//! Read-only local browser bookmarks (Chrome, Arc, Brave, Edge, Vivaldi, Safari, Firefox)
//! and live open tabs discovery / focusing via `browser_bridge` and read-only AppleScript.

use anyhow::{bail, ensure, Context, Result};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const MAX_BOOKMARK_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_BOOKMARKS_PER_BROWSER: usize = 3000;
const MAX_PROFILES_PER_BROWSER: usize = 32;
const MAX_RETURNED_BOOKMARKS: usize = 500;
const MAX_FOLDER_DEPTH: usize = 32;

const CHROMIUM_BROWSERS: &[(&str, &str)] = &[
    ("Google Chrome", "Google/Chrome"),
    ("Arc", "Arc/User Data"),
    ("Brave", "BraveSoftware/Brave-Browser"),
    ("Microsoft Edge", "Microsoft Edge"),
    ("Vivaldi", "Vivaldi"),
];

const APPLESCRIPT_BROWSERS: &[&str] = &[
    "Safari",
    "Google Chrome",
    "Arc",
    "Brave Browser",
    "Microsoft Edge",
    "Vivaldi",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserBookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    pub browser: String,
    pub folder: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkScanResult {
    pub bookmarks: Vec<BrowserBookmark>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserTab {
    pub id: String,
    pub title: String,
    pub url: String,
    pub browser: String,
    pub window_index: Option<i64>,
    pub tab_index: Option<i64>,
    pub bridge_tab_id: Option<i64>,
    pub active: bool,
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn is_safe_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 || trimmed.chars().any(char::is_control) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")) && trimmed.len() > 8
}

pub fn open_bookmark(url: &str) -> Result<()> {
    let trimmed = url.trim();
    ensure!(
        is_safe_http_url(trimmed),
        "Only http:// and https:// bookmark URLs can be opened"
    );
    let output = Command::new("/usr/bin/open").arg(trimmed).output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("Failed to open URL ({})", output.status);
        }
        bail!("Failed to open URL: {msg}");
    }
    Ok(())
}

pub fn parse_chromium_bookmarks_json(raw: &[u8], browser: &str) -> Result<Vec<BrowserBookmark>> {
    let doc: Value = serde_json::from_slice(raw)
        .with_context(|| format!("Invalid Chromium bookmarks JSON for {browser}"))?;
    let Some(roots) = doc.get("roots").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (root_key, node) in roots {
        let root_label = node
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(root_key.as_str());
        walk_chromium_node(node, browser, root_label, 0, &mut out);
        if out.len() >= MAX_BOOKMARKS_PER_BROWSER {
            break;
        }
    }
    Ok(out)
}

