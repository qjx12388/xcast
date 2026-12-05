//! Account-free plain Quicklink interchange. This format is not a backup.
use crate::{Entry, EntryKind, Store};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Transaction, TransactionBehavior};
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ITEMS: usize = 1000;

fn optional_string<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let value = String::deserialize(deserializer)?;
    Ok((!value.is_empty()).then_some(value))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuicklinkJson {
    pub name: String,
    pub link: String,
    #[serde(
        rename = "iconName",
        default,
        deserialize_with = "optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon_name: Option<String>,
    #[serde(
        rename = "openWith",
        default,
        deserialize_with = "optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub open_with: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ImportResult {
    pub imported: usize,
    pub skipped_duplicates: usize,
}

pub(crate) fn validate(items: &[QuicklinkJson]) -> Result<()> {
    if items.len() > MAX_ITEMS {
        bail!("at most 1000 Quicklinks are supported");
    }
    for item in items {
        if item.name.trim().is_empty() || item.name.len() > 512 {
            bail!("Quicklink name must be nonblank and at most 512 bytes");
        }
        if item.link.trim().is_empty()
            || item.link.len() > 1024 * 1024
            || item.link.chars().any(char::is_control)
        {
            bail!("Quicklink must be nonblank, at most 1 MiB, and contain no control characters");
        }
        for value in [&item.icon_name, &item.open_with].into_iter().flatten() {
            if value.len() > 1024 || value.chars().any(char::is_control) {
                bail!(
                    "Quicklink option must be at most 1024 bytes and contain no control characters"
                );
            }
        }
    }
    Ok(())
}
pub(crate) fn normalize(items: &mut [QuicklinkJson]) {
    for item in items {
        if item.icon_name.as_deref() == Some("") {
            item.icon_name = None;
        }
        if item.open_with.as_deref() == Some("") {
            item.open_with = None;
        }
    }
}

pub fn parse(bytes: &[u8]) -> Result<Vec<QuicklinkJson>> {
    if bytes.len() > MAX_BYTES {
        bail!("Quicklink JSON exceeds 8 MiB");
    }
    let mut items: Vec<QuicklinkJson> =
        serde_json::from_slice(bytes).context("invalid Quicklink JSON")?;
    validate(&items)?;
    normalize(&mut items);
    Ok(items)
}

pub fn read(path: &Path) -> Result<Vec<QuicklinkJson>> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    parse(&bytes)
}

