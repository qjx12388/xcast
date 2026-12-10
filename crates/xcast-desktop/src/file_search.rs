use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, LazyLock, Mutex,
    },
    time::{Duration, Instant, SystemTime},
};
use xcast_core::{Entry, EntryKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortOrder {
    #[default]
    Relevance,
    Name,
    ModifiedNewest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchScope {
    #[default]
    ConfiguredRoots,
    EntireMac,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct FileSearchConfig {
    #[serde(default)]
    roots: Vec<PathBuf>,
    #[serde(default)]
    scope: SearchScope,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StoredFileSearchSettings {
    LegacyRoots(Vec<PathBuf>),
    Config(FileSearchConfig),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotlightQuery {
    Name(String),
    Expression(String),
}

const MAX_BYTES: u64 = 1024 * 1024;
pub const MAX_RESULTS: usize = 1000;
const MAX_RECENT_RESULTS: usize = 100;
const MAX_DIRECTORY_DRILLDOWN_ENTRIES: usize = 500;
const MAX_FILTER_TERM_CHARS: usize = 128;
const RECENT_CACHE_TTL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecentCacheKey {
    scope: SearchScope,
    roots: Vec<PathBuf>,
}

struct RecentCacheEntry {
    key: RecentCacheKey,
    fetched_at: Instant,
    entries: Vec<Entry>,
}

static RECENT_CACHE: LazyLock<Mutex<Option<RecentCacheEntry>>> = LazyLock::new(|| Mutex::new(None));

pub fn invalidate_recent_cache() {
    if let Ok(mut guard) = RECENT_CACHE.lock() {
        *guard = None;
    }
}

pub fn roots() -> Result<Vec<PathBuf>> {
    configured_roots(&settings_path())
}

fn settings_path() -> PathBuf {
    crate::default_db_path().with_file_name("file-search.json")
}

fn read_stored_settings(settings: &Path) -> Result<Option<StoredFileSearchSettings>> {
    if !settings.exists() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(settings)?
        .take(65_537)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() <= 65_536,
        "File search settings exceed size limit"
    );
    let parsed = serde_json::from_slice(&bytes).context("Read file search directories")?;
    Ok(Some(parsed))
}

fn default_home_root() -> Result<Vec<PathBuf>> {
    Ok(vec![PathBuf::from(
        std::env::var_os("HOME").context("Home directory unavailable")?,
    )])
}

fn configured_roots(settings: &Path) -> Result<Vec<PathBuf>> {
    let paths: Vec<_> = match std::env::var_os("XCAST_FILE_SEARCH_ROOTS") {
        Some(value) => std::env::split_paths(&value).collect(),
        None => match read_stored_settings(settings)? {
            Some(StoredFileSearchSettings::LegacyRoots(paths)) => paths,
            Some(StoredFileSearchSettings::Config(config)) if !config.roots.is_empty() => {
                config.roots
            }
            Some(StoredFileSearchSettings::Config(_)) | None => default_home_root()?,
        },
    };
    validate_roots(paths)
}

fn load_scope_from(settings: &Path) -> Result<SearchScope> {
    Ok(match read_stored_settings(settings)? {
        Some(StoredFileSearchSettings::Config(config)) => config.scope,
        Some(StoredFileSearchSettings::LegacyRoots(_)) | None => SearchScope::ConfiguredRoots,
    })
}

pub fn load_scope() -> SearchScope {
    load_scope_from(&settings_path()).unwrap_or_default()
}

fn effective_scope() -> SearchScope {
    if std::env::var_os("XCAST_FILE_SEARCH_ROOTS").is_some() {
        SearchScope::ConfiguredRoots
    } else {
        load_scope()
    }
}

fn validate_roots(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if paths.is_empty() || paths.len() > 16 {
        bail!("Configure between 1 and 16 file search roots");
    }
    paths
        .into_iter()
        .map(|path| {
            if !path.is_absolute() || !path.is_dir() {
                bail!(
                    "File search root must be an existing absolute directory: {}",
                    path.display()
                );
            }
            path.canonicalize().context("Resolve file search root")
        })
        .collect()
}

fn write_settings_bytes(target: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(target.parent().context("Settings directory unavailable")?)?;
    let temporary = target.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(&temporary, target)?;
        Ok(())
    })();
    let _ = std::fs::remove_file(temporary);
    result
}

fn save_roots_to(target: &Path, paths: Vec<PathBuf>) -> Result<()> {
    let paths = validate_roots(paths)?;
    let scope = load_scope_from(target).unwrap_or_default();
    let bytes = if scope == SearchScope::ConfiguredRoots {
        // Keep the compact array representation for default scope so legacy consumers remain compatible.
        serde_json::to_vec_pretty(&paths)?
    } else {
        serde_json::to_vec_pretty(&FileSearchConfig {
            roots: paths,
            scope,
        })?
    };
    write_settings_bytes(target, &bytes)
}

pub fn save_roots(paths: Vec<PathBuf>) -> Result<()> {
    let result = save_roots_to(&settings_path(), paths);
    if result.is_ok() {
        invalidate_recent_cache();
    }
    result
}

fn save_scope_to(target: &Path, scope: SearchScope) -> Result<()> {
    let existing_roots = match read_stored_settings(target)? {
        Some(StoredFileSearchSettings::LegacyRoots(paths)) if !paths.is_empty() => paths,
        Some(StoredFileSearchSettings::Config(config)) if !config.roots.is_empty() => config.roots,
        _ => validate_roots(default_home_root()?)?,
    };
    let bytes = serde_json::to_vec_pretty(&FileSearchConfig {
        roots: existing_roots,
        scope,
    })?;
    write_settings_bytes(target, &bytes)
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn save_scope(scope: SearchScope) -> Result<()> {
    let result = save_scope_to(&settings_path(), scope);
    if result.is_ok() {
        invalidate_recent_cache();
    }
    result
}

pub fn diagnostics() -> Result<String> {
    let roots = roots()?;
    let mut lines = Vec::new();
    for root in roots {
        let mut command = Command::new("/usr/bin/mdutil");
        command.arg("-s").arg(&root);
        let bytes = output(command, &AtomicU64::new(0), 0)?;
        lines.push(format!("{}\n{}", root.display(), String::from_utf8_lossy(&bytes).trim()));
    }
    Ok(lines.join("\n\n"))
}

pub fn settings_view() -> serde_json::Value {
    let scope = roots().map(|paths| paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"))
        .unwrap_or_else(|error| error.to_string());
    serde_json::json!({"kind":"detail", "xcastFileSettings":true,
        "markdown":format!("{}\n\n{}\n\n{}", crate::i18n::text("Search Directories"), scope,
            crate::i18n::text("Choose up to 16 directories. Environment overrides take precedence. Spotlight must index these directories. Search returns up to 1000 results; narrow the query when this limit is reached.")),
        "actions":[{"id":"choose-roots","title":crate::i18n::text("Choose Search Directories…")},
            {"id":"check-index","title":crate::i18n::text("Check Spotlight Indexing")},
            {"id":"reset-roots","title":crate::i18n::text("Reset to Home Directory")}]})
}

fn has_filter_prefix(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.starts_with("kind:")
        || lower.starts_with("ext:")
        || lower.starts_with("modified:")
        || lower.starts_with("content:")
}

fn validate_spotlight_term(value: &str) -> Result<&str> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        bail!("Spotlight filter value cannot be empty");
    }
    if trimmed.chars().count() > MAX_FILTER_TERM_CHARS {
        bail!("Spotlight filter value exceeds character limit");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '+' | '@'))
    {
        bail!("Spotlight filter contains unsupported metacharacters");
    }
    Ok(trimmed)
}

pub fn compile_spotlight_query(query: &str) -> Result<Option<SpotlightQuery>> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 4096 || trimmed.contains('\0') {
        bail!("File search query exceeds limit or contains NUL");
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if !tokens.iter().any(|token| has_filter_prefix(token)) {
        return Ok(Some(SpotlightQuery::Name(trimmed.to_owned())));
    }

    let mut predicates: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < tokens.len() {
        let token = tokens[index];
        let lower = token.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("kind:") {
            let predicate = match value {
                "pdf" => "kMDItemContentTypeTree == 'com.adobe.pdf'",
                "image" => "kMDItemContentTypeTree == 'public.image'",
                "audio" => "kMDItemContentTypeTree == 'public.audio'",
                "video" => "kMDItemContentTypeTree == 'public.movie'",
                "folder" => "kMDItemContentTypeTree == 'public.folder'",
                "document" => {
                    "(kMDItemContentTypeTree == 'public.text' || kMDItemContentTypeTree == 'public.composite-content' || kMDItemContentTypeTree == 'public.spreadsheet' || kMDItemContentTypeTree == 'public.presentation')"
                }
                _ => bail!(
                    "Unsupported kind filter '{value}' (expected pdf, image, audio, video, folder, or document)"
                ),
            };
            predicates.push(predicate.to_owned());
            index += 1;
        } else if lower.starts_with("ext:") {
            let value = &token["ext:".len()..];
            if value.is_empty()
                || value.len() > 16
                || !value.bytes().all(|byte| byte.is_ascii_alphanumeric())
            {
                bail!("Invalid extension filter '{value}' (expected alphanumeric extension)");
            }
            predicates.push(format!(
                "kMDItemFSName == '*.{}'cd",
                value.to_ascii_lowercase()
            ));
            index += 1;
        } else if let Some(value) = lower.strip_prefix("modified:") {
            let predicate = match value {
                "today" => "kMDItemFSContentChangeDate >= $time.today",
                "week" => "kMDItemFSContentChangeDate >= $time.today(-7)",
                "month" => "kMDItemFSContentChangeDate >= $time.today(-30)",
                _ => bail!("Unsupported modified filter '{value}' (expected today, week, or month)"),
            };
            predicates.push(predicate.to_owned());
            index += 1;
        } else if lower.starts_with("content:") {
            let inline = &token["content:".len()..];
            index += 1;
            let raw = if !inline.is_empty() {
                inline.to_owned()
            } else {
                let mut words = Vec::new();
                while index < tokens.len() && !has_filter_prefix(tokens[index]) {
                    words.push(tokens[index]);
                    index += 1;
                }
                words.join(" ")
            };
            if raw.trim().is_empty() {
                if tokens.len() == 1 {
                    return Ok(None);
                }
                bail!("Content filter requires search text");
            }
            let safe = validate_spotlight_term(&raw)?;
            predicates.push(format!("kMDItemTextContent == '*{safe}*'cd"));
        } else {
            let safe = validate_spotlight_term(token)?;
            predicates.push(format!("kMDItemFSName == '*{safe}*'cd"));
            index += 1;
        }
    }

    if predicates.is_empty() {
        return Ok(None);
    }
    Ok(Some(SpotlightQuery::Expression(predicates.join(" && "))))
}

fn build_mdfind_command(root: Option<&Path>, compiled: &SpotlightQuery) -> Command {
    let mut command = Command::new("/usr/bin/mdfind");
    command.arg("-0");
    if let Some(root) = root {
        command.arg("-onlyin").arg(root);
    }
    match compiled {
        SpotlightQuery::Name(name) => {
            command.arg("-name").arg(name);
        }
        SpotlightQuery::Expression(expr) => {
            command.arg(expr);
        }
    }
    command
}

#[cfg(test)]
fn command(root: &Path, query: &str) -> Result<Command> {
    let compiled = compile_spotlight_query(query)?
        .context("File search query is empty")?;
    Ok(build_mdfind_command(Some(root), &compiled))
}

fn output(mut command: Command, generation: &AtomicU64, expected: u64) -> Result<Vec<u8>> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .context("Spotlight stdout unavailable")?;
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout
            .take(MAX_BYTES)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = tx.send(result);
    });
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut received = None;
    let result = loop {
        if generation.load(Ordering::Relaxed) != expected {
            break Err(anyhow::anyhow!("File search cancelled"));
        }
        if Instant::now() >= deadline {
            break Err(anyhow::anyhow!("Spotlight search timed out"));
        }
        if received.is_some() {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break Ok(received.take().unwrap()),
                Ok(Some(_)) => {
                    break Err(anyhow::anyhow!(
                        "Spotlight search failed; check indexing and directory access"
                    ));
                }
                Err(error) => break Err(error.into()),
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            }
            continue;
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(Ok(bytes)) if bytes.len() == MAX_BYTES as usize => break Ok(bytes),
            Ok(Ok(bytes)) => received = Some(bytes),
            Ok(Err(error)) => break Err(error).context("Read Spotlight output"),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break Err(anyhow::anyhow!("Spotlight reader disconnected"));
            }
        }
    };
    // Reap on completion, cancellation, timeout, or a capped output stream.
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
    }
    let _ = child.wait();
    let _ = reader.join();
    result
}