fn walk_chromium_node(
    node: &Value,
    browser: &str,
    folder: &str,
    depth: usize,
    out: &mut Vec<BrowserBookmark>,
) {
    if depth > MAX_FOLDER_DEPTH || out.len() >= MAX_BOOKMARKS_PER_BROWSER {
        return;
    }
    let node_type = node.get("type").and_then(Value::as_str).unwrap_or("");
    if node_type == "url" {
        let url = node.get("url").and_then(Value::as_str).unwrap_or("").trim();
        if is_safe_http_url(url) {
            let raw_title = node
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let title = if raw_title.is_empty() { url } else { raw_title };
            let raw_id = node
                .get("guid")
                .or_else(|| node.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let id = if raw_id.is_empty() {
                format!("{browser}:{}", out.len())
            } else {
                format!("{browser}:{raw_id}")
            };
            out.push(BrowserBookmark {
                id,
                title: title.to_owned(),
                url: url.to_owned(),
                browser: browser.to_owned(),
                folder: folder.to_owned(),
            });
        }
        return;
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        let next_folder = if depth == 0 {
            folder.to_owned()
        } else {
            let name = node
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if name.is_empty() {
                folder.to_owned()
            } else if folder.is_empty() {
                name.to_owned()
            } else {
                format!("{folder} / {name}")
            }
        };
        for child in children {
            if out.len() >= MAX_BOOKMARKS_PER_BROWSER {
                break;
            }
            walk_chromium_node(child, browser, &next_folder, depth + 1, out);
        }
    }
}

pub fn parse_safari_bookmarks_json(raw: &[u8]) -> Result<Vec<BrowserBookmark>> {
    let doc: Value = serde_json::from_slice(raw).context("Invalid Safari bookmarks JSON")?;
    let mut out = Vec::new();
    walk_safari_node(&doc, "", 0, &mut out);
    Ok(out)
}

fn walk_safari_node(node: &Value, folder: &str, depth: usize, out: &mut Vec<BrowserBookmark>) {
    if depth > MAX_FOLDER_DEPTH || out.len() >= MAX_BOOKMARKS_PER_BROWSER {
        return;
    }
    let kind = node
        .get("WebBookmarkType")
        .and_then(Value::as_str)
        .unwrap_or("");
    if kind == "WebBookmarkTypeLeaf" {
        let url = node
            .get("URLString")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if is_safe_http_url(url) {
            let title = node
                .get("URIDictionary")
                .and_then(|d| d.get("title"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(url);
            let uuid = node
                .get("WebBookmarkUUID")
                .and_then(Value::as_str)
                .unwrap_or("");
            let id = if uuid.is_empty() {
                format!("Safari:{}", out.len())
            } else {
                format!("Safari:{uuid}")
            };
            out.push(BrowserBookmark {
                id,
                title: title.to_owned(),
                url: url.to_owned(),
                browser: "Safari".into(),
                folder: folder.to_owned(),
            });
        }
        return;
    }

    let raw_title = node
        .get("Title")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if raw_title == "History" {
        return;
    }
    let display_title = match raw_title {
        "BookmarksBar" => "Favorites",
        "BookmarksMenu" => "Bookmarks Menu",
        "com.apple.ReadingList" => "Reading List",
        other => other,
    };
    let next_folder = if display_title.is_empty() {
        folder.to_owned()
    } else if folder.is_empty() {
        display_title.to_owned()
    } else {
        format!("{folder} / {display_title}")
    };
    if let Some(children) = node.get("Children").and_then(Value::as_array) {
        for child in children {
            if out.len() >= MAX_BOOKMARKS_PER_BROWSER {
                break;
            }
            walk_safari_node(child, &next_folder, depth + 1, out);
        }
    }
}

fn is_permission_denied_message(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("operation not permitted")
        || lower.contains("permission denied")
        || lower.contains("don’t have permission")
        || lower.contains("don't have permission")
        || lower.contains("not permitted")
}

fn read_safari_bookmarks(home: &Path) -> Result<Vec<BrowserBookmark>> {
    let plist_path = home.join("Library/Safari/Bookmarks.plist");
    match fs::metadata(&plist_path) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            bail!("Safari bookmarks require Full Disk Access (System Settings > Privacy & Security > Full Disk Access)");
        }
        Err(err) => return Err(err.into()),
    }

    let output = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-", "--"])
        .arg(&plist_path)
        .stdin(Stdio::null())
        .output()
        .context("Failed to run plutil for Safari bookmarks")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if is_permission_denied_message(&stderr) {
            bail!("Safari bookmarks require Full Disk Access (System Settings > Privacy & Security > Full Disk Access)");
        }
        let msg = stderr.trim();
        bail!(
            "Failed to read Safari bookmarks: {}",
            if msg.is_empty() { "plutil error" } else { msg }
        );
    }
    parse_safari_bookmarks_json(&output.stdout)
}

