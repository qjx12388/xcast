use crate::{parse_arguments, EntryKind, Store};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TextExpansionSettings {
    pub enabled: bool,
    pub excluded_apps: Vec<String>,
}

impl Default for TextExpansionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            excluded_apps: [
                "com.apple.Terminal",
                "com.googlecode.iterm2",
                "com.1password.1password",
                "com.agilebits.onepassword7",
                "com.apple.systempreferences",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnippetExpansion {
    pub keyword: String,
    pub text: String,
    pub revision: String,
    pub requires_render: bool,
    #[serde(skip)]
    pub prepared: Option<crate::PreparedSnippet>,
}

pub(crate) fn validate_expansion(text: &str) -> Result<()> {
    if text.is_empty() || text.encode_utf16().count() > 16_384 {
        bail!("automatic expansion needs 1–16384 UTF-16 units");
    }
    parse_arguments(text)?;
    Ok(())
}

pub(crate) fn validate_keyword(keyword: &str, target: &str) -> Result<()> {
    if keyword.is_empty() { return Ok(()); }
    if !(2..=64).contains(&keyword.chars().count())
        || keyword.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        bail!("keyword must contain 2–64 visible characters without spaces");
    }
    validate_expansion(target)
}

impl Store {
    pub(crate) fn init_text_expansion(&self) -> Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS snippet_keywords (
                id TEXT PRIMARY KEY REFERENCES entries(id), keyword TEXT NOT NULL UNIQUE,
                enabled INTEGER NOT NULL DEFAULT 1
             );
             CREATE TABLE IF NOT EXISTS text_expansion_settings (
                id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL
             );
             CREATE TRIGGER IF NOT EXISTS delete_snippet_keyword AFTER DELETE ON entries
             BEGIN DELETE FROM snippet_keywords WHERE id=OLD.id; END;
             CREATE TRIGGER IF NOT EXISTS remove_non_snippet_keyword AFTER UPDATE OF kind ON entries
             WHEN NEW.kind != 'snippet'
             BEGIN DELETE FROM snippet_keywords WHERE id=NEW.id; END;",
        )?;
        Ok(())
    }

    pub fn snippet_keyword(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT keyword FROM snippet_keywords WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn snippet_expansion_enabled(&self, id: &str) -> Result<Option<bool>> {
        Ok(self
            .db
            .query_row(
                "SELECT enabled FROM snippet_keywords WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_snippet_expansion_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        if self.db.execute(
            "UPDATE snippet_keywords SET enabled=?2 WHERE id=?1",
            params![id, enabled],
        )? == 0
        {
            bail!("assign a snippet keyword first");
        }
        Ok(())
    }

    pub fn set_snippet_keyword(&self, id: &str, keyword: &str) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        let old = self.content_document(id)?.map(|doc| doc.metadata.snippet_keyword).unwrap_or_default();
        Self::set_snippet_keyword_in(&tx, id, keyword)?;
        if old != keyword {
            tx.execute("UPDATE sync_items SET pending=1, local_version=local_version+1 WHERE id=?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_snippet_with_keyword(&self, entry: &crate::Entry, keyword: &str) -> Result<()> {
        if entry.kind != EntryKind::Snippet {
            bail!("keywords can only be assigned to snippets");
        }
        let tx = self.db.unchecked_transaction()?;
        Self::upsert_entry(&tx, entry)?;
        Self::set_snippet_keyword_in(&tx, &entry.id, keyword)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn set_snippet_keyword_in(db: &Connection, id: &str, keyword: &str) -> Result<()> {
        let (kind, target): (String, String) = db.query_row(
            "SELECT kind, target FROM entries WHERE id=?1", [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?.context("snippet not found")?;
        if kind != EntryKind::Snippet.as_str() {
            bail!("keywords can only be assigned to snippets");
        }
        if keyword.is_empty() {
            db.execute("DELETE FROM snippet_keywords WHERE id=?1", [id])?;
            db.execute("DELETE FROM deferred_snippet_keywords WHERE id=?1", [id])?;
            return Ok(());
        }
        validate_keyword(keyword, &target)?;
        let deferred_enabled: Option<bool> = db.query_row("SELECT enabled FROM deferred_snippet_keywords WHERE id=?1", [id], |r| r.get(0)).optional()?;
        let result = db.execute(
            "INSERT INTO snippet_keywords(id,keyword) VALUES(?1,?2)
             ON CONFLICT(id) DO UPDATE SET keyword=excluded.keyword",
            params![id, keyword],
        );
        match result {
            Err(rusqlite::Error::SqliteFailure(ref error, _))
                if error.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
            {
                bail!("keyword is already assigned to another snippet")
            }
            result => { result?; }
        }
        if let Some(enabled) = deferred_enabled {
            db.execute("UPDATE snippet_keywords SET enabled=?2 WHERE id=?1", params![id, enabled])?;
        }
        db.execute("DELETE FROM deferred_snippet_keywords WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn text_expansion_settings(&self) -> Result<TextExpansionSettings> {
        let value: Option<String> = self
            .db
            .query_row(
                "SELECT value FROM text_expansion_settings WHERE id=1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(match value {
            Some(v) => serde_json::from_str(&v)?,
            None => TextExpansionSettings::default(),
        })
    }

    pub fn set_text_expansion_settings(&self, settings: &TextExpansionSettings) -> Result<()> {
        if settings.excluded_apps.len() > 100
            || settings.excluded_apps.iter().any(|id| {
                id.is_empty()
                    || id.len() > 255
                    || !id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
            })
        {
            bail!("use at most 100 application bundle IDs, each containing letters, digits, dots, hyphens or underscores");
        }
        self.db.execute("INSERT INTO text_expansion_settings VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET value=excluded.value", [serde_json::to_string(settings)?])?;
        Ok(())
    }

    pub fn snippet_expansions(&self) -> Result<Vec<SnippetExpansion>> {
        let mut stmt = self.db.prepare(
            "SELECT entries.id,entries.title,entries.subtitle,entries.target,
                    CASE WHEN snippet_keywords.enabled=1 THEN snippet_keywords.keyword END
             FROM entries LEFT JOIN snippet_keywords USING(id)
             WHERE entries.kind='snippet' ORDER BY snippet_keywords.keyword",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((crate::Entry { id: r.get(0)?, kind: EntryKind::Snippet, title: r.get(1)?, subtitle: r.get(2)?, target: r.get(3)? }, r.get::<_, Option<String>>(4)?))
        })?;
        let mut catalog = Vec::new();
        let mut records = Vec::new();
        for row in rows {
            let (entry, keyword) = row?;
            if let Some(keyword) = keyword {
                records.push(SnippetExpansion { keyword, text: entry.target.clone(), revision: String::new(), requires_render: false, prepared: None });
            }
            catalog.push(entry);
        }
        let mut result = Vec::new();
        for record in records {
            let mut record = record;
            let Ok(prepared) = Self::prepare_snippet_in(&record.text, &catalog) else { continue };
            record.text = prepared.text().to_owned();
            record.revision = prepared.revision();
            record.requires_render = prepared.requires_render();
            record.prepared = Some(prepared);
            // Synced or edited snippets can become malformed or exceed the native limit.
            if validate_expansion(&record.text).is_ok() {
                result.push(record);
                if result.len() > 1000 {
                    bail!("automatic expansion supports at most 1000 enabled keywords");
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;
    use std::path::Path;
    fn snippet(store: &Store, id: &str, target: &str) {
        store
            .upsert(&Entry {
                id: id.into(),
                kind: EntryKind::Snippet,
                title: id.into(),
                subtitle: "".into(),
                target: target.into(),
            })
            .unwrap();
    }
    #[test]
    fn keyword_records_preserve_reference_modifier_identity() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        snippet(&store, "child", "hello");
        snippet(&store, "upper", r#"{snippet name="child" | uppercase}"#);
        snippet(&store, "lower", r#"{snippet name="child" | lowercase}"#);
        store.set_snippet_keyword("upper", ";upper").unwrap();
        store.set_snippet_keyword("lower", ";lower").unwrap();
        let records = store.snippet_expansions().unwrap();
        assert_eq!(records[0].text, records[1].text);
        assert_ne!(records[0].revision, records[1].revision);
        assert!(records.iter().all(|record| record.requires_render));
        let upper = records.iter().find(|record| record.keyword == ";upper").unwrap();
        assert_eq!(upper.prepared.as_ref().unwrap().render_expansion(&[], "", "", None).unwrap(), "HELLO");
        assert!(serde_json::to_value(upper).unwrap().get("prepared").is_none());
    }

    #[test]
    fn expansion_resolves_leaf_references_and_skips_missing() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        snippet(&store, "child", "Hello {date}");
        snippet(&store, "parent", r#"{snippet name="child"}!"#);
        snippet(&store, "missing", r#"{snippet name="absent"}"#);
        store.set_snippet_keyword("parent", ";parent").unwrap();
        store.set_snippet_keyword("missing", ";missing").unwrap();
        let records = store.snippet_expansions().unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].text, "Hello {date}!");
    }

    #[test]
    fn keywords_are_unique_local_and_cleaned_up() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        snippet(&store, "s1", "你好 👋");
        snippet(&store, "s2", "second");
        let pending = store.pending(EntryKind::Snippet).unwrap().len();
        store.set_snippet_keyword("s1", ";hello").unwrap();
        assert_eq!(store.pending(EntryKind::Snippet).unwrap().len(), pending);
        assert_eq!(store.set_snippet_keyword("s2", ";hello").unwrap_err().to_string(),
            "keyword is already assigned to another snippet");
        assert_eq!(store.snippet_expansions().unwrap()[0].text, "你好 👋");
        store.set_snippet_keyword("s1", ";hi").unwrap();
        store.set_snippet_keyword("s2", ";hello").unwrap();
        store.delete("s1").unwrap();
        assert!(store.snippet_keyword("s1").unwrap().is_none());
        store.set_snippet_keyword("s2", "").unwrap();
        assert!(store.snippet_expansions().unwrap().is_empty());
    }
    #[test]
    fn unsafe_or_ambiguous_expansions_are_rejected() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        snippet(&store, "s", "literal");
        for keyword in ["a", "a b", "a\nb"] {
            assert!(store.set_snippet_keyword("s", keyword).is_err());
        }
        assert!(store.set_snippet_keyword("s", &"x".repeat(65)).is_err());
        store.set_snippet_keyword("s", "中文").unwrap();
        store.set_snippet_keyword("s", ";ok").unwrap();
        snippet(&store, "s", "{argument name=\"name\"}");
        assert_eq!(store.snippet_expansions().unwrap().len(), 1);
        assert!(store.set_snippet_keyword("s", ";ok").is_ok());
        snippet(&store, "s", "{argument name=bad}");
        assert!(store.snippet_expansions().unwrap().is_empty());
        assert!(store.set_snippet_keyword("s", ";bad").is_err());
        snippet(&store, "s", &"😀".repeat(8193));
        assert!(store.snippet_expansions().unwrap().is_empty());
    }

    #[test]
    fn snippet_enable_is_local_and_survives_keyword_edits() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        snippet(&store, "s", "hello");
        assert_eq!(store.snippet_expansion_enabled("s").unwrap(), None);
        assert!(store.set_snippet_expansion_enabled("s", false).is_err());
        store.set_snippet_keyword("s", "中文").unwrap();
        assert_eq!(store.snippet_expansion_enabled("s").unwrap(), Some(true));
        store.set_snippet_expansion_enabled("s", false).unwrap();
        store.set_snippet_keyword("s", "你好").unwrap();
        assert!(store.snippet_expansions().unwrap().is_empty());
        store.set_snippet_expansion_enabled("s", true).unwrap();
        assert_eq!(store.snippet_expansions().unwrap()[0].keyword, "你好");
    }

    #[test]
    fn snippet_and_keyword_save_rolls_back_together() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let entry = |id: &str, target: &str| Entry {
            id: id.into(), kind: EntryKind::Snippet, title: id.into(),
            subtitle: String::new(), target: target.into(),
        };
        let original = entry("existing", "original");
        store.upsert_snippet_with_keyword(&original, ";existing").unwrap();
        store.set_snippet_expansion_enabled("existing", false).unwrap();
        let sync_version = || -> i64 {
            store.db.query_row("SELECT local_version FROM sync_items WHERE id='existing'", [], |r| r.get(0)).unwrap()
        };
        let version = sync_version();
        for keyword in ["x", ";existing"] {
            assert!(store.upsert_snippet_with_keyword(&entry("new", "new body"), keyword).is_err());
            assert!(!store.list().unwrap().iter().any(|e| e.id == "new"));
            assert_eq!(store.db.query_row("SELECT count(*) FROM sync_items WHERE id='new'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        }
        store.upsert_snippet_with_keyword(&entry("other", "other"), ";other").unwrap();
        for keyword in ["x", ";other"] {
            assert!(store.upsert_snippet_with_keyword(&entry("existing", "changed"), keyword).is_err());
            assert_eq!(store.list().unwrap().into_iter().find(|e| e.id == "existing"), Some(original.clone()));
            assert_eq!(store.snippet_keyword("existing").unwrap().as_deref(), Some(";existing"));
            assert_eq!(sync_version(), version);
        }
        store.upsert_snippet_with_keyword(&entry("existing", "changed"), ";changed").unwrap();
        assert_eq!(store.snippet_expansion_enabled("existing").unwrap(), Some(false));
        assert_eq!(store.snippet_keyword("existing").unwrap().as_deref(), Some(";changed"));
        store.upsert_snippet_with_keyword(&entry("existing", "changed again"), "").unwrap();
        assert_eq!(store.snippet_keyword("existing").unwrap(), None);
        assert!(sync_version() > version);
    }
    #[test]
    fn expansion_settings_are_opt_in_and_persist() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut settings = store.text_expansion_settings().unwrap();
        assert!(!settings.enabled);
        assert!(settings
            .excluded_apps
            .contains(&"com.googlecode.iterm2".into()));
        settings.enabled = true;
        store.set_text_expansion_settings(&settings).unwrap();
        assert_eq!(store.text_expansion_settings().unwrap(), settings);
        settings.excluded_apps.push("invalid bundle id".into());
        assert!(store.set_text_expansion_settings(&settings).is_err());
    }

    #[test]
    fn keyword_limit_counts_valid_expansions_without_hiding_later_records() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let tx = store.db.unchecked_transaction().unwrap();
        for i in 0..1000 {
            tx.execute(
                "INSERT INTO entries(id,kind,title,target) VALUES(?1,'snippet',?1,'hello')",
                [format!("s{i:04}")],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO snippet_keywords(id,keyword) VALUES(?1,?1)",
                [format!("s{i:04}")],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        assert_eq!(store.snippet_expansions().unwrap().len(), 1000);
        for i in 1000..1002 {
            snippet(&store, &format!("s{i:04}"), "hello");
            store
                .set_snippet_keyword(&format!("s{i:04}"), &format!("s{i:04}"))
                .unwrap();
        }
        assert!(store.snippet_expansions().is_err());
        // An edit/sync can turn existing keyword entries into malformed templates.
        store
            .db
            .execute(
                "UPDATE entries SET target='{argument' WHERE id != 's1001'",
                [],
            )
            .unwrap();
        let remaining = store.snippet_expansions().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].keyword, "s1001");
    }
}
