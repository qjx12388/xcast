use crate::Store;
use anyhow::{bail, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ClipboardSettings {
    pub enabled: bool,
    pub max_age_days: u32,
    pub max_count: u32,
    pub excluded_apps: Vec<String>,
}

impl Default for ClipboardSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            max_age_days: 30,
            max_count: 500,
            excluded_apps: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClipboardItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub captured_at: i64,
    pub text: Option<String>,
    pub html: Option<String>,
    pub file_path: Option<String>,
    #[serde(default)]
    pub file_paths: Vec<String>,
    #[serde(default)]
    pub png_base64: Option<String>,
    pub source_app: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}

impl ClipboardItem {
    pub fn content_hash(&self) -> String {
        // Length-delimited JSON distinguishes text, HTML and file representations.
        let payload = if self.file_paths.is_empty() && self.png_base64.is_none() {
            serde_json::to_vec(&(&self.text, &self.html, &self.file_path)).unwrap()
        } else {
            serde_json::to_vec(&(
                &self.text,
                &self.html,
                &self.file_path,
                &self.file_paths,
                &self.png_base64,
            ))
            .unwrap()
        };
        format!("{:x}", Sha256::digest(payload))
    }

    pub fn content(&self) -> serde_json::Value {
        let mut value = serde_json::json!({"text":self.text.as_deref().unwrap_or("")});
        if let Some(html) = &self.html {
            value["html"] = html.clone().into();
        }
        if let Some(file) = &self.file_path {
            value["file"] = file.clone().into();
        }
        if !self.file_paths.is_empty() {
            value["files"] = self.file_paths.clone().into();
        }
        if let Some(png) = &self.png_base64 {
            value["pngBase64"] = png.clone().into();
        }
        value
    }
}

impl Store {
    pub(crate) fn init_clipboard(&self) -> Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS clipboard_settings (
                id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS clipboard_history (
                id TEXT PRIMARY KEY, captured_at INTEGER NOT NULL,
                text TEXT, html TEXT, file_path TEXT, source_app TEXT,
                pinned INTEGER NOT NULL DEFAULT 0, content_hash TEXT NOT NULL UNIQUE
             );",
        )?;
        let has_payload = self
            .db
            .prepare("PRAGMA table_info(clipboard_history)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .any(|name| name == "payload");
        if !has_payload {
            if let Err(error) = self
                .db
                .execute("ALTER TABLE clipboard_history ADD COLUMN payload TEXT", [])
            {
                let migrated = self
                    .db
                    .prepare("PRAGMA table_info(clipboard_history)")?
                    .query_map([], |row| row.get::<_, String>(1))?
                    .any(|name| name.as_deref() == Ok("payload"));
                if !migrated {
                    return Err(error.into());
                }
            }
        }
        Ok(())
    }

