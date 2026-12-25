use anyhow::Result;
use std::{
    collections::{HashMap, HashSet},
    env, fs, io,
    path::{Path, PathBuf},
};
use xcast_core::{Entry, EntryKind, Store};

struct ScanRoot {
    path: PathBuf,
    recursive: bool,
    filter_core_services: bool,
}

pub fn refresh(store: &Store) -> Result<usize> {
    refresh_with_status(store).map(|(count, _)| count)
}

/// Scans configured macOS application directories and returns `(indexed_count, changed)`,
/// where `changed` is true only if at least one application entry was added, updated, or removed.
#[allow(dead_code)]
pub fn refresh_with_status(store: &Store) -> Result<(usize, bool)> {
    let mut roots = vec![
        ScanRoot {
            path: PathBuf::from("/Applications"),
            recursive: true,
            filter_core_services: false,
        },
        ScanRoot {
            path: PathBuf::from("/System/Applications"),
            recursive: true,
            filter_core_services: false,
        },
        ScanRoot {
            path: PathBuf::from("/System/Library/CoreServices/Applications"),
            recursive: true,
            filter_core_services: false,
        },
        // Non-recursive and Info.plist-filtered so internal agents/helpers stay out of search.
        ScanRoot {
            path: PathBuf::from("/System/Library/CoreServices"),
            recursive: false,
            filter_core_services: true,
        },
    ];
    if let Some(home) = env::var_os("HOME") {
        roots.push(ScanRoot {
            path: PathBuf::from(home).join("Applications"),
            recursive: true,
            filter_core_services: false,
        });
    }
    refresh_roots(store, &roots)
}

fn refresh_roots(store: &Store, roots: &[ScanRoot]) -> Result<(usize, bool)> {
    let existing: HashMap<_, _> = store
        .list()?
        .into_iter()
        .map(|entry| (entry.id.clone(), entry))
        .collect();
    let mut count = 0;
    let mut changed = false;
    for root in roots {
        let mut found = Vec::new();
        match scan(&root.path, root.recursive, root.filter_core_services, &mut found) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        }
        let found_ids: HashSet<String> = found.iter().map(|entry| entry.id.clone()).collect();
        count += found.len();
        for entry in found {
            match existing.get(&entry.id) {
                Some(old) if old.kind != EntryKind::Application || old == &entry => continue,
                _ => {
                    store.upsert(&entry)?;
                    changed = true;
                }
            }
        }
        for entry in existing.values().filter(|entry| {
            let owned_by_root = if root.recursive {
                Path::new(&entry.target).starts_with(&root.path)
            } else {
                Path::new(&entry.target).parent() == Some(root.path.as_path())
            };
            entry.kind == EntryKind::Application
                && entry.id == format!("app:{}", entry.target)
                && owned_by_root
        }) {
            let missing = matches!(fs::symlink_metadata(&entry.target), Err(error) if error.kind() == io::ErrorKind::NotFound);
            let filtered_out = root.filter_core_services && !found_ids.contains(&entry.id);
            if missing || filtered_out {
                store.delete(&entry.id)?;
                changed = true;
            }
        }
    }
    Ok((count, changed))
}

