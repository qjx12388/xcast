use crate::Store;
use anyhow::{bail, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ClipboardFilter {
    #[default]
    All,
    Text,
    Images,
    Links,
    Files,
    Pinned,
}

impl ClipboardFilter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Text,
        Self::Images,
        Self::Links,
        Self::Files,
        Self::Pinned,
    ];
}

#[allow(dead_code)] // Re-exported from xcast-core in Phase 3 integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTransform {
    Uppercase,
    Lowercase,
    TitleCase,
    Trim,
    PrettyJson,
}

#[allow(dead_code)] // Re-exported from xcast-core in Phase 3 integration.
pub fn transform_clipboard_text(text: &str, kind: TextTransform) -> Result<String> {
    match kind {
        TextTransform::Uppercase => Ok(text.to_uppercase()),
        TextTransform::Lowercase => Ok(text.to_lowercase()),
        TextTransform::TitleCase => {
            let mut out = String::with_capacity(text.len());
            let mut new_word = true;
            for ch in text.chars() {
                if ch.is_alphanumeric() {
                    if new_word {
                        for upper in ch.to_uppercase() {
                            out.push(upper);
                        }
                        new_word = false;
                    } else {
                        for lower in ch.to_lowercase() {
                            out.push(lower);
                        }
                    }
                } else {
                    out.push(ch);
                    if !matches!(ch, '\'' | '\u{2019}') || new_word {
                        new_word = true;
                    }
                }
            }
            Ok(out)
        }
        TextTransform::Trim => Ok(text.trim().to_owned()),
        TextTransform::PrettyJson => {
            let value: serde_json::Value = serde_json::from_str(text.trim())
                .map_err(|err| anyhow::anyhow!("clipboard text is not valid JSON: {err}"))?;
            Ok(serde_json::to_string_pretty(&value)?)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardItemKind {
    #[default]
    Text,
    Html,
    Link,
    Image,
    File,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardListItem {
    pub id: String,
    pub kind: ClipboardItemKind,
    #[serde(default)]
    pub title: Option<String>,
    pub preview_text: String,
    pub char_count: usize,
    pub line_count: usize,
    pub has_plain_text: bool,
    pub has_html: bool,
    pub has_image: bool,
    pub is_link: bool,
    #[serde(default)]
    pub image_path: Option<String>,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub file_paths: Vec<String>,
    #[serde(default)]
    pub source_app: Option<String>,
    #[serde(default)]
    pub captured_at: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub has_ocr: bool,
    #[serde(default)]
    pub ocr_text_preview: Option<String>,
}

impl ClipboardListItem {
    pub fn is_image(&self) -> bool {
        self.has_image
    }

    pub fn is_file(&self) -> bool {
        self.file_path.is_some() || !self.file_paths.is_empty()
    }

    pub fn is_link(&self) -> bool {
        self.is_link
    }

    pub fn is_text(&self) -> bool {
        !self.is_file() && !self.is_image() && (self.has_plain_text || self.has_html)
    }

    pub fn can_copy_plain_text(&self) -> bool {
        self.has_plain_text || self.is_file()
    }

    pub fn matches_filter(&self, filter: ClipboardFilter) -> bool {
        match filter {
            ClipboardFilter::All => true,
            ClipboardFilter::Text => self.is_text(),
            ClipboardFilter::Images => self.is_image(),
            ClipboardFilter::Links => self.is_link(),
            ClipboardFilter::Files => self.is_file(),
            ClipboardFilter::Pinned => self.pinned,
        }
    }

    pub fn display_title(&self) -> Option<&str> {
        self.title.as_deref().map(str::trim).filter(|t| !t.is_empty())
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
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub ocr_text: Option<String>,
    #[serde(default)]
    pub image_path: Option<String>,
}

fn is_link_text(text: Option<&str>) -> bool {
    let Some(trimmed) = text.map(str::trim) else {
        return false;
    };
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("https://") && trimmed.len() > 8)
        || (lower.starts_with("http://") && trimmed.len() > 7)
        || (lower.starts_with("mailto:") && trimmed[7..].contains('@'))
}

impl ClipboardItem {
    pub fn is_image(&self) -> bool {
        self.png_base64.as_deref().is_some_and(|s| !s.is_empty())
            || self.image_path.as_deref().is_some_and(|s| !s.is_empty())
    }

    pub fn is_file(&self) -> bool {
        self.file_path.is_some() || !self.file_paths.is_empty()
    }

    pub fn is_link(&self) -> bool {
        is_link_text(self.text.as_deref())
    }

    pub fn is_text(&self) -> bool {
        !self.is_file()
            && !self.is_image()
            && (self.text.as_deref().is_some_and(|t| !t.is_empty())
                || self.html.as_deref().is_some_and(|h| !h.is_empty()))
    }

    pub fn matches_filter(&self, filter: ClipboardFilter) -> bool {
        match filter {
            ClipboardFilter::All => true,
            ClipboardFilter::Text => self.is_text(),
            ClipboardFilter::Images => self.is_image(),
            ClipboardFilter::Links => self.is_link(),
            ClipboardFilter::Files => self.is_file(),
            ClipboardFilter::Pinned => self.pinned,
        }
    }

    pub fn display_title(&self) -> Option<&str> {
        self.title.as_deref().map(str::trim).filter(|t| !t.is_empty())
    }
}

impl ClipboardItem {
    pub fn content_hash(&self) -> String {
        struct HashWriter(Sha256);
        impl std::io::Write for HashWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.update(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        // Length-delimited JSON distinguishes text, HTML, file, and image representations.
        let mut hasher = HashWriter(Sha256::new());
        let res = if self.file_paths.is_empty()
            && self.png_base64.is_none()
            && self.image_path.is_none()
        {
            serde_json::to_writer(&mut hasher, &(&self.text, &self.html, &self.file_path))
        } else if self.image_path.is_none() {
            serde_json::to_writer(
                &mut hasher,
                &(
                    &self.text,
                    &self.html,
                    &self.file_path,
                    &self.file_paths,
                    &self.png_base64,
                ),
            )
        } else {
            serde_json::to_writer(
                &mut hasher,
                &(
                    &self.text,
                    &self.html,
                    &self.file_path,
                    &self.file_paths,
                    &self.png_base64,
                    &self.image_path,
                ),
            )
        };
        res.unwrap();
        format!("{:x}", hasher.0.finalize())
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
    fn ensure_clipboard_column(&self, column: &str, alter_sql: &str) -> Result<()> {
        let has_column = self
            .db
            .prepare("PRAGMA table_info(clipboard_history)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .any(|name| name.as_deref() == Ok(column));
        if !has_column {
            if let Err(error) = self.db.execute(alter_sql, []) {
                let migrated = self
                    .db
                    .prepare("PRAGMA table_info(clipboard_history)")?
                    .query_map([], |row| row.get::<_, String>(1))?
                    .any(|name| name.as_deref() == Ok(column));
                if !migrated {
                    return Err(error.into());
                }
            }
        }
        Ok(())
    }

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
        self.ensure_clipboard_column(
            "payload",
            "ALTER TABLE clipboard_history ADD COLUMN payload TEXT",
        )?;
        self.ensure_clipboard_column(
            "title",
            "ALTER TABLE clipboard_history ADD COLUMN title TEXT",
        )?;
        self.ensure_clipboard_column(
            "ocr_text",
            "ALTER TABLE clipboard_history ADD COLUMN ocr_text TEXT",
        )?;
        self.ensure_clipboard_column(
            "image_path",
            "ALTER TABLE clipboard_history ADD COLUMN image_path TEXT",
        )?;
        self.ensure_clipboard_column(
            "text_char_count",
            "ALTER TABLE clipboard_history ADD COLUMN text_char_count INTEGER",
        )?;
        self.ensure_clipboard_column(
            "text_line_count",
            "ALTER TABLE clipboard_history ADD COLUMN text_line_count INTEGER",
        )?;
        self.db.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_clipboard_history_pinned_captured
                ON clipboard_history(pinned, captured_at);
             CREATE INDEX IF NOT EXISTS idx_clipboard_history_captured_at
                ON clipboard_history(captured_at);
             CREATE INDEX IF NOT EXISTS idx_clipboard_history_image_path
                ON clipboard_history(image_path) WHERE image_path IS NOT NULL;
             CREATE INDEX IF NOT EXISTS idx_clipboard_history_image_order
                ON clipboard_history(pinned, captured_at) WHERE image_path IS NOT NULL;
             UPDATE clipboard_history
             SET text_char_count = CASE WHEN text IS NULL THEN 0 ELSE length(text) END,
                 text_line_count = CASE
                     WHEN text IS NULL OR text = '' THEN 0
                     ELSE length(text) - length(replace(text, char(10), ''))
                          + CASE WHEN substr(text, -1) = char(10) THEN 0 ELSE 1 END
                 END
             WHERE text_char_count IS NULL OR text_line_count IS NULL;",
        )?;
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
        self.insert_clipboard_item(item, now, true)
    }

    pub fn capture_clipboard_once(&self, item: &ClipboardItem, now: i64) -> Result<bool> {
        self.insert_clipboard_item(item, now, false)
    }

    fn insert_clipboard_item(
        &self,
        item: &ClipboardItem,
        now: i64,
        require_enabled: bool,
    ) -> Result<bool> {
        let length = item.text.as_ref().map_or(0, String::len)
            + item.html.as_ref().map_or(0, String::len)
            + item.file_path.as_ref().map_or(0, String::len)
            + item.file_paths.iter().map(String::len).sum::<usize>()
            + item.png_base64.as_ref().map_or(0, String::len)
            + item.image_path.as_ref().map_or(0, String::len);
        if length == 0 {
            return Ok(false);
        }
        if length > 1_048_576 {
            bail!("clipboard item exceeds 1 MiB");
        }
        let tx = self.db.unchecked_transaction()?;
        // Recheck inside the write transaction: disabling capture must stop in-flight records.
        let settings = self.clipboard_settings()?;
        if (require_enabled && !settings.enabled)
            || item
                .source_app
                .as_ref()
                .is_some_and(|app| settings.excluded_apps.contains(app))
        {
            return Ok(false);
        }
        let hash = item.content_hash();
        let (char_count, line_count) = text_counts(item.text.as_deref());
        tx.execute(
            "INSERT INTO clipboard_history(id,captured_at,text,html,file_path,source_app,content_hash,payload,ocr_text,image_path,text_char_count,text_line_count)
             VALUES(?1,?2,?3,?4,?5,?6,?1,?7,?8,?9,?10,?11)
             ON CONFLICT(content_hash) DO UPDATE SET captured_at=excluded.captured_at,source_app=excluded.source_app,
                 image_path=COALESCE(excluded.image_path, clipboard_history.image_path),
                 ocr_text=COALESCE(excluded.ocr_text, clipboard_history.ocr_text),
                 text_char_count=excluded.text_char_count,
                 text_line_count=excluded.text_line_count,
                 rowid=(SELECT coalesce(max(rowid),0)+1 FROM clipboard_history)",
            params![
                hash,
                now,
                item.text,
                item.html,
                item.file_path,
                item.source_app,
                serde_json::to_string(&(item.file_paths.clone(), &item.png_base64))?,
                item.ocr_text,
                item.image_path,
                char_count,
                line_count
            ],
        )?;
        self.prune_clipboard(now)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn set_clipboard_ocr_text(&self, id: &str, ocr_text: &str) -> Result<()> {
        if ocr_text.len() > 1_048_576 {
            bail!("clipboard OCR text exceeds 1 MiB");
        }
        let normalized = ocr_text.trim();
        let value = (!normalized.is_empty()).then_some(normalized);
        self.db.execute(
            "UPDATE clipboard_history SET ocr_text = ?2 WHERE id = ?1",
            params![id, value],
        )?;
        Ok(())
    }

    pub fn referenced_clipboard_image_paths(&self) -> Result<HashSet<String>> {
        let mut stmt = self.db.prepare(
            "SELECT image_path FROM clipboard_history WHERE image_path IS NOT NULL AND image_path != ''",
        )?;
        let paths = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        Ok(paths)
    }

    pub fn prune_clipboard(&self, now: i64) -> Result<()> {
        self.prune_clipboard_count(now)?;
        Ok(())
    }

    pub fn prune_clipboard_count(&self, now: i64) -> Result<usize> {
        let settings = self.clipboard_settings()?;
        let cutoff = now - i64::from(settings.max_age_days) * 86400;
        let has_expired: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM clipboard_history WHERE pinned=0 AND captured_at < ?1)",
            [cutoff],
            |r| r.get(0),
        )?;
        let expired = if has_expired {
            self.db.execute(
                "DELETE FROM clipboard_history WHERE pinned=0 AND captured_at < ?1",
                [cutoff],
            )?
        } else {
            0
        };
        let has_overflow: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM clipboard_history WHERE pinned=0 LIMIT 1 OFFSET ?1)",
            [settings.max_count],
            |r| r.get(0),
        )?;
        let overflow = if has_overflow {
            self.db.execute(
                "DELETE FROM clipboard_history WHERE pinned=0 AND id IN
                 (SELECT id FROM clipboard_history WHERE pinned=0 ORDER BY captured_at DESC,rowid DESC LIMIT -1 OFFSET ?1)",
                [settings.max_count],
            )?
        } else {
            0
        };
        Ok(expired + overflow)
    }

    pub fn clipboard_history(&self, query: &str, limit: usize) -> Result<Vec<ClipboardItem>> {
        self.clipboard_history_filtered(query, ClipboardFilter::All, limit)
    }

    pub fn clipboard_history_filtered(
        &self,
        query: &str,
        filter: ClipboardFilter,
        limit: usize,
    ) -> Result<Vec<ClipboardItem>> {
        let limit = limit.min(10_000);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let has_query = !query.trim().is_empty();
        let sql = build_clipboard_select_sql(
            "SELECT id,captured_at,text,html,file_path,source_app,pinned,payload,title,ocr_text,image_path FROM clipboard_history",
            filter,
            has_query,
        );
        let mut stmt = self.db.prepare_cached(&sql)?;
        let rows = if has_query {
            let query_lower = query.to_lowercase();
            stmt.query_map(params![query_lower, limit as i64], clipboard_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            stmt.query_map(params![limit as i64], clipboard_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        if filter == ClipboardFilter::Links {
            Ok(rows
                .into_iter()
                .filter(|item| item.is_link())
                .collect())
        } else {
            Ok(rows)
        }
    }

    pub fn clipboard_history_summaries_filtered(
        &self,
        query: &str,
        filter: ClipboardFilter,
        limit: usize,
    ) -> Result<Vec<ClipboardListItem>> {
        let limit = limit.min(10_000);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let has_query = !query.trim().is_empty();
        let sql = build_clipboard_select_sql(CLIPBOARD_SUMMARY_SELECT_PREFIX, filter, has_query);
        let mut stmt = self.db.prepare_cached(&sql)?;
        let rows = if has_query {
            let query_lower = query.to_lowercase();
            stmt.query_map(params![query_lower, limit as i64], clipboard_summary_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            stmt.query_map(params![limit as i64], clipboard_summary_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        if filter == ClipboardFilter::Links {
            Ok(rows.into_iter().filter(|item| item.is_link()).collect())
        } else {
            Ok(rows)
        }
    }

    pub fn clipboard_item_by_id(&self, id: &str) -> Result<Option<ClipboardItem>> {
        Ok(self
            .db
            .query_row(
                "SELECT id,captured_at,text,html,file_path,source_app,pinned,payload,title,ocr_text,image_path
                 FROM clipboard_history WHERE id = ?1",
                [id],
                clipboard_row,
            )
            .optional()?)
    }

    pub fn clipboard_ocr_candidates(&self, limit: usize) -> Result<Vec<ClipboardItem>> {
        let limit = limit.min(10_000);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.db.prepare(
            "SELECT id,captured_at,text,html,file_path,source_app,pinned,payload,title,ocr_text,image_path
             FROM clipboard_history
             WHERE image_path IS NOT NULL AND image_path != '' AND trim(coalesce(ocr_text, '')) = ''
             ORDER BY pinned DESC, captured_at DESC, rowid DESC
             LIMIT ?1",
        )?;
        let items = stmt
            .query_map([limit as i64], clipboard_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(items)
    }

    pub fn clipboard_item_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self.db.prepare("SELECT id FROM clipboard_history")?;
        let ids = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    pub fn update_clipboard_item(
        &self,
        id: &str,
        title: Option<&str>,
        text: Option<&str>,
    ) -> Result<Option<ClipboardItem>> {
        let mut stmt = self.db.prepare(
            "SELECT id,captured_at,text,html,file_path,source_app,pinned,payload,title,ocr_text,image_path
             FROM clipboard_history WHERE id = ?1",
        )?;
        let Some(mut item) = stmt
            .query_map(params![id], clipboard_row)?
            .next()
            .transpose()?
        else {
            return Ok(None);
        };
        drop(stmt);
        let next_title = title
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        if next_title.as_ref().is_some_and(|t| t.len() > 512) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "clipboard item title exceeds 512 bytes",
            )
            .into());
        }
        if let Some(new_text) = text {
            if new_text.len() > 1_048_576 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "clipboard item text exceeds 1 MiB",
                )
                .into());
            }
            let normalized = (!new_text.is_empty()).then(|| new_text.to_owned());
            if normalized.is_none()
                && !item.is_file()
                && !item.is_image()
                && item.html.is_none()
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "clipboard text item cannot be empty",
                )
                .into());
            }
            if normalized != item.text {
                item.html = None;
                item.text = normalized;
            }
        }
        item.title = next_title;
        let next_hash = item.content_hash();
        let (char_count, line_count) = text_counts(item.text.as_deref());
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM clipboard_history WHERE content_hash = ?1 AND id != ?2",
            params![next_hash, item.id],
        )?;
        tx.execute(
            "UPDATE clipboard_history SET text = ?2, html = ?3, title = ?4, content_hash = ?5, text_char_count = ?6, text_line_count = ?7 WHERE id = ?1",
            params![item.id, item.text, item.html, item.title, next_hash, char_count, line_count],
        )?;
        tx.commit()?;
        Ok(Some(item))
    }

    pub fn delete_unpinned_clipboard_history(&self) -> Result<usize> {
        Ok(self
            .db
            .execute("DELETE FROM clipboard_history WHERE pinned = 0", [])?)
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
                "SELECT id,captured_at,text,html,file_path,source_app,pinned,payload,title,ocr_text,image_path FROM clipboard_history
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

const CLIPBOARD_PREVIEW_MAX_CHARS: usize = 200;

const SQL_IS_IMAGE_PREDICATE: &str = "(
    (image_path IS NOT NULL AND image_path != '')
    OR (
        payload IS NOT NULL
        AND payload != '[[],null]'
        AND payload != '[[],\"\"]'
        AND (
            (substr(payload, 1, 5) = '[[],\"' AND substr(payload, 1, 6) != '[[],\"\"')
            OR coalesce(json_extract(payload, '$[1]'), '') != ''
        )
    )
)";