/// Copies `places.sqlite` (and any `-wal`/`-shm` sidecars) to a private temporary snapshot
/// directory so Firefox's live database is never locked, then queries bookmarks read-only.
pub fn read_firefox_bookmarks_snapshot(places_db: &Path) -> Result<Vec<BrowserBookmark>> {
    let meta = fs::metadata(places_db)
        .with_context(|| format!("Firefox places.sqlite not found at {}", places_db.display()))?;
    if meta.len() > MAX_BOOKMARK_FILE_BYTES * 4 {
        bail!("Firefox places.sqlite exceeds 128 MiB safety cap");
    }

    let temp_dir = std::env::temp_dir().join(format!("xcast-ff-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&temp_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temp_dir, fs::Permissions::from_mode(0o700))?;
    }
    let _guard = TempDirGuard(temp_dir.clone());

    let snap_db = temp_dir.join("places.sqlite");
    fs::copy(places_db, &snap_db).context("Failed to copy Firefox places.sqlite snapshot")?;
    for suffix in ["-wal", "-shm"] {
        let mut src_os = places_db.as_os_str().to_os_string();
        src_os.push(suffix);
        let src = PathBuf::from(src_os);
        if src.is_file() {
            let mut dst_os = snap_db.as_os_str().to_os_string();
            dst_os.push(suffix);
            let _ = fs::copy(&src, PathBuf::from(dst_os));
        }
    }

    let conn = Connection::open_with_flags(
        &snap_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .context("Failed to open Firefox places.sqlite snapshot")?;

    let mut stmt = conn.prepare(
        "SELECT b.id, COALESCE(NULLIF(TRIM(b.title), ''), NULLIF(TRIM(p.title), ''), p.url), p.url, COALESCE(parent.title, '') \
         FROM moz_bookmarks b \
         JOIN moz_places p ON b.fk = p.id \
         LEFT JOIN moz_bookmarks parent ON b.parent = parent.id \
         WHERE b.type = 1 AND (p.url LIKE 'http://%' OR p.url LIKE 'https://%') \
         ORDER BY COALESCE(b.lastModified, 0) DESC, b.id DESC \
         LIMIT 2000",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;

    let mut out = Vec::new();
    for row in rows.flatten() {
        let (bid, title, url, folder) = row;
        if is_safe_http_url(&url) {
            out.push(BrowserBookmark {
                id: format!("Firefox:{bid}"),
                title: title.trim().to_owned(),
                url: url.trim().to_owned(),
                browser: "Firefox".into(),
                folder: folder.trim().to_owned(),
            });
        }
    }
    Ok(out)
}

fn browser_base_name(browser: &str) -> &str {
    browser
        .split_once(" (")
        .map(|(base, _)| base)
        .unwrap_or(browser)
}

fn chromium_profile_dirs(root: &Path) -> Vec<(String, PathBuf)> {
    let mut profile_dirs = Vec::new();
    let default_dir = root.join("Default");
    if default_dir.is_dir() {
        profile_dirs.push(("Default".to_owned(), default_dir));
    }
    if let Ok(entries) = fs::read_dir(root) {
        let mut extras: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if !path.is_dir() {
                    return None;
                }
                let name = path.file_name()?.to_str()?;
                if name.starts_with("Profile ") || name == "Guest Profile" {
                    Some((name.to_owned(), path))
                } else {
                    None
                }
            })
            .collect();
        fn profile_sort_key(name: &str) -> (bool, u64, &str) {
            let is_guest = name == "Guest Profile";
            let num = name
                .strip_prefix("Profile ")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(u64::MAX);
            (is_guest, num, name)
        }
        extras.sort_by(|(a, _), (b, _)| profile_sort_key(a).cmp(&profile_sort_key(b)));
        profile_dirs.extend(extras);
    }
    profile_dirs.truncate(MAX_PROFILES_PER_BROWSER);
    profile_dirs
}

fn read_chromium_browser_bookmarks(
    support_dir: &Path,
    browser: &str,
    rel_root: &str,
) -> Vec<BrowserBookmark> {
    let root = support_dir.join(rel_root);
    if !root.is_dir() {
        return Vec::new();
    }
    let profile_dirs = chromium_profile_dirs(&root);

    let mut out = Vec::new();
    let mut seen_urls = HashSet::new();
    for (profile_name, profile_dir) in profile_dirs {
        let bookmark_file = profile_dir.join("Bookmarks");
        let Ok(meta) = fs::metadata(&bookmark_file) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_BOOKMARK_FILE_BYTES {
            continue;
        }
        let display_browser = if profile_name == "Default" {
            browser.to_owned()
        } else {
            format!("{browser} ({profile_name})")
        };
        if let Ok(raw) = fs::read(&bookmark_file) {
            if let Ok(parsed) = parse_chromium_bookmarks_json(&raw, &display_browser) {
                for item in parsed {
                    if !seen_urls.insert(item.url.clone()) {
                        continue;
                    }
                    out.push(item);
                    if out.len() >= MAX_BOOKMARKS_PER_BROWSER {
                        return out;
                    }
                }
            }
        }
    }
    out
}

fn read_firefox_bookmarks(support_dir: &Path) -> Result<Vec<BrowserBookmark>> {
    let profiles_dir = support_dir.join("Firefox/Profiles");
    if !profiles_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut profile_dirs: Vec<PathBuf> = fs::read_dir(&profiles_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join("places.sqlite").is_file())
        .collect();
    profile_dirs.sort();
    profile_dirs.truncate(MAX_PROFILES_PER_BROWSER);
    for profile in profile_dirs {
        let db = profile.join("places.sqlite");
        if let Ok(items) = read_firefox_bookmarks_snapshot(&db) {
            let profile_name = profile
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            for mut item in items {
                if !seen_urls.insert(item.url.clone()) {
                    continue;
                }
                if !profile_name.is_empty() {
                    if let Some(suffix) = item.id.strip_prefix("Firefox:") {
                        item.id = format!("Firefox:{profile_name}:{suffix}");
                    }
                }
                out.push(item);
                if out.len() >= MAX_BOOKMARKS_PER_BROWSER {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

#[allow(dead_code)]
pub fn list_all_bookmarks() -> BookmarkScanResult {
    list_bookmarks("")
}

pub fn list_bookmarks(query: &str) -> BookmarkScanResult {
    let mut result = BookmarkScanResult::default();
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        result.warnings.push("HOME directory is unset".into());
        return result;
    };
    let support_dir = home.join("Library/Application Support");
    let mut collected = Vec::new();

    for &(browser, rel_root) in CHROMIUM_BROWSERS {
        collected.extend(read_chromium_browser_bookmarks(&support_dir, browser, rel_root));
    }
    match read_safari_bookmarks(&home) {
        Ok(safari) => collected.extend(safari),
        Err(err) => result.warnings.push(err.to_string()),
    }
    match read_firefox_bookmarks(&support_dir) {
        Ok(firefox) => collected.extend(firefox),
        Err(err) => result.warnings.push(err.to_string()),
    }

    result.bookmarks = filter_and_dedupe_bookmarks(collected, query, MAX_RETURNED_BOOKMARKS);
    result
}

pub fn filter_and_dedupe_bookmarks(
    bookmarks: Vec<BrowserBookmark>,
    query: &str,
    limit: usize,
) -> Vec<BrowserBookmark> {
    let needle = query.trim().to_ascii_lowercase();
    let mut seen = HashSet::new();
    let mut filtered = Vec::new();
    for item in bookmarks {
        let dedupe_key = (
            browser_base_name(&item.browser).to_owned(),
            item.url.clone(),
        );
        if !seen.insert(dedupe_key) {
            continue;
        }
        if !needle.is_empty() {
            let matches = item.title.to_ascii_lowercase().contains(&needle)
                || item.url.to_ascii_lowercase().contains(&needle)
                || item.folder.to_ascii_lowercase().contains(&needle)
                || item.browser.to_ascii_lowercase().contains(&needle);
            if !matches {
                continue;
            }
        }
        filtered.push(item);
        if filtered.len() >= limit {
            break;
        }
    }
    filtered
}

fn parse_bridge_tabs(val: &Value) -> Vec<BrowserTab> {
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let mut tabs = Vec::new();
    for item in arr {
        let Some(url) = item.get("url").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if url.is_empty() {
            continue;
        }
        let bridge_id = item.get("id").and_then(Value::as_i64);
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(url);
        let active = item.get("active").and_then(Value::as_bool).unwrap_or(false);
        tabs.push(BrowserTab {
            id: format!(
                "bridge:{}",
                bridge_id.map(|i| i.to_string()).unwrap_or_else(|| tabs.len().to_string())
            ),
            title: title.to_owned(),
            url: url.to_owned(),
            browser: "Browser Extension".into(),
            window_index: None,
            tab_index: None,
            bridge_tab_id: bridge_id,
            active,
        });
    }
    tabs
}

fn parse_applescript_tabs_json(raw: &[u8]) -> Vec<BrowserTab> {
    let Ok(Value::Array(arr)) = serde_json::from_slice::<Value>(raw) else {
        return Vec::new();
    };
    let mut tabs = Vec::new();
    for item in arr {
        let browser = item
            .get("browser")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let url = item.get("url").and_then(Value::as_str).unwrap_or("").trim();
        if browser.is_empty() || url.is_empty() {
            continue;
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(url);
        let win_idx = item.get("windowIndex").and_then(Value::as_i64);
        let tab_idx = item.get("tabIndex").and_then(Value::as_i64);
        let active = item.get("active").and_then(Value::as_bool).unwrap_or(false);
        tabs.push(BrowserTab {
            id: format!(
                "{browser}:{}:{}",
                win_idx.unwrap_or(0),
                tab_idx.unwrap_or(0)
            ),
            title: title.to_owned(),
            url: url.to_owned(),
            browser: browser.to_owned(),
            window_index: win_idx,
            tab_index: tab_idx,
            bridge_tab_id: None,
            active,
        });
    }
    tabs
}

fn query_running_browsers_tabs() -> Result<Vec<BrowserTab>> {
    // Read-only JXA script that ONLY inspects already-running browsers (never launches closed apps).
    let jxa = r#"
function run() {
  var results = [];
  function safeRunning(appName) {
    try { return Application(appName).running(); } catch (e) { return false; }
  }
  if (safeRunning("Safari")) {
    try {
      var safari = Application("Safari");
      var wins = safari.windows();
      for (var w = 0; w < wins.length && results.length < 300; w++) {
        var win = wins[w];
        var curUrl = "";
        try { curUrl = String(win.currentTab.url() || ""); } catch (e) {}
        var tabs = [];
        try { tabs = win.tabs(); } catch (e) { continue; }
        for (var t = 0; t < tabs.length && results.length < 300; t++) {
          try {
            var tab = tabs[t];
            var u = String(tab.url() || "");
            if (!u) continue;
            var title = String(tab.name() || u);
            results.push({
              browser: "Safari",
              title: title,
              url: u,
              windowIndex: w + 1,
              tabIndex: t + 1,
              active: u === curUrl
            });
          } catch (e) {}
        }
      }
    } catch (e) {}
  }
  var chromium = ["Google Chrome", "Arc", "Brave Browser", "Microsoft Edge", "Vivaldi"];
  for (var b = 0; b < chromium.length && results.length < 300; b++) {
    var appName = chromium[b];
    if (!safeRunning(appName)) continue;
    try {
      var app = Application(appName);
      var wins = app.windows();
      for (var w = 0; w < wins.length && results.length < 300; w++) {
        var win = wins[w];
        var activeIdx = -1;
        try { activeIdx = Number(win.activeTabIndex()); } catch (e) {}
        var tabs = [];
        try { tabs = win.tabs(); } catch (e) { continue; }
        for (var t = 0; t < tabs.length && results.length < 300; t++) {
          try {
            var tab = tabs[t];
            var u = String(tab.url() || "");
            if (!u) continue;
            var title = String(tab.title() || u);
            results.push({
              browser: appName,
              title: title,
              url: u,
              windowIndex: w + 1,
              tabIndex: t + 1,
              active: (t + 1) === activeIdx
            });
          } catch (e) {}
        }
      }
    } catch (e) {}
  }
  return JSON.stringify(results);
}
"#;
    let output = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", jxa])
        .stdin(Stdio::null())
        .output()
        .context("Failed to query open browser tabs via osascript")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("Failed to query open browser tabs ({})", output.status);
        }
        bail!("{msg}");
    }
    Ok(parse_applescript_tabs_json(&output.stdout))
}

pub fn filter_and_dedupe_tabs(tabs: Vec<BrowserTab>, query: &str) -> Vec<BrowserTab> {
    let needle = query.trim().to_ascii_lowercase();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tab in tabs {
        if !seen.insert((tab.url.clone(), tab.title.clone())) {
            continue;
        }
        if !needle.is_empty() {
            let matched = tab.title.to_ascii_lowercase().contains(&needle)
                || tab.url.to_ascii_lowercase().contains(&needle)
                || tab.browser.to_ascii_lowercase().contains(&needle);
            if !matched {
                continue;
            }
        }
        out.push(tab);
    }
    out
}

pub fn list_open_tabs(query: &str) -> Result<Vec<BrowserTab>> {
    let mut combined = Vec::new();
    if crate::browser_bridge::available() {
        if let Ok(val) = crate::browser_bridge::request("get_tabs", &Value::Null) {
            combined.extend(parse_bridge_tabs(&val));
        }
    }
    match query_running_browsers_tabs() {
        Ok(os_tabs) => combined.extend(os_tabs),
        Err(err) => {
            if combined.is_empty() {
                return Err(err);
            }
        }
    }
    Ok(filter_and_dedupe_tabs(combined, query))
}

pub fn is_supported_applescript_browser(browser: &str) -> bool {
    APPLESCRIPT_BROWSERS.contains(&browser)
}

const SAFARI_FOCUS_TAB_APPLESCRIPT: &str = "\
on run argv
set wIdx to item 1 of argv as integer
set tIdx to item 2 of argv as integer
tell application \"Safari\"
set current tab of window wIdx to tab tIdx of window wIdx
set index of window wIdx to 1
activate
end tell
end run";

const CHROMIUM_FOCUS_TAB_JXA: &str = r#"
function run(argv) {
  var appName = String(argv[0] || "");
  var wIdx = parseInt(argv[1], 10);
  var tIdx = parseInt(argv[2], 10);
  if (!appName || !(wIdx > 0) || !(tIdx > 0)) {
    throw new Error("Invalid browser tab target");
  }
  var app = Application(appName);
  if (!app.running()) {
    throw new Error(appName + " is not running");
  }
  var wins = app.windows();
  if (wIdx > wins.length) {
    throw new Error("Browser window no longer exists");
  }
  var win = wins[wIdx - 1];
  var focused = false;
  try {
    win.activeTabIndex = tIdx;
    focused = true;
  } catch (e) {}
  if (!focused) {
    var tabs = win.tabs();
    if (tIdx <= tabs.length) {
      tabs[tIdx - 1].select();
      focused = true;
    }
  }
  if (!focused) {
    throw new Error("Browser tab no longer exists");
  }
  try {
    win.index = 1;
  } catch (e) {}
  app.activate();
  return "ok";
}
"#;

pub fn focus_tab(tab: &BrowserTab) -> Result<()> {
    if let Some(tab_id) = tab.bridge_tab_id {
        if tab_id >= 0
            && crate::browser_bridge::available()
            && crate::browser_bridge::request("focus_tab", &json!({"tabId": tab_id})).is_ok()
        {
            return Ok(());
        }
    }

    if let (Some(win_idx), Some(tab_idx)) = (tab.window_index, tab.tab_index) {
        if win_idx > 0 && tab_idx > 0 && is_supported_applescript_browser(&tab.browser) {
            let mut cmd = Command::new("/usr/bin/osascript");
            if tab.browser == "Safari" {
                cmd.args(["-e", SAFARI_FOCUS_TAB_APPLESCRIPT, "--"])
                    .arg(win_idx.to_string())
                    .arg(tab_idx.to_string());
            } else {
                cmd.args(["-l", "JavaScript", "-e", CHROMIUM_FOCUS_TAB_JXA, "--"])
                    .arg(&tab.browser)
                    .arg(win_idx.to_string())
                    .arg(tab_idx.to_string());
            }
            let output = cmd.stdin(Stdio::null()).output()?;
            if output.status.success() {
                return Ok(());
            }
            let stderr = String::from_utf8_lossy(&output.stderr);
            let msg = stderr.trim();
            if !msg.is_empty() {
                bail!("Failed to focus tab in {}: {msg}", tab.browser);
            }
        }
    }

    if is_safe_http_url(&tab.url) {
        return open_bookmark(&tab.url);
    }
    bail!("Unable to focus browser tab")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chromium_bookmarks_and_filters_unsafe_urls() -> Result<()> {
        let sample = br#"{
            "roots": {
                "bookmark_bar": {
                    "name": "Bookmarks Bar",
                    "type": "folder",
                    "children": [
                        {"guid": "g1", "name": "Rust Docs", "type": "url", "url": "https://doc.rust-lang.org/"},
                        {"guid": "g2", "name": "Bookmarklet", "type": "url", "url": "javascript:alert(1)"},
                        {
                            "name": "Work",
                            "type": "folder",
                            "children": [
                                {"guid": "g3", "name": "GitHub", "type": "url", "url": "https://github.com"}
                            ]
                        }
                    ]
                }
            }
        }"#;
        let parsed = parse_chromium_bookmarks_json(sample, "Google Chrome")?;
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].title, "Rust Docs");
        assert_eq!(parsed[0].folder, "Bookmarks Bar");
        assert_eq!(parsed[1].title, "GitHub");
        assert_eq!(parsed[1].folder, "Bookmarks Bar / Work");
        Ok(())
    }

    #[test]
    fn parses_safari_bookmarks_json_and_skips_history() -> Result<()> {
        let sample = br#"{
            "Title": "",
            "WebBookmarkType": "WebBookmarkTypeList",
            "Children": [
                {
                    "Title": "BookmarksBar",
                    "WebBookmarkType": "WebBookmarkTypeList",
                    "Children": [
                        {
                            "WebBookmarkType": "WebBookmarkTypeLeaf",
                            "WebBookmarkUUID": "u1",
                            "URLString": "https://webkit.org/",
                            "URIDictionary": { "title": "WebKit" }
                        }
                    ]
                },
                {
                    "Title": "History",
                    "WebBookmarkType": "WebBookmarkTypeList",
                    "Children": [
                        {
                            "WebBookmarkType": "WebBookmarkTypeLeaf",
                            "URLString": "https://ignored.example/"
                        }
                    ]
                }
            ]
        }"#;
        let parsed = parse_safari_bookmarks_json(sample)?;
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].title, "WebKit");
        assert_eq!(parsed[0].folder, "Favorites");
        assert_eq!(parsed[0].browser, "Safari");
        Ok(())
    }

    #[test]
    fn reads_firefox_places_sqlite_via_isolated_temp_snapshot() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db_path = dir.path().join("places.sqlite");
        {
            let conn = Connection::open(&db_path)?;
            conn.execute_batch(
                "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, title TEXT);
                 CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, title TEXT, lastModified INTEGER);
                 INSERT INTO moz_bookmarks (id, type, fk, parent, title, lastModified) VALUES (2, 2, NULL, 1, 'Bookmarks Toolbar', 100);
                 INSERT INTO moz_places (id, url, title) VALUES (10, 'https://mozilla.org', 'Mozilla');
                 INSERT INTO moz_places (id, url, title) VALUES (11, 'place:sort=8', 'Recent Tags');
                 INSERT INTO moz_bookmarks (id, type, fk, parent, title, lastModified) VALUES (100, 1, 10, 2, 'Mozilla Home', 200);
                 INSERT INTO moz_bookmarks (id, type, fk, parent, title, lastModified) VALUES (101, 1, 11, 2, 'Internal', 300);",
            )?;
        }

        let items = read_firefox_bookmarks_snapshot(&db_path)?;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Mozilla Home");
        assert_eq!(items[0].url, "https://mozilla.org");
        assert_eq!(items[0].folder, "Bookmarks Toolbar");
        assert_eq!(items[0].browser, "Firefox");
        Ok(())
    }

    #[test]
    fn scans_multiple_chromium_profiles_tags_non_default_and_dedupes_by_browser_base() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let chrome_root = dir.path().join("Google/Chrome");
        let write_bookmarks = |profile: &str, entries: &[(&str, &str, &str)]| -> Result<()> {
            let pdir = chrome_root.join(profile);
            fs::create_dir_all(&pdir)?;
            let children: Vec<Value> = entries
                .iter()
                .map(|(guid, name, url)| {
                    json!({
                        "guid": guid,
                        "name": name,
                        "type": "url",
                        "url": url,
                    })
                })
                .collect();
            let doc = json!({
                "roots": {
                    "bookmark_bar": {
                        "name": "Bookmarks Bar",
                        "type": "folder",
                        "children": children,
                    }
                }
            });
            fs::write(pdir.join("Bookmarks"), serde_json::to_vec(&doc)?)?;
            Ok(())
        };

        write_bookmarks(
            "Default",
            &[
                ("g1", "Shared Docs", "https://shared.example.com"),
                ("g2", "Personal", "https://personal.example.com"),
            ],
        )?;
        write_bookmarks(
            "Profile 1",
            &[
                ("g1", "Shared Docs Dup", "https://shared.example.com"),
                ("g3", "Work Portal", "https://work.example.com"),
            ],
        )?;
        write_bookmarks(
            "Guest Profile",
            &[("g4", "Guest Help", "https://guest.example.com")],
        )?;
        // Non-user profile folder should be ignored.
        write_bookmarks(
            "System Profile",
            &[("g5", "Ignored", "https://ignored.example.com")],
        )?;

        let scanned = read_chromium_browser_bookmarks(dir.path(), "Google Chrome", "Google/Chrome");
        assert_eq!(scanned.len(), 4);
        assert_eq!(scanned[0].browser, "Google Chrome");
        assert_eq!(scanned[0].url, "https://shared.example.com");
        assert_eq!(scanned[1].browser, "Google Chrome");
        assert_eq!(scanned[1].url, "https://personal.example.com");
        assert_eq!(scanned[2].browser, "Google Chrome (Profile 1)");
        assert_eq!(scanned[2].url, "https://work.example.com");
        assert_eq!(scanned[3].browser, "Google Chrome (Guest Profile)");
        assert_eq!(scanned[3].url, "https://guest.example.com");

        // Verify filter_and_dedupe_bookmarks also deduplicates by (browser_base, url) while
        // preserving identical URLs across different browsers.
        let synthetic = vec![
            BrowserBookmark {
                id: "Google Chrome:1".into(),
                title: "Shared".into(),
                url: "https://same.example.com".into(),
                browser: "Google Chrome".into(),
                folder: "Bar".into(),
            },
            BrowserBookmark {
                id: "Google Chrome (Profile 1):1".into(),
                title: "Shared Profile 1".into(),
                url: "https://same.example.com".into(),
                browser: "Google Chrome (Profile 1)".into(),
                folder: "Bar".into(),
            },
            BrowserBookmark {
                id: "Firefox:1".into(),
                title: "Shared Firefox".into(),
                url: "https://same.example.com".into(),
                browser: "Firefox".into(),
                folder: "Toolbar".into(),
            },
        ];
        let deduped = filter_and_dedupe_bookmarks(synthetic, "", 50);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].browser, "Google Chrome");
        assert_eq!(deduped[1].browser, "Firefox");
        Ok(())
    }

    #[test]
    fn scans_multiple_firefox_profiles_and_dedupes_by_url() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profiles_root = dir.path().join("Firefox/Profiles");
        let seed_profile = |name: &str, rows: &[(i64, &str, &str)]| -> Result<()> {
            let pdir = profiles_root.join(name);
            fs::create_dir_all(&pdir)?;
            let db_path = pdir.join("places.sqlite");
            let conn = Connection::open(&db_path)?;
            conn.execute_batch(
                "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, title TEXT);
                 CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, title TEXT, lastModified INTEGER);
                 INSERT INTO moz_bookmarks (id, type, fk, parent, title, lastModified) VALUES (2, 2, NULL, 1, 'Toolbar', 100);",
            )?;
            for (idx, (bid, title, url)) in rows.iter().enumerate() {
                let place_id = (idx as i64) + 10;
                conn.execute(
                    "INSERT INTO moz_places (id, url, title) VALUES (?1, ?2, ?3)",
                    rusqlite::params![place_id, url, title],
                )?;
                conn.execute(
                    "INSERT INTO moz_bookmarks (id, type, fk, parent, title, lastModified) VALUES (?1, 1, ?2, 2, ?3, ?4)",
                    rusqlite::params![bid, place_id, title, 200 + (idx as i64)],
                )?;
            }
            Ok(())
        };

        seed_profile(
            "aaaa.default-release",
            &[
                (100, "Shared Site", "https://shared-ff.example.com"),
                (101, "Alpha Docs", "https://alpha-ff.example.com"),
            ],
        )?;
        seed_profile(
            "bbbb.work",
            &[
                (100, "Shared Site Dup", "https://shared-ff.example.com"),
                (101, "Work Wiki", "https://work-ff.example.com"),
            ],
        )?;
        // Profile directory without places.sqlite should be skipped cleanly.
        fs::create_dir_all(profiles_root.join("cccc.empty"))?;

        let items = read_firefox_bookmarks(dir.path())?;
        assert_eq!(items.len(), 3);
        let urls: Vec<&str> = items.iter().map(|b| b.url.as_str()).collect();
        assert!(urls.contains(&"https://shared-ff.example.com"));
        assert!(urls.contains(&"https://alpha-ff.example.com"));
        assert!(urls.contains(&"https://work-ff.example.com"));
        // Distinct IDs even when both profiles had SQLite bookmark id 101.
        let ids: HashSet<&str> = items.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids.len(), 3);
        Ok(())
    }

    #[test]
    fn tab_parsing_filtering_dedup_and_safety_checks_work() {
        assert!(is_safe_http_url("https://example.com/path"));
        assert!(!is_safe_http_url("javascript:alert(1)"));
        assert!(!is_safe_http_url("file:///etc/passwd"));
        assert!(is_permission_denied_message("Operation not permitted"));
        assert!(is_supported_applescript_browser("Safari"));
        assert!(!is_supported_applescript_browser("EvilApp"));

        let bridge = parse_bridge_tabs(&json!([
            {"id": 7, "title": "Docs", "url": "https://docs.rs", "active": true}
        ]));
        let os = parse_applescript_tabs_json(
            br#"[{"browser":"Google Chrome","title":"Docs","url":"https://docs.rs","windowIndex":1,"tabIndex":2,"active":false},{"browser":"Safari","title":"Apple","url":"https://apple.com","windowIndex":1,"tabIndex":1,"active":true}]"#,
        );
        let mut all = bridge;
        all.extend(os);
        let deduped = filter_and_dedupe_tabs(all, "");
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].bridge_tab_id, Some(7));
        assert_eq!(filter_and_dedupe_tabs(deduped, "apple").len(), 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn focus_tab_scripts_compile_with_osacompile() -> Result<()> {
        use std::io::Write;

        let dir = tempfile::tempdir()?;
        for (lang, name, source) in [
            ("AppleScript", "safari_focus.scpt", SAFARI_FOCUS_TAB_APPLESCRIPT),
            ("JavaScript", "chromium_focus.scpt", CHROMIUM_FOCUS_TAB_JXA),
        ] {
            let out_path = dir.path().join(name);
            let mut child = Command::new("/usr/bin/osacompile")
                .args(["-l", lang, "-o"])
                .arg(&out_path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            child
                .stdin
                .take()
                .context("osacompile stdin")?
                .write_all(source.as_bytes())?;
            let output = child.wait_with_output()?;
            assert!(
                output.status.success(),
                "osacompile ({lang}) failed for {name}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(out_path.is_file());
        }
        Ok(())
    }
}
