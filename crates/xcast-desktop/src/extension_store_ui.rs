use std::{collections::BTreeMap, io::Read, os::unix::fs::OpenOptionsExt, path::PathBuf};

use serde_json::{json, Value};
use xcast_core::{Entry, EntryKind};

use crate::extension::{encode_path, ExtensionTarget};

// shortcut: browse registered local packages until the signed catalog and installer ship.
pub fn view(entries: anyhow::Result<Vec<Entry>>) -> Value {
    let actions = json!([
        {"id":"store:add-local", "title":"Add Local Extension…"},
        {"id":"store:refresh", "title":"Refresh Local Extensions"}
    ]);
    let mut items = vec![json!({
        "id":"store:discover", "title":"Discover", "subtitle":"Coming soon",
        "section":0, "sectionTitle":"Extension Store",
        "actions":actions,
        "detail":{
            "markdown":"# Extension Store\n\nBrowse or add local extensions on this Mac.\n\nOnline discovery and installation are coming soon. No account required.",
            "metadata":[
                {"title":"Online catalog", "text":"Not available yet"},
                {"title":"Online install / update", "text":"Not available yet"},
                {"title":"On this Mac", "text":"Locally registered extensions"}
            ]
        }
    })];
    match entries {
        Ok(entries) => {
            let mut packages: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
            let mut invalid = 0;
            for entry in entries
                .into_iter()
                .filter(|e| e.kind == EntryKind::Extension)
            {
                match serde_json::from_str::<ExtensionTarget>(&entry.target) {
                    Ok(target) => packages
                        .entry(target.directory)
                        .or_default()
                        .push(entry.title),
                    Err(_) => invalid += 1,
                }
            }
            for (index, (directory, mut commands)) in packages.into_iter().enumerate() {
                commands.sort();
                let manifest = std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(directory.join("package.json"))
                    .ok()
                    .filter(|file| file.metadata().is_ok_and(|metadata| metadata.is_file()))
                    .and_then(|file| {
                        serde_json::from_reader::<_, Value>(file.take(256 * 1024)).ok()
                    })
                    .filter(Value::is_object);
                let title = manifest
                    .as_ref()
                    .and_then(|m| m["title"].as_str().or(m["name"].as_str()))
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        directory
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });
                let text = |field: &str| {
                    manifest
                        .as_ref()
                        .and_then(|m| m[field].as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Not specified")
                        .to_owned()
                };
                items.push(json!({
                    "id":format!("store:local:{index}"), "title":title,
                    "subtitle":"Local", "section":1, "sectionTitle":"On this Mac",
                    "storeDirectory":encode_path(&directory),
                    "actions":[
                        {"id":"store:show-folder", "title":"Show Extension Folder"},
                        {"id":"store:add-local", "title":"Add Local Extension…"},
                        {"id":"store:refresh", "title":"Refresh Local Extensions"}
                    ],
                    "keywords":format!("{} {} {}", text("name"), text("description"), commands.join(" ")),
                    "detail":{
                        "markdown":"## Local extension\n\nThis local package has not been verified by the Store.",
                        "metadata":[
                            {"title":"Extension", "text":title},
                            {"title":"Description", "text":text("description")},
                            {"title":"Version", "text":text("version")},
                            {"title":"Publisher (unverified)", "text":text("author")},
                            {"title":"Commands", "text":commands.join(", ")},
                            {"title":"Location", "text":directory.to_string_lossy()},
                            {"title":"Metadata", "text":if manifest.is_some() {"Read from package.json"} else {"Unavailable · package.json missing or invalid"}}
                        ]
                    }
                }));
            }
            if invalid > 0 {
                items[0]["detail"]["metadata"].as_array_mut().unwrap().push(json!({
                    "title":"Registration warning", "text":format!("{invalid} command registration(s) could not be read")
                }));
            }
            let count = items.len() - 1;
            items[0]["detail"]["metadata"][2]["text"] =
                json!(format!("{count} local extension(s)"));
        }
        Err(error) => {
            items[0]["detail"]["metadata"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "title":"Local catalog error", "text":error.to_string()
                }));
        }
    }
    json!({"kind":"list", "xcastStore":true, "isShowingDetail":true,
        "items":items, "storeItems":items, "actions":actions, "empty":"No matching local extensions"})
}

