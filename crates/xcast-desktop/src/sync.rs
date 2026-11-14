use crate::crypto::Key;
use anyhow::{bail, Context, Result};
use reqwest::{blocking::Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    os::fd::AsRawFd,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::Duration,
};
use uuid::Uuid;
use xcast_core::{Entry, EntryKind, Store};

#[derive(Deserialize)]
struct Encryption {
    key_id: Option<String>,
    verifier: Option<Value>,
}

#[derive(Deserialize)]
struct Changes {
    items: Vec<RemoteItem>,
    next_cursor: i64,
}

#[derive(Deserialize)]
struct RemoteItem {
    item_id: String,
    payload: Option<Value>,
    deleted: bool,
    revision: i64,
}

#[derive(Serialize)]
struct PutItem {
    payload: Option<Value>,
    deleted: bool,
    expected_revision: Option<i64>,
}

fn endpoint(base: &Url, collection: &str, item: Option<&str>) -> Result<Url> {
    let mut url = base.clone();
    url.set_query(None);
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| anyhow::anyhow!("invalid sync URL"))?;
        path.pop_if_empty().extend(["v1", "sync", collection]);
        if let Some(item) = item {
            path.push(item);
        }
    }
    Ok(url)
}

struct SyncLock(File);

impl Drop for SyncLock {
    fn drop(&mut self) {
        // A forked child can retain the descriptor until exec, so unlock explicitly.
        while unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) } != 0 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                break;
            }
        }
    }
}

// The lock file must never be unlinked; the OS also unlocks on exit/crash.
fn lock(path: &Path) -> Result<SyncLock> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path.with_extension("sync-lock"))?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        bail!("private sync is already running for this database");
    }
    Ok(SyncLock(file))
}

pub fn run(store: &Store, path: &Path) -> Result<()> {
    let _lock = lock(path)?;
    let base = crate::saas::base_url()?;
    let token = crate::saas::token(&base)?;
    synchronize(store, &base, &token)
}

