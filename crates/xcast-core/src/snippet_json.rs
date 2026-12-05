//! Account-free plain snippet interchange. This format is not a backup.
use crate::{ContentDocument, ContentMetadata, Entry, EntryKind, Store};
use anyhow::{bail, Context, Result};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ITEMS: usize = 1000;

fn present_keyword<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let value = String::deserialize(deserializer)?;
    Ok((!value.is_empty()).then_some(value))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnippetJson {
    pub name: String,
    pub text: String,
    #[serde(
        default,
        deserialize_with = "present_keyword",
        skip_serializing_if = "Option::is_none"
    )]
    pub keyword: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ImportResult {
    pub imported: usize,
    pub inactive_keywords: usize,
}

pub(crate) fn validate(items: &[SnippetJson]) -> Result<()> {
    if items.len() > MAX_ITEMS {
        bail!("at most 1000 snippets are supported");
    }
    for item in items {
        if item.name.trim().is_empty() || item.name.len() > 512 {
            bail!("snippet name must be nonblank and at most 512 bytes");
        }
        if item.text.len() > 1024 * 1024 {
            bail!("snippet text exceeds 1 MiB");
        }
        if let Some(keyword) = item.keyword.as_deref().filter(|k| !k.is_empty()) {
            crate::text_expansion::validate_keyword(keyword, &item.text)?;
        }
    }
    Ok(())
}

pub(crate) fn normalize(items: &mut [SnippetJson]) {
    for item in items {
        if item.keyword.as_deref() == Some("") {
            item.keyword = None;
        }
    }
}

pub fn parse(bytes: &[u8]) -> Result<Vec<SnippetJson>> {
    if bytes.len() > MAX_BYTES {
        bail!("snippet JSON exceeds 8 MiB");
    }
    let mut items: Vec<SnippetJson> =
        serde_json::from_slice(bytes).context("invalid snippet JSON")?;
    validate(&items)?;
    normalize(&mut items);
    Ok(items)
}

pub fn read(path: &Path) -> Result<Vec<SnippetJson>> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    parse(&bytes)
}

