use crate::{Entry, EntryKind, Store};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentMetadata {
    pub tags: Vec<String>,
    pub snippet_keyword: String,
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

fn validate(document: &ContentDocument) -> Result<()> {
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
    if document.entry.kind == EntryKind::Note && document.entry.target.len() > 1024 * 1024 {
        bail!("note body exceeds 1 MiB");
    }
    Ok(())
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
        };
        Ok(Some(ContentDocument { entry, metadata }))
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
}
