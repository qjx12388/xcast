use std::collections::HashMap;
use xcast_core::{Entry, EntryKind, LauncherUsage};

pub fn selection_after_refresh(entries: &[Entry], id: Option<&str>, previous: usize) -> usize {
    id.and_then(|id| entries.iter().position(|entry| entry.id == id))
        .unwrap_or_else(|| previous.min(entries.len().saturating_sub(1)))
}

pub fn primary_action(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Calculator => "Copy Result",
        EntryKind::Snippet => "Copy Snippet",
        EntryKind::Note => "Edit Note",
        EntryKind::Command | EntryKind::ScriptCommand => "Run Command",
        _ => "Open",
    }
}

fn section_for_usage(entry: &Entry, usage: LauncherUsage) -> &'static str {
    if usage.favorite {
        "Favorites"
    } else if usage.launches > 0 {
        "Suggestions"
    } else if entry.kind == EntryKind::Application {
        "Applications"
    } else if !entry.id.starts_with("xcast:") {
        "Suggestions"
    } else {
        "Commands"
    }
}

fn group_for_section(section: &'static str) -> u8 {
    match section {
        "Favorites" => 0,
        "Suggestions" => 1,
        "Applications" => 2,
        _ => 3,
    }
}

pub fn section(entry: &Entry, usage: &HashMap<String, LauncherUsage>) -> &'static str {
    let item_usage = usage.get(&entry.id).copied().unwrap_or_default();
    section_for_usage(entry, item_usage)
}

pub fn rank(entries: &mut Vec<Entry>, usage: &HashMap<String, LauncherUsage>) {
    let mut keyed: Vec<(Entry, u8, LauncherUsage)> = std::mem::take(entries)
        .into_iter()
        .map(|entry| {
            let item_usage = usage.get(&entry.id).copied().unwrap_or_default();
            let group = group_for_section(section_for_usage(&entry, item_usage));
            (entry, group, item_usage)
        })
        .collect();
    keyed.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| b.2.last_used.cmp(&a.2.last_used))
            .then_with(|| b.2.launches.cmp(&a.2.launches))
            .then_with(|| a.0.title.cmp(&b.0.title))
            .then_with(|| a.0.id.cmp(&b.0.id))
    });
    let mut suggestions = 0usize;
    entries.reserve(keyed.len());
    for (entry, group, _) in keyed {
        if entry.kind != EntryKind::Application && group == 1 {
            suggestions += 1;
            if suggestions > 8 {
                continue;
            }
        }
        entries.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> Entry {
        Entry {
            id: id.into(),
            kind: EntryKind::Command,
            title: id.into(),
            subtitle: String::new(),
            target: String::new(),
        }
    }

    #[test]
    fn catalog_refresh_keeps_identity_after_reorder_and_clamps_removed_selection() {
        let entries = vec![entry("new"), entry("first"), entry("selected")];
        assert_eq!(selection_after_refresh(&entries, Some("selected"), 1), 2);
        assert_eq!(selection_after_refresh(&entries, Some("removed"), 8), 2);
        assert_eq!(selection_after_refresh(&entries, None, 0), 0);
        assert_eq!(selection_after_refresh(&[], Some("selected"), 2), 0);
    }

    #[test]
    fn favorites_outside_old_search_limit_and_recent_commands_are_visible() {
        let mut entries = (0..30)
            .map(|index| entry(&format!("app:{index:02}")))
            .collect::<Vec<_>>();
        entries.extend([entry("xcast:settings"), entry("xcast:files")]);
        let usage = HashMap::from([
            (
                "app:29".into(),
                LauncherUsage {
                    favorite: true,
                    ..Default::default()
                },
            ),
            (
                "xcast:files".into(),
                LauncherUsage {
                    launches: 2,
                    last_used: 100,
                    ..Default::default()
                },
            ),
            (
                "app:25".into(),
                LauncherUsage {
                    launches: 10,
                    last_used: 90,
                    ..Default::default()
                },
            ),
        ]);
        rank(&mut entries, &usage);
        assert_eq!(entries[0].id, "app:29");
        assert_eq!(entries[1].id, "xcast:files");
        assert_eq!(entries[2].id, "app:25");
        assert_eq!(entries.len(), 10);
        assert_eq!(entries.last().unwrap().id, "xcast:settings");
        assert_eq!(section(&entries[0], &usage), "Favorites");
        assert_eq!(section(&entries[1], &usage), "Suggestions");
    }

    #[test]
    fn every_application_remains_visible_including_more_than_eight_recent_apps() {
        let mut entries = (0..120).map(|index| {
            let mut app = entry(&format!("app:{index:03}"));
            app.kind = EntryKind::Application;
            app.target = format!("/Applications/Tool {index:03}.app");
            app
        }).collect::<Vec<_>>();
        entries.push(entry("xcast:settings"));
        let usage = (0..12).map(|index| (format!("app:{index:03}"), LauncherUsage {
            launches: 1, last_used: index + 1, ..Default::default()
        })).chain(std::iter::once(("app:119".into(), LauncherUsage {
            favorite: true, ..Default::default()
        }))).collect::<HashMap<_, _>>();
        let mut index = xcast_core::SearchIndex::default();
        index.update(entries);
        let mut entries = index.search("", usize::MAX, &usage, &HashMap::new());
        rank(&mut entries, &usage);
        assert_eq!(entries.len(), 121);
        assert_eq!(entries[0].id, "app:119");
        assert_eq!(entries[1].id, "app:011");
        assert_eq!(section(&entries[13], &usage), "Applications");
        assert_eq!(entries.last().unwrap().id, "xcast:settings");
        assert_eq!(index.search("app:", usize::MAX, &usage, &HashMap::new()).len(), 120);
    }
}
