use crate::crypto::Key;
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use reqwest::{blocking::Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::Read,
    os::fd::AsRawFd,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;
use xcast_core::{
    ai_commands::{self, AiCommand},
    ai_history::History,
    ai_workspace::{self, AiAgent, AiProject},
    decode_content_document,
    dictation::{self, DictationSettings},
    encode_content_document,
    focus::write_json_atomic,
    mcp::{self, McpServerConfig},
    notes,
    sync_config::{
        self, merge_mcp_server_preserving_local_secrets, sanitize_mcp_server_for_sync,
        validate_sync_envelope_version, SyncCategory, SyncCategorySettings, SYNC_COLLECTIONS,
    },
    window_layouts::{self, WindowLayout},
    ContentDocument, EntryKind, Store,
};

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
    let data_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let categories = SyncCategorySettings::load_from(&data_dir.join("sync-categories.json"))?;
    synchronize_with_categories(store, &base, &token, &categories, data_dir)
}

#[allow(dead_code)]
fn synchronize(store: &Store, base: &Url, token: &str) -> Result<()> {
    let data_dir = std::env::temp_dir().join("xcast-sync-default");
    synchronize_with_categories(store, base, token, &SyncCategorySettings::default(), &data_dir)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

const MAX_SYNC_AI_CHAT_BYTES: usize = 1_500_000;

fn extended_state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("sync-extended-state.json")
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CollectionSyncState {
    #[serde(default)]
    revisions: BTreeMap<String, i64>,
    #[serde(default)]
    hashes: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ExtendedSyncState {
    #[serde(default)]
    collections: BTreeMap<String, CollectionSyncState>,
}

impl ExtendedSyncState {
    fn load(data_dir: &Path) -> Result<Self> {
        let path = extended_state_path(data_dir);
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut bytes = Vec::new();
        File::open(&path)?
            .take(4 * 1024 * 1024)
            .read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes)
            .context("corrupt sync-extended-state.json; refusing to overwrite remote state")
    }

    fn save(&self, data_dir: &Path) -> Result<()> {
        write_json_atomic(&extended_state_path(data_dir), self)
    }
}

fn load_or_recover_key(
    scope: &str,
    account: &str,
    expected_id: &str,
    verifier: &Value,
) -> Result<(Key, bool)> {
    match Key::load(scope) {
        Ok(key) if key.id() == expected_id => {
            key.verify(account, verifier)?;
            return Ok((key, false));
        }
        Ok(_) => {}
        Err(err) if crate::session::is_not_found(&err) => {}
        Err(err) => return Err(err),
    }
    let pending_scope = format!("{scope}\nrotation-pending");
    if let Ok(pending) = Key::load(&pending_scope) {
        if pending.id() == expected_id && pending.verify(account, verifier).is_ok() {
            pending.store(scope)?;
            let _ = Key::delete(&pending_scope);
            return Ok((pending, true));
        }
    }
    bail!("private sync recovery key mismatch; import the correct key");
}

fn synchronize_with_categories(
    store: &Store,
    base: &Url,
    token: &str,
    categories: &SyncCategorySettings,
    data_dir: &Path,
) -> Result<()> {
    synchronize_with_categories_and_key_loader(
        store,
        base,
        token,
        categories,
        data_dir,
        load_or_recover_key,
    )
}

fn synchronize_with_categories_and_key_loader<F>(
    store: &Store,
    base: &Url,
    token: &str,
    categories: &SyncCategorySettings,
    data_dir: &Path,
    load_key: F,
) -> Result<()>
where
    F: FnOnce(&str, &str, &str, &Value) -> Result<(Key, bool)>,
{
    if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
        managed.enforce_sync(true, categories, xcast_core::enterprise_policy::unix_now())?;
    }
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
            let verifier = config
                .verifier
                .as_ref()
                .context("encryption verifier missing")?;
            let (key, recovered) = load_key(&scope, &account, &id, verifier)?;
            if recovered {
                match store.encryption_key_id()? {
                    Some(old_pin) if old_pin != id => {
                        store.rotate_encryption_key_pin(&old_pin, &id)?;
                        let _ = fs::remove_file(extended_state_path(data_dir));
                    }
                    _ => store.pin_encryption_key(&id)?,
                }
            } else {
                store.pin_encryption_key(&id)?;
            }
            Some(key)
        }
        None => {
            if store.encryption_key_id()?.is_some() {
                bail!("server attempted private sync encryption downgrade");
            }
            None
        }
    };
    if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
        managed.enforce_sync(
            key.is_some(),
            categories,
            xcast_core::enterprise_policy::unix_now(),
        )?;
    }
    let all_core = [
        (SyncCategory::Quicklinks, "quicklinks", EntryKind::Quicklink),
        (SyncCategory::Snippets, "snippets", EntryKind::Snippet),
        (SyncCategory::Notes, "notes", EntryKind::Note),
    ];
    let collections: Vec<_> = all_core
        .into_iter()
        .filter(|(cat, _, _)| categories.is_enabled(*cat))
        .map(|(_, name, kind)| (name, kind))
        .collect();
    // Decode every content page before changing local data or uploading, so an
    // unsupported future document cannot cause a partial sync.
    let mut downloaded = Vec::new();
    let mut remaining = 64 * 1024 * 1024usize;
    for &(collection, kind) in &collections {
        let mut cursor = store.cursor(collection)?;
        loop {
            let response = client
                .get(endpoint(base, collection, None)?)
                .query(&[("after", cursor)])
                .bearer_auth(token)
                .send()?
                .error_for_status()?;
            let mut bytes = Vec::new();
            response.take(remaining as u64 + 1).read_to_end(&mut bytes)?;
            anyhow::ensure!(
                bytes.len() <= remaining,
                "private sync download exceeds 64 MiB; local data retained"
            );
            remaining -= bytes.len();
            let changes: Changes = serde_json::from_slice(&bytes)?;
            let count = changes.items.len();
            anyhow::ensure!(count <= 500, "server returned too many sync items");
            for item in changes.items {
                if item.revision <= cursor {
                    bail!("server returned a non-increasing revision");
                }
                let (id, payload) = decode_item(key.as_ref(), &account, collection, &item)?;
                let document = if item.deleted {
                    None
                } else {
                    Some(content_document(
                        payload.context("remote payload missing")?,
                        &id,
                        kind,
                    )?)
                };
                downloaded.push((collection, kind, id, document, item.revision));
                cursor = item.revision;
            }
            if count < 500 {
                break;
            }
            if changes.next_cursor != cursor {
                bail!("server cursor mismatch");
            }
        }
    }
    for (collection, kind, id, document, revision) in &downloaded {
        store.merge_sync_content_document(collection, *kind, id, document.as_ref(), *revision)?;
    }
    for &(collection, kind) in &collections {
        for change in store.pending_content_documents(kind)? {
            let deleted = change.document.is_none();
            let plain = change
                .document
                .as_ref()
                .map(encode_content_document)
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
    if categories.is_enabled(SyncCategory::Settings) {
        let collection = "settings";
        let mut cursor = store.cursor(collection)?;
        loop {
            let changes: Changes = client
                .get(endpoint(base, collection, None)?)
                .query(&[("after", cursor)])
                .bearer_auth(token)
                .send()?
                .error_for_status()?
                .json()?;
            let count = changes.items.len();
            for item in changes.items {
                anyhow::ensure!(
                    item.revision > cursor,
                    "server returned a non-increasing revision"
                );
                let (wire_id, payload) = decode_item(key.as_ref(), &account, collection, &item)?;
                if let Some(id) = wire_id.strip_prefix("launcher:") {
                    let settings = if item.deleted {
                        xcast_core::LauncherSettings::default()
                    } else {
                        serde_json::from_value(payload.context("remote launcher settings missing")?)?
                    };
                    store.merge_launcher_settings(id, &settings, item.revision)?;
                } else {
                    store.set_cursor(collection, item.revision)?;
                }
                cursor = item.revision;
            }
            if count < 500 {
                break;
            }
            anyhow::ensure!(changes.next_cursor == cursor, "server cursor mismatch");
        }
        for change in store.pending_launcher_settings()? {
            let id = format!("launcher:{}", change.id);
            let (remote_id, payload) = encode_item(
                key.as_ref(),
                &account,
                collection,
                &id,
                false,
                Some(serde_json::to_value(&change.settings)?),
            )?;
            let uploaded: RemoteItem = client
                .put(endpoint(base, collection, Some(&remote_id))?)
                .bearer_auth(token)
                .json(&PutItem {
                    payload,
                    deleted: false,
                    expected_revision: change.expected_revision,
                })
                .send()?
                .error_for_status()
                .context("launcher settings upload failed; local changes retained")?
                .json()?;
            anyhow::ensure!(
                uploaded.item_id == remote_id
                    && uploaded.revision > change.expected_revision.unwrap_or(0),
                "invalid launcher settings acknowledgment"
            );
            store.mark_launcher_settings_uploaded(
                &change.id,
                uploaded.revision,
                change.local_version,
            )?;
        }
        println!("settings: synchronized");
    }
    sync_extended_categories(
        &client,
        store,
        base,
        token,
        &account,
        key.as_ref(),
        categories,
        data_dir,
        &mut remaining,
    )?;
    Ok(())
}

type DecodedChanges = Vec<(String, Option<Value>, i64)>;

#[allow(clippy::too_many_arguments)]
fn fetch_collection_changes(
    client: &Client,
    base: &Url,
    token: &str,
    account: &str,
    collection: &str,
    key: Option<&Key>,
    mut cursor: i64,
    remaining: &mut usize,
) -> Result<(DecodedChanges, i64)> {
    let mut out = Vec::new();
    loop {
        let response = client
            .get(endpoint(base, collection, None)?)
            .query(&[("after", cursor)])
            .bearer_auth(token)
            .send()?
            .error_for_status()?;
        let mut bytes = Vec::new();
        response.take(*remaining as u64 + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() <= *remaining,
            "private sync download exceeds 64 MiB; local data retained"
        );
        *remaining -= bytes.len();
        let changes: Changes = serde_json::from_slice(&bytes)?;
        let count = changes.items.len();
        anyhow::ensure!(count <= 500, "server returned too many sync items");
        for item in changes.items {
            if item.revision <= cursor {
                bail!("server returned a non-increasing revision");
            }
            let (id, payload) = decode_item(key, account, collection, &item)?;
            out.push((id, payload, item.revision));
            cursor = item.revision;
        }
        if count < 500 {
            break;
        }
        if changes.next_cursor != cursor {
            bail!("server cursor mismatch");
        }
    }
    Ok((out, cursor))
}

#[allow(clippy::too_many_arguments)]
fn sync_extended_categories(
    client: &Client,
    store: &Store,
    base: &Url,
    token: &str,
    account: &str,
    key: Option<&Key>,
    categories: &SyncCategorySettings,
    data_dir: &Path,
    remaining: &mut usize,
) -> Result<()> {
    let extended = [
        SyncCategory::AiCommands,
        SyncCategory::AiAgents,
        SyncCategory::AiProjects,
        SyncCategory::AiChats,
        SyncCategory::McpConfigs,
        SyncCategory::Themes,
        SyncCategory::WindowLayouts,
        SyncCategory::DictationStyles,
        SyncCategory::NoteAssets,
    ];
    let active: Vec<SyncCategory> = extended
        .into_iter()
        .filter(|cat| categories.is_enabled(*cat))
        .collect();
    if active.is_empty() {
        return Ok(());
    }
    let mut ext_state = ExtendedSyncState::load(data_dir)?;
    for cat in active {
        let collection = cat.collection_name();
        let prev_cursor = store.cursor(collection)?;
        let (changes, next_cursor) = fetch_collection_changes(
            client,
            base,
            token,
            account,
            collection,
            key,
            prev_cursor,
            remaining,
        )?;
        if cat == SyncCategory::NoteAssets {
            sync_note_assets(
                client,
                store,
                base,
                token,
                account,
                key,
                data_dir,
                changes,
                next_cursor,
                ext_state.collections.entry(collection.to_owned()).or_default(),
            )?;
            continue;
        }
        let col_state = ext_state.collections.entry(collection.to_owned()).or_default();
        let mut local_items = load_extended_local_items(cat, data_dir)?;
        let mut changed_local = false;
        for (id, payload, rev) in changes {
            col_state.revisions.insert(id.clone(), rev);
            match payload {
                None => {
                    let wire_opt = local_items.get(&id).map(|v| prepare_wire_value(cat, v));
                    let local_dirty = wire_opt
                        .as_ref()
                        .and_then(|v| serde_json::to_vec(v).ok())
                        .map(|b| sha256_hex(&b))
                        .is_some_and(|h| col_state.hashes.get(&id) != Some(&h));
                    if !local_dirty && local_items.remove(&id).is_some() {
                        col_state.hashes.remove(&id);
                        changed_local = true;
                    } else if !local_dirty {
                        col_state.hashes.remove(&id);
                    }
                }
                Some(remote_val) => {
                    validate_sync_envelope_version(&remote_val, 1)?;
                    let wire_val = prepare_wire_value(cat, &remote_val);
                    let remote_hash = sha256_hex(&serde_json::to_vec(&wire_val)?);
                    let existing_local = local_items.get(&id);
                    let local_dirty = existing_local
                        .and_then(|v| serde_json::to_vec(&prepare_wire_value(cat, v)).ok())
                        .map(|b| sha256_hex(&b))
                        .is_some_and(|h| col_state.hashes.get(&id) != Some(&h));
                    let take_remote = if !local_dirty {
                        true
                    } else {
                        let local_ts = existing_local
                            .and_then(|v| v.get("updated_at_unix").and_then(Value::as_i64))
                            .unwrap_or(0);
                        let remote_ts = remote_val
                            .get("updated_at_unix")
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        sync_config::merge_versioned_record(local_ts, remote_ts, false, false)
                            == sync_config::MergeDecision::TakeRemote
                    };
                    if take_remote {
                        let stored = if cat == SyncCategory::McpConfigs {
                            merge_mcp_server_preserving_local_secrets(
                                &remote_val,
                                existing_local,
                            )
                        } else {
                            remote_val
                        };
                        col_state.hashes.insert(id.clone(), remote_hash);
                        local_items.insert(id, stored);
                        changed_local = true;
                    }
                }
            }
        }
        if changed_local {
            save_extended_local_items(cat, data_dir, &local_items)?;
        }
        if next_cursor > prev_cursor {
            store.set_cursor(collection, next_cursor)?;
        }
        let mut dirty_uploads = Vec::new();
        for (id, value) in &local_items {
            let wire_val = prepare_wire_value(cat, value);
            let h = sha256_hex(&serde_json::to_vec(&wire_val)?);
            if col_state.hashes.get(id) != Some(&h) {
                dirty_uploads.push((id.clone(), Some(wire_val), Some(h)));
            }
        }
        let deleted_ids: Vec<String> = col_state
            .hashes
            .keys()
            .filter(|id| !local_items.contains_key(*id) && col_state.revisions.contains_key(*id))
            .cloned()
            .collect();
        for id in deleted_ids {
            dirty_uploads.push((id, None, None));
        }
        for (id, payload_opt, hash_opt) in dirty_uploads {
            let deleted = payload_opt.is_none();
            let expected_revision = col_state.revisions.get(&id).copied();
            let (remote_id, wire_payload) =
                encode_item(key, account, collection, &id, deleted, payload_opt)?;
            let uploaded: RemoteItem = client
                .put(endpoint(base, collection, Some(&remote_id))?)
                .bearer_auth(token)
                .json(&PutItem {
                    payload: wire_payload,
                    deleted,
                    expected_revision,
                })
                .send()?
                .error_for_status()
                .with_context(|| format!("upload {collection}/{id} failed; local data is retained"))?
                .json()?;
            anyhow::ensure!(
                uploaded.item_id == remote_id && uploaded.revision > expected_revision.unwrap_or(0),
                "server returned invalid upload acknowledgment for {collection}/{id}"
            );
            col_state.revisions.insert(id.clone(), uploaded.revision);
            match hash_opt {
                Some(h) => {
                    col_state.hashes.insert(id, h);
                }
                None => {
                    col_state.hashes.remove(&id);
                }
            }
        }
        ext_state.save(data_dir)?;
        println!("{collection}: synchronized");
    }
    Ok(())
}

fn prepare_wire_value(cat: SyncCategory, value: &Value) -> Value {
    match cat {
        SyncCategory::McpConfigs => sanitize_mcp_server_for_sync(value).0,
        _ => value.clone(),
    }
}

fn load_extended_local_items(cat: SyncCategory, data_dir: &Path) -> Result<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    match cat {
        SyncCategory::AiCommands => {
            for cmd in ai_commands::load_commands_at(&data_dir.join("ai-commands.json"))? {
                if !cmd.builtin {
                    out.insert(cmd.id.clone(), serde_json::to_value(cmd)?);
                }
            }
        }
        SyncCategory::AiAgents => {
            for agent in ai_workspace::load_agents_at(&data_dir.join("ai-agents.json"))? {
                if !agent.builtin {
                    out.insert(agent.id.clone(), serde_json::to_value(agent)?);
                }
            }
        }
        SyncCategory::AiProjects => {
            for project in ai_workspace::load_projects_at(&data_dir.join("ai-projects.json"))? {
                out.insert(project.id.clone(), serde_json::to_value(project)?);
            }
        }
        SyncCategory::AiChats => {
            let path = data_dir.join("ai-chat-history.json");
            if path.exists() && !path.with_extension("disabled").exists() {
                if let Ok(key) = Key::local_history(&path.to_string_lossy(), false) {
                    if let Ok(history) = History::load_with(&path, Some(key)) {
                        for chat in history.conversations {
                            let val = serde_json::to_value(&chat)?;
                            if serde_json::to_vec(&val)?.len() <= MAX_SYNC_AI_CHAT_BYTES {
                                out.insert(chat.id.clone(), val);
                            }
                        }
                    }
                }
            }
        }
        SyncCategory::McpConfigs => {
            for srv in mcp::load_user_servers_at(&data_dir.join("mcp-servers.json"))? {
                out.insert(srv.name.clone(), srv.to_registry_value()?);
            }
        }
        SyncCategory::Themes => {
            let path = data_dir.join("custom-theme.json");
            if path.exists() {
                let theme = crate::theme::CustomTheme::import_json(&path)?;
                out.insert("active".to_owned(), serde_json::to_value(theme)?);
            }
        }
        SyncCategory::WindowLayouts => {
            for layout in window_layouts::load_layouts_from(&data_dir.join("window-layouts.json"))? {
                out.insert(layout.id.clone(), serde_json::to_value(layout)?);
            }
        }
        SyncCategory::DictationStyles => {
            let path = data_dir.join("dictation-settings.json");
            if path.exists() {
                let settings = dictation::load_dictation_settings_at(&path)?;
                out.insert("settings".to_owned(), serde_json::to_value(settings)?);
            }
        }
        SyncCategory::NoteAssets
        | SyncCategory::Quicklinks
        | SyncCategory::Snippets
        | SyncCategory::Notes
        | SyncCategory::Settings => {}
    }
    Ok(out)
}

