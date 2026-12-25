mod date_offsets;
mod date_formats;
mod quarter_names;
mod calculator_colors;
pub mod rayconfig;
pub use date_formats::SnippetClock;
pub mod emoji_symbols;
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(feature = "ai")]
pub mod ai;
#[cfg(feature = "ai")]
pub mod ai_cli_providers;
#[cfg(feature = "ai")]
pub mod ai_commands;
#[cfg(feature = "ai")]
pub mod ai_workspace;
#[cfg(feature = "ai")]
pub mod mcp;
#[cfg(feature = "ai")]
pub mod emoji_ai;
#[cfg(feature = "ai")]
pub mod ai_history;
#[cfg(feature = "ai")]
pub mod ai_key;
#[cfg(feature = "ai")]
pub mod ai_attach;
#[cfg(feature = "ai")]
pub mod cloud_sharing;
#[cfg(feature = "ai")]
pub mod cloud_sync;
#[cfg(feature = "ai")]
pub mod currency;
#[cfg(feature = "ai")]
pub mod proxy;

mod arguments;
pub use arguments::{
    expand_nested_snippets_bounded, parse_arguments, parse_quicklink_arguments,
    quicklink_template_probe, render_quicklink_arguments, render_snippet_copy,
    render_snippet_template, snippet_template_uses_clipboard, snippet_template_uses_clock,
    substitute_arguments, Argument, BrowserTabSpec, PreparedSnippet, RenderedExpansion,
};
mod conversion;
pub use conversion::{convert_units, format_conversion};
mod clipboard;
pub use clipboard::{
    transform_clipboard_text, ClipboardFilter, ClipboardItem, ClipboardItemKind, ClipboardListItem,
    ClipboardSettings, TextTransform,
};
mod text_expansion;
pub use text_expansion::{SnippetExpansion, TextExpansionSettings};
mod launcher;
mod launcher_sync;
pub use launcher_sync::{LauncherSettings, LauncherSettingsChange};
mod calculator_history;
pub use calculator_history::CalculationRecord;
mod calculator_dates;
pub mod calculator_online;
mod calculator_money;
mod calculator_functions;
mod calculator_bases;
mod calculator_grammar;
mod calculator_implicit;
mod calculator_factorial;
mod calculator_dimensions;
mod calculator_rates;
mod calculator_science;
pub use launcher::{LauncherPreference, LauncherUsage};
mod search;
pub use search::{calculator_entry, SearchIndex};
mod extension_store;
mod sharing;
mod backup;
pub use backup::{
    read_backup_file, run_scheduled_backup_if_due, write_backup_file, BackupDocument,
    BackupLauncherPreference, BackupQuicklinkMeta, BackupScheduleConfig, BackupScheduleFrequency,
    BackupSelection, BackupSummary,
};
mod content;
pub mod auto_quit;
pub mod calendar_parse;
pub mod fallback_commands;
pub mod quicklink_library;
pub mod snippet_json;
pub mod quicklink_json;
pub mod notes;
pub mod focus;
pub mod games;
pub mod translator;
pub mod dictation;
pub mod enterprise_policy;
pub mod mobile;
pub mod script_commands;
pub mod sync_config;
pub mod window_layouts;
pub mod widgets;
pub mod wrapped;
pub mod colors;
pub mod mcp_server;
pub use sync_config::{SyncCategory, SyncCategorySettings, SYNC_COLLECTIONS};
pub use content::{
    decode_content_document, encode_content_document, parse_tags_csv, render_snippet_html,
    ContentDocument, ContentMetadata, PendingContentChange, SnippetFormat,
};
pub use extension_store::{StoreSafety, StoreRestriction,
    extract_store_package, verify_store_index, ContainerPackageManifest, StoreIndex, StorePackageManifest,
    MAX_STORE_ARCHIVE_BYTES,
};
pub use sharing::{validate_shared_entry, RevocationResult};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub kind: EntryKind,
    pub title: String,
    pub subtitle: String,
    pub target: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Application,
    Quicklink,
    Snippet,
    Note,
    Command,
    Extension,
    Calculator,
    File,
    ScriptCommand,
}

impl EntryKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Application => "application",
            Self::Quicklink => "quicklink",
            Self::Snippet => "snippet",
            Self::Note => "note",
            Self::Command => "command",
            Self::Extension => "extension",
            Self::Calculator => "calculator",
            Self::File => "file",
            Self::ScriptCommand => "script_command",
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value {
            "application" => Ok(Self::Application),
            "quicklink" => Ok(Self::Quicklink),
            "snippet" => Ok(Self::Snippet),
            "note" => Ok(Self::Note),
            "command" => Ok(Self::Command),
            "extension" => Ok(Self::Extension),
            "calculator" => Ok(Self::Calculator),
            "file" => Ok(Self::File),
            "script_command" => Ok(Self::ScriptCommand),
            _ => bail!("unknown entry kind: {value}"),
        }
    }
}

struct SearchCache {
    data_version: i64,
    total_changes: i64,
    usage: HashMap<String, LauncherUsage>,
    preferences: HashMap<String, LauncherPreference>,
}

pub struct Store {
    db: Connection,
    search_index: std::cell::RefCell<SearchIndex>,
    search_cache: std::cell::RefCell<Option<SearchCache>>,
}

#[derive(Debug, Clone)]
pub struct PendingChange {
    pub id: String,
    pub kind: EntryKind,
    pub entry: Option<Entry>,
    pub expected_revision: Option<i64>,
    pub local_version: i64,
}

const STORE_SCHEMA_VERSION: i32 = 1;

