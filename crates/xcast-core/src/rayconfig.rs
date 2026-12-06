//! Account-free portable JSON `.rayconfig` bundle interchange and standalone Raycast
//! Snippets / Quicklinks JSON auto-detection. Secrets, tokens, clipboard, and AI history
//! are never exported.

use crate::notes::NoteSort;
use crate::quicklink_json::QuicklinkJson;
use crate::snippet_json::SnippetJson;
use crate::{EntryKind, LauncherPreference, Store};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;

pub const MAX_RAYCONFIG_BYTES: usize = 16 * 1024 * 1024;
pub const RAYCONFIG_SCHEMA_VERSION: u32 = 1;
const RAYCONFIG_BINARY_ERR: &str = "Encrypted or binary .rayconfig archives cannot be imported directly. Export unencrypted JSON snippets/quicklinks or an XCast .rayconfig JSON bundle instead.";

fn default_schema_version() -> u32 {
    RAYCONFIG_SCHEMA_VERSION
}

fn default_format() -> String {
    "xcast-rayconfig-json".to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RayconfigNote {
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RayconfigPreference {
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub hotkey: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RayconfigBundle {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default)]
    pub snippets: Vec<SnippetJson>,
    #[serde(default, alias = "quickLinks")]
    pub quicklinks: Vec<QuicklinkJson>,
    #[serde(default)]
    pub notes: Vec<RayconfigNote>,
    #[serde(default, alias = "commandPreferences")]
    pub preferences: BTreeMap<String, RayconfigPreference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "windowGaps")]
    pub window_gaps: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "windowLayouts")]
    pub window_layouts: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "compactMode")]
    pub compact_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "scheduleMenubar")]
    pub schedule_menubar: Option<bool>,
}

