use std::{collections::BTreeMap, io::Read, os::unix::fs::OpenOptionsExt, path::PathBuf};

use serde_json::{json, Value};
use xcast_core::{Entry, EntryKind, StoreIndex, StorePackageManifest};

use crate::extension::{encode_path, ExtensionTarget};

pub fn view(entries: anyhow::Result<Vec<Entry>>) -> Value {
    let actions = json!([
        {"id":"store:add-local", "title":crate::i18n::text("Add Local Extension…")},
        {"id":"store:refresh", "title":crate::i18n::text("Refresh Store")}
    ]);
    let mut items = vec![json!({
        "id":"store:discover", "title":crate::i18n::text("Discover"), "subtitle":crate::i18n::text("Browse extensions"),
        "section":0, "sectionTitle":crate::i18n::text("Extension Store"),
        "actions":actions,
        "detail":{
            "markdown":crate::i18n::text("# Extension Store\n\nBrowse or add local extensions on this Mac.\n\nOnline catalog status is loading or unavailable. No account required."),
            "metadata":[
                {"title":crate::i18n::text("Online catalog"), "text":crate::i18n::text("Loading or unavailable")},
                {"title":crate::i18n::text("Online install / update"), "text":crate::i18n::text("Loading or unavailable")},
                {"title":crate::i18n::text("On this Mac"), "text":crate::i18n::text("Locally registered extensions")}
            ]
        }
    })];
    match entries {
        Ok(entries) => {
            let mut packages: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
            let mut invalid = 0;
            for entry in entries.into_iter().filter(|e| {
                e.kind == EntryKind::Extension && !e.id.starts_with("remote-extension:")
            }) {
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
                    "subtitle":crate::i18n::text("Local"), "section":1, "sectionTitle":crate::i18n::text("On this Mac"),
                    "storeDirectory":encode_path(&directory),
                    "actions":[
                        {"id":"store:show-folder", "title":crate::i18n::text("Show Extension Folder")},
                        {"id":"store:remove", "title":crate::i18n::text("Remove")},
                        {"id":"store:add-local", "title":crate::i18n::text("Add Local Extension…")},
                        {"id":"store:refresh", "title":crate::i18n::text("Refresh Store")}
                    ],
                    "keywords":format!("{} {} {}", text("name"), text("description"), commands.join(" ")),
                    "detail":{
                        "markdown":crate::i18n::text("## Local extension\n\nThis local package has not been verified by the Store."),
                        "metadata":[
                            {"title":crate::i18n::text("Extension"), "text":title},
                            {"title":crate::i18n::text("Description"), "text":text("description")},
                            {"title":crate::i18n::text("Version"), "text":text("version")},
                            {"title":crate::i18n::text("Publisher (unverified)"), "text":text("author")},
                            {"title":crate::i18n::text("Commands"), "text":commands.join(", ")},
                            {"title":crate::i18n::text("Location"), "text":directory.to_string_lossy()},
                            {"title":crate::i18n::text("Metadata"), "text":crate::i18n::text(if manifest.is_some() {"Read from package.json"} else {"Unavailable · package.json missing or invalid"})}
                        ]
                    }
                }));
            }
            if invalid > 0 {
                items[0]["detail"]["metadata"].as_array_mut().unwrap().push(json!({
                    "title":crate::i18n::text("Registration warning"), "text":crate::i18n::text(&format!("{invalid} command registration(s) could not be read"))
                }));
            }
            let count = items.len() - 1;
            items[0]["detail"]["metadata"][2]["text"] =
                json!(crate::i18n::text(&format!("{count} local extension(s)")));
        }
        Err(error) => {
            items[0]["detail"]["metadata"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "title":crate::i18n::text("Local catalog error"), "text":error.to_string()
                }));
        }
    }
    json!({"kind":"list", "xcastStore":true, "isShowingDetail":true,
        "items":items, "storeItems":items, "actions":actions, "empty":crate::i18n::text("No matching local extensions")})
}