fn entries(bytes: &[u8], roots: Option<&[PathBuf]>) -> Vec<Entry> {
    let mut seen = HashSet::new();
    bytes
        .split_inclusive(|byte| *byte == 0)
        .filter_map(|record| {
            let path = PathBuf::from(std::str::from_utf8(record.strip_suffix(&[0])?).ok()?);
            if !path.is_absolute() {
                return None;
            }
            let resolved = path.canonicalize().ok()?;
            if roots.is_some_and(|allowed| !allowed.iter().any(|root| resolved.starts_with(root)))
                || !seen.insert(resolved.clone())
            {
                return None;
            }
            let target = resolved.to_str()?.to_owned();
            let kind = if resolved.is_dir() { "Folder" } else { "File" };
            Some(Entry {
                id: format!("file:{target}"),
                kind: EntryKind::File,
                title: resolved.file_name()?.to_string_lossy().into_owned(),
                subtitle: format!("{kind} · {target}"),
                target,
            })
        })
        .take(MAX_RESULTS)
        .collect()
}

pub fn sort_entries(entries: &mut [Entry], sort: SortOrder) {
    match sort {
        SortOrder::Relevance => {}
        SortOrder::Name => {
            entries.sort_by(|a, b| {
                a.title
                    .to_lowercase()
                    .cmp(&b.title.to_lowercase())
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
        SortOrder::ModifiedNewest => {
            entries.sort_by_cached_key(|entry| {
                let modified = std::fs::symlink_metadata(&entry.target)
                    .and_then(|meta| meta.modified())
                    .ok();
                (
                    std::cmp::Reverse(modified),
                    entry.title.to_lowercase(),
                    entry.id.clone(),
                )
            });
        }
    }
}

fn recent_command(root: Option<&Path>) -> Command {
    let mut command = Command::new("/usr/bin/mdfind");
    command.arg("-0");
    if let Some(root) = root {
        command.arg("-onlyin").arg(root);
    }
    command.arg("kMDItemFSContentChangeDate >= $time.today(-7)");
    command
}

fn is_recent_cache_path(path: &Path) -> bool {
    let mut prev_library = false;
    for component in path.components() {
        if let Component::Normal(name) = component {
            if prev_library && name == "Caches" {
                return true;
            }
            prev_library = name == "Library";
        } else {
            prev_library = false;
        }
    }
    false
}

/// Single-pass parser for `recent()`: skips `Library/Caches` before `canonicalize()`
/// and reads both directory kind and mtime from one `symlink_metadata()` call.
fn recent_entries(bytes: &[u8], roots: Option<&[PathBuf]>) -> Vec<(Option<SystemTime>, Entry)> {
    let mut seen = HashSet::new();
    bytes
        .split_inclusive(|byte| *byte == 0)
        .filter_map(|record| {
            let path = Path::new(std::str::from_utf8(record.strip_suffix(&[0])?).ok()?);
            if !path.is_absolute() || is_recent_cache_path(path) {
                return None;
            }
            let resolved = path.canonicalize().ok()?;
            if is_recent_cache_path(&resolved)
                || roots.is_some_and(|allowed| !allowed.iter().any(|root| resolved.starts_with(root)))
                || !seen.insert(resolved.clone())
            {
                return None;
            }
            let meta = std::fs::symlink_metadata(&resolved).ok()?;
            let target = resolved.to_str()?.to_owned();
            let kind = if meta.is_dir() { "Folder" } else { "File" };
            let modified = meta.modified().ok();
            Some((
                modified,
                Entry {
                    id: format!("file:{target}"),
                    kind: EntryKind::File,
                    title: resolved.file_name()?.to_string_lossy().into_owned(),
                    subtitle: format!("{kind} · {target}"),
                    target,
                },
            ))
        })
        .take(MAX_RESULTS)
        .collect()
}

fn finalize_recent_entries(mut items: Vec<(Option<SystemTime>, Entry)>) -> Vec<Entry> {
    let mut seen = HashSet::new();
    items.retain(|(_, entry)| seen.insert(entry.id.clone()));
    items.sort_by_cached_key(|(modified, entry)| {
        (
            std::cmp::Reverse(*modified),
            entry.title.to_lowercase(),
            entry.id.clone(),
        )
    });
    items.truncate(MAX_RECENT_RESULTS);
    items.into_iter().map(|(_, entry)| entry).collect()
}

fn recent_with_cache<F>(
    cache: &Mutex<Option<RecentCacheEntry>>,
    key: RecentCacheKey,
    ttl: Duration,
    fetch: F,
) -> Result<Vec<Entry>>
where
    F: FnOnce() -> Result<Vec<Entry>>,
{
    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.key == key && cached.fetched_at.elapsed() < ttl {
                return Ok(cached.entries.clone());
            }
        }
    }
    let entries = fetch()?;
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(RecentCacheEntry {
            key,
            fetched_at: Instant::now(),
            entries: entries.clone(),
        });
    }
    Ok(entries)
}