const SQL_IS_FILE_PREDICATE: &str = "(
    file_path IS NOT NULL
    OR (
        payload IS NOT NULL
        AND substr(payload, 1, 4) != '[[],'
        AND coalesce(json_array_length(payload, '$[0]'), 0) > 0
    )
)";

const SQL_IS_TEXT_PREDICATE: &str = "(
    file_path IS NULL
    AND (image_path IS NULL OR image_path = '')
    AND (
        payload IS NULL
        OR payload = '[[],null]'
        OR payload = '[[],\"\"]'
        OR (
            substr(payload, 1, 5) != '[[],\"'
            AND coalesce(json_array_length(payload, '$[0]'), 0) = 0
            AND coalesce(json_extract(payload, '$[1]'), '') = ''
        )
    )
    AND ((text IS NOT NULL AND text != '') OR (html IS NOT NULL AND html != ''))
)";

const SQL_IS_LINK_PREDICATE: &str = "(
    text IS NOT NULL
    AND (
        lower(substr(text, 1, 8)) = 'https://'
        OR lower(substr(text, 1, 7)) IN ('http://', 'mailto:')
        OR (
            instr(' ' || char(9, 10, 11, 12, 13), substr(text, 1, 1)) > 0
            AND instr('hHmM', substr(ltrim(substr(text, 1, 128), ' ' || char(9, 10, 11, 12, 13)), 1, 1)) > 0
            AND (
                lower(substr(ltrim(text, ' ' || char(9, 10, 11, 12, 13)), 1, 8)) = 'https://'
                OR lower(substr(ltrim(text, ' ' || char(9, 10, 11, 12, 13)), 1, 7)) IN ('http://', 'mailto:')
            )
        )
    )
    AND (
        (lower(substr(ltrim(text, ' ' || char(9, 10, 11, 12, 13)), 1, 8)) = 'https://' AND length(trim(text, ' ' || char(9, 10, 11, 12, 13))) > 8)
        OR (lower(substr(ltrim(text, ' ' || char(9, 10, 11, 12, 13)), 1, 7)) = 'http://' AND length(trim(text, ' ' || char(9, 10, 11, 12, 13))) > 7)
        OR (lower(substr(ltrim(text, ' ' || char(9, 10, 11, 12, 13)), 1, 7)) = 'mailto:' AND instr(substr(trim(text, ' ' || char(9, 10, 11, 12, 13)), 8), '@') > 0)
    )
    AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), ' ') = 0
    AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(9)) = 0
    AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(10)) = 0
    AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(11)) = 0
    AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(12)) = 0
    AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(13)) = 0
)";