fn merge_synced_ai_chats(
    existing: Vec<xcast_core::ai_history::Conversation>,
    items: &BTreeMap<String, Value>,
) -> Result<Vec<xcast_core::ai_history::Conversation>> {
    let mut merged = Vec::with_capacity(items.len());
    for v in items.values() {
        merged.push(serde_json::from_value(v.clone())?);
    }
    for chat in existing {
        if !items.contains_key(&chat.id)
            && serde_json::to_vec(&chat)?.len() > MAX_SYNC_AI_CHAT_BYTES
        {
            merged.push(chat);
        }
    }
    Ok(merged)
}

fn save_extended_local_items(
    cat: SyncCategory,
    data_dir: &Path,
    items: &BTreeMap<String, Value>,
) -> Result<()> {
    match cat {
        SyncCategory::AiCommands => {
            let mut cmds = Vec::with_capacity(items.len());
            for v in items.values() {
                let mut cmd: AiCommand = serde_json::from_value(v.clone())?;
                cmd.builtin = false;
                ai_commands::validate_command(&cmd)?;
                cmds.push(cmd);
            }
            ai_commands::save_commands_at(&data_dir.join("ai-commands.json"), &cmds)?;
        }
        SyncCategory::AiAgents => {
            let path = data_dir.join("ai-agents.json");
            let existing = ai_workspace::load_agents_at(&path)?;
            for old in existing {
                if !items.contains_key(&old.id) {
                    let _ = ai_workspace::delete_agent_at(&path, &old.id);
                }
            }
            for v in items.values() {
                let mut agent: AiAgent = serde_json::from_value(v.clone())?;
                agent.builtin = false;
                ai_workspace::upsert_agent_at(&path, agent)?;
            }
        }
        SyncCategory::AiProjects => {
            let path = data_dir.join("ai-projects.json");
            let existing = ai_workspace::load_projects_at(&path)?;
            for old in existing {
                if !items.contains_key(&old.id) {
                    let _ = ai_workspace::delete_project_at(&path, &old.id);
                }
            }
            for v in items.values() {
                let project: AiProject = serde_json::from_value(v.clone())?;
                ai_workspace::upsert_project_at(&path, project)?;
            }
        }
        SyncCategory::AiChats => {
            let path = data_dir.join("ai-chat-history.json");
            if !path.with_extension("disabled").exists() {
                let key = Key::local_history(&path.to_string_lossy(), true)?;
                let mut history = if path.exists() {
                    History::load_with(&path, Some(key.clone()))?
                } else {
                    History::default()
                };
                history.set_key(key);
                let existing = std::mem::take(&mut history.conversations);
                history.conversations = merge_synced_ai_chats(existing, items)?;
                history.save(&path)?;
            }
        }
        SyncCategory::McpConfigs => {
            let path = data_dir.join("mcp-servers.json");
            let mut servers = Vec::with_capacity(items.len());
            for v in items.values() {
                servers.push(McpServerConfig::from_registry_value(None, v)?);
            }
            mcp::save_user_servers_at(&path, &servers)?;
        }
        SyncCategory::Themes => {
            let path = data_dir.join("custom-theme.json");
            match items.get("active") {
                Some(v) => {
                    let theme: crate::theme::CustomTheme = serde_json::from_value(v.clone())?;
                    theme.validate()?;
                    write_json_atomic(&path, &theme)?;
                }
                None => match fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                },
            }
        }
        SyncCategory::WindowLayouts => {
            let mut layouts = Vec::with_capacity(items.len());
            for v in items.values() {
                layouts.push(serde_json::from_value::<WindowLayout>(v.clone())?);
            }
            window_layouts::save_layouts_to(&data_dir.join("window-layouts.json"), &layouts)?;
        }
        SyncCategory::DictationStyles => {
            if let Some(v) = items.get("settings") {
                let settings: DictationSettings = serde_json::from_value(v.clone())?;
                dictation::save_dictation_settings_at(
                    &data_dir.join("dictation-settings.json"),
                    &settings,
                )?;
            }
        }
        SyncCategory::NoteAssets
        | SyncCategory::Quicklinks
        | SyncCategory::Snippets
        | SyncCategory::Notes
        | SyncCategory::Settings => {}
    }
    Ok(())
}