fn synchronize(store: &Store, base: &Url, token: &str) -> Result<()> {
    let legacy = format!(
        "{:x}",
        Sha256::digest(format!("{base}\n{token}").as_bytes())
    );
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    #[derive(Deserialize)]
    struct Account {
        id: Uuid,
    }
    let mut account_url = base.clone();
    account_url
        .path_segments_mut()
        .map_err(|_| anyhow::anyhow!("invalid sync URL"))?
        .pop_if_empty()
        .extend(["v1", "account"]);
    let account: Account = client
        .get(account_url)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    let fingerprint = format!(
        "account-v1:{:x}",
        Sha256::digest(format!("{base}\n{}", account.id).as_bytes())
    );
    store.bind_sync_account(&fingerprint, &legacy)?;
    let account = account.id.to_string();
    let scope = format!("{base}\n{account}");
    let config: Encryption = client
        .get(crate::saas::endpoint(base, &["v1", "sync-encryption"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    let key = match config.key_id {
        Some(id) => {
            let key = Key::load(&scope)?;
            if key.id() != id {
                bail!("private sync recovery key mismatch; import the correct key");
            }
            key.verify(
                &account,
                config
                    .verifier
                    .as_ref()
                    .context("encryption verifier missing")?,
            )?;
            store.pin_encryption_key(&id)?;
            Some(key)
        }
        None => {
            if store.encryption_key_id()?.is_some() {
                bail!("server attempted private sync encryption downgrade");
            }
            None
        }
    };
    for (collection, kind) in [
        ("quicklinks", EntryKind::Quicklink),
        ("snippets", EntryKind::Snippet),
        ("notes", EntryKind::Note),
    ] {
        let mut cursor = store.cursor(collection)?;
        loop {
            let response = client
                .get(endpoint(base, collection, None)?)
                .query(&[("after", cursor)])
                .bearer_auth(token)
                .send()?
                .error_for_status()?;
            let changes: Changes = response.json()?;
            let count = changes.items.len();
            for item in changes.items {
                if item.revision <= cursor {
                    bail!("server returned a non-increasing revision");
                }
                let (id, payload) = decode_item(key.as_ref(), &account, collection, &item)?;
                let entry: Option<Entry> = if item.deleted {
                    None
                } else {
                    Some(serde_json::from_value(
                        payload.context("remote payload missing")?,
                    )?)
                };
                store.merge_sync_item(collection, kind, &id, entry.as_ref(), item.revision)?;
                cursor = item.revision;
            }
            if count < 500 {
                break;
            }
            if changes.next_cursor != cursor {
                bail!("server cursor mismatch");
            }
        }
        for change in store.pending(kind)? {
            let deleted = change.entry.is_none();
            let plain = change
                .entry
                .as_ref()
                .map(serde_json::to_value)
                .transpose()?;
            let (remote_id, payload) = encode_item(
                key.as_ref(),
                &account,
                collection,
                &change.id,
                deleted,
                plain,
            )?;
            let response = client
                .put(endpoint(base, collection, Some(&remote_id))?)
                .bearer_auth(token)
                .json(&PutItem {
                    payload,
                    deleted,
                    expected_revision: change.expected_revision,
                })
                .send()?
                .error_for_status()
                .with_context(|| format!("upload {} failed; local data is retained", change.id))?;
            let uploaded: RemoteItem = response.json()?;
            if uploaded.item_id != remote_id
                || uploaded.revision <= change.expected_revision.unwrap_or(0)
            {
                bail!("server returned an invalid upload acknowledgment");
            }
            store.mark_uploaded(&change.id, uploaded.revision, change.local_version)?;
        }
        println!("{collection}: synchronized");
    }
    let collection = "settings";
    let mut cursor = store.cursor(collection)?;
    loop {
        let changes: Changes = client.get(endpoint(base,collection,None)?).query(&[("after",cursor)])
            .bearer_auth(token).send()?.error_for_status()?.json()?;
        let count = changes.items.len();
        for item in changes.items {
            anyhow::ensure!(item.revision > cursor,"server returned a non-increasing revision");
            let (wire_id,payload) = decode_item(key.as_ref(),&account,collection,&item)?;
            if let Some(id) = wire_id.strip_prefix("launcher:") {
                let settings = if item.deleted {xcast_core::LauncherSettings::default()}
                    else {serde_json::from_value(payload.context("remote launcher settings missing")?)?};
                store.merge_launcher_settings(id,&settings,item.revision)?;
            } else { store.set_cursor(collection,item.revision)?; }
            cursor = item.revision;
        }
        if count < 500 {break;}
        anyhow::ensure!(changes.next_cursor == cursor,"server cursor mismatch");
    }
    for change in store.pending_launcher_settings()? {
        let id = format!("launcher:{}",change.id);
        let (remote_id,payload) = encode_item(key.as_ref(),&account,collection,&id,false,Some(serde_json::to_value(&change.settings)?))?;
        let uploaded: RemoteItem = client.put(endpoint(base,collection,Some(&remote_id))?).bearer_auth(token)
            .json(&PutItem {payload,deleted:false,expected_revision:change.expected_revision})
            .send()?.error_for_status().context("launcher settings upload failed; local changes retained")?.json()?;
        anyhow::ensure!(uploaded.item_id == remote_id && uploaded.revision > change.expected_revision.unwrap_or(0),"invalid launcher settings acknowledgment");
        store.mark_launcher_settings_uploaded(&change.id,uploaded.revision,change.local_version)?;
    }
    println!("settings: synchronized");
    Ok(())
}

fn encode_item(
    key: Option<&Key>,
    account: &str,
    collection: &str,
    id: &str,
    deleted: bool,
    payload: Option<Value>,
) -> Result<(String, Option<Value>)> {
    match key {
        None => Ok((id.to_owned(), payload)),
        Some(key) => {
            let remote_id = key.remote_id(account, collection, id);
            let envelope = key.seal(
                account,
                collection,
                &remote_id,
                deleted,
                &json!({"id":id,"payload":payload}),
            )?;
            Ok((remote_id, Some(envelope)))
        }
    }
}
fn decode_item(
    key: Option<&Key>,
    account: &str,
    collection: &str,
    item: &RemoteItem,
) -> Result<(String, Option<Value>)> {
    if let Some(key) = key {
        let value = key.open(
            account,
            collection,
            &item.item_id,
            item.deleted,
            item.payload.as_ref().context("encrypted payload missing")?,
        )?;
        let id = value["id"].as_str().context("encrypted identity missing")?;
        if key.remote_id(account, collection, id) != item.item_id {
            bail!("encrypted identity mismatch");
        }
        Ok((
            id.to_owned(),
            if item.deleted {
                None
            } else {
                Some(value["payload"].clone())
            },
        ))
    } else {
        if item.item_id.starts_with("enc:") {
            bail!("unexpected encrypted item; local data retained");
        }
        Ok((item.item_id.clone(), item.payload.clone()))
    }
}

/// Enable is one-way; keys are persisted before any server migration, so a crash is recoverable.
pub fn encryption(
    store: &Store,
    path: &Path,
    operation: &str,
    recovery: Option<&str>,
) -> Result<()> {
    let _lock = lock(path)?;
    let base = crate::saas::base_url()?;
    let token = crate::saas::token(&base)?;
    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let account_value: Value = client
        .get(crate::saas::endpoint(&base, &["v1", "account"])?)
        .bearer_auth(&token)
        .send()?
        .error_for_status()?
        .json()?;
    let account =
        Uuid::parse_str(account_value["id"].as_str().context("invalid account")?)?.to_string();
    let fingerprint = format!(
        "account-v1:{:x}",
        Sha256::digest(format!("{base}\n{account}").as_bytes())
    );
    let legacy = format!(
        "{:x}",
        Sha256::digest(format!("{base}\n{token}").as_bytes())
    );
    store.bind_sync_account(&fingerprint, &legacy)?;
    let scope = format!("{base}\n{account}");
    let url = crate::saas::endpoint(&base, &["v1", "sync-encryption"])?;
    let config: Encryption = client
        .get(url.clone())
        .bearer_auth(&token)
        .send()?
        .error_for_status()?
        .json()?;
    if let Some(pin) = store.encryption_key_id()? {
        if config.key_id.as_deref() != Some(&pin) {
            bail!("server encryption configuration changed; local data retained");
        }
    }
    match operation {
        "status" => {
            println!(
                "Private sync encryption: {}",
                if config.key_id.is_some() {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            if let Some(id) = config.key_id {
                println!("Key ID: {id}");
                let key = Key::load(&scope)?;
                key.verify(
                    &account,
                    config.verifier.as_ref().context("verifier missing")?,
                )?;
                println!("Recovery key: available and verified in Keychain");
            }
        }
        "export" | "export-file" => {
            let key = Key::load(&scope)?;
            if config.key_id.is_some() {
                key.verify(
                    &account,
                    config.verifier.as_ref().context("verifier missing")?,
                )?;
            }
            if operation == "export-file" {
                export_key_file(Path::new(recovery.context("Choose a recovery key destination")?), &key.export())?;
            } else {
                println!("{}", key.export());
            }
        }
        "import" => {
            let key = Key::parse(recovery.context("recovery key must be supplied on stdin")?)?;
            if config.key_id.as_deref() != Some(&key.id()) {
                bail!("recovery key does not match this account");
            }
            key.verify(
                &account,
                config.verifier.as_ref().context("verifier missing")?,
            )?;
            key.store(&scope)?;
            store.pin_encryption_key(&key.id())?;
            println!("Recovery key imported into Keychain");
        }
        "enable" => {
            if config.key_id.is_some() {
                synchronize(store, &base, &token)?;
                return Ok(());
            }
            let key = match Key::load(&scope) {
                Ok(key) => key,
                Err(e) if crate::session::is_not_found(&e) => {
                    let key = Key::generate()?;
                    key.store(&scope)?;
                    key
                }
                Err(e) => return Err(e),
            };
            let mut snapshot = vec![];
            for collection in ["settings", "quicklinks", "snippets", "notes"] {
                let mut cursor = 0;
                loop {
                    let changes: Changes = client
                        .get(endpoint(&base, collection, None)?)
                        .query(&[("after", cursor)])
                        .bearer_auth(&token)
                        .send()?
                        .error_for_status()?
                        .json()?;
                    let count = changes.items.len();
                    for item in changes.items {
                        if item.revision <= cursor {
                            bail!("invalid migration revision");
                        }
                        cursor = item.revision;
                        let (encrypted_id, payload) = encode_item(
                            Some(&key),
                            &account,
                            collection,
                            &item.item_id,
                            item.deleted,
                            item.payload,
                        )?;
                        snapshot.push(json!({"collection":collection,"item_id":item.item_id,"expected_revision":item.revision,
                            "encrypted_id":encrypted_id,"payload":payload,"deleted":item.deleted}));
                    }
                    if count < 500 {
                        break;
                    }
                    if cursor != changes.next_cursor {
                        bail!("invalid migration cursor");
                    }
                }
            }
            let body = serde_json::to_vec(
                &json!({"key_id":key.id(),"verifier":key.verifier(&account)?,"items":snapshot}),
            )?;
            if body.len() > 64 * 1024 * 1024 {
                bail!("encryption upgrade exceeds 64 MiB; server data was not changed");
            }
            client
                .put(url)
                .bearer_auth(&token)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body)
                .send()?
                .error_for_status()
                .context("encryption upgrade failed; no partial migration, retry after syncing")?;
            store.pin_encryption_key(&key.id())?;
            synchronize(store, &base, &token)?;
            println!("E2EE enabled. Back up your recovery key using `encryption export` to a private file.");
        }
        _ => bail!(
            "usage: xcast-desktop encryption enable|status|export|import (import reads stdin)"
        ),
    }
    Ok(())
}

fn export_key_file(path: &Path, key: &str) -> Result<()> {
    use std::io::Write;
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
        .context("Choose a new file for the recovery key; existing files are never overwritten")?;
    if let Err(error) = file.write_all(format!("{key}\n").as_bytes()).and_then(|_| file.sync_all()) {
        let _ = std::fs::remove_file(path);
        return Err(error).context("Save recovery key");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_export_is_private_and_never_overwrites_or_follows_links() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("xcast-key-{}", Uuid::new_v4()));
        export_key_file(&path, "fixture").unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(export_key_file(&path, "replacement").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fixture\n");
        let link = path.with_extension("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(export_key_file(&link, "replacement").is_err());
        std::fs::remove_file(link).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn encrypted_wire_retains_original_identity_for_deletes_and_rejects_plaintext() {
        let key = Key::generate().unwrap();
        for deleted in [false, true] {
            let (id, payload) = encode_item(
                Some(&key),
                "account",
                "notes",
                "note:private title",
                deleted,
                if deleted {
                    None
                } else {
                    Some(json!({"text":"private body"}))
                },
            )
            .unwrap();
            let item = RemoteItem {
                item_id: id,
                payload,
                deleted,
                revision: 1,
            };
            let (local, plain) = decode_item(Some(&key), "account", "notes", &item).unwrap();
            assert_eq!(local, "note:private title");
            assert_eq!(plain.is_none(), deleted);
            assert!(decode_item(None, "account", "notes", &item).is_err());
            let plain_item = RemoteItem {
                item_id: local,
                payload: plain,
                deleted,
                revision: 1,
            };
            assert!(decode_item(Some(&key), "account", "notes", &plain_item).is_err());
        }
    }

    #[test]
    fn sync_lock_rejects_overlap_and_releases_on_drop() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("db.sqlite");
        let first = lock(&path).unwrap();
        assert!(lock(&path).is_err());
        assert!(lock(&temp.path().join("other.sqlite")).is_ok());
        drop(first);
        assert!(lock(&path).is_ok());
        let target = temp.path().join("target");
        std::fs::write(&target, "retained").unwrap();
        std::os::unix::fs::symlink(&target, path.with_file_name("symlink.sync-lock")).unwrap();
        assert!(lock(&path.with_file_name("symlink.sqlite")).is_err());
        assert_eq!(std::fs::read_to_string(target).unwrap(), "retained");
    }

    #[test]
    fn dropped_sync_lock_is_released_even_if_fork_inherited_descriptor() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("db.sqlite");
        let first = lock(&path).unwrap();
        let mut pipe = [0; 2];
        assert_eq!(unsafe { libc::pipe(pipe.as_mut_ptr()) }, 0);
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0);
        if pid == 0 {
            unsafe {
                libc::close(pipe[1]);
                let mut byte = 0u8;
                libc::read(pipe[0], (&mut byte as *mut u8).cast(), 1);
                libc::_exit(0);
            }
        }
        unsafe { libc::close(pipe[0]) };
        drop(first);
        let released = lock(&path).is_ok();
        unsafe {
            libc::close(pipe[1]);
            libc::waitpid(pid, std::ptr::null_mut(), 0);
        }
        assert!(released, "forked child retained the dropped sync lock");
    }

    #[test]
    fn sync_endpoint_preserves_prefix_and_encodes_item_identity() {
        let base = Url::parse("http://127.0.0.1:8787/prefix/").unwrap();
        let url = endpoint(&base, "snippets", Some("item/one?#")).unwrap();
        assert_eq!(url.path(), "/prefix/v1/sync/snippets/item%2Fone%3F%23");
        assert!(url.query().is_none());
    }
}
