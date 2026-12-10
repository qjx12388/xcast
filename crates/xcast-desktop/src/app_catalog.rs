use anyhow::Result;
use std::{
    collections::HashMap,
    env, fs, io,
    path::{Path, PathBuf},
};
use xcast_core::{Entry, EntryKind, Store};

pub fn refresh(store: &Store) -> Result<usize> {
    refresh_with_status(store).map(|(count, _)| count)
}

/// Scans configured macOS application directories and returns `(indexed_count, changed)`,
/// where `changed` is true only if at least one application entry was added, updated, or removed.
#[allow(dead_code)]
pub fn refresh_with_status(store: &Store) -> Result<(usize, bool)> {
    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Library/CoreServices/Applications"),
    ];
    if let Some(home) = env::var_os("HOME") {
        roots.push(PathBuf::from(home).join("Applications"));
    }
    refresh_roots(store, &roots)
}

fn refresh_roots(store: &Store, roots: &[PathBuf]) -> Result<(usize, bool)> {
    let existing: HashMap<_, _> = store
        .list()?
        .into_iter()
        .map(|entry| (entry.id.clone(), entry))
        .collect();
    let mut count = 0;
    let mut changed = false;
    for root in roots {
        let mut found = Vec::new();
        match scan(root, &mut found) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        }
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
            entry.kind == EntryKind::Application
                && entry.id == format!("app:{}", entry.target)
                && Path::new(&entry.target).starts_with(root)
        }) {
            if matches!(fs::symlink_metadata(&entry.target), Err(error) if error.kind() == io::ErrorKind::NotFound)
            {
                store.delete(&entry.id)?;
                changed = true;
            }
        }
    }
    Ok((count, changed))
}

fn scan(directory: &Path, found: &mut Vec<Entry>) -> io::Result<()> {
    for item in fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        if path.extension().is_some_and(|ext| ext == "app") {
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
        } else if let Ok(file_type) = item.file_type() {
            if file_type.is_dir() && !file_type.is_symlink() {
                scan(&path, found)?;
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
        assert_eq!(refresh_roots(&store, std::slice::from_ref(&root))?, (5, true));
        // Second identical scan reports changed == false so UI can skip icon/catalog refresh.
        assert_eq!(refresh_roots(&store, std::slice::from_ref(&root))?, (5, false));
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
        assert_eq!(refresh_roots(&store, &[root])?, (0, false));
        assert!(store
            .list()?
            .iter()
            .any(|entry| entry.id == format!("app:{old}")));
        Ok(())
    }
}