fn safe_note_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && !name.contains("..")
}

#[allow(clippy::too_many_arguments)]
fn sync_note_assets(
    client: &Client,
    store: &Store,
    base: &Url,
    token: &str,
    account: &str,
    key: Option<&Key>,
    data_dir: &Path,
    changes: Vec<(String, Option<Value>, i64)>,
    next_cursor: i64,
    col_state: &mut CollectionSyncState,
) -> Result<()> {
    let assets_dir = data_dir.join("note-assets");
    let prev_cursor = store.cursor("note_assets")?;
    for (id, payload, rev) in changes {
        col_state.revisions.insert(id.clone(), rev);
        if !safe_note_asset_name(&id) {
            bail!("invalid remote note asset filename");
        }
        match payload {
            None => {
                let target = assets_dir.join(&id);
                let local_dirty = fs::read(&target)
                    .ok()
                    .map(|b| sha256_hex(&b))
                    .is_some_and(|h| col_state.hashes.get(&id) != Some(&h));
                if !local_dirty {
                    let _ = fs::remove_file(target);
                    col_state.hashes.remove(&id);
                }
            }
            Some(val) => {
                validate_sync_envelope_version(&val, 1)?;
                let b64 = val["data_base64"]
                    .as_str()
                    .context("remote note asset missing data_base64")?;
                let raw = STANDARD.decode(b64)?;
                anyhow::ensure!(
                    raw.len() <= notes::MAX_NOTE_ASSET_BYTES,
                    "remote note asset exceeds 5 MiB limit"
                );
                let sha = sha256_hex(&raw);
                if let Some(expected_sha) = val["sha256"].as_str() {
                    anyhow::ensure!(sha == expected_sha, "remote note asset checksum mismatch");
                }
                fs::create_dir_all(&assets_dir)?;
                let dest = assets_dir.join(&id);
                let temp = assets_dir.join(format!(".{}.tmp", Uuid::new_v4()));
                fs::write(&temp, &raw)?;
                fs::rename(&temp, &dest)?;
                col_state.hashes.insert(id, sha);
            }
        }
    }
    if next_cursor > prev_cursor {
        store.set_cursor("note_assets", next_cursor)?;
    }
    let mut present = BTreeSet::new();
    if assets_dir.is_dir() {
        for entry in fs::read_dir(&assets_dir)? {
            let entry = entry?;
            let path = entry.path();
            if fs::symlink_metadata(&path)?.is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !safe_note_asset_name(&name) {
                    continue;
                }
                let bytes = fs::read(&path)?;
                if bytes.len() > notes::MAX_NOTE_ASSET_BYTES {
                    continue;
                }
                let sha = sha256_hex(&bytes);
                present.insert(name.clone());
                if col_state.hashes.get(&name) != Some(&sha) {
                    let payload = json!({
                        "schema_version": 1,
                        "file_name": name,
                        "sha256": sha,
                        "data_base64": STANDARD.encode(&bytes),
                    });
                    let expected_revision = col_state.revisions.get(&name).copied();
                    let (remote_id, wire_payload) = encode_item(
                        key,
                        account,
                        "note_assets",
                        &name,
                        false,
                        Some(payload),
                    )?;
                    let uploaded: RemoteItem = client
                        .put(endpoint(base, "note_assets", Some(&remote_id))?)
                        .bearer_auth(token)
                        .json(&PutItem {
                            payload: wire_payload,
                            deleted: false,
                            expected_revision,
                        })
                        .send()?
                        .error_for_status()?
                        .json()?;
                    anyhow::ensure!(
                        uploaded.item_id == remote_id
                            && uploaded.revision > expected_revision.unwrap_or(0),
                        "invalid note asset upload acknowledgment"
                    );
                    col_state.revisions.insert(name.clone(), uploaded.revision);
                    col_state.hashes.insert(name, sha);
                }
            }
        }
    }
    let removed: Vec<String> = col_state
        .hashes
        .keys()
        .filter(|name| !present.contains(*name) && col_state.revisions.contains_key(*name))
        .cloned()
        .collect();
    for name in removed {
        let expected_revision = col_state.revisions.get(&name).copied();
        let (remote_id, wire_payload) =
            encode_item(key, account, "note_assets", &name, true, None)?;
        let uploaded: RemoteItem = client
            .put(endpoint(base, "note_assets", Some(&remote_id))?)
            .bearer_auth(token)
            .json(&PutItem {
                payload: wire_payload,
                deleted: true,
                expected_revision,
            })
            .send()?
            .error_for_status()?
            .json()?;
        col_state.revisions.insert(name.clone(), uploaded.revision);
        col_state.hashes.remove(&name);
    }
    println!("note_assets: synchronized");
    Ok(())
}