const SQL_SEARCH_PREDICATE: &str = "(
    (title IS NOT NULL AND instr(lower(title), ?1) > 0)
    OR (text IS NOT NULL AND instr(lower(text), ?1) > 0)
    OR (file_path IS NOT NULL AND instr(lower(file_path), ?1) > 0)
    OR (source_app IS NOT NULL AND instr(lower(source_app), ?1) > 0)
    OR (payload IS NOT NULL AND substr(payload, 1, 4) != '[[],' AND instr(lower(coalesce(json_extract(payload, '$[0]'), '')), ?1) > 0)
    OR (ocr_text IS NOT NULL AND instr(lower(ocr_text), ?1) > 0)
)";

const CLIPBOARD_SUMMARY_SELECT_PREFIX: &str = "SELECT
    id,
    captured_at,
    substr(text, 1, 200),
    COALESCE(text_char_count, CASE WHEN text IS NULL THEN 0 ELSE length(text) END),
    COALESCE(text_line_count, CASE
        WHEN text IS NULL OR text = '' THEN 0
        ELSE length(text) - length(replace(text, char(10), ''))
             + CASE WHEN substr(text, -1) = char(10) THEN 0 ELSE 1 END
    END),
    CASE
        WHEN text_char_count IS NOT NULL THEN CASE WHEN text_char_count > 0 THEN 1 ELSE 0 END
        WHEN text IS NOT NULL AND text != '' THEN 1
        ELSE 0
    END,
    CASE WHEN html IS NOT NULL AND html != '' THEN 1 ELSE 0 END,
    file_path,
    source_app,
    pinned,
    CASE
        WHEN payload IS NOT NULL AND substr(payload, 1, 4) != '[[],' THEN json_extract(payload, '$[0]')
        ELSE NULL
    END,
    CASE
        WHEN image_path IS NOT NULL AND image_path != '' THEN 1
        WHEN payload IS NULL THEN 0
        ELSE CASE substr(payload, 1, 6)
            WHEN '[[],nu' THEN 0
            WHEN '[[],\"\"' THEN 0
            ELSE CASE
                WHEN substr(payload, 1, 5) = '[[],\"' THEN 1
                WHEN coalesce(json_extract(payload, '$[1]'), '') != '' THEN 1
                ELSE 0
            END
        END
    END,
    title,
    CASE
        WHEN ocr_text IS NOT NULL THEN substr(ltrim(ocr_text, ' ' || char(9, 10, 13)), 1, 200)
        ELSE NULL
    END,
    image_path,
    CASE
        WHEN text_char_count IS NOT NULL AND text_char_count <= 200 THEN -1
        WHEN text IS NULL OR text = '' THEN 0
        WHEN instr('hHmM ' || char(9, 10, 11, 12, 13), substr(text, 1, 1)) = 0 THEN 0
        WHEN instr('hHmM', substr(ltrim(substr(text, 1, 128), ' ' || char(9, 10, 11, 12, 13)), 1, 1)) = 0 THEN 0
        WHEN length(ltrim(substr(text, 1, 128), ' ' || char(9, 10, 11, 12, 13))) >= 8
             AND lower(substr(ltrim(substr(text, 1, 128), ' ' || char(9, 10, 11, 12, 13)), 1, 8)) != 'https://'
             AND lower(substr(ltrim(substr(text, 1, 128), ' ' || char(9, 10, 11, 12, 13)), 1, 7)) NOT IN ('http://', 'mailto:') THEN 0
        WHEN (
            (lower(substr(ltrim(text, ' ' || char(9, 10, 11, 12, 13)), 1, 8)) = 'https://'
                AND length(trim(text, ' ' || char(9, 10, 11, 12, 13))) > 8)
            OR (lower(substr(ltrim(text, ' ' || char(9, 10, 11, 12, 13)), 1, 7)) = 'http://'
                AND length(trim(text, ' ' || char(9, 10, 11, 12, 13))) > 7)
            OR (lower(substr(ltrim(text, ' ' || char(9, 10, 11, 12, 13)), 1, 7)) = 'mailto:'
                AND instr(substr(trim(text, ' ' || char(9, 10, 11, 12, 13)), 8), '@') > 0)
        )
        AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), ' ') = 0
        AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(9)) = 0
        AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(10)) = 0
        AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(11)) = 0
        AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(12)) = 0
        AND instr(trim(text, ' ' || char(9, 10, 11, 12, 13)), char(13)) = 0
        THEN 1
        ELSE 0
    END
