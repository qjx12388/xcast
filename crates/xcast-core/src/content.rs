use crate::{Entry, EntryKind, Store};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnippetFormat {
    #[default]
    Plain,
    Markdown,
    Html,
}

impl SnippetFormat {
    pub fn is_plain(&self) -> bool {
        *self == Self::Plain
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Markdown => "markdown",
            Self::Html => "html",
        }
    }

    pub fn parse_str(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "markdown" => Self::Markdown,
            "html" => Self::Html,
            _ => Self::Plain,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Plain => Self::Markdown,
            Self::Markdown => Self::Html,
            Self::Html => Self::Plain,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain Text",
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentMetadata {
    pub tags: Vec<String>,
    pub snippet_keyword: String,
    #[serde(default, skip_serializing_if = "SnippetFormat::is_plain")]
    pub snippet_format: SnippetFormat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentDocument {
    pub entry: Entry,
    pub metadata: ContentMetadata,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StrictEntry {
    id: String,
    kind: EntryKind,
    title: String,
    subtitle: String,
    target: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u32,
    entry: StrictEntry,
    metadata: ContentMetadata,
}

impl From<Entry> for StrictEntry {
    fn from(e: Entry) -> Self {
        Self {
            id: e.id,
            kind: e.kind,
            title: e.title,
            subtitle: e.subtitle,
            target: e.target,
        }
    }
}
impl From<StrictEntry> for Entry {
    fn from(e: StrictEntry) -> Self {
        Self {
            id: e.id,
            kind: e.kind,
            title: e.title,
            subtitle: e.subtitle,
            target: e.target,
        }
    }
}

pub(crate) fn validate(document: &ContentDocument) -> Result<()> {
    let m = &document.metadata;
    if !m.tags.is_empty()
        && !matches!(
            document.entry.kind,
            EntryKind::Snippet | EntryKind::Quicklink
        )
    {
        bail!("tags require a snippet or quicklink");
    }
    if m.tags.len() > 32 {
        bail!("at most 32 tags are supported");
    }
    let mut seen = HashSet::new();
    for tag in &m.tags {
        if tag.trim().is_empty() || tag.len() > 128 || !seen.insert(tag) {
            bail!("invalid or duplicate tag");
        }
    }
    if !m.snippet_keyword.is_empty() {
        if document.entry.kind != EntryKind::Snippet {
            bail!("keywords require a snippet");
        }
        crate::text_expansion::validate_keyword(&m.snippet_keyword, &document.entry.target)
            .context("snippet keyword cannot sync with this body; remove the keyword or correct the expansion body")?;
    }
    if !m.snippet_format.is_plain() && document.entry.kind != EntryKind::Snippet {
        bail!("rich snippet formatting requires a snippet");
    }
    if document.entry.kind == EntryKind::Note && document.entry.target.len() > 1024 * 1024 {
        bail!("note body exceeds 1 MiB");
    }
    Ok(())
}

pub fn parse_tags_csv(input: &str) -> Result<Vec<String>> {
    let mut tags = Vec::new();
    for part in input.split(',') {
        let tag = part.trim();
        if tag.is_empty() {
            continue;
        }
        if tag.len() > 128 {
            bail!("tag exceeds 128 bytes");
        }
        if tags.iter().any(|existing: &String| existing == tag) {
            bail!("duplicate tag: {tag}");
        }
        if tags.len() >= 32 {
            bail!("tags cannot exceed 32 items");
        }
        tags.push(tag.to_owned());
    }
    Ok(tags)
}

pub fn encode_content_document(document: &ContentDocument) -> Result<Value> {
    validate(document)?;
    if document.metadata == ContentMetadata::default() {
        return Ok(serde_json::to_value(&document.entry)?);
    }
    Ok(serde_json::to_value(Envelope {
        version: 2,
        entry: document.entry.clone().into(),
        metadata: document.metadata.clone(),
    })?)
}

pub fn decode_content_document(value: Value) -> Result<ContentDocument> {
    let document = if value.get("version").is_some()
        || value.get("entry").is_some()
        || value.get("metadata").is_some()
    {
        let envelope: Envelope = serde_json::from_value(value)?;
        if envelope.version != 2 {
            bail!("unsupported content document version");
        }
        ContentDocument {
            entry: envelope.entry.into(),
            metadata: envelope.metadata,
        }
    } else {
        let entry: StrictEntry = serde_json::from_value(value)?;
        ContentDocument {
            entry: entry.into(),
            metadata: ContentMetadata::default(),
        }
    };
    validate(&document)?;
    Ok(document)
}

#[derive(Debug, Clone)]
pub struct PendingContentChange {
    pub id: String,
    pub kind: EntryKind,
    pub document: Option<ContentDocument>,
    pub expected_revision: Option<i64>,
    pub local_version: i64,
}

impl Store {
    pub(crate) fn init_content(&self) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS content_tags (id TEXT PRIMARY KEY, tags TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS deferred_snippet_keywords (id TEXT PRIMARY KEY, keyword TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1);
            CREATE TRIGGER IF NOT EXISTS delete_deferred_keyword AFTER DELETE ON entries BEGIN DELETE FROM deferred_snippet_keywords WHERE id=OLD.id; END;
            CREATE TRIGGER IF NOT EXISTS remove_non_snippet_deferred_keyword AFTER UPDATE OF kind ON entries WHEN NEW.kind != 'snippet' BEGIN DELETE FROM deferred_snippet_keywords WHERE id=NEW.id; END;
            CREATE TRIGGER IF NOT EXISTS delete_content_tags AFTER DELETE ON entries BEGIN DELETE FROM content_tags WHERE id=OLD.id; END;
            CREATE TABLE IF NOT EXISTS snippet_formats (id TEXT PRIMARY KEY, format TEXT NOT NULL);
            CREATE TRIGGER IF NOT EXISTS delete_snippet_format AFTER DELETE ON entries BEGIN DELETE FROM snippet_formats WHERE id=OLD.id; END;
            CREATE TRIGGER IF NOT EXISTS remove_non_snippet_format AFTER UPDATE OF kind ON entries WHEN NEW.kind != 'snippet' BEGIN DELETE FROM snippet_formats WHERE id=NEW.id; END;
            CREATE TRIGGER IF NOT EXISTS remove_non_content_tags AFTER UPDATE OF kind ON entries WHEN NEW.kind NOT IN ('snippet','quicklink') BEGIN DELETE FROM content_tags WHERE id=NEW.id; END;")?;
        let has_enabled = tx
            .prepare("PRAGMA table_info(deferred_snippet_keywords)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .any(|column| column.as_deref() == Ok("enabled"));
        if !has_enabled {
            tx.execute("ALTER TABLE deferred_snippet_keywords ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1", [])?;
        }
        tx.execute_batch("CREATE TABLE IF NOT EXISTS content_migrations (name TEXT PRIMARY KEY);")?;
        let migrated: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM content_migrations WHERE name='keyword_sync_v1')",
            [],
            |r| r.get(0),
        )?;
        if !migrated {
            tx.execute("UPDATE sync_items SET pending=1,local_version=local_version+1 WHERE kind='snippet' AND deleted=0 AND pending=0 AND EXISTS(SELECT 1 FROM snippet_keywords WHERE snippet_keywords.id=sync_items.id)", [])?;
            tx.execute(
                "INSERT INTO content_migrations(name) VALUES('keyword_sync_v1')",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn content_document(&self, id: &str) -> Result<Option<ContentDocument>> {
        let Some(entry) = self.get(id)? else {
            return Ok(None);
        };
        let tags: Option<String> = self
            .db
            .query_row("SELECT tags FROM content_tags WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        let snippet_format: Option<String> = if entry.kind == EntryKind::Snippet {
            self.db
                .query_row("SELECT format FROM snippet_formats WHERE id=?1", [id], |r| r.get(0))
                .optional()?
        } else {
            None
        };
        let metadata = ContentMetadata {
            tags: tags
                .map(|v| serde_json::from_str(&v))
                .transpose()?
                .unwrap_or_default(),
            snippet_keyword: self
                .db
                .query_row(
                    "SELECT keyword FROM deferred_snippet_keywords WHERE id=?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?
                .or(self.snippet_keyword(id)?)
                .unwrap_or_default(),
            snippet_format: snippet_format
                .as_deref()
                .map(SnippetFormat::parse_str)
                .unwrap_or_default(),
        };
        Ok(Some(ContentDocument { entry, metadata }))
    }

    pub fn all_content_tags(&self) -> Result<std::collections::HashMap<String, Vec<String>>> {
        let mut stmt = self.db.prepare("SELECT id, tags FROM content_tags")?;
        let mut map = std::collections::HashMap::new();
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, raw) = row?;
            let tags: Vec<String> = serde_json::from_str(&raw)?;
            if !tags.is_empty() {
                map.insert(id, tags);
            }
        }
        Ok(map)
    }

    pub fn set_content_tags(&self, id: &str, tags: &[String]) -> Result<()> {
        let mut doc = self
            .content_document(id)?
            .with_context(|| format!("content entry missing: {id}"))?;
        doc.metadata.tags = tags.to_vec();
        validate(&doc)?;
        self.upsert_content_document(&doc)
    }

    /// Whether the requested keyword has an active registration. Disabled expansions still have a registration.
    pub fn snippet_keyword_is_active(&self, id: &str) -> Result<bool> {
        Ok(self.snippet_keyword(id)?.is_some())
    }

    pub(crate) fn apply_content_metadata(
        db: &Connection,
        doc: &ContentDocument,
        defer_collision: bool,
    ) -> Result<()> {
        if doc.metadata.tags.is_empty() {
            db.execute("DELETE FROM content_tags WHERE id=?1", [&doc.entry.id])?;
        } else {
            db.execute("INSERT INTO content_tags(id,tags) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET tags=excluded.tags", params![doc.entry.id, serde_json::to_string(&doc.metadata.tags)?])?;
        }
        if doc.entry.kind == EntryKind::Snippet {
            if doc.metadata.snippet_format.is_plain() {
                db.execute("DELETE FROM snippet_formats WHERE id=?1", [&doc.entry.id])?;
            } else {
                db.execute(
                    "INSERT INTO snippet_formats(id,format) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET format=excluded.format",
                    params![doc.entry.id, doc.metadata.snippet_format.as_str()],
                )?;
            }
            let keyword = &doc.metadata.snippet_keyword;
            let collision = defer_collision
                && !keyword.is_empty()
                && db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM snippet_keywords WHERE keyword=?1 AND id!=?2)",
                    params![keyword, doc.entry.id],
                    |r| r.get::<_, bool>(0),
                )?;
            if collision {
                let enabled: bool = db.query_row("SELECT enabled FROM snippet_keywords WHERE id=?1 UNION ALL SELECT enabled FROM deferred_snippet_keywords WHERE id=?1 LIMIT 1", [&doc.entry.id], |r| r.get(0)).optional()?.unwrap_or(true);
                db.execute("DELETE FROM snippet_keywords WHERE id=?1", [&doc.entry.id])?;
                db.execute("INSERT INTO deferred_snippet_keywords(id,keyword,enabled) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET keyword=excluded.keyword,enabled=excluded.enabled", params![doc.entry.id, keyword, enabled])?;
            } else {
                Self::set_snippet_keyword_in(db, &doc.entry.id, keyword)?;
            }
        }
        Ok(())
    }

    pub fn upsert_content_document(&self, doc: &ContentDocument) -> Result<()> {
        validate(doc)?;
        let tx = self.db.unchecked_transaction()?;
        let deferred: Option<String> = tx
            .query_row(
                "SELECT keyword FROM deferred_snippet_keywords WHERE id=?1",
                [&doc.entry.id],
                |r| r.get(0),
            )
            .optional()?;
        Self::upsert_entry(&tx, &doc.entry)?;
        if deferred.as_deref() == Some(doc.metadata.snippet_keyword.as_str()) {
            if doc.metadata.tags.is_empty() {
                tx.execute("DELETE FROM content_tags WHERE id=?1", [&doc.entry.id])?;
            } else {
                tx.execute("INSERT INTO content_tags(id,tags) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET tags=excluded.tags", params![doc.entry.id, serde_json::to_string(&doc.metadata.tags)?])?;
            }
            if doc.entry.kind == EntryKind::Snippet {
                if doc.metadata.snippet_format.is_plain() {
                    tx.execute("DELETE FROM snippet_formats WHERE id=?1", [&doc.entry.id])?;
                } else {
                    tx.execute("INSERT INTO snippet_formats(id,format) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET format=excluded.format", params![doc.entry.id, doc.metadata.snippet_format.as_str()])?;
                }
            }
        } else {
            Self::apply_content_metadata(&tx, doc, false)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn pending_content_documents(&self, kind: EntryKind) -> Result<Vec<PendingContentChange>> {
        let tx = self.db.unchecked_transaction()?;
        let rows = tx.prepare("SELECT id,revision,deleted,local_version FROM sync_items WHERE kind=?1 AND pending=1 ORDER BY id")?
            .query_map([kind.as_str()], |r| Ok((r.get::<_,String>(0)?, r.get::<_,Option<i64>>(1)?, r.get::<_,bool>(2)?, r.get::<_,i64>(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut result = Vec::new();
        for (id, expected_revision, deleted, local_version) in rows {
            let document = if deleted {
                None
            } else {
                Some(
                    self.content_document(&id)?
                        .with_context(|| format!("pending entry missing: {id}"))?,
                )
            };
            result.push(PendingContentChange {
                id,
                kind,
                document,
                expected_revision,
                local_version,
            });
        }
        tx.commit()?;
        Ok(result)
    }

    pub fn merge_sync_content_document(
        &self,
        collection: &str,
        kind: EntryKind,
        id: &str,
        document: Option<&ContentDocument>,
        revision: i64,
    ) -> Result<()> {
        if let Some(doc) = document {
            validate(doc)?;
        }
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        if collection != format!("{}s", kind.as_str()) || revision <= self.cursor(collection)? {
            bail!("invalid sync collection or revision");
        }
        self.validate_remote(id, kind, document.map(|doc| &doc.entry))?;
        let pending = self.is_pending(id)?;
        let local = self.content_document(id)?;
        let local_enabled: Option<bool> = tx.query_row(
            "SELECT enabled FROM snippet_keywords WHERE id=?1 UNION ALL SELECT enabled FROM deferred_snippet_keywords WHERE id=?1 LIMIT 1", [id], |r| r.get(0)
        ).optional()?;
        let pending_delete = pending && local.is_none();
        if pending && self.revision(id)? == Some(revision) {
            self.set_cursor(collection, revision)?;
            tx.commit()?;
            return Ok(());
        }
        self.apply_remote_entry(&tx, id, kind, document.map(|doc| &doc.entry), revision)?;
        if let Some(doc) = document {
            Self::apply_content_metadata(&tx, doc, true)?;
        }
        if pending && local.as_ref() != document {
            if let Some(mut copy) = local.or_else(|| document.cloned()) {
                copy.entry.id = format!("conflict:{}", uuid::Uuid::new_v4());
                copy.entry.title.push_str(" (conflict copy)");
                Self::upsert_entry(&tx, &copy.entry)?;
                Self::apply_content_metadata(&tx, &copy, true)?;
                if let Some(enabled) = local_enabled {
                    tx.execute(
                        "UPDATE snippet_keywords SET enabled=?2 WHERE id=?1",
                        params![copy.entry.id, enabled],
                    )?;
                    tx.execute(
                        "UPDATE deferred_snippet_keywords SET enabled=?2 WHERE id=?1",
                        params![copy.entry.id, enabled],
                    )?;
                }
            }
        }
        if pending_delete && document.is_some() {
            Self::delete_entry(&tx, id, false)?;
        }
        self.set_cursor(collection, revision)?;
        tx.commit()?;
        Ok(())
    }
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_safe_link_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

fn render_inline_markdown(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while !rest.is_empty() {
        if rest.starts_with('[') {
            if let Some(close_bracket) = rest[1..].find(']') {
                let label = &rest[1..1 + close_bracket];
                let after_bracket = &rest[1 + close_bracket + 1..];
                if let Some(after_paren) = after_bracket.strip_prefix('(') {
                    if let Some(close_paren) = after_paren.find(')') {
                        let url = after_paren[..close_paren].trim();
                        if is_safe_link_url(url) {
                            out.push_str("<a href=\"");
                            out.push_str(&escape_html(url));
                            out.push_str("\">");
                            out.push_str(&escape_html(label));
                            out.push_str("</a>");
                        } else {
                            out.push_str(&escape_html(label));
                        }
                        rest = &after_paren[close_paren + 1..];
                        continue;
                    }
                }
            }
        }
        if rest.starts_with("**") {
            if let Some(end) = rest[2..].find("**") {
                if end > 0 {
                    out.push_str("<strong>");
                    out.push_str(&escape_html(&rest[2..2 + end]));
                    out.push_str("</strong>");
                    rest = &rest[2 + end + 2..];
                    continue;
                }
            }
        }
        if let Some(stripped) = rest.strip_prefix('`') {
            if let Some(end) = stripped.find('`') {
                if end > 0 {
                    out.push_str("<code>");
                    out.push_str(&escape_html(&stripped[..end]));
                    out.push_str("</code>");
                    rest = &stripped[end + 1..];
                    continue;
                }
            }
        }
        if rest.starts_with('*') && !rest.starts_with("**") {
            if let Some(end) = rest[1..].find('*') {
                if end > 0 {
                    out.push_str("<em>");
                    out.push_str(&escape_html(&rest[1..1 + end]));
                    out.push_str("</em>");
                    rest = &rest[1 + end + 1..];
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
        rest = &rest[ch.len_utf8()..];
    }
    out
}

fn sanitize_html(raw: &str) -> String {
    // Strip executable/embedded elements, inline event handlers, and unsafe URI schemes.
    let mut result = String::with_capacity(raw.len());
    let mut i = 0usize;
    let blocked_blocks = ["script", "style", "iframe", "object", "embed"];
    let mut skip_until: Option<String> = None;

    while i < raw.len() {
        let slice = &raw[i..];
        let lower_prefix: String = slice.chars().take(24).collect::<String>().to_ascii_lowercase();
        if let Some(end_tag) = &skip_until {
            if lower_prefix.starts_with(end_tag.as_str()) {
                if let Some(gt) = slice.find('>') {
                    i += gt + 1;
                    skip_until = None;
                    continue;
                }
            }
            let ch = slice.chars().next().unwrap();
            i += ch.len_utf8();
            continue;
        }
        if slice.starts_with('<') {
            if let Some(gt) = slice.find('>') {
                let tag_inner = &slice[1..gt];
                let tag_lower = tag_inner.trim_start().to_ascii_lowercase();
                if let Some(blocked) = blocked_blocks
                    .iter()
                    .find(|tag| tag_lower.starts_with(&format!("{tag}")) && tag_lower[tag.len()..].chars().next().is_none_or(|c| c.is_whitespace() || c == '/' || c == '>'))
                {
                    if !tag_inner.trim_end().ends_with('/') {
                        skip_until = Some(format!("</{blocked}"));
                    }
                    i += gt + 1;
                    continue;
                }
                if blocked_blocks.iter().any(|tag| tag_lower.starts_with(&format!("/{tag}")))
                    || tag_lower.starts_with("meta")
                    || tag_lower.starts_with("link")
                {
                    i += gt + 1;
                    continue;
                }
                let cleaned_tag = strip_unsafe_tag_attributes(tag_inner);
                result.push('<');
                result.push_str(&cleaned_tag);
                result.push('>');
                i += gt + 1;
                continue;
            }
        }
        let ch = slice.chars().next().unwrap();
        result.push(ch);
        i += ch.len_utf8();
    }
    result
}

fn strip_unsafe_tag_attributes(tag_inner: &str) -> String {
    let parts: Vec<&str> = tag_inner.split_whitespace().collect();
    if parts.is_empty() {
        return String::new();
    }
    let mut kept = vec![parts[0].to_owned()];
    for part in &parts[1..] {
        let lower = part.to_ascii_lowercase();
        if lower.starts_with("on") && lower.contains('=') {
            continue;
        }
        if (lower.starts_with("href=") || lower.starts_with("src="))
            && (lower.contains("javascript:") || lower.contains("vbscript:") || lower.contains("data:"))
        {
            continue;
        }
        kept.push((*part).to_owned());
    }
    kept.join(" ")
}

/// Render rich snippet HTML when `format` is Markdown or Html; returns `None` for Plain.
pub fn render_snippet_html(body: &str, format: SnippetFormat) -> Option<String> {
    match format {
        SnippetFormat::Plain => None,
        SnippetFormat::Markdown => {
            let lines: Vec<String> = body.lines().map(render_inline_markdown).collect();
            Some(lines.join("<br>"))
        }
        SnippetFormat::Html => Some(sanitize_html(body)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn document(id: &str, keyword: &str) -> ContentDocument {
        ContentDocument {
            entry: Entry {
                id: id.into(),
                kind: EntryKind::Snippet,
                title: "Title".into(),
                subtitle: "".into(),
                target: "body".into(),
            },
            metadata: ContentMetadata {
                tags: vec!["Work".into()],
                snippet_keyword: keyword.into(),
                ..Default::default()
            },
        }
    }
    fn store() -> Store {
        Store::open(std::path::Path::new(":memory:")).unwrap()
    }

    #[test]
    fn codec_is_strict_and_preserves_legacy_wire() {
        let mut doc = document("one", ";one");
        let value = encode_content_document(&doc).unwrap();
        assert_eq!(decode_content_document(value.clone()).unwrap(), doc);
        assert!(serde_json::from_value::<Entry>(value.clone()).is_err());
        for (path, value) in [("version", json!(3)), ("extra", json!(true))] {
            let mut invalid = value_for(&doc);
            invalid[path] = value;
            assert!(decode_content_document(invalid).is_err());
        }
        let mut invalid = value_for(&doc);
        invalid["entry"]["future"] = json!(1);
        assert!(decode_content_document(invalid).is_err());
        let mut invalid = value_for(&doc);
        invalid["metadata"]["future"] = json!(1);
        assert!(decode_content_document(invalid).is_err());
        doc.metadata = ContentMetadata::default();
        let legacy = encode_content_document(&doc).unwrap();
        assert_eq!(legacy, serde_json::to_value(&doc.entry).unwrap());
        assert_eq!(decode_content_document(legacy.clone()).unwrap(), doc);
        let mut invalid = legacy;
        invalid["future"] = json!(1);
        assert!(decode_content_document(invalid).is_err());
    }
    fn value_for(doc: &ContentDocument) -> Value {
        encode_content_document(doc).unwrap()
    }

    #[test]
    fn validates_limits_and_kinds() {
        let mut doc = document("a", ";a");
        for tags in [
            vec![" ".into()],
            vec!["x".repeat(129)],
            vec!["x".into(), "x".into()],
            (0..33).map(|i| i.to_string()).collect(),
        ] {
            doc.metadata.tags = tags;
            assert!(encode_content_document(&doc).is_err());
        }
        doc.metadata.tags.clear();
        doc.entry.kind = EntryKind::Quicklink;
        assert!(encode_content_document(&doc).is_err());
        doc.entry.kind = EntryKind::Snippet;
        doc.metadata.snippet_keyword = "a b".into();
        assert!(encode_content_document(&doc).is_err());
    }

    #[test]
    fn local_metadata_is_atomic_pending_and_survives_legacy_upserts() {
        let store = store();
        let mut doc = document("a", ";a");
        store.upsert_content_document(&doc).unwrap();
        let change = store
            .pending_content_documents(EntryKind::Snippet)
            .unwrap()
            .remove(0);
        store.mark_uploaded("a", 1, change.local_version).unwrap();
        doc.metadata.tags.push("Personal".into());
        store.upsert_content_document(&doc).unwrap();
        assert_eq!(
            store.pending_content_documents(EntryKind::Snippet).unwrap()[0]
                .document
                .as_ref(),
            Some(&doc)
        );
        store.upsert(&doc.entry).unwrap();
        store.upsert_snippet_with_keyword(&doc.entry, ";a").unwrap();
        assert_eq!(store.content_document("a").unwrap(), Some(doc.clone()));
        let other = document("b", ";b");
        store.upsert_content_document(&other).unwrap();
        doc.entry.target = "changed".into();
        doc.metadata.snippet_keyword = ";b".into();
        doc.metadata.tags.clear();
        assert!(store.upsert_content_document(&doc).is_err());
        assert_eq!(
            store.content_document("a").unwrap().unwrap().entry.target,
            "body"
        );
        assert_eq!(
            store
                .content_document("a")
                .unwrap()
                .unwrap()
                .metadata
                .tags
                .len(),
            2
        );
        store.delete("a").unwrap();
        assert!(store.content_document("a").unwrap().is_none());
        assert!(store.snippet_keyword("a").unwrap().is_none());
    }

    #[test]
    fn conflicts_preserve_same_keyword_without_stealing_registration() {
        let store = store();
        let local = document("a", ";same");
        store.upsert_content_document(&local).unwrap();
        let mut remote = local.clone();
        remote.metadata.tags = vec!["remote".into()];
        store
            .merge_sync_content_document("snippets", EntryKind::Snippet, "a", Some(&remote), 1)
            .unwrap();
        assert_eq!(store.cursor("snippets").unwrap(), 1);
        assert_eq!(store.content_document("a").unwrap(), Some(remote));
        assert!(store.snippet_keyword_is_active("a").unwrap());
        let pending = store.pending_content_documents(EntryKind::Snippet).unwrap();
        let mut copy = pending.iter().find_map(|p| p.document.clone()).unwrap();
        assert_eq!(copy.metadata, local.metadata);
        assert!(!store.snippet_keyword_is_active(&copy.entry.id).unwrap());
        copy.entry.title = "updated".into();
        store.upsert(&copy.entry).unwrap();
        assert_eq!(
            store.content_document(&copy.entry.id).unwrap(),
            Some(copy.clone())
        );
        copy.metadata.tags.push("edited".into());
        store.upsert_content_document(&copy).unwrap();
        assert!(!store.snippet_keyword_is_active(&copy.entry.id).unwrap());
        assert!(store.set_snippet_keyword(&copy.entry.id, ";same").is_err());
        assert_eq!(
            store.content_document(&copy.entry.id).unwrap(),
            Some(copy.clone())
        );
        store.set_snippet_keyword(&copy.entry.id, ";other").unwrap();
        assert!(store.snippet_keyword_is_active(&copy.entry.id).unwrap());
    }

    #[test]
    fn shared_duplicate_retains_requested_keyword_and_revocation_snapshot() {
        let store = store();
        let source = document("local", ";same");
        store.upsert_content_document(&source).unwrap();
        let imported = store
            .import_shared_content_document("account", "team", document("remote", ";same"))
            .unwrap();
        assert_eq!(
            store.content_document(&imported.entry.id).unwrap(),
            Some(imported.clone())
        );
        assert!(!store.snippet_keyword_is_active(&imported.entry.id).unwrap());
        assert!(store.snippet_keyword_is_active("local").unwrap());
        assert_eq!(
            store
                .reconcile_shared_imports("account", "team", &[])
                .unwrap()
                .removed,
            1
        );
        assert!(store.snippet_keyword_is_active("local").unwrap());
    }

    #[test]
    fn disabled_state_survives_remote_deferral_and_reactivation() {
        let store = store();
        let original = document("a", ";old");
        store.upsert_content_document(&original).unwrap();
        store.set_snippet_expansion_enabled("a", false).unwrap();
        let pending = store.pending_content_documents(EntryKind::Snippet).unwrap();
        store
            .mark_uploaded("a", 1, pending[0].local_version)
            .unwrap();
        store
            .upsert_content_document(&document("b", ";taken"))
            .unwrap();
        let mut remote = original.clone();
        remote.metadata.snippet_keyword = ";taken".into();
        store
            .merge_sync_content_document("snippets", EntryKind::Snippet, "a", Some(&remote), 2)
            .unwrap();
        assert!(!store.snippet_keyword_is_active("a").unwrap());
        assert_eq!(store.content_document("a").unwrap(), Some(remote));
        store.set_snippet_keyword("a", ";new").unwrap();
        assert_eq!(store.snippet_expansion_enabled("a").unwrap(), Some(false));
        assert_eq!(
            store.snippet_keyword("b").unwrap().as_deref(),
            Some(";taken")
        );
    }

    #[test]
    fn disabled_state_survives_remote_tombstone_conflict_copy() {
        let store = store();
        let doc = document("a", ";old");
        store.upsert_content_document(&doc).unwrap();
        store.set_snippet_expansion_enabled("a", false).unwrap();
        store
            .merge_sync_content_document("snippets", EntryKind::Snippet, "a", None, 1)
            .unwrap();
        let copy = store
            .pending_content_documents(EntryKind::Snippet)
            .unwrap()
            .into_iter()
            .find_map(|c| c.document)
            .unwrap();
        assert_eq!(copy.metadata, doc.metadata);
        assert_eq!(
            store.snippet_expansion_enabled(&copy.entry.id).unwrap(),
            Some(false)
        );
    }

    #[test]
    fn old_database_keywords_queue_once_and_survive_legacy_remote_conflict() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("legacy.sqlite");
        let doc = document("old", ";old");
        {
            let store = Store::open(&path).unwrap();
            store
                .upsert_snippet_with_keyword(&doc.entry, ";old")
                .unwrap();
            let version = store.pending(EntryKind::Snippet).unwrap()[0].local_version;
            store.mark_uploaded("old", 1, version).unwrap();
            store.db.execute_batch("DROP TABLE content_migrations; DROP TABLE content_tags; DROP TABLE deferred_snippet_keywords;").unwrap();
        }
        {
            let store = Store::open(&path).unwrap();
            let pending = store.pending_content_documents(EntryKind::Snippet).unwrap();
            assert_eq!(pending.len(), 1);
            assert_eq!(
                pending[0]
                    .document
                    .as_ref()
                    .unwrap()
                    .metadata
                    .snippet_keyword,
                ";old"
            );
            let mut remote = doc.entry.clone();
            remote.target = "remote body".into();
            let remote_doc = ContentDocument {
                entry: remote,
                metadata: ContentMetadata::default(),
            };
            store
                .merge_sync_content_document(
                    "snippets",
                    EntryKind::Snippet,
                    "old",
                    Some(&remote_doc),
                    2,
                )
                .unwrap();
            let pending = store.pending_content_documents(EntryKind::Snippet).unwrap();
            assert_eq!(pending.len(), 1);
            let copy = pending[0].document.as_ref().unwrap();
            assert_eq!(copy.metadata.snippet_keyword, ";old");
            assert_eq!(copy.entry.target, "body");
            store
                .mark_uploaded(&pending[0].id, 3, pending[0].local_version)
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert!(store
            .pending_content_documents(EntryKind::Snippet)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn invalid_legacy_body_fails_safely_and_keyword_removal_recovers() {
        let store = store();
        let doc = document("a", ";old");
        store.upsert_content_document(&doc).unwrap();
        store
            .db
            .execute("UPDATE entries SET target='' WHERE id='a'", [])
            .unwrap();
        let snapshot = store
            .pending_content_documents(EntryKind::Snippet)
            .unwrap()
            .remove(0)
            .document
            .unwrap();
        let error = encode_content_document(&snapshot).unwrap_err().to_string();
        assert!(error.contains("remove the keyword or correct the expansion body"));
        assert_eq!(store.content_document("a").unwrap(), Some(snapshot.clone()));
        store.set_snippet_keyword("a", "").unwrap();
        let recovered = store
            .pending_content_documents(EntryKind::Snippet)
            .unwrap()
            .remove(0)
            .document
            .unwrap();
        assert_eq!(recovered.entry.target, "");
        assert!(encode_content_document(&recovered).is_ok());
    }

    #[test]
    fn sharing_revocation_preserves_metadata_customizations() {
        let store = store();
        let remote = document("remote", ";remote");
        let imported = store
            .import_shared_content_document("account", "team", remote.clone())
            .unwrap();
        assert_eq!(
            store.content_document(&imported.entry.id).unwrap(),
            Some(imported.clone())
        );
        let removed = store
            .reconcile_shared_imports("account", "team", &[])
            .unwrap();
        assert_eq!(removed.removed, 1);
        let mut imported = store
            .import_shared_content_document("account", "team", remote)
            .unwrap();
        imported.metadata.tags.push("mine".into());
        store.upsert_content_document(&imported).unwrap();
        let result = store
            .reconcile_shared_imports("account", "team", &[])
            .unwrap();
        assert_eq!(result.preserved, 1);
        assert_eq!(
            store.content_document(&imported.entry.id).unwrap(),
            Some(imported)
        );
    }

    #[test]
    fn tag_helpers_parse_store_and_enforce_kind_and_limits() {
        assert_eq!(
            parse_tags_csv(" dev, rust , , cli ").unwrap(),
            vec!["dev", "rust", "cli"]
        );
        assert!(parse_tags_csv("dup, dup").is_err());
        assert!(parse_tags_csv(&"a".repeat(129)).is_err());
        let many = (0..33).map(|i| format!("t{i}")).collect::<Vec<_>>().join(",");
        assert!(parse_tags_csv(&many).is_err());

        let store = store();
        store.upsert_content_document(&document("s1", ";s1")).unwrap();
        let ql = ContentDocument {
            entry: Entry {
                id: "q1".into(),
                kind: EntryKind::Quicklink,
                title: "Docs".into(),
                subtitle: "Open Quicklink".into(),
                target: "https://example.com".into(),
            },
            metadata: ContentMetadata::default(),
        };
        store.upsert_content_document(&ql).unwrap();
        store
            .set_content_tags("s1", &parse_tags_csv("work, template").unwrap())
            .unwrap();
        store
            .set_content_tags("q1", &parse_tags_csv("work, docs").unwrap())
            .unwrap();

        let all = store.all_content_tags().unwrap();
        assert_eq!(all.get("s1").unwrap(), &vec!["work".to_owned(), "template".to_owned()]);
        assert_eq!(all.get("q1").unwrap(), &vec!["work".to_owned(), "docs".to_owned()]);

        store.set_content_tags("s1", &[]).unwrap();
        assert!(!store.all_content_tags().unwrap().contains_key("s1"));

        let note = ContentDocument {
            entry: Entry {
                id: "n1".into(),
                kind: EntryKind::Note,
                title: "Note".into(),
                subtitle: "Open Note".into(),
                target: "hello".into(),
            },
            metadata: ContentMetadata::default(),
        };
        store.upsert_content_document(&note).unwrap();
        assert!(store.set_content_tags("n1", &["bad".into()]).is_err());
    }

    #[test]
    fn rich_snippet_html_sanitizes_xss_and_preserves_metadata_backward_compatibility() {
        let store = store();
        let mut md = document("rich-md", ";richmd");
        md.entry.target = "Hello **world** *team* `code` [docs](https://example.com) [bad](javascript:alert(1))".into();
        md.metadata.snippet_format = SnippetFormat::Markdown;
        store.upsert_content_document(&md).unwrap();

        let reloaded = store.content_document("rich-md").unwrap().unwrap();
        assert_eq!(reloaded.metadata.snippet_format, SnippetFormat::Markdown);
        let html = render_snippet_html(&reloaded.entry.target, reloaded.metadata.snippet_format).unwrap();
        assert!(html.contains("<strong>world</strong>"));
        assert!(html.contains("<em>team</em>"));
        assert!(html.contains("<code>code</code>"));
        assert!(html.contains("<a href=\"https://example.com\">docs</a>"));
        assert!(!html.contains("javascript:"));

        // Plain format omits snippet_format on JSON wire for backward compatibility.
        let mut plain = document("plain-wire", ";pw");
        plain.metadata.snippet_format = SnippetFormat::Plain;
        let wire = encode_content_document(&plain).unwrap();
        assert!(wire["metadata"].get("snippet_format").is_none());

        // Legacy payload without snippet_format decodes cleanly as Plain.
        let legacy_json = json!({
            "version": 2,
            "entry": { "id": "p2", "kind": "snippet", "title": "T", "subtitle": "", "target": "hi" },
            "metadata": { "tags": ["work"], "snippet_keyword": ";p2" }
        });
        assert_eq!(
            decode_content_document(legacy_json).unwrap().metadata.snippet_format,
            SnippetFormat::Plain
        );

        let unsafe_html = r#"<p onclick="alert(1)">Hello</p><script>evil()</script><a href="javascript:steal()">x</a><a href="https://safe.test">y</a>"#;
        let sanitized = render_snippet_html(unsafe_html, SnippetFormat::Html).unwrap();
        assert!(!sanitized.contains("<script"));
        assert!(!sanitized.contains("onclick"));
        assert!(!sanitized.contains("javascript:"));
        assert!(sanitized.contains("https://safe.test"));
        assert_eq!(render_snippet_html("plain", SnippetFormat::Plain), None);
    }
}