fn rotate_with_keys(
    store: &Store,
    base: &Url,
    token: &str,
    account: &str,
    old_key: &Key,
    new_key: &Key,
    data_dir: &Path,
) -> Result<()> {
    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut snapshot = Vec::new();
    for &collection in SYNC_COLLECTIONS {
        let mut cursor = 0i64;
        loop {
            let changes: Changes = client
                .get(endpoint(base, collection, None)?)
                .query(&[("after", cursor)])
                .bearer_auth(token)
                .send()?
                .error_for_status()?
                .json()?;
            let count = changes.items.len();
            for item in changes.items {
                if item.revision <= cursor {
                    bail!("invalid rotation revision");
                }
                let (plain_id, plain_payload) =
                    decode_item(Some(old_key), account, collection, &item)?;
                let (encrypted_id, reencoded_payload) = encode_item(
                    Some(new_key),
                    account,
                    collection,
                    &plain_id,
                    item.deleted,
                    plain_payload,
                )?;
                cursor = item.revision;
                snapshot.push(json!({
                    "collection": collection,
                    "item_id": item.item_id,
                    "expected_revision": item.revision,
                    "encrypted_id": encrypted_id,
                    "payload": reencoded_payload,
                    "deleted": item.deleted,
                }));
            }
            if count < 500 {
                break;
            }
            if cursor != changes.next_cursor {
                bail!("invalid rotation cursor");
            }
        }
    }
    let body = serde_json::to_vec(&json!({
        "old_key_id": old_key.id(),
        "new_key_id": new_key.id(),
        "verifier": new_key.verifier(account)?,
        "items": snapshot,
    }))?;
    if body.len() > 64 * 1024 * 1024 {
        bail!("key rotation snapshot exceeds 64 MiB; server data was not changed");
    }
    client
        .post(crate::saas::endpoint(base, &["v1", "sync-encryption", "rotate"])?)
        .bearer_auth(token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()?
        .error_for_status()
        .context("key rotation failed; retry after syncing")?;
    store.rotate_encryption_key_pin(&old_key.id(), &new_key.id())?;
    let _ = fs::remove_file(extended_state_path(data_dir));
    Ok(())
}

pub fn reset_local_binding(store: &Store, path: &Path) -> Result<()> {
    let _lock = lock(path)?;
    let data_dir = path.parent().unwrap_or_else(|| Path::new("."));
    store.reset_sync_state()?;
    let _ = fs::remove_file(extended_state_path(data_dir));
    Ok(())
}

fn wipe_remote_with_base(
    store: &Store,
    base: &Url,
    token: &str,
    data_dir: &Path,
    delete_keychain: bool,
) -> Result<()> {
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let account_value: Value = client
        .get(crate::saas::endpoint(base, &["v1", "account"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    let account =
        Uuid::parse_str(account_value["id"].as_str().context("invalid account")?)?.to_string();
    let scope = format!("{base}\n{account}");
    client
        .delete(crate::saas::endpoint(base, &["v1", "sync"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()
        .context("remote sync wipe failed")?;
    store.reset_sync_state()?;
    let _ = fs::remove_file(extended_state_path(data_dir));
    if delete_keychain {
        let _ = Key::delete(&scope);
    }
    Ok(())
}

fn content_document(value: Value, id: &str, kind: EntryKind) -> Result<ContentDocument> {
    let document = decode_content_document(value)?;
    anyhow::ensure!(document.entry.id == id && document.entry.kind == kind, "remote content identity mismatch");
    Ok(document)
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

fn verify_or_recover_encryption_pin<F>(
    store: &Store,
    config: &Encryption,
    data_dir: &Path,
    recover_key: F,
) -> Result<()>
where
    F: FnOnce(&str, &Value) -> Result<(Key, bool)>,
{
    if let Some(pin) = store.encryption_key_id()? {
        if config.key_id.as_deref() != Some(&pin) {
            let mut recovered = false;
            if let (Some(id), Some(verifier)) = (config.key_id.as_deref(), config.verifier.as_ref())
            {
                if let Ok((key, true)) = recover_key(id, verifier) {
                    store.rotate_encryption_key_pin(&pin, &key.id())?;
                    let _ = fs::remove_file(extended_state_path(data_dir));
                    recovered = true;
                }
            }
            if !recovered {
                bail!("server encryption configuration changed; local data retained");
            }
        }
    }
    Ok(())
}

fn import_recovery_key<F>(
    store: &Store,
    account: &str,
    config: &Encryption,
    recovery: &str,
    data_dir: &Path,
    store_key: F,
) -> Result<()>
where
    F: FnOnce(&Key) -> Result<()>,
{
    let key = Key::parse(recovery)?;
    if config.key_id.as_deref() != Some(&key.id()) {
        bail!("recovery key does not match this account");
    }
    key.verify(
        account,
        config.verifier.as_ref().context("verifier missing")?,
    )?;
    store_key(&key)?;
    match store.encryption_key_id()? {
        Some(old_pin) if old_pin != key.id() => {
            store.rotate_encryption_key_pin(&old_pin, &key.id())?;
            let _ = fs::remove_file(extended_state_path(data_dir));
        }
        None => {
            store.pin_encryption_key(&key.id())?;
            let _ = fs::remove_file(extended_state_path(data_dir));
        }
        Some(_) => {
            store.pin_encryption_key(&key.id())?;
        }
    }
    Ok(())
}

/// Enable is one-way; keys are persisted before any server migration, so a crash is recoverable.
pub fn encryption(
    store: &Store,
    path: &Path,
    operation: &str,
    recovery: Option<&str>,
) -> Result<()> {
    let _lock = lock(path)?;
    if matches!(operation, "enable" | "rotate") {
        if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
            anyhow::ensure!(
                !managed.is_stale(xcast_core::enterprise_policy::unix_now()),
                "cached organization policy expired; refresh enterprise policy before syncing"
            );
            anyhow::ensure!(
                managed.policy.sync_allowed,
                "Cloud Sync is disabled by organization enterprise policy"
            );
        }
    }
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
    let data_dir = path.parent().unwrap_or_else(|| Path::new("."));
    if operation == "import" {
        import_recovery_key(
            store,
            &account,
            &config,
            recovery.context("recovery key must be supplied on stdin")?,
            data_dir,
            |key| {
                key.store(&scope)?;
                let _ = Key::delete(&format!("{scope}\nrotation-pending"));
                Ok(())
            },
        )?;
        println!("Recovery key imported into Keychain");
        return Ok(());
    }
    verify_or_recover_encryption_pin(store, &config, data_dir, |id, verifier| {
        load_or_recover_key(&scope, &account, id, verifier)
    })?;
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
        "enable" => {
            if config.key_id.is_some() {
                let data_dir = path.parent().unwrap_or_else(|| Path::new("."));
                let categories =
                    SyncCategorySettings::load_from(&data_dir.join("sync-categories.json"))?;
                synchronize_with_categories(store, &base, &token, &categories, data_dir)?;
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
            for collection in SYNC_COLLECTIONS {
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
                        if !item.deleted {
                            let kind = match *collection {
                                "quicklinks" => Some(EntryKind::Quicklink),
                                "snippets" => Some(EntryKind::Snippet),
                                "notes" => Some(EntryKind::Note),
                                _ => None,
                            };
                            if let Some(kind) = kind {
                                content_document(
                                    item.payload.clone().context("remote payload missing")?,
                                    &item.item_id,
                                    kind,
                                )?;
                            }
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
            let data_dir = path.parent().unwrap_or_else(|| Path::new("."));
            let categories =
                SyncCategorySettings::load_from(&data_dir.join("sync-categories.json"))?;
            synchronize_with_categories(store, &base, &token, &categories, data_dir)?;
            println!("E2EE enabled. Back up your recovery key using `encryption export` to a private file.");
        }
        "rotate" => {
            if config.key_id.is_none() {
                bail!("enable private sync encryption before rotating keys");
            }
            let old_key = Key::load(&scope)?;
            old_key.verify(
                &account,
                config
                    .verifier
                    .as_ref()
                    .context("encryption verifier missing")?,
            )?;
            let new_key = Key::generate()?;
            let pending_scope = format!("{scope}\nrotation-pending");
            new_key.store(&pending_scope)?;
            let data_dir = path.parent().unwrap_or_else(|| Path::new("."));
            rotate_with_keys(
                store,
                &base,
                &token,
                &account,
                &old_key,
                &new_key,
                data_dir,
            )?;
            new_key.store(&scope)?;
            let _ = Key::delete(&pending_scope);
            let categories =
                SyncCategorySettings::load_from(&data_dir.join("sync-categories.json"))?;
            synchronize_with_categories(store, &base, &token, &categories, data_dir)?;
            println!(
                "Private sync recovery key rotated to {}. Export your new recovery key backup.",
                new_key.id()
            );
        }
        "wipe" => {
            let data_dir = path.parent().unwrap_or_else(|| Path::new("."));
            wipe_remote_with_base(store, &base, &token, data_dir, true)?;
            println!("Cloud sync data wiped; local data on this device was preserved.");
        }
        _ => bail!(
            "usage: xcast-desktop encryption enable|rotate|wipe|status|export|import (import reads stdin)"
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

    fn snippet(id: &str) -> xcast_core::Entry {
        xcast_core::Entry { id: id.into(), kind: EntryKind::Snippet, title: "Fixture".into(), subtitle: String::new(), target: "body".into() }
    }

    #[test]
    fn encrypted_content_preserves_legacy_and_metadata_documents() {
        let key = Key::generate().unwrap();
        for metadata in [xcast_core::ContentMetadata::default(), xcast_core::ContentMetadata { tags: vec!["work".into()], snippet_keyword: ";fixture".into(), ..Default::default() }] {
            let document = ContentDocument { entry: snippet("fixture"), metadata };
            let plain = encode_content_document(&document).unwrap();
            let (item_id, payload) = encode_item(Some(&key), "account", "snippets", "fixture", false, Some(plain.clone())).unwrap();
            let item = RemoteItem { item_id, payload, deleted: false, revision: 1 };
            let (id, decrypted) = decode_item(Some(&key), "account", "snippets", &item).unwrap();
            assert_eq!(decrypted.as_ref(), Some(&plain));
            let restored = content_document(decrypted.unwrap(), &id, EntryKind::Snippet).unwrap();
            assert_eq!(encode_content_document(&restored).unwrap(), plain);
        }
    }

    #[test]
    fn sync_download_and_upload_preserve_content_metadata() {
        use std::{io::{BufRead, BufReader, Read, Write}, net::TcpListener, thread};
        let local = ContentDocument { entry: snippet("local"), metadata: xcast_core::ContentMetadata { tags: vec!["local-tag".into()], snippet_keyword: ";local".into(), ..Default::default() } };
        let remote = ContentDocument { entry: snippet("remote"), metadata: xcast_core::ContentMetadata { tags: vec!["remote-tag".into()], snippet_keyword: ";remote".into(), ..Default::default() } };
        let remote_wire = encode_content_document(&remote).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let mut upload = None;
            for _ in 0..7 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() { break; }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") { length = value.trim().parse().unwrap(); }
                }
                let mut request_body = vec![0; length];
                reader.read_exact(&mut request_body).unwrap();
                let body = if first.starts_with("PUT ") {
                    upload = Some(serde_json::from_slice::<Value>(&request_body).unwrap());
                    json!({"item_id":"local","payload":null,"deleted":false,"revision":2})
                } else if first.contains("/v1/account ") {
                    json!({"id":"3ba2478d-9c1d-4efe-a61c-b9f5bf0fa2f5"})
                } else if first.contains("/v1/sync-encryption ") {
                    json!({"key_id":null,"verifier":null})
                } else if first.contains("/v1/sync/snippets?") {
                    json!({"items":[{"item_id":"remote","payload":remote_wire,"deleted":false,"revision":1}],"next_cursor":1})
                } else {
                    json!({"items":[],"next_cursor":0})
                }.to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
            }
            upload.unwrap()
        });
        let store = Store::open(Path::new(":memory:")).unwrap();
        store.upsert_content_document(&local).unwrap();
        synchronize(&store, &base, "fixture").unwrap();
        assert_eq!(store.content_document("remote").unwrap(), Some(remote));
        assert_eq!(store.content_document("local").unwrap(), Some(local.clone()));
        assert_eq!(server.join().unwrap()["payload"], encode_content_document(&local).unwrap());
        assert!(store.pending_content_documents(EntryKind::Snippet).unwrap().is_empty());
    }

    #[test]
    fn unsupported_download_does_not_merge_advance_or_upload() {
        use std::{io::{BufRead, BufReader, Write}, net::TcpListener, thread};
        for invalid in [json!({"version": 99}), json!({"version": 2, "entry": {}})] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
            let server = thread::spawn(move || {
                let mut requests = Vec::new();
                for _ in 0..4 {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    reader.read_line(&mut first).unwrap();
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" || line.is_empty() { break; }
                    }
                    requests.push(first.clone());
                    let body = if first.contains("/v1/account ") {
                        json!({"id":"3ba2478d-9c1d-4efe-a61c-b9f5bf0fa2f5"})
                    } else if first.contains("/v1/sync-encryption ") {
                        json!({"key_id":null,"verifier":null})
                    } else if first.contains("/v1/sync/quicklinks?") {
                        json!({"items":[{"item_id":"remote","payload":{"id":"remote","kind":"quicklink","title":"remote","subtitle":"","target":"https://example.test"},"deleted":false,"revision":1}],"next_cursor":1})
                    } else {
                        json!({"items":[{"item_id":"future","payload":invalid,"deleted":false,"revision":1}],"next_cursor":1})
                    }.to_string();
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
                }
                requests
            });
            let store = Store::open(Path::new(":memory:")).unwrap();
            store.upsert(&snippet("local")).unwrap();
            let before = serde_json::to_value(store.pending(EntryKind::Snippet).unwrap()[0].entry.as_ref().unwrap()).unwrap();
            assert!(synchronize(&store, &base, "fixture").is_err());
            let requests = server.join().unwrap();
            assert!(requests.iter().all(|request| request.starts_with("GET ")));
            assert_eq!(store.cursor("quicklinks").unwrap(), 0);
            assert_eq!(store.cursor("snippets").unwrap(), 0);
            assert!(!store.list().unwrap().iter().any(|entry| entry.id == "remote"));
            let pending = store.pending(EntryKind::Snippet).unwrap();
            assert_eq!(pending.len(), 1);
            assert_eq!(serde_json::to_value(pending[0].entry.as_ref().unwrap()).unwrap(), before);
        }
    }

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

    #[test]
    fn extended_category_sync_redacts_mcp_secrets_and_roundtrips_e2ee() {
        use std::{
            collections::HashMap,
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            sync::{Arc, Mutex},
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("xcast.db");
        let store = Store::open(&db_path).unwrap();

        ai_commands::save_commands_at(
            &dir.path().join("ai-commands.json"),
            &[AiCommand {
                id: "cmd-local".into(),
                title: "Refactor".into(),
                subtitle: "Keep small".into(),
                prompt: "Refactor {selection}".into(),
                model_override: None,
                reasoning_effort: xcast_core::ai::ReasoningEffort::Medium,
                allow_tools: false,
                builtin: false,
                updated_at_unix: 100,
            }],
        )
        .unwrap();

        let mut env = BTreeMap::new();
        env.insert("OPENAI_API_KEY".into(), "sk-top-secret".into());
        env.insert("MCP_LOG".into(), "info".into());
        mcp::save_user_servers_at(
            &dir.path().join("mcp-servers.json"),
            &[
                McpServerConfig {
                    name: "github".into(),
                    transport: "http".into(),
                    command: None,
                    args: vec![],
                    env: BTreeMap::new(),
                    url: Some("https://api.example.com/mcp".into()),
                    headers: BTreeMap::from([
                        ("Authorization".into(), "Bearer gh-secret".into()),
                        ("X-Team".into(), "eng".into()),
                    ]),
                    description: Some("GitHub".into()),
                    source: None,
                },
                McpServerConfig {
                    name: "local-stdio".into(),
                    transport: "stdio".into(),
                    command: Some("mcp-tool".into()),
                    args: vec![],
                    env,
                    url: None,
                    headers: BTreeMap::new(),
                    description: Some("Stdio".into()),
                    source: None,
                },
            ],
        )
        .unwrap();

        fs::create_dir_all(dir.path().join("note-assets")).unwrap();
        fs::write(dir.path().join("note-assets/diagram.png"), b"PNG-BYTES").unwrap();

        let remote_cmd = json!({
            "id": "cmd-remote",
            "title": "Summarize",
            "subtitle": "",
            "prompt": "Summarize {selection}",
            "model_override": null,
            "reasoning_effort": "off",
            "allow_tools": false,
            "builtin": false,
            "updated_at_unix": 200
        });
        let stored_uploads: Arc<Mutex<HashMap<String, Value>>> = Arc::new(Mutex::new(HashMap::new()));
        let uploads_clone = Arc::clone(&stored_uploads);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let mut next_rev = 1i64;
            for _ in 0..9 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let path = first.split_whitespace().nth(1).unwrap_or("");
                let resp = if first.starts_with("PUT ") {
                    let parsed: Value = serde_json::from_slice(&req_body).unwrap();
                    let col_item = path.strip_prefix("/v1/sync/").unwrap_or(path);
                    uploads_clone
                        .lock()
                        .unwrap()
                        .insert(col_item.to_owned(), parsed.clone());
                    let item_id = col_item.split('/').nth(1).unwrap_or("");
                    next_rev += 1;
                    json!({
                        "collection": col_item.split('/').next().unwrap_or(""),
                        "item_id": item_id,
                        "payload": parsed["payload"],
                        "deleted": false,
                        "revision": next_rev
                    })
                } else if path == "/v1/account" {
                    json!({"id": "3ba2478d-9c1d-4efe-a61c-b9f5bf0fa2f5"})
                } else if path == "/v1/sync-encryption" {
                    json!({"key_id": null, "verifier": null})
                } else if path.starts_with("/v1/sync/ai_commands?") {
                    json!({"items": [{"collection": "ai_commands", "item_id": "cmd-remote", "payload": remote_cmd, "deleted": false, "revision": 1}], "next_cursor": 1})
                } else {
                    json!({"items": [], "next_cursor": 0})
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.len(),
                    resp
                )
                .unwrap();
            }
        });

        let mut categories = SyncCategorySettings::default();
        for cat in SyncCategory::ALL {
            categories.set_enabled(cat, false);
        }
        categories.set_enabled(SyncCategory::AiCommands, true);
        categories.set_enabled(SyncCategory::McpConfigs, true);
        categories.set_enabled(SyncCategory::NoteAssets, true);

        synchronize_with_categories(&store, &base, "tok", &categories, dir.path()).unwrap();
        server.join().unwrap();

        let cmds = ai_commands::load_commands_at(&dir.path().join("ai-commands.json")).unwrap();
        assert_eq!(cmds.len(), 2);
        assert!(cmds.iter().any(|c| c.id == "cmd-remote"));

        let uploads = stored_uploads.lock().unwrap();
        let gh_wire = uploads["mcp_configs/github"]["payload"].to_string();
        assert!(!gh_wire.contains("gh-secret"));
        assert!(gh_wire.contains("X-Team"));
        let stdio_wire = uploads["mcp_configs/local-stdio"]["payload"].to_string();
        assert!(!stdio_wire.contains("sk-top-secret"));
        assert!(stdio_wire.contains("MCP_LOG"));
        assert!(uploads["note_assets/diagram.png"]["payload"]["sha256"].is_string());

        let local_servers = mcp::load_user_servers_at(&dir.path().join("mcp-servers.json")).unwrap();
        assert_eq!(local_servers[0].headers["Authorization"], "Bearer gh-secret");
        assert_eq!(local_servers[1].env["OPENAI_API_KEY"], "sk-top-secret");
    }

    #[test]
    fn key_rotation_reencrypts_snapshot_and_updates_pinned_key() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("xcast.db")).unwrap();
        let account = "3ba2478d-9c1d-4efe-a61c-b9f5bf0fa2f5";
        let old_key = Key::generate().unwrap();
        let new_key = Key::generate().unwrap();
        store.pin_encryption_key(&old_key.id()).unwrap();
        store.set_cursor("notes", 12).unwrap();

        let (enc_id, enc_payload) = encode_item(
            Some(&old_key),
            account,
            "notes",
            "note:secret",
            false,
            Some(json!({"id":"note:secret","kind":"note","title":"Secret","subtitle":"","target":"hello"})),
        )
        .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let old_id_copy = old_key.id();
        let new_id_copy = new_key.id();
        let server = thread::spawn(move || {
            let mut rotate_body = Value::Null;
            // 13 GET collection calls + 1 POST /v1/sync-encryption/rotate
            for _ in 0..14 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let path = first.split_whitespace().nth(1).unwrap_or("");
                if first.starts_with("POST /v1/sync-encryption/rotate") {
                    rotate_body = serde_json::from_slice(&req_body).unwrap();
                    write!(
                        stream,
                        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                } else {
                    let resp = if path.starts_with("/v1/sync/notes?") {
                        json!({
                            "items": [{
                                "collection": "notes",
                                "item_id": enc_id,
                                "payload": enc_payload,
                                "deleted": false,
                                "revision": 7
                            }],
                            "next_cursor": 7
                        })
                    } else {
                        json!({"items": [], "next_cursor": 0})
                    }
                    .to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                }
            }
            assert_eq!(rotate_body["old_key_id"], old_id_copy);
            assert_eq!(rotate_body["new_key_id"], new_id_copy);
            rotate_body
        });

        rotate_with_keys(&store, &base, "tok", account, &old_key, &new_key, dir.path()).unwrap();
        let body = server.join().unwrap();
        assert_eq!(store.encryption_key_id().unwrap().as_deref(), Some(new_key.id().as_str()));
        assert_eq!(store.cursor("notes").unwrap(), 0);

        let rotated_item = &body["items"][0];
        let item = RemoteItem {
            item_id: rotated_item["encrypted_id"].as_str().unwrap().to_owned(),
            payload: Some(rotated_item["payload"].clone()),
            deleted: false,
            revision: 8,
        };
        assert!(decode_item(Some(&old_key), account, "notes", &item).is_err());
        let (decoded_id, decoded_payload) = decode_item(Some(&new_key), account, "notes", &item).unwrap();
        assert_eq!(decoded_id, "note:secret");
        assert_eq!(decoded_payload.unwrap()["target"], "hello");
    }

    #[test]
    fn wipe_remote_clears_sync_state_while_preserving_local_entries() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("xcast.db")).unwrap();
        let entry = xcast_core::Entry {
            id: "snippet:kept".into(),
            kind: EntryKind::Snippet,
            title: "Kept".into(),
            subtitle: String::new(),
            target: "local body".into(),
        };
        store.upsert(&entry).unwrap();
        store.set_sync_enabled(true).unwrap();
        store.pin_encryption_key("key-123").unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                if first.starts_with("DELETE /v1/sync") {
                    write!(
                        stream,
                        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                } else {
                    let body = json!({"id": "3ba2478d-9c1d-4efe-a61c-b9f5bf0fa2f5"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                }
            }
        });

        wipe_remote_with_base(&store, &base, "tok", dir.path(), false).unwrap();
        server.join().unwrap();
        assert!(!store.sync_enabled().unwrap());
        assert!(store.encryption_key_id().unwrap().is_none());
        assert_eq!(store.list().unwrap(), vec![entry]);
    }

    #[test]
    fn oversized_ai_chat_is_preserved_during_sync_save() {
        let oversized = xcast_core::ai_history::Conversation {
            id: "chat-oversized".into(),
            team: "team-1".into(),
            server: "https://sync.example.invalid".into(),
            messages: vec![xcast_core::ai_history::Message {
                role: "user".into(),
                content: "x".repeat(MAX_SYNC_AI_CHAT_BYTES + 1024),
            }],
            ..Default::default()
        };
        let remote = xcast_core::ai_history::Conversation {
            id: "chat-synced".into(),
            team: "team-1".into(),
            server: "https://sync.example.invalid".into(),
            messages: vec![xcast_core::ai_history::Message {
                role: "user".into(),
                content: "hello".into(),
            }],
            ..Default::default()
        };
        let mut items = BTreeMap::new();
        items.insert("chat-synced".into(), serde_json::to_value(&remote).unwrap());

        let merged = merge_synced_ai_chats(vec![oversized], &items).unwrap();
        let ids: Vec<&str> = merged.iter().map(|c| c.id.as_str()).collect();
        assert!(ids.contains(&"chat-synced"));
        assert!(ids.contains(&"chat-oversized"));
    }

    #[test]
    fn corrupt_extended_sync_state_returns_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(extended_state_path(dir.path()), b"{not-valid-json").unwrap();
        assert!(ExtendedSyncState::load(dir.path()).is_err());
    }

    #[test]
    fn secondary_device_rotated_key_import_transitions_pin_and_syncs_cleanly() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            sync::{Arc, Mutex},
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("xcast.db")).unwrap();
        let account = "3ba2478d-9c1d-4efe-a61c-b9f5bf0fa2f5";
        let old_key = Key::generate().unwrap();
        let new_key = Key::generate().unwrap();

        let shared_doc = ContentDocument {
            entry: xcast_core::Entry {
                id: "note:shared".into(),
                kind: EntryKind::Note,
                title: "Shared".into(),
                subtitle: String::new(),
                target: "Synced before rotation".into(),
            },
            metadata: xcast_core::ContentMetadata::default(),
        };
        let primary_doc = ContentDocument {
            entry: xcast_core::Entry {
                id: "note:primary".into(),
                kind: EntryKind::Note,
                title: "From Primary".into(),
                subtitle: String::new(),
                target: "Created after rotation".into(),
            },
            metadata: xcast_core::ContentMetadata::default(),
        };
        let local_doc = ContentDocument {
            entry: xcast_core::Entry {
                id: "note:local-only".into(),
                kind: EntryKind::Note,
                title: "Offline B".into(),
                subtitle: String::new(),
                target: "Created offline on secondary".into(),
            },
            metadata: xcast_core::ContentMetadata::default(),
        };

        store.pin_encryption_key(&old_key.id()).unwrap();
        store
            .merge_sync_content_document("notes", EntryKind::Note, "note:shared", Some(&shared_doc), 5)
            .unwrap();
        store.upsert_content_document(&local_doc).unwrap();
        let ext_path = extended_state_path(dir.path());
        fs::write(&ext_path, br#"{"collections":{"ai_commands":{"revisions":{"a":5},"hashes":{}}}}"#)
            .unwrap();

        let rotated_verifier = new_key.verifier(account).unwrap();
        let rotated_config = Encryption {
            key_id: Some(new_key.id()),
            verifier: Some(rotated_verifier.clone()),
        };

        // Non-import operations must remain fail-closed when pinned key != server key_id.
        let non_import_err = verify_or_recover_encryption_pin(
            &store,
            &rotated_config,
            dir.path(),
            |_, _| bail!("private sync recovery key mismatch; import the correct key"),
        )
        .unwrap_err();
        assert!(non_import_err
            .to_string()
            .contains("server encryption configuration changed"));
        assert_eq!(
            store.encryption_key_id().unwrap().as_deref(),
            Some(old_key.id().as_str())
        );
        assert_eq!(store.cursor("notes").unwrap(), 5);
        assert!(ext_path.exists());

        // Secondary device imports the newly rotated recovery key.
        let mut stored_key_export: Option<String> = None;
        import_recovery_key(
            &store,
            account,
            &rotated_config,
            &format!("  {}\n", new_key.export()),
            dir.path(),
            |key| {
                stored_key_export = Some(key.export());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(stored_key_export.as_deref(), Some(new_key.export().as_str()));
        assert_eq!(
            store.encryption_key_id().unwrap().as_deref(),
            Some(new_key.id().as_str())
        );
        assert_eq!(store.cursor("notes").unwrap(), 0);
        assert!(!ext_path.exists());

        // Subsequent sync downloads & decrypts rotated items and uploads offline local edits.
        let (enc_shared_id, enc_shared_payload) = encode_item(
            Some(&new_key),
            account,
            "notes",
            "note:shared",
            false,
            Some(encode_content_document(&shared_doc).unwrap()),
        )
        .unwrap();
        let (enc_primary_id, enc_primary_payload) = encode_item(
            Some(&new_key),
            account,
            "notes",
            "note:primary",
            false,
            Some(encode_content_document(&primary_doc).unwrap()),
        )
        .unwrap();

        let uploaded_items: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
        let uploaded_clone = Arc::clone(&uploaded_items);
        let new_id_copy = new_key.id();
        let verifier_copy = rotated_verifier;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            // GET /v1/account, GET /v1/sync-encryption, GET /v1/sync/notes?after=0, PUT /v1/sync/notes/<enc>
            for _ in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let path = first.split_whitespace().nth(1).unwrap_or("");
                let resp = if first.starts_with("PUT /v1/sync/notes/") {
                    let remote_id = path.strip_prefix("/v1/sync/notes/").unwrap().to_owned();
                    let parsed: Value = serde_json::from_slice(&req_body).unwrap();
                    uploaded_clone
                        .lock()
                        .unwrap()
                        .push((remote_id.clone(), parsed["payload"].clone()));
                    json!({
                        "item_id": remote_id,
                        "payload": null,
                        "deleted": false,
                        "revision": 12
                    })
                } else if path == "/v1/account" {
                    json!({"id": account})
                } else if path == "/v1/sync-encryption" {
                    json!({"key_id": new_id_copy, "verifier": verifier_copy})
                } else if path == "/v1/sync/notes?after=0" {
                    json!({
                        "items": [
                            {
                                "item_id": enc_shared_id,
                                "payload": enc_shared_payload,
                                "deleted": false,
                                "revision": 10
                            },
                            {
                                "item_id": enc_primary_id,
                                "payload": enc_primary_payload,
                                "deleted": false,
                                "revision": 11
                            }
                        ],
                        "next_cursor": 11
                    })
                } else {
                    panic!("unexpected request: {first}");
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.len(),
                    resp
                )
                .unwrap();
            }
        });

        let mut categories = SyncCategorySettings::default();
        for cat in SyncCategory::ALL {
            categories.set_enabled(cat, false);
        }
        categories.set_enabled(SyncCategory::Notes, true);
        let imported_key_str = stored_key_export.unwrap();
        synchronize_with_categories_and_key_loader(
            &store,
            &base,
            "tok",
            &categories,
            dir.path(),
            |_scope, acct, expected_id, verifier| {
                let k = Key::parse(&imported_key_str)?;
                anyhow::ensure!(k.id() == expected_id);
                k.verify(acct, verifier)?;
                Ok((k, false))
            },
        )
        .unwrap();
        server.join().unwrap();

        assert_eq!(store.content_document("note:shared").unwrap(), Some(shared_doc));
        assert_eq!(store.content_document("note:primary").unwrap(), Some(primary_doc));
        assert_eq!(store.content_document("note:local-only").unwrap(), Some(local_doc));
        assert_eq!(store.list().unwrap().len(), 3, "no spurious conflict copies");
        assert_eq!(store.cursor("notes").unwrap(), 11);

        let uploads = uploaded_items.lock().unwrap();
        assert_eq!(uploads.len(), 1);
        assert!(uploads[0].0.starts_with("enc:"));
        assert!(!uploads[0].1.to_string().contains("Created offline on secondary"));
        let (decoded_id, decoded_payload) = decode_item(
            Some(&new_key),
            account,
            "notes",
            &RemoteItem {
                item_id: uploads[0].0.clone(),
                payload: Some(uploads[0].1.clone()),
                deleted: false,
                revision: 12,
            },
        )
        .unwrap();
        assert_eq!(decoded_id, "note:local-only");
        assert!(decoded_payload.is_some());
    }

    #[test]
    fn import_rejects_wrong_key_or_invalid_verifier_without_mutating_state() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("xcast.db")).unwrap();
        let account = "3ba2478d-9c1d-4efe-a61c-b9f5bf0fa2f5";
        let old_key = Key::generate().unwrap();
        let new_key = Key::generate().unwrap();
        let wrong_key = Key::generate().unwrap();

        store.pin_encryption_key(&old_key.id()).unwrap();
        store.set_cursor("notes", 5).unwrap();
        let ext_path = extended_state_path(dir.path());
        fs::write(&ext_path, b"{}").unwrap();

        let rotated_config = Encryption {
            key_id: Some(new_key.id()),
            verifier: Some(new_key.verifier(account).unwrap()),
        };
        let downgrade_config = Encryption {
            key_id: None,
            verifier: None,
        };
        let missing_verifier_config = Encryption {
            key_id: Some(new_key.id()),
            verifier: None,
        };
        let wrong_account_verifier_config = Encryption {
            key_id: Some(new_key.id()),
            verifier: Some(new_key.verifier("other-account").unwrap()),
        };

        let cases: Vec<(&Encryption, String)> = vec![
            (&rotated_config, old_key.export()),
            (&rotated_config, wrong_key.export()),
            (&rotated_config, "not-valid-base64!!!".into()),
            (&downgrade_config, new_key.export()),
            (&missing_verifier_config, new_key.export()),
            (&wrong_account_verifier_config, new_key.export()),
        ];

        for (cfg, candidate) in cases {
            let mut stored = false;
            assert!(
                import_recovery_key(&store, account, cfg, &candidate, dir.path(), |_| {
                    stored = true;
                    Ok(())
                })
                .is_err()
            );
            assert!(!stored, "key store must not be mutated on failed import");
            assert_eq!(
                store.encryption_key_id().unwrap().as_deref(),
                Some(old_key.id().as_str())
            );
            assert_eq!(store.cursor("notes").unwrap(), 5);
            assert!(ext_path.exists());
        }

        // Non-import sync must also remain strictly fail-closed when pinned key != server key_id.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let new_id_copy = new_key.id();
        let new_verifier_copy = new_key.verifier(account).unwrap();
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap_or("");
                let resp = if path == "/v1/account" {
                    json!({"id": account})
                } else {
                    json!({"key_id": new_id_copy, "verifier": new_verifier_copy})
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.len(),
                    resp
                )
                .unwrap();
            }
        });
        let new_export = new_key.export();
        let err = synchronize_with_categories_and_key_loader(
            &store,
            &base,
            "tok",
            &SyncCategorySettings::default(),
            dir.path(),
            |_, _, _, _| Ok((Key::parse(&new_export)?, false)),
        )
        .unwrap_err();
        server.join().unwrap();
        assert!(err
            .to_string()
            .contains("private sync encryption key changed"));
        assert_eq!(
            store.encryption_key_id().unwrap().as_deref(),
            Some(old_key.id().as_str())
        );
        assert_eq!(store.cursor("notes").unwrap(), 5);
    }
}