FROM clipboard_history";

fn filter_sql_predicate(filter: ClipboardFilter) -> Option<&'static str> {
    match filter {
        ClipboardFilter::All => None,
        ClipboardFilter::Pinned => Some("pinned = 1"),
        ClipboardFilter::Images => Some(SQL_IS_IMAGE_PREDICATE),
        ClipboardFilter::Files => Some(SQL_IS_FILE_PREDICATE),
        ClipboardFilter::Text => Some(SQL_IS_TEXT_PREDICATE),
        ClipboardFilter::Links => Some(SQL_IS_LINK_PREDICATE),
    }
}

fn build_clipboard_select_sql(
    select_prefix: &str,
    filter: ClipboardFilter,
    has_query: bool,
) -> String {
    let mut sql = String::with_capacity(select_prefix.len() + 512);
    sql.push_str(select_prefix);
    let filter_pred = filter_sql_predicate(filter);
    match (filter_pred, has_query) {
        (Some(fp), true) => {
            sql.push_str(" WHERE ");
            sql.push_str(fp);
            sql.push_str(" AND ");
            sql.push_str(SQL_SEARCH_PREDICATE);
        }
        (Some(fp), false) => {
            sql.push_str(" WHERE ");
            sql.push_str(fp);
        }
        (None, true) => {
            sql.push_str(" WHERE ");
            sql.push_str(SQL_SEARCH_PREDICATE);
        }
        (None, false) => {}
    }
    sql.push_str(" ORDER BY pinned DESC, captured_at DESC, rowid DESC LIMIT ");
    sql.push_str(if has_query { "?2" } else { "?1" });
    sql
}