    pub fn clipboard_settings(&self) -> Result<ClipboardSettings> {
        let value: Option<String> = self
            .db
            .query_row("SELECT value FROM clipboard_settings WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(match value {
            Some(value) => serde_json::from_str(&value)?,
            None => ClipboardSettings::default(),
        })
    }

    pub fn set_clipboard_settings(&self, settings: &ClipboardSettings) -> Result<()> {
        if !(1..=365).contains(&settings.max_age_days)
            || !(1..=10_000).contains(&settings.max_count)
        {
            bail!("clipboard retention must be 1–365 days and 1–10000 items");
        }
        if settings.excluded_apps.len() > 1000
            || settings
                .excluded_apps
                .iter()
                .any(|app| app.is_empty() || app.len() > 255 || app.chars().any(char::is_control))
        {
            bail!("invalid clipboard application exclusions");
        }
        self.db.execute(
            "INSERT INTO clipboard_settings VALUES(1, ?1) ON CONFLICT(id) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(settings)?]
        )?;
        self.prune_clipboard(current_time())
    }

    pub fn capture_clipboard(&self, item: &ClipboardItem, now: i64) -> Result<bool> {
        let length = item.text.as_ref().map_or(0, String::len)
            + item.html.as_ref().map_or(0, String::len)
            + item.file_path.as_ref().map_or(0, String::len)
            + item.file_paths.iter().map(String::len).sum::<usize>()
            + item.png_base64.as_ref().map_or(0, String::len);
        if length == 0 {
            return Ok(false);
        }
        if length > 1_048_576 {
            bail!("clipboard item exceeds 1 MiB");
        }
        let tx = self.db.unchecked_transaction()?;
        // Recheck inside the write transaction: disabling capture must stop in-flight records.
        let settings = self.clipboard_settings()?;
        if !settings.enabled
            || item
                .source_app
                .as_ref()
                .is_some_and(|app| settings.excluded_apps.contains(app))
        {
            return Ok(false);
        }
        let hash = item.content_hash();
        tx.execute(
            "INSERT INTO clipboard_history(id,captured_at,text,html,file_path,source_app,content_hash,payload)
             VALUES(?1,?2,?3,?4,?5,?6,?1,?7)
             ON CONFLICT(content_hash) DO UPDATE SET captured_at=excluded.captured_at,source_app=excluded.source_app,
                 rowid=(SELECT coalesce(max(rowid),0)+1 FROM clipboard_history)",
            params![hash, now, item.text, item.html, item.file_path, item.source_app, serde_json::to_string(&(item.file_paths.clone(), &item.png_base64))?]
        )?;
        self.prune_clipboard(now)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn prune_clipboard(&self, now: i64) -> Result<()> {
        let settings = self.clipboard_settings()?;
        self.db.execute(
            "DELETE FROM clipboard_history WHERE pinned=0 AND captured_at < ?1",
            [now - i64::from(settings.max_age_days) * 86400],
        )?;
        self.db.execute(
            "DELETE FROM clipboard_history WHERE pinned=0 AND id IN
             (SELECT id FROM clipboard_history WHERE pinned=0 ORDER BY captured_at DESC,rowid DESC LIMIT -1 OFFSET ?1)",
            [settings.max_count]
        )?;
        Ok(())
    }

    pub fn clipboard_history(&self, query: &str, limit: usize) -> Result<Vec<ClipboardItem>> {
        self.prune_clipboard(current_time())?;
        let mut stmt = self.db.prepare(
            "SELECT id,captured_at,text,html,file_path,source_app,pinned,payload FROM clipboard_history
             WHERE instr(lower(coalesce(text,'') || ' ' || coalesce(file_path,'') || ' ' || coalesce(source_app,'') || ' ' || coalesce(json_extract(payload,'$[0]'),'')),lower(?1))>0
             ORDER BY pinned DESC,captured_at DESC,rowid DESC LIMIT ?2"
        )?;
        let rows = stmt.query_map(params![query, limit.min(10_000) as i64], clipboard_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// SDK order is chronological, independently of the UI's pinned-first ordering.
    pub fn clipboard_previous(
        &self,
        offset: usize,
        current: &ClipboardItem,
    ) -> Result<Option<ClipboardItem>> {
        if offset == 0 || offset > 10_000 {
            bail!("history offset must be 1–10000");
        }
        self.prune_clipboard(current_time())?;
        Ok(self
            .db
            .query_row(
                "SELECT id,captured_at,text,html,file_path,source_app,pinned,payload FROM clipboard_history
             WHERE content_hash != ?1 ORDER BY captured_at DESC,rowid DESC LIMIT 1 OFFSET ?2",
                params![current.content_hash(), (offset - 1) as i64],
                clipboard_row,
            )
            .optional()?)
    }

    pub fn pin_clipboard(&self, id: &str, pinned: bool) -> Result<()> {
        self.db.execute(
            "UPDATE clipboard_history SET pinned=?2 WHERE id=?1",
            params![id, pinned],
        )?;
        self.prune_clipboard(current_time())
    }

    pub fn delete_clipboard(&self, id: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM clipboard_history WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn clear_clipboard_history(&self) -> Result<()> {
        self.db.execute("DELETE FROM clipboard_history", [])?;
        Ok(())
    }
}

fn clipboard_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ClipboardItem> {
    let payload: Option<String> = r.get(7)?;
    let (file_paths, png_base64) = payload
        .map(|value| {
            serde_json::from_str(&value).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    7,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })
        })
        .transpose()?
        .unwrap_or_default();
    Ok(ClipboardItem {
        id: r.get(0)?,
        captured_at: r.get(1)?,
        text: r.get(2)?,
        html: r.get(3)?,
        file_path: r.get(4)?,
        file_paths,
        png_base64,
        source_app: r.get(5)?,
        pinned: r.get(6)?,
    })
}

pub fn current_time() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(text: &str) -> ClipboardItem {
        ClipboardItem {
            text: Some(text.into()),
            ..Default::default()
        }
    }

    #[test]
    fn capture_is_opt_in_deduplicated_and_never_synced() -> Result<()> {
        let store = Store::open(Path::new(":memory:"))?;
        assert!(!store.capture_clipboard(&item("secret"), current_time())?);
        store.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            ..Default::default()
        })?;
        store.capture_clipboard(&item("one"), current_time())?;
        store.capture_clipboard(&item("one"), current_time() + 1)?;
        assert_eq!(store.clipboard_history("", 100)?.len(), 1);
        assert!(store.clipboard_history("absent", 100)?.is_empty());
        assert_eq!(
            store
                .db
                .query_row("SELECT count(*) FROM sync_items", [], |r| r
                    .get::<_, i64>(0))?,
            0
        );
        assert!(store
            .capture_clipboard(&item(&"a".repeat(1_048_577)), current_time())
            .is_err());
        Ok(())
    }

    #[test]
    fn retention_pins_clear_and_offsets() -> Result<()> {
        let store = Store::open(Path::new(":memory:"))?;
        store.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            max_count: 2,
            max_age_days: 1,
            ..Default::default()
        })?;
        let now = current_time();
        for (i, text) in ["pin", "one", "two", "three"].iter().enumerate() {
            store.capture_clipboard(&item(text), now + i as i64)?;
            if i == 0 {
                store.pin_clipboard(&item(text).content_hash(), true)?;
            }
        }
        let history = store.clipboard_history("", 100)?;
        assert_eq!(history.len(), 3);
        assert!(history[0].pinned);
        assert_eq!(
            store
                .clipboard_previous(1, &item("three"))?
                .unwrap()
                .text
                .as_deref(),
            Some("two")
        );
        assert_eq!(
            store
                .clipboard_previous(1, &item("not-captured-yet"))?
                .unwrap()
                .text
                .as_deref(),
            Some("three")
        );
        store.prune_clipboard(now + 86410)?;
        assert_eq!(store.clipboard_history("", 100)?.len(), 1);
        store.delete_clipboard(&history[0].id)?;
        assert!(store.clipboard_history("", 100)?.is_empty());
        store.capture_clipboard(&item("new"), now)?;
        store.clear_clipboard_history()?;
        assert!(store.clipboard_history("", 100)?.is_empty());
        Ok(())
    }

    #[test]
    fn recopy_reorders_within_a_second_and_preserves_pin() -> Result<()> {
        let store = Store::open(Path::new(":memory:"))?;
        store.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            ..Default::default()
        })?;
        let now = current_time();
        store.capture_clipboard(&item("first"), now)?;
        store.pin_clipboard(&item("first").content_hash(), true)?;
        store.capture_clipboard(&item("second"), now)?;
        store.capture_clipboard(&item("first"), now)?;
        assert_eq!(
            store
                .clipboard_previous(1, &item("not captured"))?
                .unwrap()
                .text
                .as_deref(),
            Some("first")
        );
        assert!(store.clipboard_history("first", 10)?[0].pinned);
        store.set_clipboard_settings(&ClipboardSettings::default())?;
        assert!(!store.capture_clipboard(&item("paused"), now)?);
        Ok(())
    }

    #[test]
    fn image_files_and_exclusions_round_trip() -> Result<()> {
        let store = Store::open(Path::new(":memory:"))?;
        store.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            excluded_apps: vec!["private.app".into()],
            ..Default::default()
        })?;
        let mut entry = ClipboardItem {
            file_paths: vec!["/tmp/one".into(), "/tmp/two".into()],
            png_base64: Some("iVBORw0KGgo=".into()),
            source_app: Some("private.app".into()),
            ..Default::default()
        };
        assert!(!store.capture_clipboard(&entry, current_time())?);
        entry.source_app = Some("public.app".into());
        assert!(store.capture_clipboard(&entry, current_time())?);
        let restored = store.clipboard_history("two", 10)?.pop().unwrap();
        assert_eq!(restored.file_paths, entry.file_paths);
        assert_eq!(restored.png_base64, entry.png_base64);
        assert_eq!(restored.content_hash(), entry.content_hash());
        Ok(())
    }

    #[test]
    fn legacy_history_migrates_without_losing_pins() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("old.sqlite");
        let db = rusqlite::Connection::open(&path)?;
        db.execute_batch("CREATE TABLE clipboard_history (id TEXT PRIMARY KEY, captured_at INTEGER NOT NULL, text TEXT, html TEXT, file_path TEXT, source_app TEXT, pinned INTEGER NOT NULL DEFAULT 0, content_hash TEXT NOT NULL UNIQUE);")?;
        db.execute(
            "INSERT INTO clipboard_history VALUES (?1,?2,?3,NULL,NULL,NULL,1,?1)",
            params![item("old").content_hash(), current_time(), "old"],
        )?;
        drop(db);
        let store = Store::open(&path)?;
        let old = store.clipboard_history("old", 1)?.pop().unwrap();
        assert!(old.pinned);
        assert_eq!(old.content_hash(), item("old").content_hash());
        assert!(old.file_paths.is_empty() && old.png_base64.is_none());
        Ok(())
    }
    use std::path::Path;
}
