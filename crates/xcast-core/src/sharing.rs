use crate::{Entry, EntryKind, Store, ContentDocument, ContentMetadata, encode_content_document, decode_content_document};
use anyhow::{bail, Result};
use rusqlite::params;
use serde::Serialize;

#[derive(Default, Serialize)]
pub struct RevocationResult {
    pub removed: usize,
    pub preserved: usize,
}

impl Store {
    pub(crate) fn init_sharing(&self) -> Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS shared_imports (
                local_id TEXT PRIMARY KEY, source TEXT NOT NULL, team TEXT NOT NULL,
                remote_id TEXT NOT NULL, snapshot TEXT NOT NULL
             );
             CREATE TRIGGER IF NOT EXISTS delete_shared_import AFTER DELETE ON entries
             BEGIN DELETE FROM shared_imports WHERE local_id=OLD.id; END;",
        )?;
        Ok(())
    }

    pub fn import_shared(&self, source: &str, team: &str, entry: Entry) -> Result<Entry> {
        Ok(self.import_shared_content_document(source, team, ContentDocument { entry, metadata: ContentMetadata::default() })?.entry)
    }

    pub fn import_shared_content_document(&self, source: &str, team: &str, mut document: ContentDocument) -> Result<ContentDocument> {
        validate_shared_entry(&document.entry)?;
        encode_content_document(&document)?;
        let remote_id = document.entry.id.clone();
        let prefix = if document.entry.kind == EntryKind::Quicklink { "link" } else { "snippet" };
        document.entry.id = format!("{prefix}:{}", uuid::Uuid::new_v4());
        document.entry.title.push_str(" (shared copy)");
        let tx = self.db.unchecked_transaction()?;
        Self::upsert_entry(&tx, &document.entry)?;
        Self::apply_content_metadata(&tx, &document, true)?;
        tx.execute(
            "INSERT INTO shared_imports(local_id,source,team,remote_id,snapshot) VALUES(?1,?2,?3,?4,?5)",
            params![document.entry.id, source, team, remote_id, serde_json::to_string(&encode_content_document(&document)?)?],
        )?;
        tx.commit()?;
        Ok(document)
    }

    pub fn shared_import_sources(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .db
            .prepare("SELECT DISTINCT source,team FROM shared_imports")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Apply an authoritative catalog; callers must not treat transport/auth failures as empty.
    pub fn reconcile_shared_imports(
        &self,
        source: &str,
        team: &str,
        active: &[String],
    ) -> Result<RevocationResult> {
        let tx = self.db.unchecked_transaction()?;
        let imports = tx.prepare("SELECT local_id,remote_id,snapshot FROM shared_imports WHERE source=?1 AND team=?2")?
            .query_map(params![source, team], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut result = RevocationResult::default();
        for (local, remote, snapshot) in imports {
            if active.contains(&remote) {
                continue;
            }
            let snapshot = decode_content_document(serde_json::from_str(&snapshot)?)?;
            let current = self.content_document(&local)?;
            // Local customization belongs to the recipient, including metadata and expansion keywords.
            if current.as_ref() == Some(&snapshot)
                && self.quicklink_metadata(&local)?.is_none()
            {
                tx.execute("INSERT INTO sync_items(id,kind,pending,deleted) VALUES(?1,?2,1,1)
                    ON CONFLICT(id) DO UPDATE SET pending=1,deleted=1,local_version=sync_items.local_version+1",
                    params![local, snapshot.entry.kind.as_str()])?;
                tx.execute("DELETE FROM entries WHERE id=?1", [&local])?;
                result.removed += 1;
            } else if current.is_some() {
                result.preserved += 1;
            }
            tx.execute("DELETE FROM shared_imports WHERE local_id=?1", [&local])?;
        }
        tx.commit()?;
        Ok(result)
    }
}

pub fn validate_shared_entry(entry: &Entry) -> Result<()> {
    if !matches!(entry.kind, EntryKind::Quicklink | EntryKind::Snippet) {
        bail!("only Quicklinks and Snippets can be shared");
    }
    if entry.title.trim().is_empty()
        || entry.title.len() > 512
        || entry.subtitle.len() > 4096
        || entry.target.is_empty()
        || entry.target.len() > 65_536
    {
        bail!("invalid shared item size or title");
    }
    if entry.kind == EntryKind::Quicklink
        && (!(entry.target.starts_with("https://")
            || entry.target.starts_with("http://")
            || entry.target.starts_with("mailto:"))
            || entry.target.chars().any(char::is_control))
    {
        bail!("shared Quicklinks must use HTTP, HTTPS or mailto");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_removes_only_unchanged_imports_in_the_matching_scope() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let remote = Entry {
            id: "remote".into(),
            kind: EntryKind::Snippet,
            title: "Greeting".into(),
            subtitle: "".into(),
            target: "hello".into(),
        };
        let first = store
            .import_shared("server/account", "team", remote.clone())
            .unwrap();
        let second = store
            .import_shared("server/account", "team", remote.clone())
            .unwrap();
        let mut edited = store
            .import_shared("server/account", "team", remote.clone())
            .unwrap();
        edited.target = "my text".into();
        store.upsert(&edited).unwrap();
        let keyword = store
            .import_shared("server/account", "team", remote.clone())
            .unwrap();
        store.set_snippet_keyword(&keyword.id, ";hello").unwrap();
        let other_account = store
            .import_shared("server/other-account", "team", remote.clone())
            .unwrap();
        let other_team = store
            .import_shared("server/account", "other-team", remote.clone())
            .unwrap();
        store.upsert(&remote).unwrap(); // An older independent copy has no provenance.
        assert_eq!(
            store
                .reconcile_shared_imports("server/account", "team", &["remote".into()])
                .unwrap()
                .removed,
            0
        );
        let result = store
            .reconcile_shared_imports("server/account", "team", &[])
            .unwrap();
        assert_eq!((result.removed, result.preserved), (2, 2));
        for entry in [&first, &second] {
            assert!(store.get(&entry.id).unwrap().is_none());
            let pending = store.pending(EntryKind::Snippet).unwrap();
            assert!(pending
                .iter()
                .any(|change| change.id == entry.id && change.entry.is_none()));
        }
        for entry in [&edited, &keyword, &other_account, &other_team, &remote] {
            assert_eq!(store.get(&entry.id).unwrap().as_ref(), Some(entry));
        }
        assert_eq!(
            store.snippet_keyword(&keyword.id).unwrap().as_deref(),
            Some(";hello")
        );
        assert_eq!(
            store
                .reconcile_shared_imports("server/account", "team", &[])
                .unwrap()
                .preserved,
            0
        );
    }

    #[test]
    fn tracked_imports_persist_and_preserve_quicklink_customizations() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("store.db");
        let entry;
        {
            let store = Store::open(&path).unwrap();
            entry = store
                .import_shared(
                    "server/account",
                    "team",
                    Entry {
                        id: "remote".into(),
                        kind: EntryKind::Quicklink,
                        title: "Docs".into(),
                        subtitle: "".into(),
                        target: "https://example.com".into(),
                    },
                )
                .unwrap();
            store
                .set_quicklink_metadata(&entry.id, None, Some("Safari"))
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.shared_import_sources().unwrap(),
            vec![("server/account".into(), "team".into())]
        );
        let result = store
            .reconcile_shared_imports("server/account", "team", &[])
            .unwrap();
        assert_eq!((result.removed, result.preserved), (0, 1));
        assert_eq!(store.get(&entry.id).unwrap(), Some(entry.clone()));
        let copy = store
            .import_shared("server/account", "team", entry)
            .unwrap();
        store.delete(&copy.id).unwrap();
        assert!(store.shared_import_sources().unwrap().is_empty());
    }

    #[test]
    fn sharing_rejects_executable_kinds_urls_and_oversized_items() {
        let mut entry = Entry {
            id: "local".into(),
            kind: EntryKind::Quicklink,
            title: "Docs".into(),
            subtitle: "".into(),
            target: "https://example.com/{query}".into(),
        };
        assert!(validate_shared_entry(&entry).is_ok());
        for target in [
            "file:///tmp/tool",
            "javascript:alert(1)",
            "xcast://run",
            "https://example.com/\n",
        ] {
            entry.target = target.into();
            assert!(validate_shared_entry(&entry).is_err());
        }
        entry.kind = EntryKind::Snippet;
        assert!(validate_shared_entry(&entry).is_ok());
        entry.target = "x".repeat(65_537);
        assert!(validate_shared_entry(&entry).is_err());
        entry.target = "text".into();
        entry.title = " ".into();
        assert!(validate_shared_entry(&entry).is_err());
        entry.title = "Title".into();
        entry.kind = EntryKind::Extension;
        assert!(validate_shared_entry(&entry).is_err());
    }
}