pub fn recent(generation: Arc<AtomicU64>, expected: u64) -> Result<Vec<Entry>> {
    if generation.load(Ordering::Relaxed) != expected {
        bail!("File search cancelled");
    }
    let scope = effective_scope();
    let configured = match scope {
        SearchScope::EntireMac => Vec::new(),
        SearchScope::ConfiguredRoots => roots()?,
    };
    let key = RecentCacheKey {
        scope,
        roots: configured.clone(),
    };
    recent_with_cache(&RECENT_CACHE, key, RECENT_CACHE_TTL, move || {
        let items = match scope {
            SearchScope::EntireMac => {
                let bytes = output(recent_command(None), &generation, expected)?;
                recent_entries(&bytes, None)
            }
            SearchScope::ConfiguredRoots => {
                let mut out = Vec::new();
                for root in &configured {
                    let bytes = output(recent_command(Some(root)), &generation, expected)?;
                    out.extend(recent_entries(&bytes, Some(&configured)));
                }
                out
            }
        };
        Ok(finalize_recent_entries(items))
    })
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn list_directory_entries(dir: &Path, query: &str) -> Result<Vec<Entry>> {
    let meta = std::fs::metadata(dir).context("Open folder")?;
    anyhow::ensure!(meta.is_dir(), "Target is not a folder");
    let trimmed = query.trim();
    let include_hidden = trimmed.starts_with('.');
    let needle = trimmed.to_lowercase();
    let mut items: Vec<(bool, Entry)> = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        if !include_hidden && name.starts_with('.') {
            continue;
        }
        if !needle.is_empty() && !name.to_lowercase().contains(&needle) {
            continue;
        }
        let Ok(child_meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let file_type = child_meta.file_type();
        let is_dir = if file_type.is_symlink() {
            std::fs::metadata(&path).is_ok_and(|target| target.is_dir())
        } else {
            file_type.is_dir()
        };
        let kind = if file_type.is_symlink() {
            "Symlink"
        } else if is_dir {
            "Folder"
        } else {
            "File"
        };
        let target = path.to_string_lossy().into_owned();
        items.push((
            is_dir,
            Entry {
                id: format!("file:{target}"),
                kind: EntryKind::File,
                title: name,
                subtitle: format!("{kind} · {target}"),
                target,
            },
        ));
    }
    items.sort_by(|(a_dir, a), (b_dir, b)| {
        b_dir
            .cmp(a_dir)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut results: Vec<Entry> = items.into_iter().map(|(_, entry)| entry).collect();
    results.truncate(MAX_DIRECTORY_DRILLDOWN_ENTRIES);
    Ok(results)
}

pub fn list_directory(
    directory: &std::path::Path,
    filter: &str,
    sort: SortOrder,
) -> Result<Vec<Entry>> {
    let meta = std::fs::metadata(directory).context("Open folder")?;
    anyhow::ensure!(meta.is_dir(), "Target is not a folder");
    let query = filter.trim().to_lowercase();
    let mut items: Vec<(bool, Entry)> = Vec::new();
    for item in std::fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        if !query.is_empty() && !name.to_lowercase().contains(&query) {
            continue;
        }
        let child_meta = std::fs::symlink_metadata(&path)?;
        let file_type = child_meta.file_type();
        let is_dir = if file_type.is_symlink() {
            std::fs::metadata(&path).is_ok_and(|target| target.is_dir())
        } else {
            file_type.is_dir()
        };
        let kind = if file_type.is_symlink() {
            "Symlink"
        } else if is_dir {
            "Folder"
        } else {
            "File"
        };
        let target = path.to_string_lossy().into_owned();
        items.push((
            is_dir,
            Entry {
                id: format!("file:{target}"),
                kind: EntryKind::File,
                title: name,
                subtitle: format!("{kind} · {target}"),
                target,
            },
        ));
    }
    if sort == SortOrder::Relevance {
        items.sort_by(|(a_dir, a), (b_dir, b)| {
            b_dir
                .cmp(a_dir)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut results: Vec<Entry> = items.into_iter().map(|(_, entry)| entry).collect();
        results.truncate(MAX_RESULTS);
        return Ok(results);
    }
    let mut results: Vec<Entry> = items.into_iter().map(|(_, entry)| entry).collect();
    sort_entries(&mut results, sort);
    results.truncate(MAX_RESULTS);
    Ok(results)
}

pub fn search(query: &str, generation: Arc<AtomicU64>, expected: u64) -> Result<Vec<Entry>> {
    let Some(compiled) = compile_spotlight_query(query)? else {
        return Ok(Vec::new());
    };
    let mut results = match effective_scope() {
        SearchScope::EntireMac => {
            let bytes = output(build_mdfind_command(None, &compiled), &generation, expected)?;
            entries(&bytes, None)
        }
        SearchScope::ConfiguredRoots => {
            let roots = roots()?;
            let mut out = Vec::new();
            for root in &roots {
                let bytes = output(
                    build_mdfind_command(Some(root), &compiled),
                    &generation,
                    expected,
                )?;
                out.extend(entries(&bytes, Some(&roots)));
            }
            out
        }
    };
    let mut seen = HashSet::new();
    results.retain(|entry| seen.insert(entry.id.clone()));
    results.truncate(MAX_RESULTS);
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories_validate_before_saving_and_results_exceed_old_limit() {
        assert!(validate_roots(vec![]).is_err());
        assert!(validate_roots(vec![PathBuf::from("relative")]).is_err());
        assert!(validate_roots(vec![std::env::temp_dir(); 17]).is_err());
        let root = std::env::temp_dir().join(format!("xcast-search-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut bytes = Vec::new();
        for i in 0..1010 {
            let file = root.join(format!("{i}.txt"));
            std::fs::write(&file, "").unwrap();
            bytes.extend_from_slice(file.to_str().unwrap().as_bytes());
            bytes.push(0);
        }
        assert_eq!(entries(&bytes, Some(std::slice::from_ref(&root))).len(), MAX_RESULTS);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn spotlight_arguments_preserve_literal_queries_and_content_mode() {
        let root = std::path::Path::new("/Users/test user");
        let command = command(root, "京都 $(touch nope)").unwrap();
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-0",
                "-onlyin",
                "/Users/test user",
                "-name",
                "京都 $(touch nope)"
            ]
        );
        let content = super::command(root, "content: telescope").unwrap();
        assert_eq!(
            content.get_args().last().unwrap(),
            "kMDItemTextContent == '*telescope*'cd"
        );
        assert!(!content.get_args().any(|arg| arg == "-name"));
    }

    #[test]
    fn results_enforce_scope_deduplicate_and_preserve_newline_names() {
        let root = std::env::temp_dir().join(format!("xcast-file-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let file = root.join("京都\nfile.txt");
        std::fs::write(&file, "content").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", root.join("outside")).unwrap();
        let bytes = format!(
            "{}\0{}\0{}\0/etc/hosts\0relative\0incomplete",
            file.display(),
            file.display(),
            root.join("outside").display()
        );
        let results = entries(bytes.as_bytes(), Some(std::slice::from_ref(&root)));
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "京都\nfile.txt");
        assert_eq!(results[0].kind, EntryKind::File);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn subprocess_failure_and_cancellation_are_reported() {
        let generation = AtomicU64::new(2);
        let mut failed = Command::new("/bin/sh");
        failed.args(["-c", "exit 3"]);
        assert!(output(failed, &generation, 2)
            .unwrap_err()
            .to_string()
            .contains("failed"));
        let mut slow = Command::new("/bin/sleep");
        slow.arg("10");
        let start = Instant::now();
        assert!(output(slow, &generation, 1)
            .unwrap_err()
            .to_string()
            .contains("cancelled"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn subprocess_output_is_bounded_and_success_is_preserved() {
        let generation = AtomicU64::new(1);
        let mut small = Command::new("/usr/bin/printf");
        small.arg("fixture");
        assert_eq!(output(small, &generation, 1).unwrap(), b"fixture");
        let large = Command::new("/usr/bin/yes");
        assert_eq!(
            output(large, &generation, 1).unwrap().len(),
            MAX_BYTES as usize
        );
    }

    #[test]
    fn subprocess_timeout_also_applies_after_stdout_closes() {
        let generation = AtomicU64::new(1);
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec 1>&-; exec /bin/sleep 10"]);
        let start = Instant::now();
        assert!(output(command, &generation, 1)
            .unwrap_err()
            .to_string()
            .contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(7));
    }

    #[test]
    fn recent_command_uses_seven_day_spotlight_predicate() {
        let root = std::path::Path::new("/Users/test user");
        let cmd = recent_command(Some(root));
        let args: Vec<_> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-0",
                "-onlyin",
                "/Users/test user",
                "kMDItemFSContentChangeDate >= $time.today(-7)"
            ]
        );

        let entire_mac = recent_command(None);
        let mac_args: Vec<_> = entire_mac
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            mac_args,
            ["-0", "kMDItemFSContentChangeDate >= $time.today(-7)"]
        );
    }

    #[test]
    fn list_directory_filters_sorts_and_marks_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("beta-dir");
        std::fs::create_dir(&sub).unwrap();
        let alpha = dir.path().join("alpha.txt");
        let zeta = dir.path().join("Zeta.md");
        std::fs::write(&alpha, "a").unwrap();
        std::fs::write(&zeta, "z").unwrap();
        std::os::unix::fs::symlink(dir.path().join("missing"), dir.path().join("broken-link"))
            .unwrap();

        let all = list_directory(dir.path(), "", SortOrder::Relevance).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].title, "beta-dir");
        assert!(all[0].subtitle.starts_with("Folder · "));
        assert!(all.iter().any(|e| e.title == "broken-link" && e.subtitle.starts_with("Symlink · ")));

        let by_name = list_directory(dir.path(), "", SortOrder::Name).unwrap();
        let titles: Vec<_> = by_name.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["alpha.txt", "beta-dir", "broken-link", "Zeta.md"]);

        let filtered = list_directory(dir.path(), "zeta", SortOrder::Name).unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].title, "Zeta.md");
    }

    #[test]
    fn spotlight_query_token_compilation_and_entire_mac_scope() {
        assert_eq!(
            compile_spotlight_query("kind:pdf ext:PDF modified:week content:invoice report")
                .unwrap(),
            Some(SpotlightQuery::Expression(
                "kMDItemContentTypeTree == 'com.adobe.pdf' && kMDItemFSName == '*.pdf'cd && kMDItemFSContentChangeDate >= $time.today(-7) && kMDItemTextContent == '*invoice*'cd && kMDItemFSName == '*report*'cd".into()
            ))
        );
        assert_eq!(
            compile_spotlight_query("kind:image modified:today").unwrap(),
            Some(SpotlightQuery::Expression(
                "kMDItemContentTypeTree == 'public.image' && kMDItemFSContentChangeDate >= $time.today".into()
            ))
        );
        assert_eq!(
            compile_spotlight_query("kind:audio modified:month").unwrap(),
            Some(SpotlightQuery::Expression(
                "kMDItemContentTypeTree == 'public.audio' && kMDItemFSContentChangeDate >= $time.today(-30)".into()
            ))
        );
        assert_eq!(
            compile_spotlight_query("kind:video").unwrap(),
            Some(SpotlightQuery::Expression(
                "kMDItemContentTypeTree == 'public.movie'".into()
            ))
        );
        assert_eq!(
            compile_spotlight_query("kind:folder").unwrap(),
            Some(SpotlightQuery::Expression(
                "kMDItemContentTypeTree == 'public.folder'".into()
            ))
        );
        let doc = compile_spotlight_query("kind:document").unwrap().unwrap();
        match doc {
            SpotlightQuery::Expression(expr) => {
                assert!(expr.contains("public.text"));
                assert!(expr.contains("public.composite-content"));
            }
            SpotlightQuery::Name(_) => panic!("expected compiled expression"),
        }
        assert_eq!(compile_spotlight_query("   ").unwrap(), None);
        assert_eq!(compile_spotlight_query("content:   ").unwrap(), None);

        // EntireMac builds mdfind without -onlyin.
        let compiled = compile_spotlight_query("kind:pdf ext:pdf").unwrap().unwrap();
        let cmd = build_mdfind_command(None, &compiled);
        let args: Vec<_> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-0",
                "kMDItemContentTypeTree == 'com.adobe.pdf' && kMDItemFSName == '*.pdf'cd"
            ]
        );
    }

    #[test]
    fn spotlight_query_rejects_injection_and_metacharacters() {
        for bad in [
            "kind:executable",
            "kind:",
            "ext:",
            "ext:pdf' || 1==1",
            "ext:a/b",
            "ext:../txt",
            "ext:toolongextensionname12345",
            "modified:year",
            "modified:today;rm",
            "content:foo' || kMDItemFSName == '*'",
            "content:foo\"bar",
            "content:$(whoami)",
            "content:`id`",
            "content:a*b",
            "kind:pdf $(rm -rf /)",
            "kind:pdf a;b",
            "kind:pdf foo'bar",
            "kind:pdf a\0b",
            "kind:pdf content:",
        ] {
            assert!(
                compile_spotlight_query(bad).is_err(),
                "expected query to be rejected: {bad:?}"
            );
        }
    }

    #[test]
    fn file_search_settings_support_legacy_array_and_scope_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let root_a = dir.path().join("root-a");
        let root_b = dir.path().join("root-b");
        std::fs::create_dir(&root_a).unwrap();
        std::fs::create_dir(&root_b).unwrap();
        let settings = dir.path().join("file-search.json");

        // Missing file defaults to ConfiguredRoots.
        assert_eq!(load_scope_from(&settings).unwrap(), SearchScope::ConfiguredRoots);

        // Legacy JSON array format loads roots and defaults scope to ConfiguredRoots.
        std::fs::write(&settings, serde_json::to_vec(&vec![&root_a]).unwrap()).unwrap();
        assert_eq!(load_scope_from(&settings).unwrap(), SearchScope::ConfiguredRoots);
        assert_eq!(
            configured_roots(&settings).unwrap(),
            vec![root_a.canonicalize().unwrap()]
        );

        // Saving roots while ConfiguredRoots keeps legacy array compatibility.
        save_roots_to(&settings, vec![root_a.clone(), root_b.clone()]).unwrap();
        let raw_val: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
        assert!(raw_val.is_array());
        assert_eq!(load_scope_from(&settings).unwrap(), SearchScope::ConfiguredRoots);

        // Saving EntireMac scope persists alongside existing roots.
        save_scope_to(&settings, SearchScope::EntireMac).unwrap();
        assert_eq!(load_scope_from(&settings).unwrap(), SearchScope::EntireMac);
        assert_eq!(
            configured_roots(&settings).unwrap(),
            vec![
                root_a.canonicalize().unwrap(),
                root_b.canonicalize().unwrap()
            ]
        );

        // Updating roots while EntireMac preserves EntireMac scope.
        save_roots_to(&settings, vec![root_b.clone()]).unwrap();
        assert_eq!(load_scope_from(&settings).unwrap(), SearchScope::EntireMac);
        assert_eq!(
            configured_roots(&settings).unwrap(),
            vec![root_b.canonicalize().unwrap()]
        );

        // Switching scope back to ConfiguredRoots succeeds.
        save_scope_to(&settings, SearchScope::ConfiguredRoots).unwrap();
        assert_eq!(load_scope_from(&settings).unwrap(), SearchScope::ConfiguredRoots);
    }

    #[test]
    fn list_directory_entries_skips_dotfiles_orders_folders_first_and_caps_at_500() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("zeta-folder")).unwrap();
        std::fs::create_dir(dir.path().join("Alpha-Folder")).unwrap();
        std::fs::create_dir(dir.path().join(".hidden-dir")).unwrap();
        std::fs::write(dir.path().join(".env"), "SECRET=1").unwrap();
        std::fs::write(dir.path().join("beta.txt"), "b").unwrap();
        std::fs::write(dir.path().join("aardvark.txt"), "a").unwrap();

        // Default query skips dotfiles and sorts folders first, then alphabetical.
        let visible = list_directory_entries(dir.path(), "").unwrap();
        let titles: Vec<_> = visible.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Alpha-Folder", "zeta-folder", "aardvark.txt", "beta.txt"]
        );

        // Case-insensitive filtering without leading '.' still skips dotfiles.
        let filtered = list_directory_entries(dir.path(), "ALPHA").unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].title, "Alpha-Folder");
        assert!(list_directory_entries(dir.path(), "env").unwrap().is_empty());

        // Leading '.' reveals matching dotfiles (alongside files containing '.'), folders still first.
        let hidden = list_directory_entries(dir.path(), ".").unwrap();
        let hidden_titles: Vec<_> = hidden.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            hidden_titles,
            [".hidden-dir", ".env", "aardvark.txt", "beta.txt"]
        );
        let env_only = list_directory_entries(dir.path(), ".ENV").unwrap();
        assert_eq!(env_only.len(), 1);
        assert_eq!(env_only[0].title, ".env");

        // Cap at 500 entries.
        let large_dir = tempfile::tempdir().unwrap();
        for i in 0..520 {
            std::fs::write(large_dir.path().join(format!("item-{i:04}.txt")), "").unwrap();
        }
        let capped = list_directory_entries(large_dir.path(), "").unwrap();
        assert_eq!(capped.len(), 500);
        assert_eq!(capped[0].title, "item-0000.txt");
    }

    #[test]
    fn recent_filters_library_caches_early_and_uses_single_pass_metadata() {
        assert!(is_recent_cache_path(Path::new("/Users/alice/Library/Caches/com.apple/foo")));
        assert!(is_recent_cache_path(Path::new("/Library/Caches/bar")));
        assert!(!is_recent_cache_path(Path::new("/Users/alice/Documents/Caches/report.pdf")));
        assert!(!is_recent_cache_path(Path::new("/Users/alice/Library/Application Support/XCast")));

        let root = tempfile::tempdir().unwrap();
        let root_path = root.path().canonicalize().unwrap();
        let cache_dir = root_path.join("Library/Caches/com.example");
        std::fs::create_dir_all(&cache_dir).unwrap();
        let cached_file = cache_dir.join("cached.bin");
        std::fs::write(&cached_file, "noise").unwrap();

        let sub_dir = root_path.join("Projects");
        std::fs::create_dir(&sub_dir).unwrap();
        let doc = root_path.join("notes.md");
        std::fs::write(&doc, "hello").unwrap();

        let raw = format!(
            "{}\0{}\0{}\0",
            cached_file.display(),
            sub_dir.display(),
            doc.display()
        );
        let parsed = recent_entries(raw.as_bytes(), Some(std::slice::from_ref(&root_path)));
        assert_eq!(parsed.len(), 2);
        assert!(parsed.iter().all(|(m, _)| m.is_some()));
        let entries = finalize_recent_entries(parsed);
        assert_eq!(entries.len(), 2);
        assert!(!entries.iter().any(|e| e.title == "cached.bin"));
        assert!(entries
            .iter()
            .any(|e| e.title == "Projects" && e.subtitle.starts_with("Folder · ")));
        assert!(entries
            .iter()
            .any(|e| e.title == "notes.md" && e.subtitle.starts_with("File · ")));
    }

    #[test]
    fn recent_cache_hits_within_ttl_and_invalidates_on_key_or_expiry() {
        let cache: Mutex<Option<RecentCacheEntry>> = Mutex::new(None);
        let key_a = RecentCacheKey {
            scope: SearchScope::ConfiguredRoots,
            roots: vec![PathBuf::from("/tmp/a")],
        };
        let key_b = RecentCacheKey {
            scope: SearchScope::EntireMac,
            roots: Vec::new(),
        };
        let sample = |name: &str| {
            vec![Entry {
                id: format!("file:/tmp/{name}"),
                kind: EntryKind::File,
                title: name.into(),
                subtitle: format!("File · /tmp/{name}"),
                target: format!("/tmp/{name}"),
            }]
        };
        let mut calls = 0usize;
        let first = recent_with_cache(&cache, key_a.clone(), Duration::from_secs(10), || {
            calls += 1;
            Ok(sample("first.txt"))
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(first[0].title, "first.txt");

        // Second call with same key within TTL serves cache without calling fetcher.
        let second = recent_with_cache(&cache, key_a.clone(), Duration::from_secs(10), || {
            calls += 1;
            Ok(sample("should-not-run.txt"))
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(second[0].title, "first.txt");

        // Changing scope/roots misses cache and invokes fetcher.
        let third = recent_with_cache(&cache, key_b, Duration::from_secs(10), || {
            calls += 1;
            Ok(sample("mac.txt"))
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(third[0].title, "mac.txt");

        // Expired TTL misses cache and invokes fetcher.
        let fourth = recent_with_cache(&cache, key_a, Duration::ZERO, || {
            calls += 1;
            Ok(sample("refreshed.txt"))
        })
        .unwrap();
        assert_eq!(calls, 3);
        assert_eq!(fourth[0].title, "refreshed.txt");
    }
}