fn scan(
    directory: &Path,
    recursive: bool,
    filter_core_services: bool,
    found: &mut Vec<Entry>,
) -> io::Result<()> {
    for item in fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        if path.extension().is_some_and(|ext| ext == "app") {
            if filter_core_services && !xcast_core::is_launchable_macos_core_service_bundle(&path) {
                continue;
            }
            let target = path.to_string_lossy().into_owned();
            found.push(Entry {
                id: format!("app:{target}"),
                kind: EntryKind::Application,
                title: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                subtitle: "Application".into(),
                target,
            });
        } else if recursive {
            if let Ok(file_type) = item.file_type() {
                if file_type.is_dir() && !file_type.is_symlink() {
                    scan(&path, true, filter_core_services, found)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn refresh_preserves_manual_entries_and_only_removes_confirmed_missing_apps() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("Applications");
        let nested = root.join("a/b/c");
        fs::create_dir_all(nested.join("Nested.app/Contents/Hidden.app"))?;
        fs::create_dir_all(nested.join("d/Deep.app"))?;
        fs::create_dir_all(root.join("Real.app"))?;
        symlink(root.join("Real.app"), root.join("Link.app"))?;
        symlink(root.join("a"), root.join("Alias"))?;
        let store = Store::open(&temp.path().join("db.sqlite"))?;
        let removed = root.join("Removed.app").to_string_lossy().into_owned();
        let manual = root.join("Manual.app").to_string_lossy().into_owned();
        store.upsert(&Entry {
            id: format!("app:{removed}"),
            kind: EntryKind::Application,
            title: "Removed".into(),
            subtitle: "Application".into(),
            target: removed.clone(),
        })?;
        store.upsert(&Entry {
            id: format!("app:{manual}"),
            kind: EntryKind::Note,
            title: "Manual".into(),
            subtitle: String::new(),
            target: manual.clone(),
        })?;
        fs::create_dir_all(&manual)?;
        let scan_root = ScanRoot {
            path: root.clone(),
            recursive: true,
            filter_core_services: false,
        };
        assert_eq!(refresh_roots(&store, std::slice::from_ref(&scan_root))?, (5, true));
        // Second identical scan reports changed == false so UI can skip icon/catalog refresh.
        assert_eq!(refresh_roots(&store, std::slice::from_ref(&scan_root))?, (5, false));
        let entries = store.list()?;
        assert!(!entries
            .iter()
            .any(|entry| entry.id == format!("app:{removed}")));
        assert!(entries
            .iter()
            .any(|entry| entry.id == format!("app:{manual}") && entry.kind == EntryKind::Note));
        assert!(entries.iter().any(|entry| entry.title == "Nested"));
        assert!(entries.iter().any(|entry| entry.title == "Link"));
        assert!(entries.iter().any(|entry| entry.title == "Deep"));
        assert!(!entries.iter().any(|entry| entry.title == "Hidden"));

        let old = root.join("Old.app").to_string_lossy().into_owned();
        store.upsert(&Entry {
            id: format!("app:{old}"),
            kind: EntryKind::Application,
            title: "Old".into(),
            subtitle: "Application".into(),
            target: old.clone(),
        })?;
        fs::rename(&root, temp.path().join("unavailable"))?;
        assert_eq!(refresh_roots(&store, &[scan_root])?, (0, false));
        assert!(store
            .list()?
            .iter()
            .any(|entry| entry.id == format!("app:{old}")));
        Ok(())
    }

    fn write_info_plist(app_dir: &Path, body: &str) -> Result<()> {
        let contents = app_dir.join("Contents");
        fs::create_dir_all(&contents)?;
        fs::write(
            contents.join("Info.plist"),
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>{body}</dict></plist>"#),
        )?;
        Ok(())
    }

    #[test]
    fn non_recursive_core_services_root_skips_nested_helpers_and_avoids_overlap() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let core_services = temp.path().join("CoreServices");
        let apps = core_services.join("Applications");
        write_info_plist(
            &core_services.join("Finder.app"),
            "<key>CFBundleExecutable</key><string>Finder</string><key>CFBundleIconFile</key><string>Finder</string>",
        )?;
        write_info_plist(
            &core_services.join("ControlCenter.app"),
            "<key>CFBundleExecutable</key><string>ControlCenter</string><key>CFBundleIconName</key><string>AppIcon</string><key>LSUIElement</key><true/>",
        )?;
        write_info_plist(
            &core_services.join("ControlStrip.app"),
            "<key>CFBundleExecutable</key><string>ControlStrip</string><key>CFBundleIconName</key><string>AppIcon</string><key>LSBackgroundOnly</key><true/>",
        )?;
        write_info_plist(
            &core_services.join("rcd.app"),
            "<key>CFBundleExecutable</key><string>rcd</string>",
        )?;
        fs::create_dir_all(core_services.join("liquiddetectiond.app"))?;
        fs::create_dir_all(core_services.join("Subdir/Helper.app"))?;
        fs::create_dir_all(core_services.join("Foo.bundle/Contents/Support/Agent.app"))?;
        fs::create_dir_all(apps.join("Utility.app"))?;

        let store = Store::open(&temp.path().join("db.sqlite"))?;
        // Pre-seed a previously indexed agent entry to confirm stale cleanup removes it.
        let stale_agent = core_services
            .join("ControlCenter.app")
            .to_string_lossy()
            .into_owned();
        store.upsert(&Entry {
            id: format!("app:{stale_agent}"),
            kind: EntryKind::Application,
            title: "ControlCenter".into(),
            subtitle: "Application".into(),
            target: stale_agent,
        })?;

        let roots = vec![
            ScanRoot {
                path: apps.clone(),
                recursive: true,
                filter_core_services: false,
            },
            ScanRoot {
                path: core_services.clone(),
                recursive: false,
                filter_core_services: true,
            },
        ];
        assert_eq!(refresh_roots(&store, &roots)?, (2, true));

        let titles: Vec<_> = store.list()?.into_iter().map(|e| e.title).collect();
        assert!(titles.contains(&"Finder".into()));
        assert!(titles.contains(&"Utility".into()));
        for excluded in [
            "ControlCenter",
            "ControlStrip",
            "rcd",
            "liquiddetectiond",
            "Helper",
            "Agent",
        ] {
            assert!(!titles.contains(&excluded.into()), "should exclude {excluded}");
        }
        assert_eq!(titles.iter().filter(|t| t.as_str() == "Utility").count(), 1);

        // Removing a top-level CoreServices app deletes it without touching Applications/.
        fs::remove_dir_all(core_services.join("Finder.app"))?;
        assert_eq!(refresh_roots(&store, &roots)?, (1, true));
        let remaining: Vec<_> = store.list()?.into_iter().map(|e| e.title).collect();
        assert_eq!(remaining, vec!["Utility"]);
        Ok(())
    }
}