impl Default for RayconfigBundle {
    fn default() -> Self {
        Self {
            schema_version: RAYCONFIG_SCHEMA_VERSION,
            format: default_format(),
            snippets: Vec::new(),
            quicklinks: Vec::new(),
            notes: Vec::new(),
            preferences: BTreeMap::new(),
            colors: None,
            window_gaps: None,
            window_layouts: None,
            compact_mode: None,
            schedule_menubar: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RayconfigImportReport {
    pub snippets_imported: usize,
    pub snippets_inactive_keywords: usize,
    pub quicklinks_imported: usize,
    pub quicklinks_skipped_duplicates: usize,
    pub notes_imported: usize,
    pub notes_skipped_duplicates: usize,
    pub preferences_imported: usize,
    pub preferences_skipped: usize,
    pub detected_format: String,
}

impl RayconfigImportReport {
    pub fn total_imported(&self) -> usize {
        self.snippets_imported
            + self.quicklinks_imported
            + self.notes_imported
            + self.preferences_imported
    }

    pub fn summary(&self) -> String {
        format!(
            "Imported {} items ({}) · {} snippets ({} inactive kw), {} quicklinks ({} skipped), {} notes ({} skipped), {} preferences ({} skipped)",
            self.total_imported(),
            self.detected_format,
            self.snippets_imported,
            self.snippets_inactive_keywords,
            self.quicklinks_imported,
            self.quicklinks_skipped_duplicates,
            self.notes_imported,
            self.notes_skipped_duplicates,
            self.preferences_imported,
            self.preferences_skipped,
        )
    }
}

pub fn parse_rayconfig_bytes(bytes: &[u8]) -> Result<(RayconfigBundle, String)> {
    ensure!(
        bytes.len() <= MAX_RAYCONFIG_BYTES,
        "rayconfig file exceeds 16 MiB limit"
    );
    if bytes.contains(&0)
        || bytes.starts_with(&[0x1f, 0x8b])
        || bytes.starts_with(b"PK\x03\x04")
    {
        bail!("{RAYCONFIG_BINARY_ERR}");
    }
    let Ok(raw_str) = std::str::from_utf8(bytes) else {
        bail!("{RAYCONFIG_BINARY_ERR}");
    };
    let text = raw_str.trim_start_matches('\u{feff}').trim();
    let Some(first_byte) = text.as_bytes().first().copied() else {
        bail!("Invalid .rayconfig JSON: file is empty");
    };
    if first_byte != b'{' && first_byte != b'[' {
        bail!("{RAYCONFIG_BINARY_ERR}");
    }

    let value: Value = serde_json::from_str(text).context("Invalid .rayconfig JSON")?;
    match value {
        Value::Array(items) => {
            if items.is_empty() {
                return Ok((RayconfigBundle::default(), "empty-json".to_owned()));
            }
            let looks_like_quicklinks = items
                .first()
                .and_then(Value::as_object)
                .is_some_and(|obj| obj.contains_key("link"));
            if looks_like_quicklinks {
                let quicklinks = crate::quicklink_json::parse(text.as_bytes())?;
                Ok((
                    RayconfigBundle {
                        quicklinks,
                        ..RayconfigBundle::default()
                    },
                    "raycast-quicklinks-json".to_owned(),
                ))
            } else {
                let snippets = crate::snippet_json::parse(text.as_bytes())?;
                Ok((
                    RayconfigBundle {
                        snippets,
                        ..RayconfigBundle::default()
                    },
                    "raycast-snippets-json".to_owned(),
                ))
            }
        }
        Value::Object(_) => {
            let mut bundle: RayconfigBundle =
                serde_json::from_str(text).context("Invalid .rayconfig bundle JSON")?;
            ensure!(
                bundle.schema_version >= 1 && bundle.schema_version <= RAYCONFIG_SCHEMA_VERSION,
                "Unsupported .rayconfig schema version {}",
                bundle.schema_version
            );
            if !bundle.snippets.is_empty() {
                crate::snippet_json::validate(&bundle.snippets)?;
                crate::snippet_json::normalize(&mut bundle.snippets);
            }
            if !bundle.quicklinks.is_empty() {
                crate::quicklink_json::validate(&bundle.quicklinks)?;
                crate::quicklink_json::normalize(&mut bundle.quicklinks);
            }
            Ok((bundle, "xcast-rayconfig-json".to_owned()))
        }
        _ => bail!("Invalid .rayconfig JSON root: expected object or array"),
    }
}

pub fn read_rayconfig_file(path: &Path) -> Result<(RayconfigBundle, String)> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_RAYCONFIG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    parse_rayconfig_bytes(&bytes)
}

pub fn write_rayconfig_file(bundle: &RayconfigBundle, path: &Path) -> Result<()> {
    ensure!(
        bundle.schema_version >= 1 && bundle.schema_version <= RAYCONFIG_SCHEMA_VERSION,
        "Unsupported .rayconfig schema version {}",
        bundle.schema_version
    );
    if !bundle.snippets.is_empty() {
        crate::snippet_json::validate(&bundle.snippets)?;
    }
    if !bundle.quicklinks.is_empty() {
        crate::quicklink_json::validate(&bundle.quicklinks)?;
    }
    let bytes = serde_json::to_vec_pretty(bundle)?;
    ensure!(
        bytes.len() <= MAX_RAYCONFIG_BYTES,
        "rayconfig file exceeds 16 MiB limit"
    );
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temp = parent.join(format!(".xcast-rayconfig-{}.tmp", uuid::Uuid::new_v4()));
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

impl Store {
    /// Export portable JSON `.rayconfig` items without secrets, tokens, clipboard, or AI history.
    pub fn export_rayconfig(&self) -> Result<RayconfigBundle> {
        let mut entries = self.list()?;
        entries.sort_by(|a, b| a.id.cmp(&b.id));

        let mut snippets = Vec::new();
        let mut quicklinks = Vec::new();
        for entry in entries {
            match entry.kind {
                EntryKind::Snippet => {
                    let keyword = self
                        .content_document(&entry.id)?
                        .map(|doc| doc.metadata.snippet_keyword)
                        .filter(|kw| !kw.is_empty());
                    snippets.push(SnippetJson {
                        name: entry.title,
                        text: entry.target,
                        keyword,
                    });
                }
                EntryKind::Quicklink => {
                    let (icon_name, open_with) =
                        self.quicklink_metadata(&entry.id)?.unwrap_or((None, None));
                    quicklinks.push(QuicklinkJson {
                        name: entry.title,
                        link: entry.target,
                        icon_name: icon_name.filter(|s| !s.is_empty()),
                        open_with: open_with.filter(|s| !s.is_empty()),
                    });
                }
                _ => {}
            }
        }

        let notes = self
            .list_notes(NoteSort::Manual)?
            .into_iter()
            .map(|rec| RayconfigNote {
                title: rec.entry.title,
                body: rec.entry.target,
                pinned: rec.pinned,
            })
            .collect();

        let preferences = self
            .launcher_preferences()?
            .into_iter()
            .filter(|(_, pref)| {
                !pref.alias.trim().is_empty() || !pref.hotkey.trim().is_empty() || pref.disabled
            })
            .map(|(id, pref)| {
                (
                    id,
                    RayconfigPreference {
                        alias: pref.alias,
                        hotkey: pref.hotkey,
                        disabled: pref.disabled,
                    },
                )
            })
            .collect();

        Ok(RayconfigBundle {
            schema_version: RAYCONFIG_SCHEMA_VERSION,
            format: default_format(),
            snippets,
            quicklinks,
            notes,
            preferences,
            ..RayconfigBundle::default()
        })
    }

    /// Import a parsed `.rayconfig` bundle or standalone Raycast Snippets / Quicklinks JSON.
    pub fn import_rayconfig(
        &self,
        bundle: &RayconfigBundle,
        detected_format: &str,
    ) -> Result<RayconfigImportReport> {
        let mut report = RayconfigImportReport {
            detected_format: detected_format.to_owned(),
            ..Default::default()
        };

        if !bundle.snippets.is_empty() {
            let res = self.import_snippets(&bundle.snippets)?;
            report.snippets_imported = res.imported;
            report.snippets_inactive_keywords = res.inactive_keywords;
        }
        if !bundle.quicklinks.is_empty() {
            let res = self.import_quicklinks(&bundle.quicklinks)?;
            report.quicklinks_imported = res.imported;
            report.quicklinks_skipped_duplicates = res.skipped_duplicates;
        }

        if !bundle.notes.is_empty() {
            let mut existing_notes: HashSet<(String, String)> = self
                .list_notes(NoteSort::Manual)?
                .into_iter()
                .map(|rec| (rec.entry.title.trim().to_owned(), rec.entry.target))
                .collect();
            for note in &bundle.notes {
                let title = note.title.trim();
                if title.is_empty() || !existing_notes.insert((title.to_owned(), note.body.clone())) {
                    report.notes_skipped_duplicates += 1;
                    continue;
                }
                self.save_note_record(None, title, &note.body, Some(note.pinned))?;
                report.notes_imported += 1;
            }
        }

        for (id, pref) in &bundle.preferences {
            if id.trim().is_empty()
                || (pref.alias.trim().is_empty() && pref.hotkey.trim().is_empty() && !pref.disabled)
            {
                report.preferences_skipped += 1;
                continue;
            }
            match self.set_launcher_preference(
                id,
                &LauncherPreference {
                    alias: pref.alias.clone(),
                    hotkey: pref.hotkey.clone(),
                    disabled: pref.disabled,
                },
            ) {
                Ok(()) => report.preferences_imported += 1,
                Err(_) => report.preferences_skipped += 1,
            }
        }

        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntryKind, LauncherPreference};

    #[test]
    fn rayconfig_exports_tagged_items_roundtrips_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let src_path = dir.path().join("src.sqlite");
        let src = Store::open(&src_path).unwrap();

        src.import_snippets(&[SnippetJson {
            name: "Greeting".into(),
            text: "Hello {cursor}".into(),
            keyword: Some("!hi".into()),
        }])
        .unwrap();
        let snip_id = src
            .list()
            .unwrap()
            .into_iter()
            .find(|e| e.kind == EntryKind::Snippet)
            .unwrap()
            .id;
        src.set_content_tags(&snip_id, &["work".to_owned()])
            .unwrap();

        src.import_quicklinks(&[QuicklinkJson {
            name: "Rust Docs".into(),
            link: "https://doc.rust-lang.org".into(),
            icon_name: Some("book-16".into()),
            open_with: Some("Safari".into()),
        }])
        .unwrap();
        let ql_id = src
            .list()
            .unwrap()
            .into_iter()
            .find(|e| e.kind == EntryKind::Quicklink)
            .unwrap()
            .id;

        src.save_note_record(None, "Scratch", "- [ ] ship rayconfig", Some(true))
            .unwrap();
        src.save_note_record(None, "Plain Note", "hello", Some(false))
            .unwrap();
        src.set_launcher_preference(
            &ql_id,
            &LauncherPreference {
                alias: "docs".into(),
                hotkey: "cmd+shift+d".into(),
                disabled: false,
            },
        )
        .unwrap();
        src.set_launcher_preference(
            "xcast:define-word",
            &LauncherPreference {
                alias: String::new(),
                hotkey: String::new(),
                disabled: true,
            },
        )
        .unwrap();

        let bundle = src.export_rayconfig().unwrap();
        assert_eq!(bundle.snippets.len(), 1);
        assert_eq!(bundle.snippets[0].keyword.as_deref(), Some("!hi"));
        assert_eq!(bundle.quicklinks.len(), 1);
        assert_eq!(bundle.quicklinks[0].icon_name.as_deref(), Some("book-16"));
        assert_eq!(bundle.quicklinks[0].open_with.as_deref(), Some("Safari"));
        assert_eq!(bundle.notes.len(), 2);
        assert!(bundle.notes.iter().any(|n| n.title == "Scratch" && n.pinned));
        assert_eq!(bundle.preferences[&ql_id].alias, "docs");

        let file_path = dir.path().join("export.rayconfig");
        write_rayconfig_file(&bundle, &file_path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let (loaded, fmt) = read_rayconfig_file(&file_path).unwrap();
        assert_eq!(fmt, "xcast-rayconfig-json");
        assert_eq!(loaded, bundle);

        let dst_path = dir.path().join("dst.sqlite");
        let dst = Store::open(&dst_path).unwrap();
        let first = dst.import_rayconfig(&loaded, &fmt).unwrap();
        assert_eq!(first.snippets_imported, 1);
        assert_eq!(first.quicklinks_imported, 1);
        assert_eq!(first.notes_imported, 2);
        assert_eq!(first.preferences_imported, 2);
        assert_eq!(dst.list_notes(NoteSort::Manual).unwrap().len(), 2);
        assert_eq!(dst.launcher_preferences().unwrap()[&ql_id].alias, "docs");
        assert!(dst.launcher_preferences().unwrap()["xcast:define-word"].disabled);

        // Re-importing the same bundle skips duplicate quicklinks and notes cleanly.
        let second = dst.import_rayconfig(&loaded, &fmt).unwrap();
        assert_eq!(second.quicklinks_imported, 0);
        assert_eq!(second.quicklinks_skipped_duplicates, 1);
        assert_eq!(second.notes_imported, 0);
        assert_eq!(second.notes_skipped_duplicates, 2);
    }

    #[test]
    fn autodetects_standalone_raycast_snippets_and_quicklinks_arrays() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).unwrap();

        let (snip_bundle, snip_fmt) = parse_rayconfig_bytes(
            br#"[{"name":"Sig","text":"Best, Corrin","keyword":"!sig"}]"#,
        )
        .unwrap();
        assert_eq!(snip_fmt, "raycast-snippets-json");
        let snip_report = store.import_rayconfig(&snip_bundle, &snip_fmt).unwrap();
        assert_eq!(snip_report.snippets_imported, 1);

        let (ql_bundle, ql_fmt) = parse_rayconfig_bytes(
            br#"[{"name":"Search","link":"https://example.com?q={query}","iconName":"globe-16"}]"#,
        )
        .unwrap();
        assert_eq!(ql_fmt, "raycast-quicklinks-json");
        let ql_report = store.import_rayconfig(&ql_bundle, &ql_fmt).unwrap();
        assert_eq!(ql_report.quicklinks_imported, 1);
    }

    #[test]
    fn rejects_binary_encrypted_rayconfig_and_oversized_inputs() {
        for sample in [
            b"\x1f\x8b\x08\x00rayconfig".as_slice(),
            b"PK\x03\x04encrypted".as_slice(),
            b"abc\x00def".as_slice(),
            &[0xff, 0xfe, 0x00],
            b"not json at all".as_slice(),
        ] {
            let err = parse_rayconfig_bytes(sample).unwrap_err().to_string();
            assert!(
                err.contains("Encrypted or binary .rayconfig archives cannot be imported directly"),
                "unexpected error for sample: {err}"
            );
        }

        let too_large = vec![b' '; MAX_RAYCONFIG_BYTES + 1];
        let err = parse_rayconfig_bytes(&too_large).unwrap_err().to_string();
        assert!(err.contains("16 MiB"));
    }

    #[test]
    fn rayconfig_optional_settings_fields_roundtrip_and_stay_backward_compatible() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("extended.rayconfig");

        let bundle = RayconfigBundle {
            colors: Some(serde_json::json!([
                {"id": "c1", "name": "Accent", "r": 255, "g": 102, "b": 0, "a": 255, "pinned": true}
            ])),
            window_gaps: Some(serde_json::json!({"outer": 12, "inner": 8})),
            window_layouts: Some(serde_json::json!([
                {"id": "l1", "name": "Coding", "slots": []}
            ])),
            compact_mode: Some(true),
            schedule_menubar: Some(false),
            ..RayconfigBundle::default()
        };

        write_rayconfig_file(&bundle, &file_path).unwrap();
        let (loaded, fmt) = read_rayconfig_file(&file_path).unwrap();
        assert_eq!(fmt, "xcast-rayconfig-json");
        assert_eq!(loaded, bundle);
        assert_eq!(loaded.compact_mode, Some(true));
        assert_eq!(loaded.schedule_menubar, Some(false));
        assert_eq!(loaded.window_gaps.as_ref().unwrap()["outer"], 12);

        // Legacy JSON omitting optional fields parses cleanly with None and omits them on serialize.
        let legacy_json = br#"{"schema_version":1,"format":"xcast-rayconfig-json","snippets":[],"quicklinks":[],"notes":[],"preferences":{}}"#;
        let (legacy, legacy_fmt) = parse_rayconfig_bytes(legacy_json).unwrap();
        assert_eq!(legacy_fmt, "xcast-rayconfig-json");
        assert!(legacy.colors.is_none());
        assert!(legacy.window_gaps.is_none());
        assert!(legacy.window_layouts.is_none());
        assert!(legacy.compact_mode.is_none());
        assert!(legacy.schedule_menubar.is_none());
        let serialized = serde_json::to_string(&legacy).unwrap();
        assert!(!serialized.contains("colors"));
        assert!(!serialized.contains("window_gaps"));
        assert!(!serialized.contains("window_layouts"));
        assert!(!serialized.contains("compact_mode"));
        assert!(!serialized.contains("schedule_menubar"));
    }
}