/// Build the Store from a verified catalog and independently loaded managed receipts.
/// Catalog and receipt failures leave local extensions available.
pub fn online_view(
    entries: anyhow::Result<Vec<Entry>>,
    catalog: anyhow::Result<StoreIndex>,
    installed: anyhow::Result<Vec<(StorePackageManifest, PathBuf)>>,
) -> Value {
    let mut result = view(entries);
    let mut items = result["storeItems"].as_array().cloned().unwrap_or_default();
    let mut metadata = vec![json!({"title":crate::i18n::text("Account"), "text":crate::i18n::text("Not required")})];
    let installed = match installed {
        Ok(installed) => Some(installed),
        Err(error) => {
            metadata.push(json!({"title":crate::i18n::text("Installation status error"), "text":error.to_string()}));
            None
        }
    };
    let mut catalog_identities = std::collections::HashSet::new();
    match catalog {
        Ok(index) => {
            metadata.push(json!({"title":crate::i18n::text("Online catalog"), "text":crate::i18n::text(&format!("{} extension(s) in signed catalog", index.packages.len() + index.containers.len()))}));
            for package in index.containers {
                let configured = crate::remote_extensions::runtimes().unwrap_or_default().iter()
                    .any(|r| r.id == crate::remote_extensions::Runtime::catalog_id(&package));
                items.push(json!({
                    "id":format!("store:container:{}:{}", package.publisher_account_id, package.name),
                    "title":package.name, "subtitle":crate::i18n::text("Docker extension"), "section":1, "sectionTitle":crate::i18n::text("Discover"),
                    "keywords":format!("{} {} {} Docker", package.name, package.publisher_account_id, package.version),
                    "containerPackage":package,
                    "actions":[{"id":"store:container-install","title":crate::i18n::text(if configured {"Review Container Update"} else {"Install Container"})},{"id":"store:refresh","title":crate::i18n::text("Refresh Store")}],
                    "detail":{"markdown":crate::i18n::text("## Docker extension\n\nThe signed catalog pins an immutable image digest. Containers can access the network. Host actions require permission. Docker administrators can read runtime tokens."),
                    "metadata":[{"title":crate::i18n::text("Image"),"text":package.image},{"title":crate::i18n::text("Version"),"text":package.version.to_string()},
                    {"title":crate::i18n::text("Publisher account"),"text":package.publisher_account_id.to_string()},
                    {"title":crate::i18n::text("Minimum XCast version"),"text":package.min_xcast_version.to_string()}]}
                }));
            }
            for package in index.packages {
                catalog_identities.insert((package.publisher_account_id, package.name.clone()));
                let receipt = installed.as_ref().and_then(|installed| {
                    installed.iter().find(|(manifest, _)| {
                        manifest.name == package.name
                            && manifest.publisher_account_id == package.publisher_account_id
                    })
                });
                let (status, actions, directory) = match (&installed, receipt) {
                    (None, _) => (
                        "Status unavailable",
                        json!([{"id":"store:refresh", "title":crate::i18n::text("Refresh Store")}]),
                        None,
                    ),
                    (_, Some((manifest, directory)))
                        if manifest.version.cmp_precedence(&package.version).is_lt() =>
                    {
                        (
                            "Update available",
                            json!([
                                {"id":"store:update", "title":crate::i18n::text("Update")},
                                {"id":"store:remove", "title":crate::i18n::text("Remove")},
                                {"id":"store:refresh", "title":crate::i18n::text("Refresh Store")}
                            ]),
                            Some(directory),
                        )
                    }
                    (_, Some((_, directory))) => (
                        "Installed",
                        json!([
                            {"id":"store:remove", "title":crate::i18n::text("Remove")},
                            {"id":"store:refresh", "title":crate::i18n::text("Refresh Store")}
                        ]),
                        Some(directory),
                    ),
                    _ => (
                        "Available",
                        json!([
                            {"id":"store:install", "title":crate::i18n::text("Install")},
                            {"id":"store:refresh", "title":crate::i18n::text("Refresh Store")}
                        ]),
                        None,
                    ),
                };
                let mut item = json!({
                    "id":format!("store:online:{}:{}", package.publisher_account_id, package.name),
                    "title":package.name, "subtitle":crate::i18n::text(status),
                    "section":1, "sectionTitle":crate::i18n::text("Discover"),
                    "keywords":format!("{} {} {}", package.name, package.publisher_account_id, package.version),
                    "storePackage":package,
                    "actions":actions,
                    "detail":{
                        "markdown":crate::i18n::text("## Store extension\n\nThe catalog metadata is signed. Commands run in a restricted worker but can request actions and data through XCast; file read isolation depends on Node permissions."),
                        "metadata":[
                            {"title":crate::i18n::text("Status"), "text":crate::i18n::text(status)},
                            {"title":crate::i18n::text("Version"), "text":package.version.to_string()},
                            {"title":crate::i18n::text("Publisher account"), "text":package.publisher_account_id.to_string()},
                            {"title":crate::i18n::text("Minimum XCast version"), "text":package.min_xcast_version.to_string()}
                        ]
                    }
                });
                if let Some(directory) = directory {
                    item["storeDirectory"] = encode_path(directory);
                }
                items.push(item);
            }
        }
        Err(error) => {
            metadata.push(json!({"title":crate::i18n::text("Online catalog error"), "text":error.to_string()}))
        }
    }
    if let Some(installed) = &installed {
        for (manifest, directory) in installed {
            // Registration canonicalizes paths; receipts may use a data-directory alias.
            let canonical = directory
                .canonicalize()
                .unwrap_or_else(|_| directory.clone());
            let keywords = items
                .iter()
                .position(|item| {
                    item["sectionTitle"] == "On this Mac"
                        && (item["storeDirectory"] == encode_path(directory)
                            || item["storeDirectory"] == encode_path(&canonical))
                })
                .map(|index| {
                    let local = items.remove(index);
                    format!(
                        "{} {}",
                        local["title"].as_str().unwrap_or_default(),
                        local["keywords"].as_str().unwrap_or_default()
                    )
                })
                .unwrap_or_default();
            if catalog_identities.contains(&(manifest.publisher_account_id, manifest.name.clone()))
            {
                if let Some(item) = items.iter_mut().find(|item| {
                    item["sectionTitle"] == "Discover"
                        && item["storeDirectory"] == encode_path(directory)
                }) {
                    item["keywords"] = json!(format!(
                        "{} {keywords}",
                        item["keywords"].as_str().unwrap_or_default()
                    ));
                }
                continue;
            }
            items.push(json!({
                "id":format!("store:installed:{}:{}", manifest.publisher_account_id, manifest.name),
                "title":manifest.name, "subtitle":crate::i18n::text("Installed"),
                "section":1, "sectionTitle":crate::i18n::text("Installed from Store"),
                "keywords":format!("{} {} {} {keywords}", manifest.name, manifest.publisher_account_id, manifest.version),
                "storePackage":manifest, "storeDirectory":encode_path(directory),
                "actions":[{"id":"store:remove", "title":crate::i18n::text("Remove")}, {"id":"store:refresh", "title":crate::i18n::text("Refresh Store")}],
                "detail":{
                    "markdown":crate::i18n::text("## Store extension\n\nCommands run in a restricted worker but can request actions and data through XCast; file read isolation depends on Node permissions."),
                    "metadata":[{"title":crate::i18n::text("Status"), "text":crate::i18n::text("Installed from Store")}, {"title":crate::i18n::text("Version"), "text":manifest.version.to_string()}]
                }
            }));
        }
    }
    let local_count = items
        .iter()
        .filter(|item| item["sectionTitle"] == "On this Mac")
        .count();
    items[0]["detail"]["metadata"][2]["text"] = json!(format!("{local_count} local extension(s)"));
    items[0]["detail"]["metadata"]
        .as_array_mut()
        .unwrap()
        .drain(0..2);
    items[0]["subtitle"] = json!("Browse extensions");
    items[0]["detail"]["markdown"] = json!("# Extension Store\n\nDiscover extensions from a signed catalog or add local extensions on this Mac. No account is required.");
    items[0]["detail"]["metadata"]
        .as_array_mut()
        .unwrap()
        .extend(metadata);
    for item in &mut items {
        if item["sectionTitle"] == "On this Mac" {
            item["section"] = json!(2);
        }
    }
    result["items"] = json!(items);
    result["storeItems"] = json!(items);
    result["empty"] = json!("No matching extensions");
    result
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

    fn package(version: &str) -> StorePackageManifest {
        serde_json::from_value(json!({
            "name":"sample", "publisher_account_id":"d26da655-e370-4a6b-bae1-f31b90a7b6cc",
            "version":version, "sha256":"a".repeat(64), "size_bytes":123,
            "min_xcast_version":"0.1.0", "tarball_path":"/packages/sample.tar.gz"
        }))
        .unwrap()
    }

    #[test]
    fn online_packages_show_receipt_status_and_support_search() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = || {
            Ok(StoreIndex {
                containers: Vec::new(),
                generated_at: 1,
                packages: vec![package("2.0.0")],
            })
        };
        let mut available = online_view(Ok(vec![]), catalog(), Ok(vec![]));
        assert_eq!(available["items"][1]["actions"][0]["id"], "store:install");
        assert_eq!(available["items"][1]["storePackage"]["name"], "sample");
        filter(&mut available, "SAMPLE");
        assert_eq!(available["items"].as_array().unwrap().len(), 1);
        let update = online_view(
            Ok(vec![]),
            catalog(),
            Ok(vec![(package("1.0.0"), dir.path().into())]),
        );
        assert_eq!(update["items"][1]["subtitle"], "Update available");
        assert_eq!(update["items"][1]["actions"][0]["id"], "store:update");
        assert_eq!(
            crate::extension::decode_path(&update["items"][1]["storeDirectory"]).unwrap(),
            dir.path()
        );
        let current = online_view(
            Ok(vec![]),
            catalog(),
            Ok(vec![(package("2.0.0"), dir.path().into())]),
        );
        assert_eq!(current["items"][1]["subtitle"], "Installed");
        assert_eq!(current["items"][1]["actions"][0]["id"], "store:remove");
        let build_metadata = online_view(
            Ok(vec![]),
            Ok(StoreIndex {
                containers: Vec::new(),
                generated_at: 1,
                packages: vec![package("2.0.0+new")],
            }),
            Ok(vec![(package("2.0.0+old"), dir.path().into())]),
        );
        assert_eq!(build_metadata["items"][1]["subtitle"], "Installed");
    }

    #[test]
    fn registered_store_package_has_one_actionable_row_online_and_offline() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().join("sample");
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(
            directory.join("package.json"),
            r#"{"name":"sample","title":"Sample Tools","version":"1.0.0"}"#,
        )
        .unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&directory, &alias).unwrap();
        let entry = Entry {
            id: "registered-command".into(),
            kind: EntryKind::Extension,
            title: "Find Notes".into(),
            subtitle: String::new(),
            target: serde_json::to_string(&ExtensionTarget {
                directory: directory.canonicalize().unwrap(),
                command: "find".into(),
            })
            .unwrap(),
        };
        for online in [true, false] {
            let catalog = if online {
                Ok(StoreIndex {
                containers: Vec::new(),
                    generated_at: 1,
                    packages: vec![package("2.0.0")],
                })
            } else {
                Err(anyhow::anyhow!("offline"))
            };
            let mut view = online_view(
                Ok(vec![entry.clone()]),
                catalog,
                Ok(vec![(package("1.0.0"), alias.clone())]),
            );
            filter(&mut view, "sample");
            assert_eq!(view["items"].as_array().unwrap().len(), 1);
            assert_eq!(
                view["items"][0]["actions"][0]["id"],
                if online {
                    "store:update"
                } else {
                    "store:remove"
                }
            );
            assert!(view["items"][0]["detail"]["markdown"]
                .as_str()
                .unwrap()
                .contains("## Store extension"));
            for query in ["Find Notes", "Sample Tools"] {
                filter(&mut view, query);
                assert_eq!(view["items"].as_array().unwrap().len(), 1);
            }
        }
    }

    #[test]
    fn failures_preserve_local_browsing_and_do_not_offer_unsafe_install() {
        let failure = online_view(
            Ok(vec![]),
            Err(anyhow::anyhow!("catalog unavailable")),
            Ok(vec![]),
        );
        assert!(failure.to_string().contains("catalog unavailable"));
        assert_eq!(failure["items"][0]["actions"][0]["id"], "store:add-local");
        let dir = tempfile::tempdir().unwrap();
        let offline = online_view(
            Ok(vec![]),
            Err(anyhow::anyhow!("offline")),
            Ok(vec![(package("1.0.0"), dir.path().into())]),
        );
        assert_eq!(offline["items"][1]["subtitle"], "Installed");
        assert_eq!(offline["items"][1]["actions"][0]["id"], "store:remove");
        assert_eq!(
            crate::extension::decode_path(&offline["items"][1]["storeDirectory"]).unwrap(),
            dir.path()
        );
        let failure = online_view(
            Ok(vec![]),
            Ok(StoreIndex {
                containers: Vec::new(),
                generated_at: 1,
                packages: vec![package("1.0.0")],
            }),
            Err(anyhow::anyhow!("receipt unavailable")),
        );
        assert!(failure.to_string().contains("receipt unavailable"));
        assert_eq!(failure["items"][1]["subtitle"], "Status unavailable");
        assert_eq!(failure["items"][1]["actions"][0]["id"], "store:refresh");
    }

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
        assert_eq!(view["items"][1]["actions"][1]["id"], "store:remove");
        assert_eq!(view["items"][1]["actions"][2]["id"], "store:add-local");
        assert_eq!(view["items"][1]["actions"][3]["id"], "store:refresh");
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
