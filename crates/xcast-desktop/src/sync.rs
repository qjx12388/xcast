use anyhow::{bail, Context, Result};
use reqwest::{blocking::Client, Url};
use serde::{Deserialize, Serialize};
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
struct Changes {
    items: Vec<RemoteItem>,
    next_cursor: i64,
}

#[derive(Deserialize)]
struct RemoteItem {
    item_id: String,
    payload: Option<Entry>,
    deleted: bool,
    revision: i64,
}

#[derive(Serialize)]
struct PutItem<'a> {
    payload: Option<&'a Entry>,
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

// flock is released by the OS on exit/crash; the lock file must never be unlinked.
fn lock(path: &Path) -> Result<File> {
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
    Ok(file)
}

pub fn run(store: &Store, path: &Path) -> Result<()> {
    let _lock = lock(path)?;
    let base = crate::saas::base_url()?;
    let token = crate::saas::token()?;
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
                let entry = if item.deleted {
                    None
                } else {
                    Some(item.payload.as_ref().context("remote payload missing")?)
                };
                store.merge_sync_item(collection, kind, &item.item_id, entry, item.revision)?;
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
            let response = client
                .put(endpoint(base, collection, Some(&change.id))?)
                .bearer_auth(token)
                .json(&PutItem {
                    payload: change.entry.as_ref(),
                    deleted: change.entry.is_none(),
                    expected_revision: change.expected_revision,
                })
                .send()?
                .error_for_status()
                .with_context(|| format!("upload {} failed; local data is retained", change.id))?;
            let uploaded: RemoteItem = response.json()?;
            if uploaded.item_id != change.id
                || uploaded.revision <= change.expected_revision.unwrap_or(0)
            {
                bail!("server returned an invalid upload acknowledgment");
            }
            store.mark_uploaded(&change.id, uploaded.revision, change.local_version)?;
        }
        println!("{collection}: synchronized");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn sync_endpoint_preserves_prefix_and_encodes_item_identity() {
        let base = Url::parse("http://127.0.0.1:8787/prefix/").unwrap();
        let url = endpoint(&base, "snippets", Some("item/one?#")).unwrap();
        assert_eq!(url.path(), "/prefix/v1/sync/snippets/item%2Fone%3F%23");
        assert!(url.query().is_none());
    }
}