pub fn filter(view: &mut Value, query: &str) {
    let query = query.trim().to_lowercase();
    view["items"] = Value::Array(
        view["storeItems"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| {
                query.is_empty()
                    || (item["id"] != "store:discover"
                        && format!(
                            "{} {}",
                            item["title"].as_str().unwrap_or_default(),
                            item["keywords"].as_str().unwrap_or_default()
                        )
                        .to_lowercase()
                        .contains(&query))
            })
            .cloned()
            .collect(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcast_core::Store;

    #[test]
    fn local_packages_are_grouped_and_search_restores_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("package.json"), r##"{"name":"sample","title":"Sample Tools","version":"1.2.3","author":"Local Author","description":"# plain text"}"##).unwrap();
        let store = Store::open(&dir.path().join("test.db")).unwrap();
        for command in ["Find Notes", "Open Notes"] {
            store
                .upsert(&Entry {
                    id: command.into(),
                    kind: EntryKind::Extension,
                    title: command.into(),
                    subtitle: String::new(),
                    target: serde_json::to_string(&ExtensionTarget {
                        directory: dir.path().into(),
                        command: command.into(),
                    })
                    .unwrap(),
                })
                .unwrap();
        }
        let mut view = view(store.list());
        assert_eq!(view["items"].as_array().unwrap().len(), 2);
        assert_eq!(
            view["items"][1]["detail"]["metadata"][1]["text"],
            "# plain text"
        );
        assert_eq!(
            view["items"][1]["detail"]["metadata"][4]["text"],
            "Find Notes, Open Notes"
        );
        filter(&mut view, "  FIND NOTES ");
        assert_eq!(view["items"][0]["title"], "Sample Tools");
        filter(&mut view, "no such extension");
        assert!(view["items"].as_array().unwrap().is_empty());
        filter(&mut view, "");
        assert_eq!(view["items"].as_array().unwrap().len(), 2);
        assert_eq!(view["items"][0]["actions"][0]["id"], "store:add-local");
        assert_eq!(view["items"][1]["actions"][0]["id"], "store:show-folder");
        assert_eq!(
            crate::extension::decode_path(&view["items"][1]["storeDirectory"]).unwrap(),
            dir.path()
        );
        assert_eq!(view["items"][1]["actions"][1]["id"], "store:add-local");
        assert_eq!(view["items"][1]["actions"][2]["id"], "store:refresh");
    }

    #[test]
    fn missing_metadata_and_invalid_registrations_do_not_hide_other_packages() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("test.db")).unwrap();
        for (id, target) in [
            ("broken", "invalid".into()),
            (
                "missing",
                serde_json::to_string(&ExtensionTarget {
                    directory: dir.path().join("missing"),
                    command: "hello".into(),
                })
                .unwrap(),
            ),
        ] {
            store
                .upsert(&Entry {
                    id: id.into(),
                    kind: EntryKind::Extension,
                    title: id.into(),
                    subtitle: String::new(),
                    target,
                })
                .unwrap();
        }
        let view = view(store.list());
        assert_eq!(view["items"][1]["title"], "missing");
        assert!(view.to_string().contains("package.json missing or invalid"));
        assert!(view
            .to_string()
            .contains("1 command registration(s) could not be read"));
    }

    #[test]
    fn non_regular_and_oversized_manifests_are_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.json");
        let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let entries = || {
            Ok(vec![Entry {
                id: "fixture".into(),
                kind: EntryKind::Extension,
                title: "Test".into(),
                subtitle: String::new(),
                target: serde_json::to_string(&ExtensionTarget {
                    directory: dir.path().into(),
                    command: "test".into(),
                })
                .unwrap(),
            }])
        };
        assert!(view(entries())
            .to_string()
            .contains("package.json missing or invalid"));
        std::fs::remove_file(&path).unwrap();
        std::fs::write(path, json!({"title":"x".repeat(256 * 1024)}).to_string()).unwrap();
        assert!(view(entries())
            .to_string()
            .contains("package.json missing or invalid"));
        assert_eq!(view(Ok(vec![]))["items"].as_array().unwrap().len(), 1);
        let mut empty = view(Err(anyhow::anyhow!("fixture error")));
        assert!(empty.to_string().contains("fixture error"));
        filter(&mut empty, "no matches");
        assert!(empty["items"].as_array().unwrap().is_empty());
        assert_eq!(
            crate::extension_actions(&empty, 0)[0]["id"],
            "store:add-local"
        );
        assert_eq!(
            crate::extension_actions(&empty, 0)[1]["id"],
            "store:refresh"
        );
    }
}