pub fn write(path: &Path, items: &[QuicklinkJson]) -> Result<()> {
    validate(items)?;
    let mut normalized = items.to_vec();
    normalize(&mut normalized);
    struct Bounded(Vec<u8>);
    impl Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
                return Err(std::io::Error::other("Quicklink JSON exceeds 8 MiB"));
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
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(&bytes.0).and_then(|_| file.flush()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}

impl Store {
    pub fn import_quicklinks(&self, items: &[QuicklinkJson]) -> Result<ImportResult> {
        validate(items)?;
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let mut result = ImportResult::default();
        for item in items {
            let duplicate: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE kind='quicklink' AND title=?1 AND target=?2)", params![item.name, item.link], |r| r.get(0))?;
            if duplicate {
                result.skipped_duplicates += 1;
                continue;
            }
            let id = loop {
                let id = format!("link:{}", uuid::Uuid::new_v4());
                let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE id=?1 UNION ALL SELECT 1 FROM sync_items WHERE id=?1)", [&id], |r| r.get(0))?;
                if !exists {
                    break id;
                }
            };
            let entry = Entry {
                id,
                kind: EntryKind::Quicklink,
                title: item.name.clone(),
                subtitle: item.link.clone(),
                target: item.link.clone(),
            };
            Self::upsert_entry(&tx, &entry)?;
            let icon = item.icon_name.as_deref().filter(|v| !v.is_empty());
            let application = item.open_with.as_deref().filter(|v| !v.is_empty());
            if icon.is_some() || application.is_some() {
                tx.execute(
                    "INSERT INTO quicklink_metadata(id,icon,application) VALUES(?1,?2,?3)",
                    params![entry.id, icon, application],
                )?;
            }
            result.imported += 1;
        }
        tx.commit()?;
        Ok(result)
    }

    pub fn export_quicklinks(&self) -> Result<Vec<QuicklinkJson>> {
        let tx = self.db.unchecked_transaction()?;
        let ids = tx
            .prepare("SELECT id FROM entries WHERE kind='quicklink' ORDER BY title,id")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut result = Vec::with_capacity(ids.len());
        for id in ids {
            let doc = self
                .content_document(&id)?
                .context("Quicklink disappeared during export")?;
            if !doc.metadata.tags.is_empty()
                || (!doc.entry.subtitle.is_empty() && doc.entry.subtitle != doc.entry.target)
            {
                bail!("cannot export Quicklink with tags or subtitle in plain JSON");
            }
            let (icon_name, open_with) = self.quicklink_metadata(&id)?.unwrap_or_default();
            result.push(QuicklinkJson {
                name: doc.entry.title,
                link: doc.entry.target,
                icon_name,
                open_with,
            });
        }
        validate(&result)?;
        normalize(&mut result);
        tx.commit()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContentDocument, ContentMetadata};

    fn item(name: &str, link: &str) -> QuicklinkJson {
        QuicklinkJson {
            name: name.into(),
            link: link.into(),
            icon_name: Some("star".into()),
            open_with: Some("Safari".into()),
        }
    }
    fn store() -> Store {
        Store::open(Path::new(":memory:")).unwrap()
    }

    #[test]
    fn parse_literal_and_optional_fields() {
        let raw = r#"[{"name":"你好","link":"https://example.com/?q={Query}","iconName":"star","openWith":"Safari"},{"name":"Path","link":"/tmp/a b","iconName":"","openWith":""},{"name":"App","link":"app://open/{argument name=\"x\"}"}]"#;
        let values = parse(raw.as_bytes()).unwrap();
        assert_eq!(values[0], item("你好", "https://example.com/?q={Query}"));
        assert_eq!(values[1].link, "/tmp/a b");
        assert_eq!(values[1].icon_name, None);
        assert_eq!(values[2].link, "app://open/{argument name=\"x\"}");
        assert_eq!(
            parse(&serde_json::to_vec(&values).unwrap()).unwrap(),
            values
        );
    }

    #[test]
    fn reject_invalid_and_oversized_input() {
        for raw in [
            "{",
            "{}",
            "[1]",
            r#"[{"name":"x","link":"y","iconName":null}]"#,
            r#"[{"name":"x","link":"y","openWith":1}]"#,
            r#"[{"name":"x","link":"y","extra":true}]"#,
            r#"[{"name":" ","link":"y"}]"#,
            r#"[{"name":"x","link":" "}]"#,
            r#"[{"name":"x","link":"x\n"}]"#,
            r#"[{"name":"x","link":"x","iconName":"\t"}]"#,
        ] {
            assert!(parse(raw.as_bytes()).is_err(), "{raw}");
        }
        assert!(parse(&vec![b' '; MAX_BYTES + 1]).is_err());
        let store = store();
        assert!(store
            .import_quicklinks(&vec![item("x", "y"); MAX_ITEMS + 1])
            .is_err());
        assert!(store
            .import_quicklinks(&[item(&"x".repeat(513), "y")])
            .is_err());
        assert!(store
            .import_quicklinks(&[item("x", &"y".repeat(1024 * 1024 + 1))])
            .is_err());
        let mut value = item("x", "y");
        value.open_with = Some("a".repeat(1025));
        assert!(store.import_quicklinks(&[value]).is_err());
        assert!(store.export_quicklinks().unwrap().is_empty());
    }

    #[test]
    fn duplicate_import_preserves_original_and_syncs_new_entries() {
        let store = store();
        let original = item("same", "https://example.com");
        assert_eq!(
            store
                .import_quicklinks(std::slice::from_ref(&original))
                .unwrap()
                .imported,
            1
        );
        assert_eq!(store.list().unwrap()[0].subtitle, original.link);
        let mut duplicate = original.clone();
        duplicate.icon_name = Some("changed".into());
        let new = item("new", "app://example");
        assert_eq!(
            store
                .import_quicklinks(&[duplicate, new.clone(), new.clone()])
                .unwrap(),
            ImportResult {
                imported: 1,
                skipped_duplicates: 2
            }
        );
        assert_eq!(store.export_quicklinks().unwrap(), vec![new, original]);
        assert_eq!(
            store
                .pending_content_documents(EntryKind::Quicklink)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn database_failure_rolls_back_entries_metadata_and_sync() {
        let store = store();
        store.db.execute_batch("CREATE TRIGGER test_failure BEFORE INSERT ON entries WHEN NEW.title='bad' BEGIN SELECT RAISE(ABORT, 'failure'); END;").unwrap();
        assert!(store
            .import_quicklinks(&[item("good", "x"), item("bad", "y")])
            .is_err());
        for table in ["entries", "quicklink_metadata", "sync_items"] {
            let count: i64 = store
                .db
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }

    #[test]
    fn export_rejects_fields_the_format_cannot_preserve() {
        for (subtitle, tags) in [("subtitle", vec![]), ("", vec!["tag".into()])] {
            let store = store();
            store
                .upsert_content_document(&ContentDocument {
                    entry: Entry {
                        id: "one".into(),
                        kind: EntryKind::Quicklink,
                        title: "one".into(),
                        subtitle: subtitle.into(),
                        target: "url".into(),
                    },
                    metadata: ContentMetadata {
                        tags,
                        snippet_keyword: String::new(),
                        ..Default::default()
                    },
                })
                .unwrap();
            assert!(store.export_quicklinks().is_err());
        }
    }

    #[test]
    fn export_accepts_subtitle_derived_from_target() {
        let store = store();
        store
            .upsert_content_document(&ContentDocument {
                entry: Entry {
                    id: "one".into(),
                    kind: EntryKind::Quicklink,
                    title: "one".into(),
                    subtitle: "https://example.com".into(),
                    target: "https://example.com".into(),
                },
                metadata: ContentMetadata::default(),
            })
            .unwrap();
        let result = store.export_quicklinks().unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].link, "https://example.com");
    }

    #[test]
    fn file_roundtrip_is_private_bounded_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quicklinks.json");
        let values = vec![item("你好", "app://{query}")];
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
        let big_path = dir.path().join("big.json");
        let big = vec![item("x", &"\\".repeat(1024 * 1024)); 5];
        assert!(write(&big_path, &big).is_err());
        assert!(!big_path.exists());
    }
}