#[cfg(unix)]
fn ensure_private_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(meta) => {
            if (meta.permissions().mode() & 0o777) != 0o600 {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let db = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        #[cfg(unix)]
        if path != Path::new(":memory:") {
            // The clipboard table can contain private, local-only content.
            ensure_private_permissions(path)?;
        }
        let current_version: i32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let needs_migration = if current_version < STORE_SCHEMA_VERSION {
            true
        } else {
            let core_tables: i64 = db.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('entries','clipboard_history','content_migrations','content_tags','deferred_snippet_keywords')",
                [],
                |row| row.get(0),
            )?;
            core_tables < 5
        };
        let store = Self {
            db,
            search_index: Default::default(),
            search_cache: Default::default(),
        };
        if needs_migration {
            store.migrate_schema()?;
        }
        #[cfg(unix)]
        if path != Path::new(":memory:") {
            for suffix in ["-wal", "-shm"] {
                let mut sidecar = path.as_os_str().to_owned();
                sidecar.push(suffix);
                ensure_private_permissions(Path::new(&sidecar))?;
            }
        }
        Ok(store)
    }

    pub fn data_version(&self) -> Result<i64> {
        Ok(self
            .db
            .query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }

    fn search_cache_stamp(&self) -> Result<(i64, i64)> {
        Ok(self
            .db
            .prepare_cached(
                "SELECT (SELECT data_version FROM pragma_data_version), total_changes()",
            )?
            .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }

    fn ensure_table_column(&self, table: &str, column: &str, alter_sql: &str) -> Result<()> {
        let pragma_sql = format!("PRAGMA table_info({table})");
        let has_column = self
            .db
            .prepare(&pragma_sql)?
            .query_map([], |row| row.get::<_, String>(1))?
            .any(|name| name.as_deref() == Ok(column));
        if !has_column {
            if let Err(error) = self.db.execute(alter_sql, []) {
                let migrated = self
                    .db
                    .prepare(&pragma_sql)?
                    .query_map([], |row| row.get::<_, String>(1))?
                    .any(|name| name.as_deref() == Ok(column));
                if !migrated {
                    return Err(error.into());
                }
            }
        }
        Ok(())
    }

    fn migrate_schema(&self) -> Result<()> {
        self.db.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS entries (
               id TEXT PRIMARY KEY,
               kind TEXT NOT NULL,
               title TEXT NOT NULL,
               subtitle TEXT NOT NULL DEFAULT '',
               target TEXT NOT NULL,
               updated_at INTEGER NOT NULL DEFAULT (unixepoch())
             );
             CREATE TABLE IF NOT EXISTS extension_subtitles (
               id TEXT PRIMARY KEY,
               subtitle TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS launcher_usage (
               id TEXT PRIMARY KEY, favorite INTEGER NOT NULL DEFAULT 0,
               launches INTEGER NOT NULL DEFAULT 0, last_used INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS launcher_preferences (
               id TEXT PRIMARY KEY, alias TEXT NOT NULL DEFAULT '', hotkey TEXT NOT NULL DEFAULT '',
               disabled INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS script_folders (
               path TEXT PRIMARY KEY
             );
             CREATE TABLE IF NOT EXISTS script_entries (
               id TEXT PRIMARY KEY, folder TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sync_items (
               id TEXT PRIMARY KEY,
               kind TEXT NOT NULL,
               revision INTEGER,
               pending INTEGER NOT NULL DEFAULT 0,
               deleted INTEGER NOT NULL DEFAULT 0,
               local_version INTEGER NOT NULL DEFAULT 1
             );
             CREATE TABLE IF NOT EXISTS sync_cursors (
               collection TEXT PRIMARY KEY,
               revision INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS sync_binding (
               id INTEGER PRIMARY KEY CHECK(id=1),
               fingerprint TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sync_encryption (
               id INTEGER PRIMARY KEY CHECK(id=1), key_id TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sync_settings (
               id INTEGER PRIMARY KEY CHECK(id=1), enabled INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS quicklink_metadata (
               id TEXT PRIMARY KEY REFERENCES entries(id), icon TEXT, application TEXT
             );
             CREATE TABLE IF NOT EXISTS menu_bar_frecency (
               bundle_id TEXT NOT NULL,
               menu_path TEXT NOT NULL,
               use_count INTEGER NOT NULL DEFAULT 0,
               last_used_at INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY (bundle_id, menu_path)
             );",
        )?;
        self.ensure_table_column(
            "sync_items",
            "local_version",
            "ALTER TABLE sync_items ADD COLUMN local_version INTEGER NOT NULL DEFAULT 1",
        )?;
        self.ensure_table_column(
            "launcher_preferences",
            "disabled",
            "ALTER TABLE launcher_preferences ADD COLUMN disabled INTEGER NOT NULL DEFAULT 0",
        )?;
        self.db.execute(
            "INSERT OR IGNORE INTO sync_items (id, kind, pending, deleted)
            SELECT id, kind, 1, 0 FROM entries WHERE kind IN ('quicklink', 'snippet', 'note')",
            [],
        )?;
        self.init_clipboard()?;
        self.init_calculator_history()?;
        self.init_launcher_sync()?;
        self.init_text_expansion()?;
        self.init_content()?;
        self.init_notes()?;
        self.init_emoji_preferences()?;
        self.init_sharing()?;
        self.db
            .pragma_update(None, "user_version", STORE_SCHEMA_VERSION)?;
        Ok(())
    }

    pub fn upsert(&self, entry: &Entry) -> Result<()> {
        if entry.kind == EntryKind::Note && entry.target.len() > 1024 * 1024 {
            bail!("note body exceeds 1 MiB");
        }
        let tx = self.db.unchecked_transaction()?;
        Self::upsert_entry(&tx, entry)?;
        tx.commit()?;
        Ok(())
    }

    fn upsert_entry(db: &Connection, entry: &Entry) -> Result<()> {
        db.execute(
            "INSERT INTO entries (id, kind, title, subtitle, target, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, unixepoch())
             ON CONFLICT(id) DO UPDATE SET
               kind=excluded.kind, title=excluded.title, subtitle=excluded.subtitle,
               target=excluded.target, updated_at=unixepoch()",
            params![
                entry.id,
                entry.kind.as_str(),
                entry.title,
                entry.subtitle,
                entry.target
            ],
        )?;
        if matches!(
            entry.kind,
            EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note
        ) {
            db.execute(
                "INSERT INTO sync_items (id, kind, pending, deleted) VALUES (?1, ?2, 1, 0)
                 ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, pending=1, deleted=0,
                   local_version=sync_items.local_version+1",
                params![entry.id, entry.kind.as_str()],
            )?;
        }
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        Self::delete_entry(&tx, id, true)?;
        tx.commit()?;
        Ok(())
    }

    fn delete_entry(tx: &Connection, id: &str, clear_preferences: bool) -> Result<()> {
        if let Some(kind) = tx
            .query_row("SELECT kind FROM entries WHERE id=?1", [id], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
        {
            if kind == "quicklink" || kind == "snippet" || kind == "note" {
                if clear_preferences {
                    tx.execute("INSERT INTO launcher_sync(id,dirty_alias)
                        SELECT id,1 FROM launcher_preferences WHERE id=?1 AND alias != ''
                        ON CONFLICT(id) DO UPDATE SET dirty_alias=1,local_version=local_version+1", [id])?;
                    tx.execute("DELETE FROM launcher_preferences WHERE id=?1", [id])?;
                }
                tx.execute(
                    "INSERT INTO sync_items (id, kind, pending, deleted) VALUES (?1, ?2, 1, 1)
                    ON CONFLICT(id) DO UPDATE SET pending=1, deleted=1,
                      local_version=sync_items.local_version+1",
                    params![id, kind],
                )?;
            }
        }
        tx.execute("DELETE FROM quicklink_metadata WHERE id=?1", [id])?;
        tx.execute("DELETE FROM note_metadata WHERE id=?1", [id])?;
        tx.execute("DELETE FROM entries WHERE id=?1", [id])?;
        tx.execute("DELETE FROM extension_subtitles WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn set_quicklink_metadata(
        &self,
        id: &str,
        icon: Option<&str>,
        application: Option<&str>,
    ) -> Result<()> {
        let kind: Option<String> = self
            .db
            .query_row("SELECT kind FROM entries WHERE id=?1", [id], |r| r.get(0))
            .optional()?;
        if kind.as_deref() != Some("quicklink") {
            bail!("metadata can only be assigned to quicklinks");
        }
        if icon.is_none() && application.is_none() {
            self.db
                .execute("DELETE FROM quicklink_metadata WHERE id=?1", [id])?;
        } else {
            self.db.execute("INSERT INTO quicklink_metadata(id,icon,application) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET icon=excluded.icon, application=excluded.application", params![id, icon, application])?;
        }
        Ok(())
    }

    pub fn quicklink_metadata(&self, id: &str) -> Result<Option<(Option<String>, Option<String>)>> {
        Ok(self
            .db
            .query_row(
                "SELECT icon,application FROM quicklink_metadata WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    pub fn replace_extension_entries(&self, prefix: &str, entries: &[Entry]) -> Result<()> {
        if entries
            .iter()
            .any(|entry| entry.kind != EntryKind::Extension || !entry.id.starts_with(prefix))
        {
            bail!("extension entry identity mismatch");
        }
        let tx = self.db.unchecked_transaction()?;
        {
            let incoming: std::collections::HashSet<&str> =
                entries.iter().map(|entry| entry.id.as_str()).collect();
            let old = {
                let mut stmt =
                    tx.prepare_cached("SELECT id FROM entries WHERE substr(id, 1, length(?1))=?1")?;
                let rows = stmt
                    .query_map([prefix], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            let mut del_entry = tx.prepare_cached("DELETE FROM entries WHERE id=?1")?;
            let mut del_sub = tx.prepare_cached("DELETE FROM extension_subtitles WHERE id=?1")?;
            for id in old {
                if !incoming.contains(id.as_str()) {
                    del_entry.execute([&id])?;
                    del_sub.execute([&id])?;
                }
            }
            let subtitles: HashMap<String, String> = {
                let mut stmt = tx.prepare_cached(
                    "SELECT id, subtitle FROM extension_subtitles WHERE substr(id, 1, length(?1))=?1",
                )?;
                let rows = stmt
                    .query_map([prefix], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<HashMap<_, _>>>()?;
                rows
            };
            let mut upsert = tx.prepare_cached(
                "INSERT INTO entries (id, kind, title, subtitle, target, updated_at)
                 VALUES (?1, 'extension', ?2, ?3, ?4, unixepoch())
                 ON CONFLICT(id) DO UPDATE SET kind='extension', title=excluded.title,
                   subtitle=excluded.subtitle, target=excluded.target, updated_at=unixepoch()",
            )?;
            for entry in entries {
                let subtitle = subtitles
                    .get(&entry.id)
                    .map(String::as_str)
                    .unwrap_or(&entry.subtitle);
                upsert.execute(params![entry.id, entry.title, subtitle, entry.target])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Replace one folder's local-only script index atomically.
    pub fn replace_script_commands(&self, folder: &str, entries: &[Entry]) -> Result<()> {
        if entries
            .iter()
            .any(|e| e.kind != EntryKind::ScriptCommand || !e.id.starts_with("script:"))
        {
            bail!("script entry identity mismatch");
        }
        let tx = self.db.unchecked_transaction()?;
        {
            tx.execute(
                "INSERT OR IGNORE INTO script_folders(path) VALUES (?1)",
                [folder],
            )?;
            let incoming: std::collections::HashSet<&str> =
                entries.iter().map(|e| e.id.as_str()).collect();
            let old = {
                let mut stmt =
                    tx.prepare_cached("SELECT id FROM script_entries WHERE folder=?1")?;
                let ids = stmt
                    .query_map([folder], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                ids
            };
            let mut del_entry =
                tx.prepare_cached("DELETE FROM entries WHERE id=?1 AND kind='script_command'")?;
            let mut del_script = tx.prepare_cached("DELETE FROM script_entries WHERE id=?1")?;
            for id in old {
                if !incoming.contains(id.as_str()) {
                    del_entry.execute([&id])?;
                    del_script.execute([&id])?;
                }
            }
            let mut upsert_entry = tx.prepare_cached(
                "INSERT INTO entries(id,kind,title,subtitle,target) VALUES (?1,'script_command',?2,?3,?4)
                ON CONFLICT(id) DO UPDATE SET kind='script_command',title=excluded.title,subtitle=excluded.subtitle,target=excluded.target",
            )?;
            let mut upsert_script = tx.prepare_cached(
                "INSERT INTO script_entries(id,folder) VALUES (?1,?2) ON CONFLICT(id) DO UPDATE SET folder=excluded.folder",
            )?;
            for e in entries {
                upsert_entry.execute(params![e.id, e.title, e.subtitle, e.target])?;
                upsert_script.execute(params![e.id, folder])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn script_folders(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .db
            .prepare("SELECT path FROM script_folders ORDER BY path")?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn script_folder(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row("SELECT folder FROM script_entries WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn remove_script_folder(&self, folder: &str) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM entries WHERE kind='script_command' AND id IN (SELECT id FROM script_entries WHERE folder=?1)",
            [folder],
        )?;
        tx.execute("DELETE FROM script_entries WHERE folder=?1", [folder])?;
        tx.execute("DELETE FROM script_folders WHERE path=?1", [folder])?;
        tx.commit()?;
        Ok(())
    }

    pub fn update_extension_subtitle(
        &self,
        id: &str,
        subtitle: Option<&str>,
        default_subtitle: &str,
    ) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE entries SET subtitle=?2, updated_at=unixepoch() WHERE id=?1 AND kind='extension'",
            params![id, subtitle.unwrap_or(default_subtitle)],
        )?;
        if changed != 1 {
            bail!("extension command is not registered");
        }
        if let Some(subtitle) = subtitle {
            tx.execute(
                "INSERT INTO extension_subtitles (id, subtitle) VALUES (?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET subtitle=excluded.subtitle",
                params![id, subtitle],
            )?;
        } else {
            tx.execute("DELETE FROM extension_subtitles WHERE id=?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn pending(&self, kind: EntryKind) -> Result<Vec<PendingChange>> {
        let tx = self.db.unchecked_transaction()?;
        let mut stmt = tx.prepare("SELECT id, kind, revision, deleted, local_version FROM sync_items WHERE kind=?1 AND pending=1 ORDER BY id")?;
        let rows = stmt.query_map([kind.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        rows.map(|row| {
            let (id, kind, expected_revision, deleted, local_version) = row?;
            let entry = if deleted {
                None
            } else {
                Some(
                    self.get(&id)?
                        .with_context(|| format!("pending entry missing: {id}"))?,
                )
            };
            Ok(PendingChange {
                id,
                kind: EntryKind::parse(&kind)?,
                entry,
                expected_revision,
                local_version,
            })
        })
        .collect()
    }

    pub fn get(&self, id: &str) -> Result<Option<Entry>> {
        let row: Option<(String, String, String, String, String)> = self
            .db
            .query_row(
                "SELECT id, kind, title, subtitle, target FROM entries WHERE id = ?1",
                [id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(id, kind, title, subtitle, target)| {
            Ok(Entry {
                id,
                kind: EntryKind::parse(&kind)?,
                title,
                subtitle,
                target,
            })
        })
        .transpose()
    }

    pub fn revision(&self, id: &str) -> Result<Option<i64>> {
        Ok(self
            .db
            .query_row("SELECT revision FROM sync_items WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }

    pub fn is_pending(&self, id: &str) -> Result<bool> {
        Ok(self
            .db
            .query_row("SELECT pending FROM sync_items WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(false))
    }

    pub fn mark_uploaded(&self, id: &str, revision: i64, local_version: i64) -> Result<()> {
        self.db.execute(
            "UPDATE sync_items SET revision=?2,
             pending=CASE WHEN local_version=?3 THEN 0 ELSE pending END WHERE id=?1",
            params![id, revision, local_version],
        )?;
        Ok(())
    }

    pub fn apply_remote(
        &self,
        id: &str,
        kind: EntryKind,
        entry: Option<&Entry>,
        revision: i64,
    ) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        self.apply_remote_entry(&tx, id, kind, entry, revision)?;
        tx.commit()?;
        Ok(())
    }

    fn apply_remote_entry(
        &self,
        tx: &Connection,
        id: &str,
        kind: EntryKind,
        entry: Option<&Entry>,
        revision: i64,
    ) -> Result<()> {
        self.validate_remote(id, kind, entry)?;
        if let Some(entry) = entry {
            tx.execute(
                "INSERT INTO entries (id, kind, title, subtitle, target, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, unixepoch())
                ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, title=excluded.title,
                subtitle=excluded.subtitle, target=excluded.target, updated_at=unixepoch()",
                params![
                    entry.id,
                    kind.as_str(),
                    entry.title,
                    entry.subtitle,
                    entry.target
                ],
            )?;
        } else {
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE id=?1)", [id], |r| r.get(0))?;
            if exists {
                // Aliases sync independently, including edits still in flight. Shortcuts
                // and quicklink metadata are device-local and belong to the removed entry.
                tx.execute("UPDATE launcher_preferences SET hotkey='' WHERE id=?1", [id])?;
                tx.execute("DELETE FROM quicklink_metadata WHERE id=?1", [id])?;
                tx.execute("DELETE FROM entries WHERE id=?1", [id])?;
            }
        }
        tx.execute("INSERT INTO sync_items (id, kind, revision, pending, deleted) VALUES (?1, ?2, ?3, 0, ?4)
            ON CONFLICT(id) DO UPDATE SET revision=excluded.revision, pending=0, deleted=excluded.deleted",
            params![id, kind.as_str(), revision, entry.is_none()])?;
        Ok(())
    }

    fn validate_remote(&self, id: &str, kind: EntryKind, entry: Option<&Entry>) -> Result<()> {
        if !matches!(
            kind,
            EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note
        ) {
            bail!("remote sync cannot modify this entry kind");
        }
        if let Some(existing) = self.get(id)? {
            if existing.kind != kind {
                bail!("remote sync item conflicts with a different local entry kind");
            }
        }
        let existing_kind: Option<String> = self
            .db
            .query_row("SELECT kind FROM sync_items WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        if existing_kind.is_some_and(|existing| existing != kind.as_str()) {
            bail!("remote sync item conflicts with a different local entry kind");
        }
        if let Some(entry) = entry {
            if entry.id != id || entry.kind != kind {
                bail!("remote item identity mismatch");
            }
            if kind == EntryKind::Note && entry.target.len() > 1024 * 1024 {
                bail!("note body exceeds 1 MiB");
            }
        }
        Ok(())
    }

    /// Merge and advance the cursor together, excluding concurrent local writers.
    pub fn merge_sync_item(
        &self,
        collection: &str,
        kind: EntryKind,
        id: &str,
        entry: Option<&Entry>,
        revision: i64,
    ) -> Result<()> {
        let document = entry.cloned().map(|entry| ContentDocument { entry, metadata: ContentMetadata::default() });
        self.merge_sync_content_document(collection, kind, id, document.as_ref(), revision)
    }

    pub fn encryption_key_id(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row("SELECT key_id FROM sync_encryption WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Reset protocol revisions atomically once when remote item identities change.
    pub fn pin_encryption_key(&self, key_id: &str) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        if let Some(current) = self.encryption_key_id()? {
            if current != key_id {
                bail!("private sync encryption key changed; local data retained");
            }
        } else {
            tx.execute(
                "INSERT INTO sync_encryption(id,key_id) VALUES(1,?1)",
                [key_id],
            )?;
            tx.execute("UPDATE sync_items SET revision=NULL,pending=1", [])?;
            tx.execute("UPDATE launcher_sync SET revision=NULL,dirty_alias=1,dirty_favorite=1", [])?;
            tx.execute("DELETE FROM sync_cursors", [])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Atomically replace the pinned E2EE key ID during key rotation and mark
    /// local items pending so revisions re-sync under the rotated snapshot.
    pub fn rotate_encryption_key_pin(&self, old_key_id: &str, new_key_id: &str) -> Result<()> {
        if new_key_id.trim().is_empty() || new_key_id == old_key_id {
            bail!("new encryption key ID must be non-empty and distinct");
        }
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let current = self.encryption_key_id()?;
        if current.as_deref() != Some(old_key_id) {
            bail!("pinned encryption key does not match old key ID");
        }
        tx.execute("UPDATE sync_encryption SET key_id=?1 WHERE id=1", [new_key_id])?;
        tx.execute("UPDATE sync_items SET revision=NULL,pending=1", [])?;
        tx.execute(
            "UPDATE launcher_sync SET revision=NULL,dirty_alias=1,dirty_favorite=1",
            [],
        )?;
        tx.execute("DELETE FROM sync_cursors", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Clear cloud account binding, E2EE key pin, and sync cursors while keeping
    /// all local entries, notes, snippets, quicklinks, aliases and favorites intact.
    pub fn reset_sync_state(&self) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM sync_binding", [])?;
        tx.execute("DELETE FROM sync_encryption", [])?;
        tx.execute("DELETE FROM sync_cursors", [])?;
        tx.execute("UPDATE sync_items SET revision=NULL,pending=1", [])?;
        tx.execute(
            "UPDATE launcher_sync SET revision=NULL,dirty_alias=1,dirty_favorite=1",
            [],
        )?;
        tx.execute(
            "INSERT INTO sync_settings (id, enabled) VALUES (1, 0)
            ON CONFLICT(id) DO UPDATE SET enabled=0",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn sync_enabled(&self) -> Result<bool> {
        Ok(self
            .db
            .query_row("SELECT enabled FROM sync_settings WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(false))
    }

    pub fn set_sync_enabled(&self, enabled: bool) -> Result<()> {
        self.db.execute(
            "INSERT INTO sync_settings (id, enabled) VALUES (1, ?1)
            ON CONFLICT(id) DO UPDATE SET enabled=excluded.enabled",
            [enabled],
        )?;
        Ok(())
    }

    pub fn cursor(&self, collection: &str) -> Result<i64> {
        Ok(self
            .db
            .query_row(
                "SELECT revision FROM sync_cursors WHERE collection=?1",
                [collection],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0))
    }

    pub fn set_cursor(&self, collection: &str, revision: i64) -> Result<()> {
        self.db.execute(
            "INSERT INTO sync_cursors (collection, revision) VALUES (?1, ?2)
            ON CONFLICT(collection) DO UPDATE SET revision=excluded.revision",
            params![collection, revision],
        )?;
        Ok(())
    }

    pub fn check_sync_binding(&self, fingerprint: &str) -> Result<()> {
        let current: Option<String> = self
            .db
            .query_row(
                "SELECT fingerprint FROM sync_binding WHERE id=1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if current
            .as_deref()
            .is_some_and(|current| current != fingerprint)
        {
            bail!("this local database is already bound to another sync account or server");
        }
        Ok(())
    }

    pub fn bind_sync(&self, fingerprint: &str) -> Result<()> {
        self.bind_sync_account(fingerprint, fingerprint)
    }

    /// A matching legacy token fingerprint proves continuity for a one-time upgrade.
    pub fn bind_sync_account(&self, fingerprint: &str, legacy: &str) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        if self.check_sync_binding(fingerprint).is_err() {
            self.check_sync_binding(legacy)?;
        }
        tx.execute(
            "INSERT INTO sync_binding (id, fingerprint) VALUES (1, ?1)
            ON CONFLICT(id) DO UPDATE SET fingerprint=excluded.fingerprint",
            [fingerprint],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Entry>> {
        let mut stmt = self
            .db
            .prepare_cached("SELECT id, kind, title, subtitle, target FROM entries")?;
        let rows = stmt.query_map([], |row| {
            let kind: String = row.get(1)?;
            Ok((row.get(0)?, kind, row.get(2)?, row.get(3)?, row.get(4)?))
        })?;
        rows.map(|row| {
            let (id, kind, title, subtitle, target) = row?;
            Ok(Entry {
                id,
                kind: EntryKind::parse(&kind)?,
                title,
                subtitle,
                target,
            })
        })
        .collect()
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Entry>> {
        if let Some(entry) = calculator_entry(query) {
            return Ok(vec![entry].into_iter().take(limit).collect());
        }
        if query.trim().starts_with('=') {
            return Ok(Vec::new());
        }
        let stamp = self.search_cache_stamp()?;
        let mut cache = self.search_cache.borrow_mut();
        let needs_refresh = cache
            .as_ref()
            .is_none_or(|c| c.data_version != stamp.0 || c.total_changes != stamp.1);
        let mut index = self.search_index.borrow_mut();
        if needs_refresh {
            let entries = self.list()?;
            let usage = self.launcher_usage()?;
            let preferences = self.launcher_preferences()?;
            index.update(entries);
            *cache = Some(SearchCache {
                data_version: stamp.0,
                total_changes: stamp.1,
                usage,
                preferences,
            });
        }
        let cached = cache.as_ref().expect("search cache populated");
        Ok(index.search(query, limit, &cached.usage, &cached.preferences))
    }

    pub fn record_menu_bar_usage(&self, bundle_id: &str, menu_path: &str) -> Result<()> {
        let bundle_id = bundle_id.trim();
        let menu_path = menu_path.trim();
        ensure!(
            !bundle_id.is_empty()
                && bundle_id.len() <= 512
                && !bundle_id.chars().any(char::is_control),
            "Invalid application bundle ID"
        );
        ensure!(
            !menu_path.is_empty()
                && menu_path.len() <= 2048
                && !menu_path.chars().any(char::is_control),
            "Invalid menu path"
        );
        self.db.execute(
            "INSERT INTO menu_bar_frecency (bundle_id, menu_path, use_count, last_used_at)
             VALUES (?1, ?2, 1, unixepoch())
             ON CONFLICT(bundle_id, menu_path) DO UPDATE SET
               use_count = use_count + 1,
               last_used_at = unixepoch()",
            params![bundle_id, menu_path],
        )?;
        Ok(())
    }

    pub fn menu_bar_frecency_scores(&self, bundle_id: &str) -> Result<HashMap<String, f64>> {
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.menu_bar_frecency_scores_at(bundle_id, now_unix)
    }

    pub fn menu_bar_frecency_scores_at(
        &self,
        bundle_id: &str,
        now_unix: i64,
    ) -> Result<HashMap<String, f64>> {
        let bundle_id = bundle_id.trim();
        if bundle_id.is_empty() {
            return Ok(HashMap::new());
        }
        let mut stmt = self.db.prepare(
            "SELECT menu_path, use_count, last_used_at
             FROM menu_bar_frecency
             WHERE bundle_id = ?1",
        )?;
        let rows = stmt.query_map([bundle_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut scores = HashMap::new();
        for row in rows {
            let (menu_path, use_count, last_used_at) = row?;
            scores.insert(
                menu_path,
                compute_menu_bar_frecency_score(use_count, last_used_at, now_unix),
            );
        }
        Ok(scores)
    }

    pub fn reset_menu_bar_usage(&self, bundle_id: &str, menu_path: Option<&str>) -> Result<()> {
        let bundle_id = bundle_id.trim();
        if bundle_id.is_empty() {
            return Ok(());
        }
        if let Some(menu_path) = menu_path {
            let menu_path = menu_path.trim();
            if menu_path.is_empty() {
                return Ok(());
            }
            self.db.execute(
                "DELETE FROM menu_bar_frecency WHERE bundle_id = ?1 AND menu_path = ?2",
                params![bundle_id, menu_path],
            )?;
        } else {
            self.db.execute(
                "DELETE FROM menu_bar_frecency WHERE bundle_id = ?1",
                [bundle_id],
            )?;
        }
        Ok(())
    }

}

const MENU_BAR_FRECENCY_HALF_LIFE_SECS: f64 = 7.0 * 86_400.0;
const MAX_GENERAL_SETTINGS_BYTES: u64 = 32 * 1024;

/// Computes a frequency + exponential recency-decay score (7-day half-life) for a
/// menu bar item. Returns a finite non-negative score.
pub fn compute_menu_bar_frecency_score(use_count: i64, last_used_at: i64, now_unix: i64) -> f64 {
    if use_count <= 0 {
        return 0.0;
    }
    let age_secs = now_unix.saturating_sub(last_used_at).max(0) as f64;
    let decay = 0.5_f64.powf(age_secs / MENU_BAR_FRECENCY_HALF_LIFE_SECS);
    let score = (use_count as f64) * decay;
    if score.is_finite() && score > 0.0 {
        score
    } else {
        0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionDefaults {
    /// Whether numeric dates like `03/04/2026` default to day-first (`DD/MM/YYYY`).
    pub day_first: bool,
    /// Whether units default to metric (`km`, `°C`) rather than imperial (`mi`, `°F`).
    pub metric: bool,
    /// Default ISO 4217 currency hint (e.g. `"USD"`, `"GBP"`, `"CNY"`, `"JPY"`, `"EUR"`).
    pub currency: &'static str,
}

impl Default for RegionDefaults {
    fn default() -> Self {
        Self {
            day_first: false,
            metric: true,
            currency: "USD",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionOption {
    pub code: &'static str,
    pub name: &'static str,
    pub defaults: RegionDefaults,
}

pub const SUPPORTED_REGIONS: &[RegionOption] = &[
    RegionOption {
        code: "US",
        name: "United States",
        defaults: RegionDefaults { day_first: false, metric: false, currency: "USD" },
    },
    RegionOption {
        code: "GB",
        name: "United Kingdom",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "GBP" },
    },
    RegionOption {
        code: "CN",
        name: "China",
        defaults: RegionDefaults { day_first: false, metric: true, currency: "CNY" },
    },
    RegionOption {
        code: "TW",
        name: "Taiwan",
        defaults: RegionDefaults { day_first: false, metric: true, currency: "TWD" },
    },
    RegionOption {
        code: "HK",
        name: "Hong Kong",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "HKD" },
    },
    RegionOption {
        code: "JP",
        name: "Japan",
        defaults: RegionDefaults { day_first: false, metric: true, currency: "JPY" },
    },
    RegionOption {
        code: "KR",
        name: "South Korea",
        defaults: RegionDefaults { day_first: false, metric: true, currency: "KRW" },
    },
    RegionOption {
        code: "DE",
        name: "Germany",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "EUR" },
    },
    RegionOption {
        code: "FR",
        name: "France",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "EUR" },
    },
    RegionOption {
        code: "ES",
        name: "Spain",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "EUR" },
    },
    RegionOption {
        code: "IT",
        name: "Italy",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "EUR" },
    },
    RegionOption {
        code: "NL",
        name: "Netherlands",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "EUR" },
    },
    RegionOption {
        code: "PT",
        name: "Portugal",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "EUR" },
    },
    RegionOption {
        code: "CH",
        name: "Switzerland",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "CHF" },
    },
    RegionOption {
        code: "SE",
        name: "Sweden",
        defaults: RegionDefaults { day_first: false, metric: true, currency: "SEK" },
    },
    RegionOption {
        code: "CA",
        name: "Canada",
        defaults: RegionDefaults { day_first: false, metric: true, currency: "CAD" },
    },
    RegionOption {
        code: "AU",
        name: "Australia",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "AUD" },
    },
    RegionOption {
        code: "NZ",
        name: "New Zealand",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "NZD" },
    },
    RegionOption {
        code: "SG",
        name: "Singapore",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "SGD" },
    },
    RegionOption {
        code: "IN",
        name: "India",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "INR" },
    },
    RegionOption {
        code: "BR",
        name: "Brazil",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "BRL" },
    },
    RegionOption {
        code: "MX",
        name: "Mexico",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "MXN" },
    },
    RegionOption {
        code: "RU",
        name: "Russia",
        defaults: RegionDefaults { day_first: true, metric: true, currency: "RUB" },
    },
];

/// Normalizes an ISO 3166-1 alpha-2 region code (e.g. `"us"`, `"GB"`, `"uk"`) or
/// BCP-47 / POSIX locale tag (e.g. `"en-GB"`, `"zh_Hans_CN"`, `"en_US.UTF-8"`)
/// into an uppercase 2-letter region code. Returns `None` for empty/`"system"`/`"auto"`
/// or invalid inputs.
pub fn normalize_region_code(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_control)
        || trimmed.eq_ignore_ascii_case("system")
        || trimmed.eq_ignore_ascii_case("auto")
    {
        return None;
    }
    let without_suffix = trimmed.split(['.', '@']).next().unwrap_or("");
    let parts: Vec<&str> = without_suffix.split(['-', '_']).collect();
    let candidate = match parts.as_slice() {
        [code] if code.len() == 2 && code.bytes().all(|b| b.is_ascii_alphabetic()) => *code,
        [lang, code]
            if (2..=3).contains(&lang.len())
                && lang.bytes().all(|b| b.is_ascii_alphabetic())
                && code.len() == 2
                && code.bytes().all(|b| b.is_ascii_alphabetic()) =>
        {
            *code
        }
        [lang, script, code]
            if (2..=3).contains(&lang.len())
                && lang.bytes().all(|b| b.is_ascii_alphabetic())
                && script.len() == 4
                && script.bytes().all(|b| b.is_ascii_alphabetic())
                && code.len() == 2
                && code.bytes().all(|b| b.is_ascii_alphabetic()) =>
        {
            *code
        }
        _ => return None,
    };
    let upper = candidate.to_ascii_uppercase();
    if upper == "UK" {
        Some("GB".to_owned())
    } else {
        Some(upper)
    }
}

/// Maps an optional region code or locale tag to regional defaults (`day_first`,
/// `metric`, and ISO 4217 `currency` hint). Unknown or `None` regions safely fall
/// back to XCast's default (`day_first: false`, `metric: true`, `currency: "USD"`).
pub fn region_defaults(region: Option<&str>) -> RegionDefaults {
    let Some(code) = region.and_then(normalize_region_code) else {
        return RegionDefaults::default();
    };
    if let Some(found) = SUPPORTED_REGIONS.iter().find(|opt| opt.code == code) {
        return found.defaults;
    }
    match code.as_str() {
        "AT" | "BE" | "CY" | "EE" | "FI" | "GR" | "HR" | "IE" | "LT" | "LU" | "LV" | "MT"
        | "SI" | "SK" => RegionDefaults {
            day_first: true,
            metric: true,
            currency: "EUR",
        },
        "NO" => RegionDefaults { day_first: true, metric: true, currency: "NOK" },
        "DK" => RegionDefaults { day_first: true, metric: true, currency: "DKK" },
        "PL" => RegionDefaults { day_first: true, metric: true, currency: "PLN" },
        "AE" => RegionDefaults { day_first: true, metric: true, currency: "AED" },
        "SA" => RegionDefaults { day_first: true, metric: true, currency: "SAR" },
        "ZA" => RegionDefaults { day_first: false, metric: true, currency: "ZAR" },
        "LR" => RegionDefaults { day_first: true, metric: false, currency: "LRD" },
        "MM" => RegionDefaults { day_first: true, metric: false, currency: "MMK" },
        _ => RegionDefaults::default(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    /// Optional ISO 3166-1 alpha-2 region override (e.g. `"US"`, `"GB"`, `"CN"`, `"JP"`, `"DE"`).
    /// `None` defers to system defaults.
    pub region: Option<String>,
}

impl GeneralSettings {
    pub fn default_path() -> PathBuf {
        default_db_path().with_file_name("general-settings.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(MAX_GENERAL_SETTINGS_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_GENERAL_SETTINGS_BYTES,
            "General settings config exceeds 32 KiB"
        );
        let mut settings: Self = serde_json::from_slice(&bytes)?;
        settings.region = settings.region.as_deref().and_then(normalize_region_code);
        Ok(settings)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        let normalized_region = match self.region.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) if raw.eq_ignore_ascii_case("system") || raw.eq_ignore_ascii_case("auto") => {
                None
            }
            Some(raw) => Some(
                normalize_region_code(raw)
                    .with_context(|| format!("Invalid region code: {raw}"))?,
            ),
        };
        let normalized = Self {
            region: normalized_region,
        };
        crate::focus::write_json_atomic(path, &normalized)
    }

    pub fn region_defaults(&self) -> RegionDefaults {
        region_defaults(self.region.as_deref())
    }
}

pub fn note_preview(body: &str) -> String {
    body.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .chars()
        .take(100)
        .collect()
}

mod paths;
pub use paths::{default_db_path, is_launchable_macos_core_service_bundle};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_tombstone_clears_local_metadata_but_preserves_pending_alias_and_conflict() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut entry = sync_entry("remote-delete");
        entry.kind = EntryKind::Quicklink;
        store.apply_remote(&entry.id, entry.kind, Some(&entry), 1).unwrap();
        store.set_quicklink_metadata(&entry.id, Some("icon"), Some("app")).unwrap();
        store.set_launcher_preference(&entry.id, &LauncherPreference { alias: "local-alias".into(), hotkey: "Ctrl+Alt+K".into(), ..Default::default() }).unwrap();
        entry.title = "local edit".into();
        store.upsert(&entry).unwrap();
        let pending_alias = store.pending_launcher_settings().unwrap().remove(0);
        store.merge_sync_item("quicklinks", entry.kind, &entry.id, None, 1).unwrap();
        assert_eq!(store.launcher_preferences().unwrap()[&entry.id].hotkey, "Ctrl+Alt+K");
        assert_eq!(store.get(&entry.id).unwrap().unwrap().title, "local edit");
        store.merge_sync_item("quicklinks", entry.kind, &entry.id, None, 2).unwrap();
        let pref = &store.launcher_preferences().unwrap()[&entry.id];
        assert_eq!(pref.alias, "local-alias");
        assert!(pref.hotkey.is_empty());
        let after = store.pending_launcher_settings().unwrap().remove(0);
        assert_eq!(after.local_version, pending_alias.local_version);
        assert_eq!(after.settings, pending_alias.settings);
        assert_eq!(store.db.query_row("SELECT count(*) FROM quicklink_metadata WHERE id=?1", [&entry.id], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert!(store.list().unwrap().iter().any(|copy| copy.id.starts_with("conflict:") && copy.title == "local edit (conflict copy)"));
    }

    #[test]
    fn deleting_local_entry_clears_preferences_and_syncs_alias_atomically() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let entry = sync_entry("delete-preferences");
        store.upsert(&entry).unwrap();
        store.set_launcher_preference(&entry.id, &LauncherPreference { alias: "alias".into(), hotkey: "Ctrl+Alt+K".into(), ..Default::default() }).unwrap();
        let before = store.pending_launcher_settings().unwrap().remove(0);
        store.mark_launcher_settings_uploaded(&entry.id, 1, before.local_version).unwrap();
        store.db.execute_batch("CREATE TRIGGER fail_delete BEFORE DELETE ON entries BEGIN SELECT RAISE(ABORT, 'blocked'); END;").unwrap();
        assert!(store.delete(&entry.id).is_err());
        assert!(store.get(&entry.id).unwrap().is_some());
        assert_eq!(store.launcher_preferences().unwrap()[&entry.id].alias, "alias");
        assert!(store.pending_launcher_settings().unwrap().is_empty());
        store.db.execute_batch("DROP TRIGGER fail_delete;").unwrap();
        store.delete(&entry.id).unwrap();
        assert!(store.get(&entry.id).unwrap().is_none());
        assert!(!store.launcher_preferences().unwrap().contains_key(&entry.id));
        let cleared = store.pending_launcher_settings().unwrap().remove(0);
        assert_eq!(cleared.settings.alias, "");
        assert!(cleared.local_version > before.local_version);
        store.set_launcher_preference("unavailable-app", &LauncherPreference { alias: "app".into(), hotkey: "Ctrl+Alt+J".into(), ..Default::default() }).unwrap();
        store.delete("unavailable-app").unwrap();
        assert_eq!(store.launcher_preferences().unwrap()["unavailable-app"].alias, "app");
    }

    #[test]
    fn encryption_rebase_preserves_edits_and_does_not_duplicate_identical_records() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let entry = sync_entry("identical");
        store
            .apply_remote(&entry.id, entry.kind, Some(&entry), 1)
            .unwrap();
        store.set_cursor("snippets", 1).unwrap();
        store.pin_encryption_key("first").unwrap();
        assert_eq!(store.cursor("snippets").unwrap(), 0);
        assert_eq!(store.revision(&entry.id).unwrap(), None);
        assert!(store.is_pending(&entry.id).unwrap());
        store
            .merge_sync_item("snippets", entry.kind, &entry.id, Some(&entry), 2)
            .unwrap();
        assert_eq!(store.list().unwrap(), vec![entry.clone()]);
        assert!(!store.is_pending(&entry.id).unwrap());
        store.pin_encryption_key("first").unwrap();
        assert_eq!(store.cursor("snippets").unwrap(), 2);
        assert!(store.pin_encryption_key("different").is_err());
        assert_eq!(store.encryption_key_id().unwrap().as_deref(), Some("first"));
        let mut local = entry.clone();
        local.target = "local edit".into();
        store.upsert(&local).unwrap();
        store
            .merge_sync_item("snippets", entry.kind, &entry.id, Some(&entry), 3)
            .unwrap();
        let entries = store.list().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries
            .iter()
            .any(|e| e.title.ends_with("(conflict copy)") && e.target == "local edit"));
    }

    #[test]
    fn sync_settings_persist_without_enabling_on_first_open() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("db");
        let store = Store::open(&path).unwrap();
        assert!(!store.sync_enabled().unwrap());
        store.set_sync_enabled(true).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert!(store.sync_enabled().unwrap());
        store.set_sync_enabled(false).unwrap();
        assert!(!Store::open(&path).unwrap().sync_enabled().unwrap());
    }

    #[test]
    fn legacy_sync_binding_only_promotes_with_matching_token_and_stays_account_bound() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store.bind_sync("legacy-token").unwrap();
        assert!(store
            .bind_sync_account("account-one", "different-token")
            .is_err());
        store
            .bind_sync_account("account-one", "legacy-token")
            .unwrap();
        store
            .bind_sync_account("account-one", "rotated-token")
            .unwrap();
        assert!(store
            .bind_sync_account("account-two", "legacy-token")
            .is_err());
        assert!(store
            .bind_sync_account("other-server", "rotated-token")
            .is_err());
        store.check_sync_binding("account-one").unwrap();
    }

    fn sync_entry(target: &str) -> Entry {
        Entry {
            id: "snippet:sync-test".into(),
            kind: EntryKind::Snippet,
            title: "Sync test".into(),
            subtitle: String::new(),
            target: target.into(),
        }
    }

    #[test]
    fn sync_conflicts_and_cursor_commit_together_without_replaying_copies() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let local = sync_entry("local");
        let remote = sync_entry("remote");
        store.upsert(&local).unwrap();
        store
            .merge_sync_item("snippets", local.kind, &local.id, Some(&remote), 2)
            .unwrap();
        assert_eq!(store.get(&local.id).unwrap(), Some(remote.clone()));
        let pending = store.pending(local.kind).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].entry.as_ref().unwrap().target, "local");
        assert_eq!(store.cursor("snippets").unwrap(), 2);
        assert!(store
            .merge_sync_item("snippets", local.kind, &local.id, Some(&remote), 2)
            .is_err());
        assert_eq!(store.pending(local.kind).unwrap().len(), 1);
        store.delete(&local.id).unwrap();
        store
            .merge_sync_item("snippets", local.kind, &local.id, Some(&remote), 3)
            .unwrap();
        assert!(store.get(&local.id).unwrap().is_none());
        let pending = store.pending(local.kind).unwrap();
        assert!(pending
            .iter()
            .any(|v| v.id == local.id && v.entry.is_none() && v.expected_revision == Some(3)));
        assert!(pending
            .iter()
            .any(|v| v.entry.as_ref().is_some_and(|e| e.target == "remote")));
        let count = store.list().unwrap().len();
        let mut invalid = remote;
        invalid.id = "wrong".into();
        assert!(store
            .merge_sync_item("snippets", local.kind, &local.id, Some(&invalid), 4)
            .is_err());
        assert_eq!(store.cursor("snippets").unwrap(), 3);
        assert_eq!(store.list().unwrap().len(), count);
    }

    #[test]
    fn sync_echo_keeps_a_newer_local_edit_pending() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let entry = sync_entry("uploaded");
        store.upsert(&entry).unwrap();
        let sent = store.pending(entry.kind).unwrap().remove(0);
        let edited = sync_entry("new local edit");
        store.upsert(&edited).unwrap();
        store
            .mark_uploaded(&entry.id, 7, sent.local_version)
            .unwrap();
        store
            .merge_sync_item("snippets", entry.kind, &entry.id, Some(&entry), 7)
            .unwrap();
        assert_eq!(store.get(&entry.id).unwrap(), Some(edited));
        assert_eq!(store.pending(entry.kind).unwrap().len(), 1);
        assert_eq!(store.cursor("snippets").unwrap(), 7);
    }

    #[test]
    fn concurrent_sync_merge_never_loses_a_local_edit() {
        for _ in 0..12 {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("db");
            let store = Store::open(&path).unwrap();
            let entry = sync_entry("initial");
            store
                .apply_remote(&entry.id, entry.kind, Some(&entry), 1)
                .unwrap();
            let writer = Store::open(&path).unwrap();
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let other = barrier.clone();
            let thread = std::thread::spawn(move || {
                other.wait();
                writer.upsert(&sync_entry("concurrent local edit")).unwrap();
            });
            barrier.wait();
            let remote = sync_entry("remote");
            store
                .merge_sync_item("snippets", entry.kind, &entry.id, Some(&remote), 2)
                .unwrap();
            thread.join().unwrap();
            assert!(store
                .list()
                .unwrap()
                .iter()
                .any(|e| e.target == "concurrent local edit"));
            assert!(!store.pending(entry.kind).unwrap().is_empty());
        }
    }

    #[test]
    fn notes_keep_identity_sync_and_search_body() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let entry = Entry {
            id: "note:one".into(),
            kind: EntryKind::Note,
            title: "Daily".into(),
            subtitle: note_preview("\nFirst line\nSecond line"),
            target: "First line\nSecret telescope".into(),
        };
        assert_eq!(entry.subtitle, "First line");
        store.upsert(&entry).unwrap();
        assert_eq!(store.search("telescope", 10).unwrap(), vec![entry.clone()]);
        assert_eq!(store.pending(EntryKind::Note).unwrap().len(), 1);
        store.mark_uploaded(&entry.id, 2, 1).unwrap();
        store.delete(&entry.id).unwrap();
        assert!(store.pending(EntryKind::Note).unwrap()[0].entry.is_none());
        store
            .apply_remote(&entry.id, EntryKind::Note, Some(&entry), 3)
            .unwrap();
        assert_eq!(store.get(&entry.id).unwrap(), Some(entry));
    }

    #[test]
    fn oversized_note_is_rejected() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let entry = Entry {
            id: "note:large".into(),
            kind: EntryKind::Note,
            title: "Large".into(),
            subtitle: String::new(),
            target: "x".repeat(1024 * 1024 + 1),
        };
        assert!(store.upsert(&entry).is_err());
        assert!(store.list().unwrap().is_empty());
        assert!(store
            .apply_remote(&entry.id, EntryKind::Note, Some(&entry), 1)
            .is_err());
    }

    #[test]
    fn search_orders_exact_before_prefix_and_contains() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        for (id, title) in [("1", "Notes backup"), ("2", "Notes"), ("3", "Notes app")] {
            store
                .upsert(&Entry {
                    id: id.into(),
                    kind: EntryKind::Quicklink,
                    title: title.into(),
                    subtitle: String::new(),
                    target: "https://example.com".into(),
                })
                .unwrap();
        }
        let result = store.search("notes", 10).unwrap();
        assert_eq!(result[0].title, "Notes");
        assert_eq!(result.len(), 3);
    }

    #[test]
    fn local_edits_and_deletion_keep_sync_revision() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut entry = Entry {
            id: "link:Docs".into(),
            kind: EntryKind::Quicklink,
            title: "Docs".into(),
            subtitle: "https://example.com".into(),
            target: "https://example.com".into(),
        };
        store.upsert(&entry).unwrap();
        assert_eq!(store.pending(EntryKind::Quicklink).unwrap().len(), 1);
        store.mark_uploaded(&entry.id, 7, 1).unwrap();
        entry.target = "https://example.org".into();
        store.upsert(&entry).unwrap();
        assert_eq!(
            store.pending(EntryKind::Quicklink).unwrap()[0].expected_revision,
            Some(7)
        );
        store.delete(&entry.id).unwrap();
        let pending = store.pending(EntryKind::Quicklink).unwrap();
        assert!(pending[0].entry.is_none());
        assert_eq!(pending[0].expected_revision, Some(7));
        store
            .apply_remote(&entry.id, EntryKind::Quicklink, None, 8)
            .unwrap();
        assert!(store.pending(EntryKind::Quicklink).unwrap().is_empty());
        assert!(store.get(&entry.id).unwrap().is_none());
    }

    #[test]
    fn remote_changes_do_not_become_pending() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let entry = Entry {
            id: "snippet:Hi".into(),
            kind: EntryKind::Snippet,
            title: "Hi".into(),
            subtitle: "Copy snippet".into(),
            target: "Hello".into(),
        };
        store
            .apply_remote(&entry.id, entry.kind, Some(&entry), 12)
            .unwrap();
        store.set_cursor("snippets", 12).unwrap();
        assert_eq!(store.cursor("snippets").unwrap(), 12);
        assert_eq!(store.get(&entry.id).unwrap(), Some(entry));
        assert!(store.pending(EntryKind::Snippet).unwrap().is_empty());
    }

    #[test]
    fn upload_ack_does_not_clear_a_newer_local_edit() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut entry = Entry {
            id: "snippet:Hi".into(),
            kind: EntryKind::Snippet,
            title: "Hi".into(),
            subtitle: "Copy snippet".into(),
            target: "first".into(),
        };
        store.upsert(&entry).unwrap();
        let sent = store.pending(EntryKind::Snippet).unwrap().remove(0);
        entry.target = "second".into();
        store.upsert(&entry).unwrap();
        store
            .mark_uploaded(&entry.id, 3, sent.local_version)
            .unwrap();
        let pending = store.pending(EntryKind::Snippet).unwrap();
        assert_eq!(pending[0].expected_revision, Some(3));
        assert_eq!(pending[0].entry.as_ref().unwrap().target, "second");
    }

    #[test]
    fn sync_binding_rejects_another_account() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store.bind_sync("first").unwrap();
        assert!(store.check_sync_binding("first").is_ok());
        assert!(store.check_sync_binding("second").is_err());
    }

    #[test]
    fn calculator_returns_finite_result_without_persisting_it() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let results = store.search("= (12 + 8) / 4", 8).unwrap();
        assert_eq!(results[0].kind, EntryKind::Calculator);
        assert_eq!(results[0].target, "5");
        assert!(store.list().unwrap().is_empty());
        assert!(store.search("= 1 / 0", 8).unwrap().is_empty());
    }

    #[test]
    fn arithmetic_search_and_explicit_history_preserve_results() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let store = Store::open(&path).unwrap();
        let cases = [("1/8", "0.125"), ("2^3^2", "512"), ("(2^3)^2", "64"),
            ("sqrt(1/4)", "0.5"), ("sum(1,2,3)", "6"), ("255 to hex", "0xFF"),
            ("0xff to decimal", "255"), ("0xFF+1", "0x100"),
            ("0b10+0x10", "0b10010"), ("0x10/3", "5.3333333333"),
            ("sum(1h,30min)", "1.5 hours"),
            ("max(2hours 30min,200min)", "3 hours 20 min"),
            ("1/30000000000", "3.3333333333e-11"),
            ("abs((1.0000000000000001-1)*1e16)", "1"),
            ("9007199254740993+1", "9.0071992547P"),
            ("sin(1e-28)", "0"), ("gcd(1.5,2)", "0.5"),
            ("floor(0x10)", "16"), ("avg(1h,30min)", "0.75 hours"),
            ("$0.004 split 1", "$0.004"), ("1 C as % of 1 F", "-5.8064516129%"),
            ("asin(1)", "1.5707963268 rad"), ("log2(8)", "3"),
            ("cbrt(-8)", "-2"), ("phi+0", "1.6180339887"),
            ("sin(1,2)", "0.932039086"), ("sum((1,234),2)", "1,236"),
            ("$1,20 split 2", "$0.60"), ("1,2 is what %", "120%"),
            ("1.5e-28+0", "2e-28")];
        for expression in ["79228162514264337593543950335+1", "abs(1e29)", "0^-1"] {
            assert!(store.search(expression, 8).unwrap().iter().all(|entry| entry.kind != EntryKind::Calculator), "{expression}");
        }
        for (expression, expected) in cases {
            let result = store.search(expression, 8).unwrap().remove(0);
            assert_eq!(result.kind, EntryKind::Calculator, "{expression}");
            assert_eq!(result.title, expected, "{expression}");
            assert_eq!(result.target, expected, "{expression}");
            assert!(store.calculator_history().unwrap().iter().all(|entry| entry.subtitle != expression));
            store.record_calculation(&result).unwrap();
        }
        drop(store);
        let store = Store::open(&path).unwrap();
        let history = store.calculator_history().unwrap();
        assert_eq!(history.len(), cases.len());
        for ((expression, expected), entry) in cases.into_iter().rev().zip(&history) {
            assert_eq!(entry.title, expected);
            assert_eq!(entry.target, expected);
            assert_eq!(entry.subtitle, expression);
        }
    }

    #[test]
    fn quicklink_metadata_and_snippet_keyword_persist_with_entries() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .upsert(&Entry {
                id: "link:test".into(),
                kind: EntryKind::Quicklink,
                title: "Test".into(),
                subtitle: "https://example.com".into(),
                target: "https://example.com".into(),
            })
            .unwrap();
        store
            .set_quicklink_metadata("link:test", Some("star"), Some("Safari"))
            .unwrap();
        assert_eq!(
            store.quicklink_metadata("link:test").unwrap(),
            Some((Some("star".into()), Some("Safari".into())))
        );
        store
            .upsert(&Entry {
                id: "snippet:test".into(),
                kind: EntryKind::Snippet,
                title: "Test".into(),
                subtitle: "Copy snippet".into(),
                target: "hello".into(),
            })
            .unwrap();
        store.set_snippet_keyword("snippet:test", ";hi").unwrap();
        assert_eq!(
            store.snippet_keyword("snippet:test").unwrap(),
            Some(";hi".into())
        );
        store.delete("link:test").unwrap();
        assert!(store.quicklink_metadata("link:test").unwrap().is_none());
    }

    #[test]
    fn percentage_search_takes_precedence_without_persisting_results() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        for title in ["10% of 200", "10% of"] {
            store.upsert(&Entry { id: title.into(), kind: EntryKind::Application, title: title.into(), subtitle: String::new(), target: title.into() }).unwrap();
        }
        for query in ["10% of 200", "=10% of 200", "= 10% of 200"] {
            let results = store.search(query, 8).unwrap();
            assert_eq!(results[0].kind, EntryKind::Calculator);
            assert_eq!(results[0].target, "20");
        }
        assert!(store.search("10% of 200", 0).unwrap().is_empty());
        let malformed = store.search("10% of", 8).unwrap();
        assert_eq!(malformed[0].kind, EntryKind::Application);
        assert_eq!(malformed[0].title, "10% of");
        assert_eq!(store.list().unwrap().len(), 2);
        assert!(store.pending(EntryKind::Calculator).unwrap().is_empty());
    }

    #[test]
    fn postfix_percentage_search_precedence_and_explicit_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let store = Store::open(&path).unwrap();
        for title in ["200+10%", "10%"] {
            store.upsert(&Entry { id: title.into(), kind: EntryKind::Application, title: title.into(), subtitle: String::new(), target: title.into() }).unwrap();
        }
        for (query, expected) in [("200+10%", "220"), ("200+10%*2", "200.2"),
            ("(200+10%)*2", "440"), ("200+10%+10%", "242"),
            ("$200+10%", "$220.00"), ("(10%)", "10%"), ("10%", "10%")] {
            let results = store.search(query, 8).unwrap();
            assert_eq!(results[0].kind, EntryKind::Calculator, "{query}");
            assert_eq!(results[0].target, expected, "{query}");
            assert!(store.search(query, 0).unwrap().is_empty());
        }
        assert!(store.list().unwrap().iter().any(|entry| entry.kind == EntryKind::Application && entry.title == "10%"));
        assert!(store.calculator_history().unwrap().is_empty());
        let result = store.search("$200+10%", 8).unwrap().remove(0);
        store.record_calculation(&result).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let history = store.calculator_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].target, "$220.00");
        assert_eq!(history[0].subtitle, "$200+10%");
        assert!(store.pending(EntryKind::Calculator).unwrap().is_empty());
    }

    #[test]
    fn percentage_ratio_search_precedes_apps_and_is_ephemeral() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        for title in ["1/8 is what %", "1/0 is what %"] {
            store.upsert(&Entry { id: title.into(), kind: EntryKind::Application, title: title.into(), subtitle: String::new(), target: title.into() }).unwrap();
        }
        for query in ["1/8 is what %", "= 1/8 is what %"] {
            let results = store.search(query, 8).unwrap();
            assert_eq!(results[0].kind, EntryKind::Calculator);
            assert_eq!(results[0].title, "12.5%");
            assert_eq!(results[0].target, "12.5%");
            assert!(store.search(query, 0).unwrap().is_empty());
        }
        assert_eq!(store.search("1/0 is what %", 8).unwrap()[0].kind, EntryKind::Application);
        assert_eq!(store.list().unwrap().len(), 2);
        assert!(store.pending(EntryKind::Calculator).unwrap().is_empty());
    }

    #[test]
    fn money_search_precedes_apps_and_invalid_split_falls_back() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        for title in ["$1 split 8", "$1 split 0"] {
            store.upsert(&Entry { id: title.into(), kind: EntryKind::Application, title: title.into(), subtitle: String::new(), target: title.into() }).unwrap();
        }
        for query in ["$1 split 8", "= $1 split 8"] {
            let results = store.search(query, 8).unwrap();
            assert_eq!(results[0].kind, EntryKind::Calculator);
            assert_eq!(results[0].title, "$0.13");
            assert_eq!(results[0].target, "$0.13");
            assert!(store.search(query, 0).unwrap().is_empty());
        }
        assert_eq!(store.search("$1 split 0", 8).unwrap()[0].kind, EntryKind::Application);
        assert_eq!(store.list().unwrap().len(), 2);
        assert!(store.pending(EntryKind::Calculator).unwrap().is_empty());
    }

    #[test]
    fn conversion_search_is_ephemeral_and_respects_limit() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        for query in ["1 mi to km", "= 1 mi to km"] {
            let results = store.search(query, 8).unwrap();
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].title, "1.609344 km");
            assert_eq!(results[0].target, "1.609344");
            assert_eq!(results[0].kind, EntryKind::Calculator);
            assert!(store.search(query, 0).unwrap().is_empty());
        }
        assert!(store.search("= 1 kg to m", 8).unwrap().is_empty());
        assert!(store.list().unwrap().is_empty());
        assert!(store.pending(EntryKind::Calculator).unwrap().is_empty());
        for title in ["1Password", "2026", "Visual Studio Code", "1 kg to m"] {
            let entry = Entry { id: format!("app:{title}"), title: title.into(),
                kind: EntryKind::Application, subtitle: String::new(), target: title.into() };
            store.upsert(&entry).unwrap();
            assert_eq!(store.search(title, 1).unwrap(), vec![entry]);
        }
    }

    #[test]
    fn rotate_encryption_pin_and_reset_sync_state_preserve_local_entries() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let entry = Entry {
            id: "note:local".into(),
            kind: EntryKind::Note,
            title: "Local Note".into(),
            subtitle: "Kept".into(),
            target: "Body".into(),
        };
        store.upsert(&entry).unwrap();
        store.set_sync_enabled(true).unwrap();
        store.bind_sync("account-v1:first").unwrap();
        store.pin_encryption_key("key-old").unwrap();
        store.set_cursor("notes", 42).unwrap();

        assert!(store.rotate_encryption_key_pin("wrong-key", "key-new").is_err());
        assert!(store.rotate_encryption_key_pin("key-old", "key-old").is_err());
        store.rotate_encryption_key_pin("key-old", "key-new").unwrap();
        assert_eq!(store.encryption_key_id().unwrap().as_deref(), Some("key-new"));
        assert_eq!(store.cursor("notes").unwrap(), 0);
        assert_eq!(store.pending(EntryKind::Note).unwrap().len(), 1);

        store.reset_sync_state().unwrap();
        assert!(!store.sync_enabled().unwrap());
        assert!(store.encryption_key_id().unwrap().is_none());
        assert!(store.check_sync_binding("account-v1:second").is_ok());
        store.bind_sync("account-v1:second").unwrap();
        assert_eq!(store.list().unwrap(), vec![entry]);
    }

    #[test]
    fn menu_bar_frecency_records_decays_migrates_and_resets_per_app_and_item() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy-menu.sqlite");
        // Simulate an existing legacy database created before `menu_bar_frecency` existed.
        {
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE entries (id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, subtitle TEXT NOT NULL DEFAULT '', target TEXT NOT NULL, updated_at INTEGER NOT NULL DEFAULT (unixepoch()));",
            )
            .unwrap();
        }

        let store = Store::open(&path).unwrap();
        assert!(store.record_menu_bar_usage("", "File > Save").is_err());
        assert!(store.record_menu_bar_usage("com.apple.Safari", "").is_err());
        assert!(store.record_menu_bar_usage("com.apple.Safari", "File\nSave").is_err());

        store
            .record_menu_bar_usage("com.apple.Safari", "File > New Tab")
            .unwrap();
        store
            .record_menu_bar_usage("com.apple.Safari", "File > New Tab")
            .unwrap();
        store
            .record_menu_bar_usage("com.apple.Safari", "View > Reload Page")
            .unwrap();
        store
            .record_menu_bar_usage("com.apple.Finder", "File > New Finder Window")
            .unwrap();

        let safari_scores = store.menu_bar_frecency_scores("com.apple.Safari").unwrap();
        assert_eq!(safari_scores.len(), 2);
        assert!(safari_scores["File > New Tab"] > safari_scores["View > Reload Page"]);

        // Reopen database idempotently and verify persistence + deterministic recency decay.
        drop(store);
        let store = Store::open(&path).unwrap();
        let now = 1_750_000_000i64;
        store
            .db
            .execute(
                "UPDATE menu_bar_frecency SET use_count = 4, last_used_at = ?1 WHERE bundle_id = 'com.apple.Safari' AND menu_path = 'File > New Tab'",
                [now - 14 * 86_400],
            )
            .unwrap();
        store
            .db
            .execute(
                "UPDATE menu_bar_frecency SET use_count = 2, last_used_at = ?1 WHERE bundle_id = 'com.apple.Safari' AND menu_path = 'View > Reload Page'",
                [now],
            )
            .unwrap();
        let decayed = store
            .menu_bar_frecency_scores_at("com.apple.Safari", now)
            .unwrap();
        // 4 uses * 0.5^(14/7) = 1.0 vs 2 uses * 1.0 = 2.0 (recent item overtakes stale item).
        assert!((decayed["File > New Tab"] - 1.0).abs() < 1e-9);
        assert!((decayed["View > Reload Page"] - 2.0).abs() < 1e-9);
        assert!(decayed["View > Reload Page"] > decayed["File > New Tab"]);

        // Single-item reset keeps sibling items and other apps intact.
        store
            .reset_menu_bar_usage("com.apple.Safari", Some("File > New Tab"))
            .unwrap();
        let after_item_reset = store.menu_bar_frecency_scores("com.apple.Safari").unwrap();
        assert_eq!(after_item_reset.len(), 1);
        assert!(after_item_reset.contains_key("View > Reload Page"));
        assert_eq!(
            store.menu_bar_frecency_scores("com.apple.Finder").unwrap().len(),
            1
        );

        // App-wide reset clears remaining Safari items without affecting Finder.
        store
            .reset_menu_bar_usage("com.apple.Safari", None)
            .unwrap();
        assert!(store
            .menu_bar_frecency_scores("com.apple.Safari")
            .unwrap()
            .is_empty());
        assert_eq!(
            store.menu_bar_frecency_scores("com.apple.Finder").unwrap().len(),
            1
        );
        // Menu bar usage is local-only and never enters sync_items.
        let sync_rows: i64 = store
            .db
            .query_row("SELECT count(*) FROM sync_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sync_rows, 0);
    }

    #[test]
    fn region_settings_normalize_map_defaults_and_persist_backcompat() {
        assert_eq!(normalize_region_code("us").as_deref(), Some("US"));
        assert_eq!(normalize_region_code("UK").as_deref(), Some("GB"));
        assert_eq!(normalize_region_code("en_GB.UTF-8").as_deref(), Some("GB"));
        assert_eq!(normalize_region_code("zh_Hans_CN").as_deref(), Some("CN"));
        assert_eq!(normalize_region_code("system"), None);
        assert_eq!(normalize_region_code("auto"), None);
        assert_eq!(normalize_region_code("invalid-123"), None);

        assert_eq!(
            region_defaults(Some("US")),
            RegionDefaults { day_first: false, metric: false, currency: "USD" }
        );
        assert_eq!(
            region_defaults(Some("GB")),
            RegionDefaults { day_first: true, metric: true, currency: "GBP" }
        );
        assert_eq!(
            region_defaults(Some("CN")),
            RegionDefaults { day_first: false, metric: true, currency: "CNY" }
        );
        assert_eq!(
            region_defaults(Some("JP")),
            RegionDefaults { day_first: false, metric: true, currency: "JPY" }
        );
        assert_eq!(
            region_defaults(Some("DE")),
            RegionDefaults { day_first: true, metric: true, currency: "EUR" }
        );
        assert_eq!(region_defaults(None), RegionDefaults::default());
        assert_eq!(region_defaults(Some("ZZ")), RegionDefaults::default());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("general-settings.json");
        assert_eq!(GeneralSettings::load_from(&path).unwrap(), GeneralSettings::default());

        // Existing config with unknown keys and missing `region` loads cleanly.
        std::fs::write(&path, br#"{"future_field": true}"#).unwrap();
        let compat = GeneralSettings::load_from(&path).unwrap();
        assert_eq!(compat.region, None);
        assert_eq!(compat.region_defaults(), RegionDefaults::default());

        // Saving invalid region fails cleanly without corrupting file.
        let invalid = GeneralSettings {
            region: Some("not-a-region".into()),
        };
        assert!(invalid.save_to(&path).is_err());

        // Saving lowercase/locale region normalizes and round-trips with 0o600 permissions.
        let gb = GeneralSettings {
            region: Some("en-gb".into()),
        };
        gb.save_to(&path).unwrap();
        let loaded = GeneralSettings::load_from(&path).unwrap();
        assert_eq!(loaded.region.as_deref(), Some("GB"));
        assert_eq!(loaded.region_defaults(), region_defaults(Some("GB")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn store_open_user_version_fast_path_avoids_writes_and_data_version_tracks_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fast-open.sqlite");

        // Legacy DB with user_version = 0 migrates cleanly on first open.
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE entries (id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, subtitle TEXT NOT NULL DEFAULT '', target TEXT NOT NULL, updated_at INTEGER NOT NULL DEFAULT (unixepoch()));",
            )
            .unwrap();
        }

        let store1 = Store::open(&path).unwrap();
        let version: i32 = store1
            .db
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, STORE_SCHEMA_VERSION);
        let index_count: i64 = store1
            .db
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='index' AND tbl_name='clipboard_history' AND name LIKE 'idx_clipboard_history_%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(index_count >= 3);

        // Subsequent Store::open() must take the read-only fast path (0 write transactions).
        let dv_before = store1.data_version().unwrap();
        let store2 = Store::open(&path).unwrap();
        assert_eq!(store1.data_version().unwrap(), dv_before);

        // External writes on another connection advance PRAGMA data_version.
        let entry = Entry {
            id: "note:dv-test".into(),
            kind: EntryKind::Note,
            title: "Data Version".into(),
            subtitle: "Check".into(),
            target: "Body".into(),
        };
        store2.upsert(&entry).unwrap();
        assert_ne!(store1.data_version().unwrap(), dv_before);
        assert_eq!(store1.get(&entry.id).unwrap(), Some(entry));
    }

    #[test]
    fn store_search_cache_tracks_same_conn_cross_conn_usage_and_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("search-cache.sqlite");
        let store1 = Store::open(&path).unwrap();
        let store2 = Store::open(&path).unwrap();

        let alpha = Entry {
            id: "app:alpha".into(),
            kind: EntryKind::Application,
            title: "Alpha Tool".into(),
            subtitle: String::new(),
            target: "/Applications/Alpha.app".into(),
        };
        let beta = Entry {
            id: "app:beta".into(),
            kind: EntryKind::Application,
            title: "Beta Tool".into(),
            subtitle: String::new(),
            target: "/Applications/Beta.app".into(),
        };
        store1.upsert(&alpha).unwrap();
        store1.upsert(&beta).unwrap();

        let first = store1.search("tool", 10).unwrap();
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].id, "app:alpha");

        // Same-connection preference/usage updates invalidate cache immediately.
        store1
            .set_launcher_preference(
                "app:beta",
                &LauncherPreference {
                    alias: "zshortcut".into(),
                    hotkey: String::new(),
                    disabled: false,
                },
            )
            .unwrap();
        assert_eq!(store1.search("zshortcut", 5).unwrap()[0].id, "app:beta");

        store1.set_launcher_favorite("app:beta", true).unwrap();
        assert_eq!(store1.search("tool", 10).unwrap()[0].id, "app:beta");

        store1
            .set_launcher_preference(
                "app:beta",
                &LauncherPreference {
                    alias: "zshortcut".into(),
                    hotkey: String::new(),
                    disabled: true,
                },
            )
            .unwrap();
        assert_eq!(
            store1
                .search("tool", 10)
                .unwrap()
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            vec!["app:alpha"]
        );

        // Cross-connection write invalidates via PRAGMA data_version.
        let gamma = Entry {
            id: "app:gamma".into(),
            kind: EntryKind::Application,
            title: "Gamma Tool".into(),
            subtitle: String::new(),
            target: "/Applications/Gamma.app".into(),
        };
        store2.upsert(&gamma).unwrap();
        let after_cross = store1.search("gamma", 5).unwrap();
        assert_eq!(after_cross.len(), 1);
        assert_eq!(after_cross[0].id, "app:gamma");

        // Direct SQL mutation on the same connection invalidates via total_changes().
        store1
            .db
            .execute("DELETE FROM entries WHERE id = 'app:gamma'", [])
            .unwrap();
        assert!(store1.search("gamma", 5).unwrap().is_empty());
    }

    #[test]
    fn replace_extension_entries_and_script_commands_prune_and_preserve_subtitles() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let ext = |id: &str, title: &str, sub: &str| Entry {
            id: format!("ext:demo:{id}"),
            kind: EntryKind::Extension,
            title: title.into(),
            subtitle: sub.into(),
            target: format!("cmd:{id}"),
        };
        store
            .replace_extension_entries(
                "ext:demo:",
                &[ext("one", "One", "Default One"), ext("two", "Two", "Default Two")],
            )
            .unwrap();
        store
            .update_extension_subtitle("ext:demo:one", Some("Custom One"), "Default One")
            .unwrap();
        store
            .replace_extension_entries(
                "ext:demo:",
                &[ext("one", "One v2", "Default One"), ext("three", "Three", "Default Three")],
            )
            .unwrap();
        assert_eq!(
            store.get("ext:demo:one").unwrap().unwrap().subtitle,
            "Custom One"
        );
        assert!(store.get("ext:demo:two").unwrap().is_none());
        assert_eq!(
            store.get("ext:demo:three").unwrap().unwrap().title,
            "Three"
        );

        let scr = |id: &str, title: &str| Entry {
            id: format!("script:{id}"),
            kind: EntryKind::ScriptCommand,
            title: title.into(),
            subtitle: "Script".into(),
            target: format!("/scripts/{id}.sh"),
        };
        store
            .replace_script_commands("/scripts", &[scr("a", "A"), scr("b", "B")])
            .unwrap();
        store
            .replace_script_commands("/scripts", &[scr("b", "B2"), scr("c", "C")])
            .unwrap();
        assert!(store.get("script:a").unwrap().is_none());
        assert_eq!(store.get("script:b").unwrap().unwrap().title, "B2");
        assert_eq!(store.get("script:c").unwrap().unwrap().title, "C");
    }
}
