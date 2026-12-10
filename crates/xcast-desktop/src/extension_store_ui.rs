use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, VecDeque},
    hash::{Hash, Hasher},
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

use serde_json::{json, Value};
use xcast_core::{Entry, EntryKind, StoreIndex, StorePackageManifest};

use crate::extension::{encode_path, ExtensionTarget};

const STORE_FILTER_CACHE_CAPACITY: usize = 8;

struct StoreFilterCacheEntry {
    source_fp: u64,
    limit: usize,
    entries: Vec<(bool, String)>,
    last_query: String,
    last_matched: Vec<usize>,
    last_visible_fp: u64,
}

fn store_filter_cache() -> &'static Mutex<VecDeque<StoreFilterCacheEntry>> {
    static CACHE: OnceLock<Mutex<VecDeque<StoreFilterCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(STORE_FILTER_CACHE_CAPACITY)))
}

#[cfg(test)]
thread_local! {
    static STORE_FILTER_REBUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn hash_json_value<H: Hasher>(value: &Value, hasher: &mut H) {
    match value {
        Value::Null => 0u8.hash(hasher),
        Value::Bool(b) => {
            1u8.hash(hasher);
            b.hash(hasher);
        }
        Value::Number(n) => {
            2u8.hash(hasher);
            if let Some(i) = n.as_i64() {
                0u8.hash(hasher);
                i.hash(hasher);
            } else if let Some(u) = n.as_u64() {
                1u8.hash(hasher);
                u.hash(hasher);
            } else if let Some(f) = n.as_f64() {
                2u8.hash(hasher);
                f.to_bits().hash(hasher);
            }
        }
        Value::String(s) => {
            3u8.hash(hasher);
            s.hash(hasher);
        }
        Value::Array(items) => {
            4u8.hash(hasher);
            items.len().hash(hasher);
            for item in items {
                hash_json_value(item, hasher);
            }
        }
        Value::Object(map) => {
            5u8.hash(hasher);
            map.len().hash(hasher);
            for (k, v) in map {
                k.hash(hasher);
                hash_json_value(v, hasher);
            }
        }
    }
}

fn hash_store_items(items: &[Value]) -> u64 {
    let mut hasher = DefaultHasher::new();
    items.len().hash(&mut hasher);
    for item in items {
        hash_json_value(item, &mut hasher);
    }
    hasher.finish()
}

fn build_store_entries(items: &[Value]) -> Vec<(bool, String)> {
    items
        .iter()
        .map(|item| {
            let is_discover = item["id"] == "store:discover";
            let title = item["title"].as_str().unwrap_or_default();
            let keywords = item["keywords"].as_str().unwrap_or_default();
            let mut combined = String::with_capacity(title.len() + keywords.len() + 1);
            combined.push_str(title);
            combined.push(' ');
            combined.push_str(keywords);
            (is_discover, combined.to_lowercase())
        })
        .collect()
}

fn match_store_indices(entries: &[(bool, String)], query: &str, limit: usize) -> Vec<usize> {
    if query.is_empty() {
        (0..entries.len().min(limit)).collect()
    } else {
        entries
            .iter()
            .enumerate()
            .filter(|(_, (is_discover, haystack))| !*is_discover && haystack.contains(query))
            .take(limit)
            .map(|(index, _)| index)
            .collect()
    }
}

pub fn view(entries: anyhow::Result<Vec<Entry>>) -> Value {
    let actions = json!([
        {"id":"store:add-local", "title":crate::i18n::text("Add Local Extension…")},
        {"id":"store:refresh", "title":crate::i18n::text("Refresh Store")},
        {"id":"store:browse-community", "title":crate::i18n::text("Browse Community Extensions (GitHub)")},
        {"id":"store:install-github", "title":crate::i18n::text("Install from GitHub URL…")}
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
    let normalized_query = query.trim().to_lowercase();
    let limit = if view["xcastCommunityStore"] == true {
        200
    } else {
        usize::MAX
    };
    let Some(store_items) = view["storeItems"].as_array() else {
        view["items"] = Value::Array(Vec::new());
        return;
    };
    let source_fp = hash_store_items(store_items);
    let visible_fp = view["items"]
        .as_array()
        .map(|items| hash_store_items(items))
        .unwrap_or(0);

    let matched_indices = {
        let mut cache = store_filter_cache().lock().unwrap();
        if let Some(pos) = cache
            .iter()
            .position(|e| e.source_fp == source_fp && e.limit == limit)
        {
            if pos > 0 {
                if let Some(entry) = cache.remove(pos) {
                    cache.push_front(entry);
                }
            }
            let entry = &mut cache[0];
            if entry.last_query == normalized_query && entry.last_visible_fp == visible_fp {
                return;
            }
            let matched = match_store_indices(&entry.entries, &normalized_query, limit);
            if matched == entry.last_matched && entry.last_visible_fp == visible_fp {
                entry.last_query = normalized_query;
                return;
            }
            entry.last_query = normalized_query;
            entry.last_matched = matched.clone();
            matched
        } else {
            let entries = build_store_entries(store_items);
            let matched = match_store_indices(&entries, &normalized_query, limit);
            let already_matches_full = normalized_query.is_empty()
                && matched.len() == store_items.len()
                && view["items"]
                    .as_array()
                    .is_some_and(|items| items.len() == store_items.len() && visible_fp == source_fp);
            if cache.len() >= STORE_FILTER_CACHE_CAPACITY {
                cache.pop_back();
            }
            cache.push_front(StoreFilterCacheEntry {
                source_fp,
                limit,
                entries,
                last_query: normalized_query,
                last_matched: matched.clone(),
                last_visible_fp: if already_matches_full { visible_fp } else { 0 },
            });
            if already_matches_full {
                return;
            }
            matched
        }
    };

    #[cfg(test)]
    STORE_FILTER_REBUILDS.with(|count| count.set(count.get() + 1));

    let filtered: Vec<Value> = matched_indices
        .into_iter()
        .filter_map(|index| store_items.get(index).cloned())
        .collect();
    let new_visible_fp = hash_store_items(&filtered);
    view["items"] = Value::Array(filtered);
    let mut cache = store_filter_cache().lock().unwrap();
    if let Some(entry) = cache
        .iter_mut()
        .find(|e| e.source_fp == source_fp && e.limit == limit)
    {
        entry.last_visible_fp = new_visible_fp;
    }
}

/// Build the searchable GitHub Community Extensions catalog list view (account-free).
/// Accepts any slice of serializable items matching `CommunityExtensionSummary`.
#[allow(dead_code)]
pub fn community_catalog_view<T: serde::Serialize>(
    entries: &[T],
    query: &str,
    error: Option<&str>,
) -> Value {
    let t = crate::i18n::text;
    let global_actions = json!([
        {"id":"community:install-github", "title":t("Install from GitHub URL…")},
        {"id":"community:refresh", "title":t("Refresh Community Catalog")},
        {"id":"community:back", "title":t("Back to Extension Store")}
    ]);

    let mut store_items = Vec::new();
    if let Some(err) = error {
        store_items.push(json!({
            "id": "community:error",
            "title": t("Community Catalog Unavailable"),
            "subtitle": t("Offline or GitHub unavailable"),
            "section": 0,
            "sectionTitle": t("Community Extensions (GitHub)"),
            "keywords": "offline error github community",
            "actions": global_actions,
            "detail": {
                "markdown": format!(
                    "{}\n\n{}",
                    t("## Community catalog unavailable\n\nNo account is required, but browsing the GitHub catalog requires internet access. You can still install a local extension or retry."),
                    err
                ),
                "metadata": [
                    {"title": t("Account"), "text": t("Not required")},
                    {"title": t("Status"), "text": err}
                ]
            }
        }));
    } else {
        for raw in entries {
            let Ok(val) = serde_json::to_value(raw) else {
                continue;
            };
            let slug = val["slug"].as_str().unwrap_or("").to_owned();
            if slug.is_empty() {
                continue;
            }
            let title = val["title"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(&slug)
                .to_owned();
            let owner = val["owner"].as_str().unwrap_or("raycast").to_owned();
            let repo = val["repo"].as_str().unwrap_or("extensions").to_owned();
            let git_ref = val["git_ref"].as_str().unwrap_or("main").to_owned();
            let subdir = val["subdir"].as_str().unwrap_or("").to_owned();
            let html_url = val["html_url"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if subdir.is_empty() {
                        format!("https://github.com/{owner}/{repo}")
                    } else {
                        format!("https://github.com/{owner}/{repo}/tree/{git_ref}/{subdir}")
                    }
                });
            let community_ref = json!({
                "owner": owner,
                "repo": repo,
                "git_ref": git_ref,
                "subdir": (!subdir.is_empty()).then_some(subdir.clone())
            });
            store_items.push(json!({
                "id": format!("community:ext:{slug}"),
                "title": title,
                "subtitle": format!("{owner}/{repo}"),
                "section": 0,
                "sectionTitle": t("Community Extensions (GitHub)"),
                "keywords": format!("{slug} {title} {owner} {repo} {subdir}"),
                "communityRef": community_ref,
                "htmlUrl": html_url,
                "actions": [
                    {"id":"community:preview", "title":t("Preview & Install…")},
                    {"id":"community:open-github", "title":t("Open on GitHub")},
                    {"id":"community:install-github", "title":t("Install from GitHub URL…")},
                    {"id":"community:refresh", "title":t("Refresh Community Catalog")},
                    {"id":"community:back", "title":t("Back to Extension Store")}
                ],
                "detail": {
                    "markdown": t("## Community extension (unverified)\n\nFetched from public GitHub without an XCast account. Preview its manifest, commands, AI tools, and npm dependencies before installing.\n\nUntrusted third-party code: npm dependencies install with --ignore-scripts and commands execute in XCast's restricted Node.js worker (not a full OS sandbox)."),
                    "metadata": [
                        {"title": t("Extension"), "text": title},
                        {"title": t("Repository"), "text": format!("{owner}/{repo}")},
                        {"title": t("Branch"), "text": git_ref},
                        {"title": t("Path"), "text": if subdir.is_empty() { "/".to_owned() } else { subdir }},
                        {"title": t("Trust"), "text": t("Unverified GitHub community code")}
                    ]
                }
            }));
        }
    }

    let mut view = json!({
        "kind": "list",
        "xcastCommunityStore": true,
        "isShowingDetail": true,
        "items": [],
        "storeItems": store_items,
        "actions": global_actions,
        "empty": t("No matching community extensions")
    });
    filter(&mut view, query);
    view
}

/// Build the manifest preview & confirmation view for an untrusted GitHub community extension.
/// Accepts any serializable value matching `CommunityExtensionPreview`.
#[allow(dead_code)]
pub fn community_preview_view<T: serde::Serialize>(preview: &T) -> Value {
    let t = crate::i18n::text;
    let preview_val = serde_json::to_value(preview).unwrap_or_else(|_| json!({}));
    let name = preview_val["name"].as_str().unwrap_or("extension");
    let title = preview_val["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(name);
    let author = preview_val["author"].as_str().unwrap_or("unknown");
    let version = preview_val["version"].as_str().unwrap_or("0.0.0");
    let description = preview_val["description"].as_str().unwrap_or("");
    let owner = preview_val["source"]["owner"].as_str().unwrap_or("");
    let repo = preview_val["source"]["repo"].as_str().unwrap_or("");
    let git_ref = preview_val["source"]["git_ref"].as_str().unwrap_or("main");
    let subdir = preview_val["source"]["subdir"].as_str();
    let source_label = match subdir {
        Some(sub) if !sub.is_empty() => format!("{owner}/{repo}@{git_ref}/{sub}"),
        _ => format!("{owner}/{repo}@{git_ref}"),
    };
    let html_url = match subdir {
        Some(sub) if !sub.is_empty() => {
            format!("https://github.com/{owner}/{repo}/tree/{git_ref}/{sub}")
        }
        _ => format!("https://github.com/{owner}/{repo}"),
    };

    let commands = preview_val["commands"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let tools = preview_val["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let deps = preview_val["dependencies"]
        .as_object()
        .cloned()
        .unwrap_or_default();

    let mut md = format!("# {title}\n\n");
    if !description.is_empty() {
        md.push_str(description);
        md.push_str("\n\n");
    }
    md.push_str(&t("## Untrusted Third-Party Code\n\nThis extension comes directly from GitHub and is NOT signed by XCast. XCast installs npm dependencies with `--ignore-scripts` (lifecycle scripts disabled) and runs commands in a restricted Node.js worker (not a full OS sandbox). Review commands, AI tools, and dependencies before installing."));
    md.push_str("\n\n");

    md.push_str(&format!("### {} ({})\n", t("Commands"), commands.len()));
    for cmd in &commands {
        let cname = cmd["name"].as_str().unwrap_or("");
        let ctitle = cmd["title"].as_str().unwrap_or(cname);
        let cmode = cmd["mode"].as_str().unwrap_or("view");
        md.push_str(&format!("- **{ctitle}** (`{cname}` · `{cmode}`)\n"));
    }

    if !tools.is_empty() {
        md.push_str(&format!("\n### {} ({})\n", t("AI Tools"), tools.len()));
        for tool in &tools {
            let tname = tool["name"].as_str().unwrap_or("");
            let tdesc = tool["description"].as_str().unwrap_or("");
            if tdesc.is_empty() {
                md.push_str(&format!("- `{tname}`\n"));
            } else {
                md.push_str(&format!("- `{tname}` — {tdesc}\n"));
            }
        }
    }

    md.push_str(&format!("\n### {} ({})\n", t("Dependencies"), deps.len()));
    if deps.is_empty() {
        md.push_str(&format!("- {}\n", t("None")));
    } else {
        for (pkg, ver) in deps.iter().take(24) {
            md.push_str(&format!("- `{pkg}`: `{}`\n", ver.as_str().unwrap_or("")));
        }
        if deps.len() > 24 {
            md.push_str(&format!("- … (+{} more)\n", deps.len() - 24));
        }
    }

    json!({
        "kind": "detail",
        "xcastCommunityPreview": true,
        "communityPreview": preview_val,
        "htmlUrl": html_url,
        "markdown": md,
        "metadata": [
            {"title": t("Extension"), "text": format!("{title} ({name})")},
            {"title": t("Version"), "text": version},
            {"title": t("Publisher (unverified)"), "text": author},
            {"title": t("Source"), "text": source_label},
            {"title": t("Commands"), "text": commands.len().to_string()},
            {"title": t("AI Tools"), "text": tools.len().to_string()},
            {"title": t("Dependencies"), "text": deps.len().to_string()},
            {"title": t("Trust"), "text": t("Unverified GitHub community code")}
        ],
        "actions": [
            {"id":"community:confirm-install", "title":t("Install Community Extension")},
            {"id":"community:open-github", "title":t("Open on GitHub")},
            {"id":"community:back", "title":t("Back to Extension Store")}
        ]
    })
}

/// Build the GitHub URL entry form view for installing a community extension by HTTPS URL.
#[allow(dead_code)]
pub fn github_url_form_view() -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "form",
        "xcastCommunityGithubForm": true,
        "fields": [
            {
                "id": "url",
                "kind": "textfield",
                "title": t("GitHub Extension URL"),
                "placeholder": "https://github.com/raycast/extensions/tree/main/extensions/...",
                "value": ""
            },
            {
                "kind": "description",
                "title": t("Security Notice"),
                "text": t("Only HTTPS github.com repository or /tree/<ref>/<subdir> URLs are accepted. XCast previews package.json before installing and never runs npm lifecycle scripts (--ignore-scripts). Community extensions are untrusted third-party code.")
            }
        ],
        "actions": [
            {"id":"community:fetch-url", "title":t("Preview Extension")},
            {"id":"community:browse", "title":t("Browse Community Extensions (GitHub)")},
            {"id":"community:back", "title":t("Back to Extension Store")}
        ]
    })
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

    #[test]
    fn discover_actions_expose_community_and_github_without_breaking_remove() {
        let store_view = view(Ok(vec![]));
        let discover_actions = store_view["items"][0]["actions"].as_array().unwrap();
        assert_eq!(discover_actions[0]["id"], "store:add-local");
        assert_eq!(discover_actions[1]["id"], "store:refresh");
        assert_eq!(discover_actions[2]["id"], "store:browse-community");
        assert_eq!(discover_actions[3]["id"], "store:install-github");
        let root_actions = store_view["actions"].as_array().unwrap();
        assert_eq!(root_actions[2]["id"], "store:browse-community");
        assert_eq!(root_actions[3]["id"], "store:install-github");
    }

    #[test]
    fn community_catalog_preview_and_url_form_views_build_safely() {
        let entries = vec![
            json!({
                "slug": "linear",
                "title": "Linear",
                "owner": "raycast",
                "repo": "extensions",
                "git_ref": "main",
                "subdir": "extensions/linear",
                "html_url": "https://github.com/raycast/extensions/tree/main/extensions/linear"
            }),
            json!({
                "slug": "spotify-player",
                "title": "Spotify Player",
                "owner": "raycast",
                "repo": "extensions",
                "git_ref": "main",
                "subdir": "extensions/spotify-player",
                "html_url": "https://github.com/raycast/extensions/tree/main/extensions/spotify-player"
            }),
        ];
        let mut catalog = community_catalog_view(&entries, "", None);
        assert_eq!(catalog["xcastCommunityStore"], true);
        assert_eq!(catalog["items"].as_array().unwrap().len(), 2);
        assert_eq!(catalog["items"][0]["actions"][0]["id"], "community:preview");
        filter(&mut catalog, "spot");
        assert_eq!(catalog["items"].as_array().unwrap().len(), 1);
        assert_eq!(catalog["items"][0]["title"], "Spotify Player");

        let offline = community_catalog_view::<Value>(&[], "", Some("network unreachable"));
        assert_eq!(offline["items"].as_array().unwrap().len(), 1);
        assert_eq!(offline["items"][0]["id"], "community:error");
        assert!(offline.to_string().contains("network unreachable"));

        let preview = community_preview_view(&json!({
            "source": {
                "owner": "raycast",
                "repo": "extensions",
                "git_ref": "main",
                "subdir": "extensions/linear"
            },
            "name": "linear",
            "title": "Linear",
            "author": "thomas",
            "version": "1.2.0",
            "description": "Manage issues",
            "commands": [{"name": "search", "title": "Search Issues", "mode": "view", "description": ""}],
            "tools": [{"name": "list-issues", "title": "List Issues", "description": "List issues"}],
            "dependencies": {"@raycast/api": "^1.80.0"}
        }));
        assert_eq!(preview["kind"], "detail");
        assert_eq!(preview["xcastCommunityPreview"], true);
        assert_eq!(preview["actions"][0]["id"], "community:confirm-install");
        let md = preview["markdown"].as_str().unwrap();
        assert!(md.contains("--ignore-scripts"));
        assert!(md.contains("Search Issues"));
        assert!(md.contains("list-issues"));

        let form = github_url_form_view();
        assert_eq!(form["kind"], "form");
        assert_eq!(form["xcastCommunityGithubForm"], true);
        assert_eq!(form["fields"][0]["id"], "url");
        assert_eq!(form["actions"][0]["id"], "community:fetch-url");
    }

    #[test]
    fn store_filter_skips_redundant_clones_and_preserves_discover_exclusion() {
        let tag = uuid::Uuid::new_v4().to_string();
        let store_items = json!([
            {"id": "store:discover", "title": "Discover", "keywords": "discover alpha"},
            {"id": format!("store:{tag}:1"), "title": "Alpha Tool", "keywords": "productivity"},
            {"id": format!("store:{tag}:2"), "title": "Beta Tool", "keywords": "dev"}
        ]);
        let mut view = json!({
            "kind": "list",
            "xcastStore": true,
            "items": store_items.clone(),
            "storeItems": store_items
        });
        let before = STORE_FILTER_REBUILDS.with(|c| c.get());
        filter(&mut view, "");
        assert_eq!(STORE_FILTER_REBUILDS.with(|c| c.get()), before);
        assert_eq!(view["items"].as_array().unwrap().len(), 3);

        filter(&mut view, "alpha");
        assert_eq!(view["items"].as_array().unwrap().len(), 1);
        assert_eq!(view["items"][0]["title"], "Alpha Tool");
        let after_alpha = STORE_FILTER_REBUILDS.with(|c| c.get());
        assert!(after_alpha > before);

        filter(&mut view, "  ALPHA ");
        filter(&mut view, "alpha tool");
        assert_eq!(STORE_FILTER_REBUILDS.with(|c| c.get()), after_alpha);

        // Mutating rendered item fields (accessories/actions/detail) with unchanged
        // id/title/subtitle must invalidate the cache and propagate to view["items"].
        view["storeItems"][1]["accessories"] = json!([{"text": "Installed"}]);
        view["storeItems"][1]["actions"] = json!([{"id": "store:remove", "title": "Remove"}]);
        filter(&mut view, "alpha tool");
        assert_eq!(view["items"][0]["accessories"][0]["text"], "Installed");
        assert_eq!(view["items"][0]["actions"][0]["id"], "store:remove");
    }
}