fn text_counts(text: Option<&str>) -> (i64, i64) {
    match text {
        Some(t) if !t.is_empty() => (t.chars().count() as i64, t.lines().count() as i64),
        _ => (0, 0),
    }
}

fn sanitize_preview(raw: &str) -> String {
    raw.chars()
        .take(CLIPBOARD_PREVIEW_MAX_CHARS)
        .map(|ch| if matches!(ch, '\n' | '\r') { ' ' } else { ch })
        .collect()
}

fn clipboard_summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ClipboardListItem> {
    let text_preview: Option<String> = r.get(2)?;
    let char_count = r.get::<_, i64>(3)?.max(0) as usize;
    let line_count = r.get::<_, i64>(4)?.max(0) as usize;
    let has_plain_text: bool = r.get(5)?;
    let has_html: bool = r.get(6)?;
    let file_path: Option<String> = r.get(7)?;
    let file_paths: Vec<String> = match r.get_ref(10)?.as_str_or_null()? {
        None | Some("") | Some("[]") => Vec::new(),
        Some(raw) => serde_json::from_str(raw).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, Box::new(e))
        })?,
    };
    let has_image: bool = r.get(11)?;
    let raw_ocr_preview: Option<String> = r.get(13)?;
    let ocr_text_preview = raw_ocr_preview
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let has_ocr = ocr_text_preview.is_some();
    let sql_is_link: i64 = r.get(15)?;
    let is_link = if sql_is_link < 0 {
        is_link_text(text_preview.as_deref())
    } else {
        sql_is_link != 0
            && (char_count > CLIPBOARD_PREVIEW_MAX_CHARS || is_link_text(text_preview.as_deref()))
    };
    let is_file = file_path.is_some() || !file_paths.is_empty();
    let kind = if has_image {
        ClipboardItemKind::Image
    } else if is_file {
        ClipboardItemKind::File
    } else if is_link {
        ClipboardItemKind::Link
    } else if has_html {
        ClipboardItemKind::Html
    } else {
        ClipboardItemKind::Text
    };
    let preview_text = if let Some(text) = text_preview.as_deref().filter(|s| !s.is_empty()) {
        sanitize_preview(text)
    } else if let Some(path) = file_path.as_deref() {
        sanitize_preview(path)
    } else if let Some(first) = file_paths.first() {
        sanitize_preview(first)
    } else if has_image {
        "Image (PNG)".to_owned()
    } else if has_html {
        "HTML content".to_owned()
    } else {
        String::new()
    };
    Ok(ClipboardListItem {
        id: r.get(0)?,
        kind,
        title: r.get(12)?,
        preview_text,
        char_count,
        line_count,
        has_plain_text,
        has_html,
        has_image,
        is_link,
        image_path: r.get(14)?,
        file_path,
        file_paths,
        source_app: r.get(8)?,
        captured_at: r.get(1)?,
        pinned: r.get(9)?,
        has_ocr,
        ocr_text_preview,
    })
}