pub fn write(path: &Path, items: &[SnippetJson]) -> Result<()> {
    validate(items)?;
    let mut normalized = items.to_vec();
    normalize(&mut normalized);
    struct Bounded(Vec<u8>);
    impl Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
                return Err(std::io::Error::other("snippet JSON exceeds 8 MiB"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut bytes = Bounded(Vec::new());
    serde_json::to_writer_pretty(&mut bytes, &normalized)?;
    bytes.write_all(b"\n")?;
    let bytes = bytes.0;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(&bytes).and_then(|_| file.flush()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}

impl Store {
    pub fn import_snippets(&self, items: &[SnippetJson]) -> Result<ImportResult> {
        validate(items)?;
        let tx = self.db.unchecked_transaction()?;
        let mut result = ImportResult::default();
        for item in items {
            let id = loop {
                let id = format!("snippet:{}", uuid::Uuid::new_v4());
                let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE id=?1 UNION ALL SELECT 1 FROM sync_items WHERE id=?1)", [&id], |r| r.get(0))?;
                if !exists {
                    break id;
                }
            };
            let doc = ContentDocument {
                entry: Entry {
                    id,
                    kind: EntryKind::Snippet,
                    title: item.name.clone(),
                    subtitle: String::new(),
                    target: item.text.clone(),
                },
                metadata: ContentMetadata {
                    tags: Vec::new(),
                    snippet_keyword: item.keyword.clone().unwrap_or_default(),
                    ..Default::default()
                },
            };
            Self::upsert_entry(&tx, &doc.entry)?;
            Self::apply_content_metadata(&tx, &doc, true)?;
            if !doc.metadata.snippet_keyword.is_empty() {
                let active: Option<String> = tx
                    .query_row(
                        "SELECT keyword FROM snippet_keywords WHERE id=?1",
                        [&doc.entry.id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if active.is_none() {
                    result.inactive_keywords += 1;
                }
            }
            result.imported += 1;
        }
        tx.commit()?;
        Ok(result)
    }

    pub fn export_snippets(&self) -> Result<Vec<SnippetJson>> {
        let tx = self.db.unchecked_transaction()?;
        let ids = tx
            .prepare("SELECT id FROM entries WHERE kind='snippet' ORDER BY title,id")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut result = Vec::with_capacity(ids.len());
        for id in ids {
            let doc = self
                .content_document(&id)?
                .context("snippet disappeared during export")?;
            if !doc.metadata.tags.is_empty() {
                bail!("cannot export snippet with tags in plain JSON");
            }
            result.push(SnippetJson {
                name: doc.entry.title,
                text: doc.entry.target,
                keyword: (!doc.metadata.snippet_keyword.is_empty())
                    .then_some(doc.metadata.snippet_keyword),
            });
        }
        validate(&result)?;
        tx.commit()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippet(name: &str, keyword: Option<&str>) -> SnippetJson {
        SnippetJson {
            name: name.into(),
            text: "line 1\n你好 {date}\n{argument name=\"n\"}".into(),
            keyword: keyword.map(str::to_owned),
        }
    }
    fn store() -> Store {
        Store::open(Path::new(":memory:")).unwrap()
    }

    #[test]
    fn parse_unicode_multiline_literals_and_optional_keyword() {
        let bytes = r#"[{"name":"Hello","text":"line 1\n你好 {date}\n{argument name=\"n\"}","keyword":";hi"},{"name":"No key","text":""},{"name":"Empty","text":"ok","keyword":""}]"#;
        let items = parse(bytes.as_bytes()).unwrap();
        assert_eq!(items[0], snippet("Hello", Some(";hi")));
        assert_eq!(items[1].keyword, None);
        assert_eq!(items[2].keyword, None);
    }

    #[test]
    fn reject_invalid_documents_before_import() {
        for raw in [
            r#"{}"#,
            r#"[1]"#,
            r#"[{"name":"x","text":"x","keyword":null}]"#,
            r#"[{"name":"x","text":"x","future":1}]"#,
            r#"[{"name":" ","text":"x"}]"#,
            r#"[{"name":"x","text":"x","keyword":"a b"}]"#,
            "[",
        ] {
            assert!(parse(raw.as_bytes()).is_err(), "{raw}");
        }
        assert!(parse(&vec![b' '; MAX_BYTES + 1]).is_err());
        let store = store();
        let invalid = vec![snippet("good", Some(";good")), snippet(" ", None)];
        assert!(store.import_snippets(&invalid).is_err());
        assert!(store.export_snippets().unwrap().is_empty());
        assert!(store
            .import_snippets(&vec![snippet("x", None); MAX_ITEMS + 1])
            .is_err());
        assert!(store
            .import_snippets(&[SnippetJson {
                name: "x".into(),
                text: "x".repeat(1024 * 1024 + 1),
                keyword: None
            }])
            .is_err());
    }

    #[test]
    fn duplicates_import_as_distinct_entries_with_requested_keyword() {
        let store = store();
        let items = vec![
            snippet("same", Some(";same")),
            snippet("same", Some(";same")),
        ];
        assert_eq!(
            store.import_snippets(&items).unwrap(),
            ImportResult {
                imported: 2,
                inactive_keywords: 1
            }
        );
        let pending = store.pending_content_documents(EntryKind::Snippet).unwrap();
        assert_eq!(pending.len(), 2);
        assert_ne!(pending[0].id, pending[1].id);
        assert!(pending
            .iter()
            .all(|p| p.document.as_ref().unwrap().metadata.snippet_keyword == ";same"));
        assert_eq!(store.export_snippets().unwrap(), items);
    }

    #[test]
    fn database_failure_rolls_back_every_import() {
        let store = store();
        store.db.execute_batch("CREATE TRIGGER test_failure BEFORE INSERT ON entries WHEN NEW.title='bad' BEGIN SELECT RAISE(ABORT, 'failure'); END;").unwrap();
        assert!(store
            .import_snippets(&[snippet("good", Some(";good")), snippet("bad", None)])
            .is_err());
        assert!(store.list().unwrap().is_empty());
        assert!(store
            .pending_content_documents(EntryKind::Snippet)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn tagged_content_cannot_be_exported() {
        let store = store();
        let entry = Entry {
            id: "one".into(),
            kind: EntryKind::Snippet,
            title: "one".into(),
            subtitle: "".into(),
            target: "body".into(),
        };
        store
            .upsert_content_document(&ContentDocument {
                entry,
                metadata: ContentMetadata {
                    tags: vec!["tag".into()],
                    snippet_keyword: String::new(),
                    ..Default::default()
                },
            })
            .unwrap();
        assert!(store.export_snippets().is_err());
    }

    #[test]
    fn file_roundtrip_is_private_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippets.json");
        let values = vec![snippet("unicode", Some(";hi")), snippet("other", None)];
        write(&path, &values).unwrap();
        assert_eq!(read(&path).unwrap(), values);
        let original = fs::read(&path).unwrap();
        assert!(write(&path, &[]).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let oversized_path = dir.path().join("large.json");
        let big = vec![
            SnippetJson {
                name: "big".into(),
                text: "\n".repeat(1024 * 1024),
                keyword: None
            };
            5
        ];
        assert!(write(&oversized_path, &big).is_err());
        assert!(!oversized_path.exists());
    }
}
