use crate::{ContentDocument, EntryKind, Store};
use anyhow::{bail, ensure, Result};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

const BACKUP_VERSION: u32 = 1;
const MAX_BACKUP_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupSelection {
    pub snippets: bool,
    pub quicklinks: bool,
    pub notes: bool,
    pub launcher_preferences: bool,
    pub favorites: bool,
}

impl Default for BackupSelection {
    fn default() -> Self {
        Self {
            snippets: true,
            quicklinks: true,
            notes: true,
            launcher_preferences: true,
            favorites: true,
        }
    }
}

impl BackupSelection {
    pub fn any_selected(&self) -> bool {
        self.snippets
            || self.quicklinks
            || self.notes
            || self.launcher_preferences
            || self.favorites
    }

    fn includes_kind(&self, kind: EntryKind) -> bool {
        match kind {
            EntryKind::Snippet => self.snippets,
            EntryKind::Quicklink => self.quicklinks,
            EntryKind::Note => self.notes,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupLauncherPreference {
    pub alias: String,
    pub hotkey: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupQuicklinkMeta {
    pub icon: Option<String>,
    pub application: Option<String>,
}

mod content_doc_vec {
    use crate::{decode_content_document, encode_content_document, ContentDocument};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::Value;

    pub fn serialize<S: Serializer>(docs: &[ContentDocument], s: S) -> Result<S::Ok, S::Error> {
        let encoded = docs
            .iter()
            .map(|doc| encode_content_document(doc).map_err(serde::ser::Error::custom))
            .collect::<Result<Vec<_>, _>>()?;
        encoded.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ContentDocument>, D::Error> {
        let raw = Vec::<Value>::deserialize(d)?;
        raw.into_iter()
            .map(|value| decode_content_document(value).map_err(serde::de::Error::custom))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupDocument {
    pub version: u32,
    pub exported_at: i64,
    pub selection: BackupSelection,
    #[serde(default, with = "content_doc_vec")]
    pub documents: Vec<ContentDocument>,
    #[serde(default)]
    pub quicklink_metadata: BTreeMap<String, BackupQuicklinkMeta>,
    #[serde(default)]
    pub launcher_preferences: BTreeMap<String, BackupLauncherPreference>,
    #[serde(default)]
    pub favorites: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackupSummary {
    pub snippets: usize,
    pub quicklinks: usize,
    pub notes: usize,
    pub launcher_preferences: usize,
    pub favorites: usize,
    pub deferred_keywords: usize,
}

impl BackupSummary {
    pub fn total_items(&self) -> usize {
        self.snippets + self.quicklinks + self.notes + self.launcher_preferences + self.favorites
    }
}

fn validate_backup(doc: &BackupDocument) -> Result<()> {
    ensure!(
        doc.version == BACKUP_VERSION,
        "unsupported backup version: {}",
        doc.version
    );
    for item in &doc.documents {
        ensure!(
            matches!(
                item.entry.kind,
                EntryKind::Snippet | EntryKind::Quicklink | EntryKind::Note
            ),
            "unsupported entry kind in backup"
        );
        crate::content::validate(item)?;
    }
    for id in doc.quicklink_metadata.keys() {
        ensure!(
            !id.is_empty() && id.len() <= 512,
            "invalid quicklink metadata ID in backup"
        );
    }
    for (id, pref) in &doc.launcher_preferences {
        ensure!(
            !id.is_empty() && id.len() <= 512,
            "invalid command preference ID in backup"
        );
        let alias = pref.alias.trim();
        ensure!(
            alias.chars().count() <= 64 && !alias.chars().any(char::is_control),
            "invalid alias in backup"
        );
        ensure!(pref.hotkey.len() <= 128, "shortcut exceeds 128 bytes in backup");
    }
    for fav in &doc.favorites {
        ensure!(
            !fav.is_empty() && fav.len() <= 512,
            "invalid favorite ID in backup"
        );
    }
    Ok(())
}

pub fn write_backup_file(doc: &BackupDocument, path: &Path) -> Result<()> {
    validate_backup(doc)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temp = parent.join(format!(".xcast-backup-{}.tmp", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(doc)?;
    let write_result = (|| -> Result<()> {
        std::fs::write(&temp, bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&temp, path)?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    write_result
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupScheduleFrequency {
    #[default]
    Off,
    Daily,
    Weekly,
}

impl BackupScheduleFrequency {
    pub fn interval_secs(self) -> Option<i64> {
        match self {
            Self::Off => None,
            Self::Daily => Some(86_400),
            Self::Weekly => Some(7 * 86_400),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Daily,
            Self::Daily => Self::Weekly,
            Self::Weekly => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Daily => "Daily",
            Self::Weekly => "Weekly",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupScheduleConfig {
    pub frequency: BackupScheduleFrequency,
    pub directory: String,
    pub retention_count: usize,
    pub selection: BackupSelection,
    pub last_run_at: Option<i64>,
}

impl Default for BackupScheduleConfig {
    fn default() -> Self {
        Self {
            frequency: BackupScheduleFrequency::Off,
            directory: crate::default_db_path()
                .with_file_name("backups")
                .display()
                .to_string(),
            retention_count: 7,
            selection: BackupSelection::default(),
            last_run_at: None,
        }
    }
}

impl BackupScheduleConfig {
    pub fn default_path() -> std::path::PathBuf {
        crate::default_db_path().with_file_name("backup-schedule.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read(path)?;
        ensure!(raw.len() <= 64 * 1024, "Backup schedule config exceeds 64 KiB");
        let mut cfg: Self = serde_json::from_slice(&raw)?;
        cfg.retention_count = cfg.retention_count.clamp(1, 30);
        if cfg.directory.trim().is_empty() {
            cfg.directory = Self::default().directory;
        }
        Ok(cfg)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        ensure!(
            !self.directory.trim().is_empty(),
            "Backup directory cannot be empty"
        );
        let mut clamped = self.clone();
        clamped.retention_count = clamped.retention_count.clamp(1, 30);
        crate::focus::write_json_atomic(path, &clamped)
    }
}

pub fn run_scheduled_backup_if_due(
    store: &Store,
    config_path: &Path,
    now_unix: i64,
    force: bool,
) -> Result<Option<std::path::PathBuf>> {
    let mut cfg = BackupScheduleConfig::load_from(config_path)?;
    if !force {
        let Some(interval) = cfg.frequency.interval_secs() else {
            return Ok(None);
        };
        if let Some(last) = cfg.last_run_at {
            if now_unix.saturating_sub(last) < interval {
                return Ok(None);
            }
        }
    }
    ensure!(
        cfg.selection.any_selected(),
        "Select at least one category to export"
    );
    let dir = std::path::PathBuf::from(cfg.directory.trim());
    std::fs::create_dir_all(&dir)?;
    let mut doc = store.export_backup(&cfg.selection)?;
    doc.exported_at = now_unix;
    let out_path = dir.join(format!(
        "xcast-backup-{now_unix}-{}.json",
        &uuid::Uuid::new_v4().to_string()[..8]
    ));
    write_backup_file(&doc, &out_path)?;

    let retention = cfg.retention_count.clamp(1, 30);
    let mut existing: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with("xcast-backup-") && name.ends_with(".json"))
        })
        .collect();
    existing.sort();
    while existing.len() > retention {
        let oldest = existing.remove(0);
        if oldest != out_path {
            let _ = std::fs::remove_file(oldest);
        }
    }

    cfg.last_run_at = Some(now_unix);
    cfg.save_to(config_path)?;
    Ok(Some(out_path))
}

pub fn read_backup_file(path: &Path) -> Result<BackupDocument> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_BACKUP_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BACKUP_BYTES {
        bail!("backup file exceeds 16 MiB limit");
    }
    let doc: BackupDocument = serde_json::from_slice(&bytes)?;
    validate_backup(&doc)?;
    Ok(doc)
}

impl Store {
    /// Export selected local user items while never including secrets, tokens, clipboard, or AI history.
    pub fn export_backup(&self, selection: &BackupSelection) -> Result<BackupDocument> {
        ensure!(
            selection.any_selected(),
            "Select at least one category to export"
        );
        let mut entries = self.list()?;
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        let mut documents = Vec::new();
        let mut quicklink_metadata = BTreeMap::new();
        for entry in entries {
            if !selection.includes_kind(entry.kind) {
                continue;
            }
            if let Some(doc) = self.content_document(&entry.id)? {
                if entry.kind == EntryKind::Quicklink {
                    if let Some((icon, application)) = self.quicklink_metadata(&entry.id)? {
                        quicklink_metadata.insert(
                            entry.id.clone(),
                            BackupQuicklinkMeta { icon, application },
                        );
                    }
                }
                documents.push(doc);
            }
        }
        let launcher_preferences = if selection.launcher_preferences {
            self.launcher_preferences()?
                .into_iter()
                .map(|(id, pref)| {
                    (
                        id,
                        BackupLauncherPreference {
                            alias: pref.alias,
                            hotkey: pref.hotkey,
                            disabled: pref.disabled,
                        },
                    )
                })
                .collect()
        } else {
            BTreeMap::new()
        };
        let favorites = if selection.favorites {
            let mut favs: Vec<String> = self
                .launcher_usage()?
                .into_iter()
                .filter_map(|(id, usage)| usage.favorite.then_some(id))
                .collect();
            favs.sort();
            favs
        } else {
            Vec::new()
        };
        let doc = BackupDocument {
            version: BACKUP_VERSION,
            exported_at: crate::clipboard::current_time(),
            selection: *selection,
            documents,
            quicklink_metadata,
            launcher_preferences,
            favorites,
        };
        validate_backup(&doc)?;
        Ok(doc)
    }

    pub fn restore_backup(
        &self,
        doc: &BackupDocument,
        selection: &BackupSelection,
    ) -> Result<BackupSummary> {
        validate_backup(doc)?;
        ensure!(
            selection.any_selected(),
            "Select at least one category to restore"
        );
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let mut summary = BackupSummary::default();
        for item in &doc.documents {
            if !selection.includes_kind(item.entry.kind) {
                continue;
            }
            Self::upsert_entry(&tx, &item.entry)?;
            Self::apply_content_metadata(&tx, item, true)?;
            match item.entry.kind {
                EntryKind::Snippet => {
                    summary.snippets += 1;
                    if !item.metadata.snippet_keyword.is_empty() {
                        let deferred: bool = tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM deferred_snippet_keywords WHERE id=?1)",
                            [&item.entry.id],
                            |r| r.get(0),
                        )?;
                        if deferred {
                            summary.deferred_keywords += 1;
                        }
                    }
                }
                EntryKind::Quicklink => {
                    summary.quicklinks += 1;
                    if let Some(meta) = doc.quicklink_metadata.get(&item.entry.id) {
                        if meta.icon.is_none() && meta.application.is_none() {
                            tx.execute(
                                "DELETE FROM quicklink_metadata WHERE id=?1",
                                [&item.entry.id],
                            )?;
                        } else {
                            tx.execute(
                                "INSERT INTO quicklink_metadata(id,icon,application) VALUES(?1,?2,?3)
                                 ON CONFLICT(id) DO UPDATE SET icon=excluded.icon, application=excluded.application",
                                params![item.entry.id, meta.icon, meta.application],
                            )?;
                        }
                    }
                }
                EntryKind::Note => summary.notes += 1,
                _ => {}
            }
        }
        if selection.launcher_preferences {
            for (id, pref) in &doc.launcher_preferences {
                let alias = pref.alias.trim();
                let conflict: bool = !alias.is_empty()
                    && tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM launcher_preferences WHERE id != ?1 AND lower(alias) = lower(?2))",
                        params![id, alias],
                        |r| r.get(0),
                    )?;
                let effective_alias = if conflict { "" } else { alias };
                let previous: Option<String> = tx
                    .query_row(
                        "SELECT alias FROM launcher_preferences WHERE id=?1",
                        [id],
                        |r| r.get(0),
                    )
                    .optional()?;
                let changed = previous.as_deref().unwrap_or("") != effective_alias;
                tx.execute(
                    "INSERT INTO launcher_preferences(id, alias, hotkey, disabled) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(id) DO UPDATE SET alias=excluded.alias, hotkey=excluded.hotkey, disabled=excluded.disabled",
                    params![id, effective_alias, pref.hotkey, pref.disabled],
                )?;
                if changed {
                    tx.execute(
                        "INSERT INTO launcher_sync(id,dirty_alias) VALUES(?1,1)
                         ON CONFLICT(id) DO UPDATE SET dirty_alias=1,local_version=local_version+1",
                        [id],
                    )?;
                }
                summary.launcher_preferences += 1;
            }
        }
        if selection.favorites {
            let mut seen = std::collections::BTreeSet::new();
            for id in &doc.favorites {
                if !seen.insert(id) {
                    continue;
                }
                let previous: bool = tx
                    .query_row(
                        "SELECT favorite FROM launcher_usage WHERE id=?1",
                        [id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .unwrap_or(false);
                tx.execute(
                    "INSERT INTO launcher_usage (id, favorite) VALUES (?1, 1)
                     ON CONFLICT(id) DO UPDATE SET favorite=1",
                    [id],
                )?;
                if !previous {
                    tx.execute(
                        "INSERT INTO launcher_sync(id,dirty_favorite) VALUES(?1,1)
                         ON CONFLICT(id) DO UPDATE SET dirty_favorite=1,local_version=local_version+1",
                        [id],
                    )?;
                }
                summary.favorites += 1;
            }
        }
        tx.commit()?;
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClipboardItem, ClipboardSettings, ContentMetadata, Entry, LauncherPreference};

    fn snippet_doc(id: &str, title: &str, body: &str, keyword: &str, tags: &[&str]) -> ContentDocument {
        ContentDocument {
            entry: Entry {
                id: id.into(),
                kind: EntryKind::Snippet,
                title: title.into(),
                subtitle: "Copy snippet".into(),
                target: body.into(),
            },
            metadata: ContentMetadata {
                tags: tags.iter().map(|s| (*s).to_owned()).collect(),
                snippet_keyword: keyword.into(),
                ..Default::default()
            },
        }
    }

    #[test]
    fn selective_export_restore_round_trips_and_excludes_clipboard() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = Store::open(Path::new(":memory:"))?;
        source.upsert_content_document(&snippet_doc("s1", "Sig", "Best", ";sig", &["work"]))?;
        source.upsert_content_document(&ContentDocument {
            entry: Entry {
                id: "q1".into(),
                kind: EntryKind::Quicklink,
                title: "Docs".into(),
                subtitle: "Open Quicklink".into(),
                target: "https://example.com".into(),
            },
            metadata: ContentMetadata {
                tags: vec!["docs".into()],
                snippet_keyword: String::new(),
                ..Default::default()
            },
        })?;
        source.set_quicklink_metadata("q1", Some("link-16"), Some("Safari"))?;
        source.upsert_content_document(&ContentDocument {
            entry: Entry {
                id: "n1".into(),
                kind: EntryKind::Note,
                title: "Note".into(),
                subtitle: "Open Note".into(),
                target: "note body".into(),
            },
            metadata: ContentMetadata::default(),
        })?;
        source.set_launcher_preference(
            "q1",
            &LauncherPreference {
                alias: "doc".into(),
                hotkey: "cmd+shift+d".into(),
                ..Default::default()
            },
        )?;
        source.set_launcher_favorite("s1", true)?;
        source.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            ..Default::default()
        })?;
        source.capture_clipboard(
            &ClipboardItem {
                text: Some("secret-clipboard-token".into()),
                ..Default::default()
            },
            100,
        )?;

        let export_sel = BackupSelection {
            notes: false,
            ..Default::default()
        };
        let exported = source.export_backup(&export_sel)?;
        let file = dir.path().join("xcast-backup.json");
        write_backup_file(&exported, &file)?;

        let raw = std::fs::read_to_string(&file)?;
        assert!(!raw.contains("secret-clipboard-token"));

        let parsed = read_backup_file(&file)?;
        assert_eq!(parsed.documents.len(), 2);

        let target = Store::open(Path::new(":memory:"))?;
        let summary = target.restore_backup(&parsed, &BackupSelection::default())?;
        assert_eq!(summary.snippets, 1);
        assert_eq!(summary.quicklinks, 1);
        assert_eq!(summary.notes, 0);
        assert_eq!(summary.launcher_preferences, 1);
        assert_eq!(summary.favorites, 1);
        assert_eq!(summary.deferred_keywords, 0);

        let s1 = target.content_document("s1")?.unwrap();
        assert_eq!(s1.metadata.snippet_keyword, ";sig");
        assert_eq!(s1.metadata.tags, vec!["work".to_owned()]);
        assert_eq!(
            target.quicklink_metadata("q1")?,
            Some((Some("link-16".into()), Some("Safari".into())))
        );
        assert_eq!(
            target.launcher_preferences()?.get("q1").unwrap().alias,
            "doc"
        );
        assert!(target.launcher_usage()?.get("s1").unwrap().favorite);
        Ok(())
    }

    #[test]
    fn restore_defers_keyword_collisions_and_rejects_invalid_backup() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = Store::open(Path::new(":memory:"))?;
        source.upsert_content_document(&snippet_doc("s2", "Greeting", "Hi", ";hi", &[]))?;
        let backup = source.export_backup(&BackupSelection::default())?;

        let target = Store::open(Path::new(":memory:"))?;
        target.upsert_content_document(&snippet_doc("existing", "Other", "Yo", ";hi", &[]))?;
        let summary = target.restore_backup(&backup, &BackupSelection::default())?;
        assert_eq!(summary.snippets, 1);
        assert_eq!(summary.deferred_keywords, 1);
        assert_eq!(target.snippet_keyword("existing")?.as_deref(), Some(";hi"));
        assert!(target.snippet_keyword("s2")?.is_none());

        let unknown_field = dir.path().join("unknown.json");
        std::fs::write(
            &unknown_field,
            r#"{"version":1,"exported_at":0,"selection":{"snippets":true,"quicklinks":true,"notes":true,"launcher_preferences":true,"favorites":true},"extra":true}"#,
        )?;
        assert!(read_backup_file(&unknown_field).is_err());

        let bad_version = dir.path().join("v99.json");
        std::fs::write(
            &bad_version,
            r#"{"version":99,"exported_at":0,"selection":{"snippets":true,"quicklinks":true,"notes":true,"launcher_preferences":true,"favorites":true}}"#,
        )?;
        assert!(read_backup_file(&bad_version).is_err());

        let oversized = dir.path().join("huge.json");
        std::fs::write(&oversized, vec![b' '; MAX_BACKUP_BYTES + 1])?;
        assert!(read_backup_file(&oversized).is_err());
        Ok(())
    }

    #[test]
    fn scheduled_backup_honors_interval_excludes_secrets_and_prunes_retention() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(Path::new(":memory:"))?;
        store.upsert_content_document(&snippet_doc("s1", "Sig", "Best", ";sig", &["work"]))?;
        store.capture_clipboard(
            &ClipboardItem {
                text: Some("secret-clipboard-line".into()),
                ..Default::default()
            },
            100,
        )?;
        let backup_dir = dir.path().join("scheduled-backups");
        let cfg_path = dir.path().join("backup-schedule.json");
        BackupScheduleConfig {
            frequency: BackupScheduleFrequency::Daily,
            directory: backup_dir.display().to_string(),
            retention_count: 2,
            selection: BackupSelection::default(),
            last_run_at: None,
        }
        .save_to(&cfg_path)?;

        let first = run_scheduled_backup_if_due(&store, &cfg_path, 1_000, false)?.unwrap();
        assert!(first.exists());
        assert!(!std::fs::read_to_string(&first)?.contains("secret-clipboard-line"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&first)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Not due yet at +3600s.
        assert!(run_scheduled_backup_if_due(&store, &cfg_path, 4_600, false)?.is_none());

        // Due at +86400s, and after two more runs only 2 files remain.
        let second = run_scheduled_backup_if_due(&store, &cfg_path, 1_000 + 86_400, false)?.unwrap();
        let third = run_scheduled_backup_if_due(&store, &cfg_path, 1_000 + 2 * 86_400, false)?.unwrap();
        assert!(!first.exists());
        assert!(second.exists());
        assert!(third.exists());
        Ok(())
    }
}