fn clipboard_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ClipboardItem> {
    let (file_paths, png_base64) = match r.get_ref(7)?.as_str_or_null()? {
        None | Some("") | Some("[[],null]") => (Vec::new(), None),
        Some(value) => serde_json::from_str(value).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                7,
                rusqlite::types::Type::Text,
                Box::new(e),
            )
        })?,
    };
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
        title: r.get(8)?,
        ocr_text: r.get(9)?,
        image_path: r.get(10)?,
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
        assert!(old.title.is_none());
        Ok(())
    }

    #[test]
    fn filter_edit_rename_and_bulk_delete_unpinned() -> Result<()> {
        let store = Store::open(Path::new(":memory:"))?;
        store.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            ..Default::default()
        })?;
        let now = current_time();
        let mut plain = item("hello world");
        plain.html = Some("<p>hello world</p>".into());
        let link = item("https://example.com/docs");
        let mail = item("mailto:team@example.com");
        let mut image = item("shot.png");
        image.png_base64 = Some("iVBORw0KGgo=".into());
        let mut file = item("notes.md");
        file.file_path = Some("/tmp/notes.md".into());

        for (idx, entry) in [&plain, &link, &mail, &image, &file].into_iter().enumerate() {
            assert!(store.capture_clipboard(entry, now + idx as i64)?);
        }
        store.pin_clipboard(&link.content_hash(), true)?;

        assert_eq!(store.clipboard_history_filtered("", ClipboardFilter::All, 50)?.len(), 5);
        let texts = store.clipboard_history_filtered("", ClipboardFilter::Text, 50)?;
        assert_eq!(texts.len(), 3);
        assert_eq!(store.clipboard_history_filtered("", ClipboardFilter::Links, 50)?.len(), 2);
        assert_eq!(store.clipboard_history_filtered("", ClipboardFilter::Images, 50)?.len(), 1);
        assert_eq!(store.clipboard_history_filtered("", ClipboardFilter::Files, 50)?.len(), 1);
        assert_eq!(store.clipboard_history_filtered("", ClipboardFilter::Pinned, 50)?.len(), 1);

        // Edit title and text on an existing item, clearing stale HTML and making title searchable.
        let edited = store
            .update_clipboard_item(&plain.content_hash(), Some("Greeting Snippet"), Some("updated greeting"))?
            .expect("item exists");
        assert_eq!(edited.display_title(), Some("Greeting Snippet"));
        assert_eq!(edited.text.as_deref(), Some("updated greeting"));
        assert!(edited.html.is_none());
        assert_eq!(store.clipboard_history("Greeting Snippet", 10)?.len(), 1);

        // Image item can be renamed without altering image payload; unknown ID returns None.
        let renamed_img = store
            .update_clipboard_item(&image.content_hash(), Some("Architecture Diagram"), None)?
            .expect("image exists");
        assert_eq!(renamed_img.display_title(), Some("Architecture Diagram"));
        assert!(renamed_img.png_base64.is_some());
        assert!(store.update_clipboard_item("missing-id", Some("x"), None)?.is_none());
        assert!(store.update_clipboard_item(&plain.content_hash(), None, Some("")).is_err());

        // Bulk deleting unpinned removes 4 items and keeps the pinned link intact.
        assert_eq!(store.delete_unpinned_clipboard_history()?, 4);
        let remaining = store.clipboard_history("", 50)?;
        assert_eq!(remaining.len(), 1);
        assert!(remaining[0].pinned);
        assert_eq!(remaining[0].text.as_deref(), Some("https://example.com/docs"));
        Ok(())
    }

    #[test]
    fn capture_clipboard_once_stores_when_disabled_and_honors_exclusions() -> Result<()> {
        let store = Store::open(Path::new(":memory:"))?;
        let settings = ClipboardSettings {
            enabled: false,
            excluded_apps: vec!["com.secret.vault".into()],
            ..Default::default()
        };
        store.set_clipboard_settings(&settings)?;
        let now = current_time();
        assert!(!store.capture_clipboard(&item("ignored while off"), now)?);
        assert!(!store.capture_clipboard_once(&ClipboardItem::default(), now)?);
        let mut excluded = item("secret token");
        excluded.source_app = Some("com.secret.vault".into());
        assert!(!store.capture_clipboard_once(&excluded, now)?);
        let mut allowed = item("manual capture");
        allowed.source_app = Some("com.apple.Terminal".into());
        assert!(store.capture_clipboard_once(&allowed, now)?);
        let history = store.clipboard_history("", 10)?;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].text.as_deref(), Some("manual capture"));
        Ok(())
    }

    #[test]
    fn migration_adds_ocr_and_image_path_idempotently() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("legacy.sqlite");
        let db = rusqlite::Connection::open(&path)?;
        db.execute_batch(
            "CREATE TABLE clipboard_history (
                id TEXT PRIMARY KEY,
                captured_at INTEGER NOT NULL,
                text TEXT,
                html TEXT,
                file_path TEXT,
                source_app TEXT,
                pinned INTEGER NOT NULL DEFAULT 0,
                content_hash TEXT NOT NULL UNIQUE
            );",
        )?;
        db.execute(
            "INSERT INTO clipboard_history VALUES (?1,?2,?3,NULL,NULL,NULL,1,?1)",
            params![item("legacy-pin").content_hash(), current_time(), "legacy-pin"],
        )?;
        drop(db);

        // Open twice to verify migrations are idempotent.
        let store1 = Store::open(&path)?;
        let rows = store1.clipboard_history("legacy-pin", 10)?;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].pinned);
        assert!(rows[0].ocr_text.is_none());
        assert!(rows[0].image_path.is_none());
        drop(store1);

        let store2 = Store::open(&path)?;
        store2.set_clipboard_ocr_text(&rows[0].id, "Migrated OCR Text")?;
        let found = store2.clipboard_history_filtered("migrated ocr", ClipboardFilter::All, 10)?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, rows[0].id);
        assert_eq!(found[0].ocr_text.as_deref(), Some("Migrated OCR Text"));
        Ok(())
    }

    #[test]
    fn ocr_search_and_referenced_image_paths_track_disk_backed_images() -> Result<()> {
        let store = Store::open(Path::new(":memory:"))?;
        store.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            ..Default::default()
        })?;
        let now = current_time();
        let img1 = ClipboardItem {
            image_path: Some("/tmp/xcast/clipboard-images/aaa.png".into()),
            ..Default::default()
        };
        let img2 = ClipboardItem {
            image_path: Some("/tmp/xcast/clipboard-images/bbb.png".into()),
            ..Default::default()
        };
        assert!(img1.is_image());
        assert!(!img1.is_text());
        assert_ne!(img1.content_hash(), img2.content_hash());

        assert!(store.capture_clipboard(&img1, now)?);
        assert!(store.capture_clipboard(&img2, now + 1)?);

        let img1_id = img1.content_hash();
        let img2_id = img2.content_hash();
        store.set_clipboard_ocr_text(&img1_id, "Quarterly Invoice 100% Paid_Done")?;
        store.set_clipboard_ocr_text(&img2_id, "Quarterly Invoice 1000 PaidXDone")?;

        let images = store.clipboard_history_filtered("", ClipboardFilter::Images, 10)?;
        assert_eq!(images.len(), 2);

        let invoice = store.clipboard_history_filtered("quarterly invoice", ClipboardFilter::Images, 10)?;
        assert_eq!(invoice.len(), 2);

        // Literal LIKE characters must not act as SQL wildcards.
        let exact_pct = store.clipboard_history_filtered("100%", ClipboardFilter::All, 10)?;
        assert_eq!(exact_pct.len(), 1);
        assert_eq!(exact_pct[0].id, img1_id);

        let exact_underscore = store.clipboard_history_filtered("paid_done", ClipboardFilter::All, 10)?;
        assert_eq!(exact_underscore.len(), 1);
        assert_eq!(exact_underscore[0].id, img1_id);

        // Re-capturing the same image preserves existing OCR text.
        assert!(store.capture_clipboard(&img1, now + 2)?);
        let recopied = store.clipboard_history_filtered("100%", ClipboardFilter::All, 10)?;
        assert_eq!(recopied.len(), 1);
        assert_eq!(
            recopied[0].ocr_text.as_deref(),
            Some("Quarterly Invoice 100% Paid_Done")
        );

        let referenced = store.referenced_clipboard_image_paths()?;
        assert_eq!(referenced.len(), 2);
        assert!(referenced.contains("/tmp/xcast/clipboard-images/aaa.png"));
        assert!(referenced.contains("/tmp/xcast/clipboard-images/bbb.png"));

        store.delete_clipboard(&img1_id)?;
        let after_delete = store.referenced_clipboard_image_paths()?;
        assert_eq!(after_delete.len(), 1);
        assert!(!after_delete.contains("/tmp/xcast/clipboard-images/aaa.png"));
        assert!(after_delete.contains("/tmp/xcast/clipboard-images/bbb.png"));

        store.clear_clipboard_history()?;
        assert!(store.referenced_clipboard_image_paths()?.is_empty());
        Ok(())
    }

    #[test]
    fn transform_clipboard_text_handles_all_variants() -> Result<()> {
        assert_eq!(
            transform_clipboard_text("hello World", TextTransform::Uppercase)?,
            "HELLO WORLD"
        );
        assert_eq!(
            transform_clipboard_text("HELLO World", TextTransform::Lowercase)?,
            "hello world"
        );
        assert_eq!(
            transform_clipboard_text("hello WORLD, don't 'stop'-now", TextTransform::TitleCase)?,
            "Hello World, Don't 'Stop'-Now"
        );
        assert_eq!(
            transform_clipboard_text("  \t hello \n ", TextTransform::Trim)?,
            "hello"
        );
        let pretty = transform_clipboard_text("{\"a\":[true,2],\"b\":1}", TextTransform::PrettyJson)?;
        assert_eq!(pretty, "{\n  \"a\": [\n    true,\n    2\n  ],\n  \"b\": 1\n}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&pretty)?,
            serde_json::json!({"a": [true, 2], "b": 1})
        );
        assert!(transform_clipboard_text("not json", TextTransform::PrettyJson).is_err());
        Ok(())
    }

    #[test]
    fn summaries_by_id_ocr_candidates_ids_and_prune_count() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("clipboard-opt.sqlite");
        let store = Store::open(&path)?;
        let observer = Store::open(&path)?;
        store.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            max_age_days: 7,
            max_count: 20,
            ..Default::default()
        })?;

        let now = current_time();
        let long_text = format!("first line\n{}\nthird line", "x".repeat(250));
        let mut plain = item(&long_text);
        plain.source_app = Some("com.apple.Notes".into());

        let mut rich = item("hello rich");
        rich.html = Some("<p>hello rich</p>".into());

        let html_only = ClipboardItem {
            html: Some("<div>only html</div>".into()),
            ..Default::default()
        };
        let padded_link = item("  https://example.com/path?q=1  \n");
        let bad_link_bare = item("https://");
        let bad_link_space = item("https://example.com extra");
        let mail_link = item("MAILTO:ops@example.com");
        let bad_mail = item("mailto:missing-at");

        let inline_img = ClipboardItem {
            png_base64: Some("iVBORw0KGgo=".into()),
            ..Default::default()
        };
        let disk_img_pending = ClipboardItem {
            image_path: Some("/tmp/xcast/clipboard-images/pending.png".into()),
            ..Default::default()
        };
        let disk_img_done = ClipboardItem {
            image_path: Some("/tmp/xcast/clipboard-images/done.png".into()),
            ocr_text: Some("  Invoice Total 42  ".into()),
            ..Default::default()
        };
        let single_file = ClipboardItem {
            file_path: Some("/tmp/report.pdf".into()),
            ..Default::default()
        };
        let multi_file = ClipboardItem {
            file_paths: vec!["/tmp/a.txt".into(), "/tmp/b.txt".into()],
            ..Default::default()
        };

        let entries = [
            &plain,
            &rich,
            &html_only,
            &padded_link,
            &bad_link_bare,
            &bad_link_space,
            &mail_link,
            &bad_mail,
            &inline_img,
            &disk_img_pending,
            &disk_img_done,
            &single_file,
            &multi_file,
        ];
        for (idx, entry) in entries.iter().enumerate() {
            assert!(store.capture_clipboard(entry, now + idx as i64)?);
        }
        store.pin_clipboard(&padded_link.content_hash(), true)?;
        store.update_clipboard_item(&plain.content_hash(), Some("Long Snippet"), None)?;

        // SQL filter parity between full items and lightweight summaries across all filters.
        for filter in ClipboardFilter::ALL {
            let full = store.clipboard_history_filtered("", filter, 50)?;
            let summaries = store.clipboard_history_summaries_filtered("", filter, 50)?;
            let full_ids: Vec<&str> = full.iter().map(|i| i.id.as_str()).collect();
            let sum_ids: Vec<&str> = summaries.iter().map(|i| i.id.as_str()).collect();
            assert_eq!(full_ids, sum_ids, "filter {filter:?}");
            assert!(full.iter().all(|i| i.matches_filter(filter)), "filter {filter:?}");
            assert!(summaries.iter().all(|i| i.matches_filter(filter)), "filter {filter:?}");
        }

        // Whitespace-only query skips text filtering and respects SQL LIMIT.
        let ws_limited = store.clipboard_history_summaries_filtered("   \t ", ClipboardFilter::All, 3)?;
        assert_eq!(ws_limited.len(), 3);
        assert_eq!(ws_limited[0].id, padded_link.content_hash());

        // Check summary fields: truncation, newline sanitization, counts, kinds, OCR, files.
        let all_summaries = store.clipboard_history_summaries_filtered("", ClipboardFilter::All, 50)?;
        let plain_sum = all_summaries.iter().find(|s| s.id == plain.content_hash()).unwrap();
        assert_eq!(plain_sum.kind, ClipboardItemKind::Text);
        assert_eq!(plain_sum.display_title(), Some("Long Snippet"));
        assert_eq!(plain_sum.char_count, long_text.chars().count());
        assert_eq!(plain_sum.line_count, 3);
        assert_eq!(plain_sum.preview_text.chars().count(), CLIPBOARD_PREVIEW_MAX_CHARS);
        assert!(!plain_sum.preview_text.contains('\n'));
        assert!(plain_sum.has_plain_text && !plain_sum.has_html && !plain_sum.has_image);

        let rich_sum = all_summaries.iter().find(|s| s.id == rich.content_hash()).unwrap();
        assert_eq!(rich_sum.kind, ClipboardItemKind::Html);
        assert!(rich_sum.has_plain_text && rich_sum.has_html);

        let link_sum = all_summaries.iter().find(|s| s.id == padded_link.content_hash()).unwrap();
        assert_eq!(link_sum.kind, ClipboardItemKind::Link);
        assert!(link_sum.is_link() && link_sum.pinned);

        let ocr_sum = all_summaries.iter().find(|s| s.id == disk_img_done.content_hash()).unwrap();
        assert_eq!(ocr_sum.kind, ClipboardItemKind::Image);
        assert!(ocr_sum.has_ocr);
        assert_eq!(ocr_sum.ocr_text_preview.as_deref(), Some("Invoice Total 42"));

        let multi_sum = all_summaries.iter().find(|s| s.id == multi_file.content_hash()).unwrap();
        assert_eq!(multi_sum.kind, ClipboardItemKind::File);
        assert_eq!(multi_sum.file_paths, vec!["/tmp/a.txt", "/tmp/b.txt"]);
        assert!(multi_sum.can_copy_plain_text());

        // clipboard_item_by_id loads full blobs on demand.
        let loaded_rich = store.clipboard_item_by_id(&rich.content_hash())?.unwrap();
        assert_eq!(loaded_rich.html.as_deref(), Some("<p>hello rich</p>"));
        let loaded_img = store.clipboard_item_by_id(&inline_img.content_hash())?.unwrap();
        assert_eq!(loaded_img.png_base64.as_deref(), Some("iVBORw0KGgo="));
        assert!(store.clipboard_item_by_id("nonexistent")?.is_none());

        // clipboard_ocr_candidates only returns disk images missing OCR text.
        let candidates = store.clipboard_ocr_candidates(10)?;
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].id, disk_img_pending.content_hash());
        store.set_clipboard_ocr_text(&disk_img_pending.content_hash(), "café receipt")?;
        assert!(store.clipboard_ocr_candidates(10)?.is_empty());
        assert_eq!(
            store
                .clipboard_history_filtered("CAFÉ", ClipboardFilter::All, 10)?
                .len(),
            1
        );
        assert_eq!(
            store
                .clipboard_history_summaries_filtered("CAFÉ", ClipboardFilter::Images, 10)?
                .len(),
            1
        );

        // clipboard_item_ids matches all stored rows.
        let ids: HashSet<String> = store.clipboard_item_ids()?.into_iter().collect();
        assert_eq!(ids.len(), entries.len());
        assert!(ids.contains(&plain.content_hash()));

        // Read paths must not perform SQLite writes (observer data_version stays stable).
        let dv_before = observer.data_version()?;
        let _ = store.clipboard_history_filtered("", ClipboardFilter::All, 50)?;
        let _ = store.clipboard_history_summaries_filtered("hello", ClipboardFilter::Text, 50)?;
        assert_eq!(store.prune_clipboard_count(now + 100)?, 0);
        assert_eq!(observer.data_version()?, dv_before);

        // Prune expires unpinned items and returns exact deleted count while keeping pinned.
        let deleted = store.prune_clipboard_count(now + 8 * 86400)?;
        assert_eq!(deleted, entries.len() - 1);
        assert_eq!(store.clipboard_item_ids()?.len(), 1);
        assert_ne!(observer.data_version()?, dv_before);
        Ok(())
    }

    #[test]
    fn streaming_content_hash_matches_json_vec_across_item_shapes() {
        let cases = [
            ClipboardItem {
                text: Some("hello".into()),
                html: Some("<b>hello</b>".into()),
                file_path: Some("/tmp/a".into()),
                ..Default::default()
            },
            ClipboardItem {
                text: Some("multi".into()),
                file_paths: vec!["/tmp/a".into(), "/tmp/b".into()],
                png_base64: Some("iVBORw0KGgo=".into()),
                ..Default::default()
            },
            ClipboardItem {
                image_path: Some("/tmp/xcast/clipboard-images/aaa.png".into()),
                ..Default::default()
            },
        ];
        for item in cases {
            let expected = if item.file_paths.is_empty()
                && item.png_base64.is_none()
                && item.image_path.is_none()
            {
                serde_json::to_vec(&(&item.text, &item.html, &item.file_path)).unwrap()
            } else if item.image_path.is_none() {
                serde_json::to_vec(&(
                    &item.text,
                    &item.html,
                    &item.file_path,
                    &item.file_paths,
                    &item.png_base64,
                ))
                .unwrap()
            } else {
                serde_json::to_vec(&(
                    &item.text,
                    &item.html,
                    &item.file_path,
                    &item.file_paths,
                    &item.png_base64,
                    &item.image_path,
                ))
                .unwrap()
            };
            assert_eq!(item.content_hash(), format!("{:x}", Sha256::digest(expected)));
        }
    }

    #[test]
    fn summary_sql_projections_match_full_items_on_long_urls_whitespace_and_payloads() -> Result<()>
    {
        let store = Store::open(Path::new(":memory:"))?;
        store.set_clipboard_settings(&ClipboardSettings {
            enabled: true,
            max_count: 100,
            ..Default::default()
        })?;
        let now = current_time();
        let long_https = item(&format!("https://example.com/{}", "a".repeat(250)));
        let long_padded_https = item(&format!(
            "  \n\thttps://example.com/{}  \n",
            "b".repeat(250)
        ));
        let deeply_padded_https = item(&format!(
            "{}https://example.com/{}",
            " ".repeat(140),
            "c".repeat(80)
        ));
        let long_https_with_space = item(&format!("https://example.com/{} extra", "d".repeat(220)));
        let long_mailto = item(&format!("MAILTO:{}@example.com", "e".repeat(220)));
        let long_bad_mailto = item(&format!("mailto:{}", "f".repeat(220)));
        let long_indented_json = item(&format!(
            "  {{\n    \"payload\": \"{}\"\n  }}",
            "g".repeat(250)
        ));
        let long_hello = item(&format!("hello {}", "h".repeat(250)));
        let long_module = item(&format!("  module {}", "m".repeat(250)));
        let empty_png = ClipboardItem {
            text: Some("empty png payload".into()),
            png_base64: Some(String::new()),
            ..Default::default()
        };
        let multi_file_with_img = ClipboardItem {
            file_paths: vec!["/tmp/one.png".into(), "/tmp/two.png".into()],
            png_base64: Some("iVBORw0KGgo=".into()),
            ..Default::default()
        };
        let all = [
            &long_https,
            &long_padded_https,
            &deeply_padded_https,
            &long_https_with_space,
            &long_mailto,
            &long_bad_mailto,
            &long_indented_json,
            &long_hello,
            &long_module,
            &empty_png,
            &multi_file_with_img,
        ];
        for (idx, entry) in all.iter().enumerate() {
            assert!(store.capture_clipboard(entry, now + idx as i64)?);
        }
        // Also clear text_char_count on one row to exercise the legacy NULL fallback path.
        store.db.execute(
            "UPDATE clipboard_history SET text_char_count = NULL, text_line_count = NULL WHERE id = ?1",
            [long_https.content_hash()],
        )?;

        for filter in ClipboardFilter::ALL {
            let full = store.clipboard_history_filtered("", filter, 100)?;
            let summaries = store.clipboard_history_summaries_filtered("", filter, 100)?;
            assert_eq!(full.len(), summaries.len(), "filter {filter:?}");
            for (f, s) in full.iter().zip(summaries.iter()) {
                assert_eq!(f.id, s.id, "id mismatch for filter {filter:?}");
                assert_eq!(f.is_link(), s.is_link(), "is_link mismatch for {}", f.id);
                assert_eq!(f.is_image(), s.is_image(), "is_image mismatch for {}", f.id);
                assert_eq!(f.is_file(), s.is_file(), "is_file mismatch for {}", f.id);
                assert_eq!(f.is_text(), s.is_text(), "is_text mismatch for {}", f.id);
                assert_eq!(
                    f.text.as_deref().is_some_and(|t| !t.is_empty()),
                    s.has_plain_text,
                    "has_plain_text mismatch for {}",
                    f.id
                );
            }
        }
        Ok(())
    }
    use std::path::Path;
}
