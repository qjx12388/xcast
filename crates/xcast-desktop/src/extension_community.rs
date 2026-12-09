//! Account-free GitHub Community Extension catalog, manifest preview, and safe installer.
//!
//! # Security & Untrusted Extension Boundary
//! Community extensions fetched from GitHub are **untrusted third-party code**.
//! Unlike signed Store packages, they carry no XCast cryptographic signature:
//! - Catalog search (`fetch_community_catalog`) and manifest preview (`fetch_extension_preview`)
//!   are strictly read-only HTTP GET operations over HTTPS to GitHub endpoints and NEVER execute
//!   any extension code.
//! - Installation (`install_community_extension`) must only be invoked after explicit user
//!   confirmation of the parsed manifest (commands, AI tools, and npm dependencies).
//! - Downloads enforce strict HTTPS-only GitHub hosts, bounded response sizes, relative-path
//!   containment (no leading `/`, no `..`, no backslashes, no symlinks), and staging before swap.
//! - Dependency installation always executes `npm install --ignore-scripts --no-audit --no-fund`
//!   with `npm_config_ignore_scripts=true` so npm lifecycle scripts (`preinstall`/`install`/
//!   `postinstall`) are NEVER executed, and `package.json` build scripts are NEVER executed.
//! - At runtime, extension commands and AI tools run in XCast's restricted Node.js worker
//!   (not a full OS sandbox; filesystem isolation depends on Node permissions and explicit host
//!   confirmations).

use anyhow::{bail, ensure, Context, Result};
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    env,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use xcast_core::{default_db_path, Store};

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);
const NPM_TIMEOUT: Duration = Duration::from_secs(120);
const BUILD_TIMEOUT: Duration = Duration::from_secs(60);

const MAX_CATALOG_BYTES: u64 = 16 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_CONTENTS_JSON_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SINGLE_FILE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_TOTAL_INSTALL_BYTES: u64 = 25 * 1024 * 1024;
const MAX_EXTENSION_FILES: usize = 250;
const MAX_EXTENSION_DIRS: usize = 64;
const MAX_DIR_DEPTH: usize = 12;
const MAX_URL_LEN: usize = 2048;
const MAX_COMMANDS: usize = 100;
const MAX_TOOLS: usize = 64;
const MAX_DEPENDENCIES: usize = 256;
const CATALOG_CACHE_TTL_SECS: u64 = 6 * 60 * 60;
const MAX_CHILD_OUTPUT_BYTES: usize = 64 * 1024;

const COMMUNITY_CATALOG_URL: &str =
    "https://api.github.com/repos/raycast/extensions/contents/extensions";
const USER_AGENT: &str = "XCast-Desktop/0.1 (+https://github.com/raycast/extensions)";

const ALLOWED_GITHUB_HOSTS: &[&str] = &[
    "github.com",
    "api.github.com",
    "raw.githubusercontent.com",
    "codeload.github.com",
    "objects.githubusercontent.com",
];

/// Percent-encode a single GitHub URL path segment safely while keeping unreserved path chars.
const PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubExtensionRef {
    pub owner: String,
    pub repo: String,
    pub git_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
}

impl GitHubExtensionRef {
    pub fn canonical_url(&self) -> String {
        match &self.subdir {
            Some(subdir) if !subdir.is_empty() => format!(
                "https://github.com/{}/{}/tree/{}/{}",
                self.owner, self.repo, self.git_ref, subdir
            ),
            _ => format!("https://github.com/{}/{}", self.owner, self.repo),
        }
    }

    pub fn raw_manifest_url(&self) -> String {
        match &self.subdir {
            Some(subdir) if !subdir.is_empty() => format!(
                "https://raw.githubusercontent.com/{}/{}/{}/{}/package.json",
                self.owner, self.repo, self.git_ref, subdir
            ),
            _ => format!(
                "https://raw.githubusercontent.com/{}/{}/{}/package.json",
                self.owner, self.repo, self.git_ref
            ),
        }
    }

    pub fn raw_file_url(&self, rel_path: &str) -> Result<String> {
        let valid = validate_safe_relative_path(rel_path)?;
        let mut full_segments: Vec<String> = Vec::new();
        if let Some(subdir) = &self.subdir {
            for seg in subdir.split('/').filter(|s| !s.is_empty()) {
                full_segments.push(utf8_percent_encode(seg, PATH_SEGMENT_ENCODE_SET).to_string());
            }
        }
        for comp in valid.components() {
            if let Component::Normal(os) = comp {
                let s = os.to_str().context("non-UTF-8 path segment")?;
                full_segments.push(utf8_percent_encode(s, PATH_SEGMENT_ENCODE_SET).to_string());
            }
        }
        Ok(format!(
            "https://raw.githubusercontent.com/{}/{}/{}/{}",
            self.owner,
            self.repo,
            self.git_ref,
            full_segments.join("/")
        ))
    }

    pub fn contents_api_url(&self, rel_dir: Option<&str>) -> Result<String> {
        let mut full_segments: Vec<String> = Vec::new();
        if let Some(subdir) = &self.subdir {
            for seg in subdir.split('/').filter(|s| !s.is_empty()) {
                full_segments.push(utf8_percent_encode(seg, PATH_SEGMENT_ENCODE_SET).to_string());
            }
        }
        if let Some(dir) = rel_dir.filter(|s| !s.is_empty()) {
            let valid = validate_safe_relative_path(dir)?;
            for comp in valid.components() {
                if let Component::Normal(os) = comp {
                    let s = os.to_str().context("non-UTF-8 directory segment")?;
                    full_segments
                        .push(utf8_percent_encode(s, PATH_SEGMENT_ENCODE_SET).to_string());
                }
            }
        }
        let path_suffix = if full_segments.is_empty() {
            String::new()
        } else {
            format!("/{}", full_segments.join("/"))
        };
        Ok(format!(
            "https://api.github.com/repos/{}/{}/contents{}?ref={}",
            self.owner, self.repo, path_suffix, self.git_ref
        ))
    }

    #[allow(dead_code)]
    pub fn slug(&self) -> String {
        let raw = self
            .subdir
            .as_deref()
            .and_then(|s| s.rsplit('/').next())
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.repo);
        sanitize_slug(raw)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunityExtensionSummary {
    pub slug: String,
    pub title: String,
    pub owner: String,
    pub repo: String,
    pub git_ref: String,
    pub subdir: String,
    pub html_url: String,
}

impl CommunityExtensionSummary {
    #[allow(dead_code)]
    pub fn extension_ref(&self) -> GitHubExtensionRef {
        GitHubExtensionRef {
            owner: self.owner.clone(),
            repo: self.repo.clone(),
            git_ref: self.git_ref.clone(),
            subdir: (!self.subdir.is_empty()).then(|| self.subdir.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunityCommandSummary {
    pub name: String,
    pub title: String,
    pub mode: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunityToolSummary {
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunityExtensionPreview {
    pub source: GitHubExtensionRef,
    pub name: String,
    pub title: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub commands: Vec<CommunityCommandSummary>,
    pub tools: Vec<CommunityToolSummary>,
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct CachedCatalog {
    fetched_at_unix: u64,
    items: Vec<CommunityExtensionSummary>,
}

#[derive(Serialize, Deserialize)]
struct CommunityInstallReceipt {
    source: GitHubExtensionRef,
    name: String,
    version: String,
    installed_at_unix: u64,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn is_valid_github_ident(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 100
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_safe_entry_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch == '.') && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 64 {
        out.truncate(64);
        while out.ends_with('-') {
            out.pop();
        }
    }
    if out.is_empty() {
        "community-extension".to_owned()
    } else {
        out
    }
}

fn humanize_slug(slug: &str) -> String {
    slug.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Strictly parse and validate a GitHub extension URL.
///
/// Accepted forms (HTTPS only, `github.com` host only):
/// - `https://github.com/<owner>/<repo>`
/// - `https://github.com/<owner>/<repo>/tree/<ref>`
/// - `https://github.com/<owner>/<repo>/tree/<ref>/<subdir>`
///
/// Rejects HTTP, non-`github.com` hosts, credentials, ports, query/fragment,
/// percent-encoding, backslashes, `..` traversal, leading `/` in subdir, or
/// characters outside `[A-Za-z0-9._-]` in `owner`, `repo`, `ref`, and `subdir` segments.
pub fn parse_github_extension_url(url: &str) -> Result<GitHubExtensionRef> {
    let trimmed = url.trim();
    ensure!(!trimmed.is_empty(), "GitHub URL is required");
    ensure!(trimmed.len() <= MAX_URL_LEN, "GitHub URL is too long");
    ensure!(
        !trimmed.chars().any(char::is_control),
        "GitHub URL contains invalid control characters"
    );
    ensure!(
        !trimmed.contains('\\') && !trimmed.contains('%'),
        "GitHub URL contains disallowed escape or backslash characters"
    );

    let parsed = reqwest::Url::parse(trimmed).context("Invalid GitHub URL")?;
    ensure!(
        parsed.scheme() == "https",
        "Only HTTPS GitHub URLs are allowed"
    );
    ensure!(
        parsed.host_str() == Some("github.com"),
        "Only github.com URLs are allowed"
    );
    ensure!(
        parsed.port().is_none(),
        "Custom ports are not allowed in GitHub URLs"
    );
    ensure!(
        parsed.username().is_empty() && parsed.password().is_none(),
        "Credentials are not allowed in GitHub URLs"
    );
    ensure!(
        parsed.query().is_none() && parsed.fragment().is_none(),
        "Query strings and fragments are not allowed in GitHub extension URLs"
    );

    // Inspect raw path BEFORE `Url::parse` path normalization so `..` and `//` cannot slip past.
    let raw_after_host = trimmed
        .strip_prefix("https://github.com/")
        .context("GitHub URL must begin with https://github.com/")?;
    ensure!(
        !raw_after_host.starts_with('/'),
        "GitHub URL path must not start with extra '/'"
    );
    ensure!(
        !raw_after_host.contains("//"),
        "GitHub URL path must not contain empty segments"
    );

    let raw_trimmed = raw_after_host.strip_suffix('/').unwrap_or(raw_after_host);
    ensure!(!raw_trimmed.is_empty(), "GitHub owner and repository are required");

    let segments: Vec<&str> = raw_trimmed.split('/').collect();
    for seg in &segments {
        ensure!(
            *seg != "." && *seg != "..",
            "Path traversal segments ('.' or '..') are not allowed"
        );
    }

    ensure!(
        segments.len() >= 2,
        "GitHub URL must include <owner>/<repo>"
    );
    let owner = segments[0];
    ensure!(is_valid_github_ident(owner), "Invalid GitHub owner name");

    let repo_raw = segments[1];
    let repo = if segments.len() == 2 && repo_raw.ends_with(".git") && repo_raw.len() > 4 {
        &repo_raw[..repo_raw.len() - 4]
    } else {
        repo_raw
    };
    ensure!(is_valid_github_ident(repo), "Invalid GitHub repository name");

    if segments.len() == 2 {
        return Ok(GitHubExtensionRef {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
            git_ref: "main".to_owned(),
            subdir: None,
        });
    }

    ensure!(
        segments[2] == "tree" && segments.len() >= 4,
        "GitHub extension URLs with paths must use /tree/<ref>/<subdir>"
    );
    let git_ref = segments[3];
    ensure!(is_valid_github_ident(git_ref), "Invalid Git ref");

    if segments.len() == 4 {
        return Ok(GitHubExtensionRef {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
            git_ref: git_ref.to_owned(),
            subdir: None,
        });
    }

    let subdir_segments = &segments[4..];
    ensure!(
        subdir_segments.len() <= MAX_DIR_DEPTH,
        "Extension subdirectory path is too deep"
    );
    for seg in subdir_segments {
        ensure!(
            is_valid_github_ident(seg),
            "Invalid character in extension subdirectory segment '{seg}'"
        );
    }
    let subdir = subdir_segments.join("/");
    ensure!(
        !subdir.starts_with('/') && !subdir.contains("..") && subdir.len() <= 512,
        "Invalid extension subdirectory path"
    );

    Ok(GitHubExtensionRef {
        owner: owner.to_owned(),
        repo: repo.to_owned(),
        git_ref: git_ref.to_owned(),
        subdir: Some(subdir),
    })
}

/// Validate a relative path for strict containment (zip-slip / tar-slip / traversal protection).
pub fn validate_safe_relative_path(rel: &str) -> Result<PathBuf> {
    ensure!(!rel.is_empty(), "Empty relative path");
    ensure!(rel.len() <= 512, "Relative path exceeds 512 bytes");
    ensure!(
        !rel.starts_with('/') && !rel.contains('\\') && !rel.contains('\0'),
        "Disallowed absolute, backslash, or NUL path"
    );
    ensure!(
        !rel.chars().any(char::is_control),
        "Relative path contains control characters"
    );

    let mut clean = PathBuf::new();
    let mut depth = 0usize;
    for raw_seg in rel.split('/') {
        ensure!(
            !raw_seg.is_empty() && raw_seg != "." && raw_seg != "..",
            "Path traversal or empty segment rejected: '{rel}'"
        );
        ensure!(raw_seg.len() <= 255, "Path component too long");
        depth += 1;
        ensure!(depth <= MAX_DIR_DEPTH, "Path depth exceeds limit");
        clean.push(raw_seg);
    }
    ensure!(
        clean.components().all(|c| matches!(c, Component::Normal(_))),
        "Non-normal path component rejected"
    );
    Ok(clean)
}

/// Validate an archive entry path (for GitHub tarballs/zips) against zip/tar-slip attacks,
/// stripping the single top-level `<repo>-<sha>/` wrapper directory and optionally scoping to `subdir`.
#[allow(dead_code)]
pub fn validate_archive_entry_path(
    entry_path: &str,
    expected_subdir: Option<&str>,
) -> Result<Option<PathBuf>> {
    ensure!(
        !entry_path.is_empty() && !entry_path.starts_with('/') && !entry_path.contains('\\'),
        "Archive entry path must be relative without backslashes"
    );
    ensure!(
        !entry_path.contains('\0') && !entry_path.chars().any(char::is_control),
        "Archive entry path contains invalid characters"
    );
    let trimmed = entry_path.trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    for part in &parts {
        ensure!(
            !part.is_empty() && *part != "." && *part != "..",
            "Archive path traversal rejected: '{entry_path}'"
        );
    }
    // Strip the single top-level archive wrapper folder (e.g. `extensions-main/`).
    if parts.len() <= 1 {
        return Ok(None);
    }
    let inner = &parts[1..];
    let scoped = match expected_subdir.filter(|s| !s.is_empty()) {
        Some(subdir) => {
            let sub_parts: Vec<&str> = subdir.split('/').collect();
            if inner.len() <= sub_parts.len() || inner[..sub_parts.len()] != sub_parts[..] {
                return Ok(None);
            }
            &inner[sub_parts.len()..]
        }
        None => inner,
    };
    if scoped.is_empty() {
        return Ok(None);
    }
    let joined = scoped.join("/");
    Ok(Some(validate_safe_relative_path(&joined)?))
}

fn github_http_client(timeout: Duration) -> Result<reqwest::blocking::Client> {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 3 {
            return attempt.error("too many redirects");
        }
        let url = attempt.url();
        let allowed = url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| ALLOWED_GITHUB_HOSTS.contains(&host));
        if allowed {
            attempt.follow()
        } else {
            attempt.error("redirect to disallowed host blocked")
        }
    });
    reqwest::blocking::Client::builder()
        .timeout(timeout)
        .redirect(policy)
        .user_agent(USER_AGENT)
        .build()
        .context("build GitHub HTTP client")
}

fn read_bounded_response(mut response: reqwest::blocking::Response, max: u64) -> Result<Vec<u8>> {
    let status = response.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        bail!("GitHub rate limit reached (HTTP {}); try again later", status.as_u16());
    }
    if !status.is_success() {
        bail!("GitHub returned HTTP {}", status.as_u16());
    }
    ensure!(
        response.content_length().is_none_or(|len| len <= max),
        "GitHub response exceeds {} byte safety cap",
        max
    );
    let mut data = Vec::new();
    response
        .by_ref()
        .take(max + 1)
        .read_to_end(&mut data)
        .context("read GitHub response body")?;
    ensure!(
        (data.len() as u64) <= max,
        "GitHub response exceeds {} byte safety cap",
        max
    );
    Ok(data)
}

pub fn community_cache_path() -> Result<PathBuf> {
    Ok(default_db_path()
        .parent()
        .context("XCast data directory")?
        .join("community-cache")
        .join("catalog.json"))
}

pub fn community_extensions_root() -> Result<PathBuf> {
    Ok(default_db_path()
        .parent()
        .context("XCast data directory")?
        .join("community-extensions"))
}

fn load_cached_catalog(cache_path: &Path, now: u64) -> Option<Vec<CommunityExtensionSummary>> {
    let meta = fs::symlink_metadata(cache_path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_CATALOG_BYTES {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(cache_path)
        .ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_CATALOG_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if (bytes.len() as u64) > MAX_CATALOG_BYTES {
        return None;
    }
    let cached: CachedCatalog = serde_json::from_slice(&bytes).ok()?;
    if now.saturating_sub(cached.fetched_at_unix) <= CATALOG_CACHE_TTL_SECS {
        Some(cached.items)
    } else {
        None
    }
}

fn save_cached_catalog(cache_path: &Path, items: &[CommunityExtensionSummary], now: u64) -> Result<()> {
    let parent = cache_path.parent().context("catalog cache directory")?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".catalog-{}.tmp", uuid::Uuid::new_v4()));
    let payload = serde_json::to_vec(&CachedCatalog {
        fetched_at_unix: now,
        items: items.to_vec(),
    })?;
    let write_res = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&payload)?;
        file.sync_all()?;
        fs::rename(&tmp, cache_path)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_res
}

pub fn parse_catalog_response(bytes: &[u8]) -> Result<Vec<CommunityExtensionSummary>> {
    let entries: Vec<Value> =
        serde_json::from_slice(bytes).context("parse GitHub community catalog JSON")?;
    let mut items = Vec::new();
    for entry in entries {
        if entry["type"].as_str() != Some("dir") {
            continue;
        }
        let Some(name) = entry["name"].as_str() else {
            continue;
        };
        if !is_valid_github_ident(name) {
            continue;
        }
        let subdir = format!("extensions/{name}");
        items.push(CommunityExtensionSummary {
            slug: name.to_owned(),
            title: humanize_slug(name),
            owner: "raycast".to_owned(),
            repo: "extensions".to_owned(),
            git_ref: "main".to_owned(),
            subdir: subdir.clone(),
            html_url: format!("https://github.com/raycast/extensions/tree/main/{subdir}"),
        });
    }
    items.sort_by(|a, b| a.slug.cmp(&b.slug));
    Ok(items)
}

pub fn filter_community_catalog(
    items: &[CommunityExtensionSummary],
    query: &str,
) -> Vec<CommunityExtensionSummary> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return items.to_vec();
    }
    items
        .iter()
        .filter(|item| {
            item.slug.to_ascii_lowercase().contains(&needle)
                || item.title.to_ascii_lowercase().contains(&needle)
        })
        .cloned()
        .collect()
}

/// Fetch and filter the public `raycast/extensions` community catalog (100% account-free).
///
/// Uses a 10-second timeout, bounded response cap, and a 6-hour disk cache under
/// `<data_dir>/community-cache/catalog.json`. Returns a clean offline error when
/// uncached and unreachable.
pub fn fetch_community_catalog(query: &str) -> Result<Vec<CommunityExtensionSummary>> {
    fetch_community_catalog_at(&community_cache_path()?, query, false)
}

/// Same as `fetch_community_catalog` with explicit cache bypass (`force_refresh = true`).
#[allow(dead_code)]
pub fn fetch_community_catalog_with_refresh(
    query: &str,
    force_refresh: bool,
) -> Result<Vec<CommunityExtensionSummary>> {
    fetch_community_catalog_at(&community_cache_path()?, query, force_refresh)
}

fn fetch_community_catalog_at(
    cache_path: &Path,
    query: &str,
    force_refresh: bool,
) -> Result<Vec<CommunityExtensionSummary>> {
    let now = now_unix();
    if !force_refresh {
        if let Some(cached) = load_cached_catalog(cache_path, now) {
            return Ok(filter_community_catalog(&cached, query));
        }
    }

    let client = github_http_client(HTTP_TIMEOUT)?;
    let response = client
        .get(COMMUNITY_CATALOG_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|err| {
            anyhow::anyhow!(
                "Community catalog unavailable offline or unreachable ({err}). Connect to the internet or add a local extension."
            )
        })?;
    let bytes = read_bounded_response(response, MAX_CATALOG_BYTES)?;
    let items = parse_catalog_response(&bytes)?;
    let _ = save_cached_catalog(cache_path, &items, now);
    Ok(filter_community_catalog(&items, query))
}

fn clean_manifest_str(val: &Value, max_len: usize) -> String {
    val.as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(max_len)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Parse a raw `package.json` manifest into a `CommunityExtensionPreview` without executing code.
pub fn parse_extension_manifest(
    source: GitHubExtensionRef,
    raw: &[u8],
) -> Result<CommunityExtensionPreview> {
    parse_extension_manifest_with_ai(source, raw, None)
}

/// Parse a raw `package.json` manifest merged with an optional standalone
/// `ai.yaml` / `ai.yml` / `ai.json5` file into a `CommunityExtensionPreview`
/// without executing any extension code.
pub fn parse_extension_manifest_with_ai(
    source: GitHubExtensionRef,
    raw: &[u8],
    raw_ai: Option<(&str, &[u8])>,
) -> Result<CommunityExtensionPreview> {
    ensure!(
        (raw.len() as u64) <= MAX_MANIFEST_BYTES,
        "Extension package.json exceeds 256 KiB limit"
    );
    let mut manifest: Value =
        serde_json::from_slice(raw).context("Extension package.json is not valid JSON")?;
    ensure!(
        manifest.is_object(),
        "Extension package.json must be a JSON object"
    );
    if let Some((ai_filename, ai_bytes)) = raw_ai {
        ensure!(
            (ai_bytes.len() as u64) <= crate::extension::MAX_AI_CONFIG_BYTES,
            "Extension {ai_filename} exceeds 256 KiB limit"
        );
        ensure!(
            !ai_bytes.contains(&0),
            "Extension {ai_filename} contains NUL byte"
        );
        let ai_text = std::str::from_utf8(ai_bytes)
            .with_context(|| format!("Extension {ai_filename} must be valid UTF-8"))?;
        let parsed_ai = if ai_filename.ends_with(".json5") {
            crate::extension::parse_json5_value(
                ai_text,
                crate::extension::MAX_AI_CONFIG_BYTES as usize,
            )?
        } else {
            crate::extension::parse_yaml_value(
                ai_text,
                crate::extension::MAX_AI_CONFIG_BYTES as usize,
            )?
        };
        let ai_map = parsed_ai
            .as_object()
            .cloned()
            .with_context(|| format!("Extension {ai_filename} root value must be an object"))?;
        let pkg_obj = manifest.as_object_mut().expect("verified JSON object");
        if let Some(existing) = pkg_obj.get("ai") {
            ensure!(
                existing.is_null() || existing.is_object(),
                "Extension package.json 'ai' must be an object"
            );
        }
        let mut merged = pkg_obj
            .get("ai")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (k, v) in ai_map {
            merged.insert(k, v);
        }
        pkg_obj.insert("ai".to_owned(), Value::Object(merged));
    }

    let name = clean_manifest_str(&manifest["name"], 128);
    ensure!(!name.is_empty(), "Extension package.json is missing 'name'");
    ensure!(
        is_valid_github_ident(&name),
        "Extension 'name' contains disallowed characters"
    );

    let title = {
        let t = clean_manifest_str(&manifest["title"], 160);
        if t.is_empty() {
            humanize_slug(&name)
        } else {
            t
        }
    };
    let author = if manifest["author"].is_string() {
        clean_manifest_str(&manifest["author"], 128)
    } else if manifest["author"].is_object() {
        clean_manifest_str(&manifest["author"]["name"], 128)
    } else {
        String::new()
    };
    let author = if author.is_empty() {
        source.owner.clone()
    } else {
        author
    };
    let version = {
        let v = clean_manifest_str(&manifest["version"], 64);
        if v.is_empty() {
            "0.0.0".to_owned()
        } else {
            v
        }
    };
    let description = clean_manifest_str(&manifest["description"], 512);

    let empty_commands = Vec::new();
    let raw_commands = match manifest.get("commands") {
        None | Some(Value::Null) => &empty_commands,
        Some(Value::Array(arr)) => arr,
        Some(_) => bail!("Extension package.json 'commands' must be an array"),
    };
    ensure!(
        raw_commands.len() <= MAX_COMMANDS,
        "Extension declares more than {MAX_COMMANDS} commands"
    );

    let mut commands = Vec::with_capacity(raw_commands.len());
    let mut seen_commands = HashSet::new();
    for item in raw_commands {
        let cmd_name = item["name"].as_str().unwrap_or("");
        ensure!(
            is_safe_entry_name(cmd_name),
            "Invalid command name '{cmd_name}' in package.json"
        );
        ensure!(
            seen_commands.insert(cmd_name.to_owned()),
            "Duplicate command name '{cmd_name}' in package.json"
        );
        let mode = clean_manifest_str(&item["mode"], 32);
        ensure!(
            matches!(mode.as_str(), "view" | "no-view" | "menu-bar"),
            "Unsupported command mode '{mode}' for command '{cmd_name}'"
        );
        let cmd_title = {
            let t = clean_manifest_str(&item["title"], 160);
            if t.is_empty() {
                cmd_name.to_owned()
            } else {
                t
            }
        };
        let cmd_desc = clean_manifest_str(&item["description"], 300);
        commands.push(CommunityCommandSummary {
            name: cmd_name.to_owned(),
            title: cmd_title,
            mode,
            description: cmd_desc,
        });
    }

    let mut tools = Vec::new();
    let mut seen_tools = HashSet::new();
    if let Some(raw_tools_val) = manifest.get("tools").filter(|v| !v.is_null()) {
        let raw_tools = raw_tools_val
            .as_array()
            .context("Extension package.json 'tools' must be an array")?;
        ensure!(
            raw_tools.len() <= MAX_TOOLS,
            "Extension declares more than {MAX_TOOLS} AI tools"
        );
        for item in raw_tools {
            let tool_name = item["name"].as_str().unwrap_or("");
            ensure!(
                is_safe_entry_name(tool_name),
                "Invalid tool name '{tool_name}' in package.json"
            );
            if !seen_tools.insert(tool_name.to_owned()) {
                continue;
            }
            let tool_title = {
                let t = clean_manifest_str(&item["title"], 160);
                if t.is_empty() {
                    tool_name.to_owned()
                } else {
                    t
                }
            };
            let tool_desc = clean_manifest_str(&item["description"], 300);
            tools.push(CommunityToolSummary {
                name: tool_name.to_owned(),
                title: tool_title,
                description: tool_desc,
            });
        }
    }

    let has_resource_provider = match manifest.get("resourceProvider") {
        None | Some(Value::Null) => false,
        Some(Value::String(provider)) => {
            ensure!(
                is_safe_entry_name(provider),
                "Invalid resourceProvider name '{provider}' in package.json"
            );
            true
        }
        Some(_) => bail!("Extension package.json 'resourceProvider' must be a string"),
    };

    let has_ai = match manifest.get("ai") {
        None | Some(Value::Null) => false,
        Some(ai_val) => {
            let ai_obj = ai_val
                .as_object()
                .context("Extension package.json 'ai' must be an object")?;
            let _ = crate::extension::parse_extension_ai_config(ai_val, &name)?;
            !ai_obj.is_empty()
        }
    };

    ensure!(
        !commands.is_empty() || !tools.is_empty() || has_resource_provider || has_ai,
        "Extension package.json declares no commands, tools, resourceProvider, or ai capabilities"
    );

    let mut dependencies = BTreeMap::new();
    if let Some(deps_obj) = manifest["dependencies"].as_object() {
        ensure!(
            deps_obj.len() <= MAX_DEPENDENCIES,
            "Extension declares more than {MAX_DEPENDENCIES} dependencies"
        );
        for (pkg, ver) in deps_obj {
            let pkg_clean: String = pkg
                .chars()
                .filter(|c| !c.is_control())
                .take(128)
                .collect();
            let ver_clean = clean_manifest_str(ver, 128);
            if !pkg_clean.is_empty() {
                dependencies.insert(pkg_clean, ver_clean);
            }
        }
    }

    Ok(CommunityExtensionPreview {
        source,
        name,
        title,
        author,
        version,
        description,
        commands,
        tools,
        dependencies,
    })
}

/// Fetch and parse `package.json` (max 256 KiB) and optional `ai.yaml`/`ai.yml`/`ai.json5`
/// for a validated `GitHubExtensionRef`.
pub fn fetch_extension_preview(ext: &GitHubExtensionRef) -> Result<CommunityExtensionPreview> {
    let url = ext.raw_manifest_url();
    let client = github_http_client(HTTP_TIMEOUT)?;
    let response = client.get(&url).send().map_err(|err| {
        anyhow::anyhow!("Could not fetch extension manifest from GitHub ({err})")
    })?;
    let bytes = read_bounded_response(response, MAX_MANIFEST_BYTES)?;
    match parse_extension_manifest(ext.clone(), &bytes) {
        Ok(preview) => Ok(preview),
        Err(initial_err) => {
            // Command-less extensions may declare their AI config in `ai.yaml`/`ai.yml`/`ai.json5`.
            for filename in crate::extension::AI_CONFIG_FILENAMES {
                let Ok(ai_url) = ext.raw_file_url(filename) else {
                    continue;
                };
                let Ok(resp) = client.get(&ai_url).send() else {
                    continue;
                };
                if resp.status() == reqwest::StatusCode::NOT_FOUND {
                    continue;
                }
                let ai_bytes =
                    read_bounded_response(resp, crate::extension::MAX_AI_CONFIG_BYTES)?;
                return parse_extension_manifest_with_ai(
                    ext.clone(),
                    &bytes,
                    Some((filename, &ai_bytes)),
                );
            }
            Err(initial_err)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopiedCommunityAssets {
    pub ai_config: Option<String>,
    pub help_markdown: Option<String>,
    pub skills: Vec<String>,
}

fn find_exact_root_filename(root: &Path, candidates: &[&str]) -> Result<Option<String>> {
    let mut exact_entries = HashSet::new();
    for entry in fs::read_dir(root).context("read extension directory")? {
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str() {
            exact_entries.insert(name.to_owned());
        }
    }
    for candidate in candidates {
        if exact_entries.contains(*candidate) {
            return Ok(Some((*candidate).to_owned()));
        }
    }
    Ok(None)
}

/// Safely copy `ai.yaml`/`ai.yml`/`ai.json5`, bundled `skills/<name>/SKILL.md`,
/// and `help.md`/`HELP.md` from `src_root` into `dst_root`, rejecting symlinks,
/// path traversal, oversized files, and invalid `SKILL.md` frontmatter.
#[allow(dead_code)]
pub fn copy_community_extension_assets(
    src_root: &Path,
    dst_root: &Path,
) -> Result<CopiedCommunityAssets> {
    let canonical_src = src_root
        .canonicalize()
        .context("canonicalize source extension directory")?;
    fs::create_dir_all(dst_root).context("create destination extension directory")?;
    let mut copied = CopiedCommunityAssets::default();

    // 1. Optional ai.yaml / ai.yml / ai.json5 (<= 256 KiB, no symlinks, valid object).
    if let Some(ai_filename) =
        find_exact_root_filename(&canonical_src, crate::extension::AI_CONFIG_FILENAMES)?
    {
        let raw = crate::extension::read_bounded_no_symlink_file_in_dir(
            &canonical_src,
            Path::new(&ai_filename),
            crate::extension::MAX_AI_CONFIG_BYTES,
            &ai_filename,
        )?
        .with_context(|| format!("missing {ai_filename}"))?;
        let parsed = if ai_filename.ends_with(".json5") {
            crate::extension::parse_json5_value(
                &raw,
                crate::extension::MAX_AI_CONFIG_BYTES as usize,
            )?
        } else {
            crate::extension::parse_yaml_value(
                &raw,
                crate::extension::MAX_AI_CONFIG_BYTES as usize,
            )?
        };
        ensure!(
            parsed.is_object(),
            "{ai_filename} root value must be an object"
        );
        write_staged_file(dst_root, &ai_filename, raw.as_bytes())?;
        copied.ai_config = Some(ai_filename);
    }

    // 2. Optional help.md / HELP.md (<= 64 KiB, no symlinks).
    if let Some(help_filename) =
        find_exact_root_filename(&canonical_src, crate::extension::HELP_MARKDOWN_FILENAMES)?
    {
        let raw = crate::extension::read_bounded_no_symlink_file_in_dir(
            &canonical_src,
            Path::new(&help_filename),
            crate::extension::MAX_HELP_MARKDOWN_BYTES,
            &help_filename,
        )?
        .with_context(|| format!("missing {help_filename}"))?;
        write_staged_file(dst_root, &help_filename, raw.as_bytes())?;
        copied.help_markdown = Some(help_filename);
    }

    // 3. Optional bundled skills/<name>/SKILL.md (<= 64 KiB, strict frontmatter, no symlinks).
    let skills_root = canonical_src.join("skills");
    match fs::symlink_metadata(&skills_root) {
        Ok(meta) => {
            ensure!(
                !meta.file_type().is_symlink(),
                "symlinks are rejected in community extension skills directory"
            );
            ensure!(
                meta.file_type().is_dir(),
                "extension skills entry must be a directory"
            );
            let mut entries: Vec<PathBuf> = fs::read_dir(&skills_root)
                .context("read skills directory")?
                .collect::<std::io::Result<Vec<_>>>()?
                .into_iter()
                .map(|e| e.path())
                .collect();
            entries.sort();
            for entry_path in entries {
                let entry_meta =
                    fs::symlink_metadata(&entry_path).context("stat skill directory")?;
                ensure!(
                    !entry_meta.file_type().is_symlink(),
                    "symlinks are rejected inside skills directory"
                );
                ensure!(
                    entry_meta.file_type().is_dir(),
                    "non-directory entry rejected inside skills/: {}",
                    entry_path.display()
                );
                let dir_name = entry_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .context("skill directory name must be valid UTF-8")?;
                ensure!(
                    crate::extension::is_valid_skill_name(dir_name),
                    "invalid skill directory name '{dir_name}' (must match ^[a-z0-9-]+$, <= 64 chars)"
                );
                let rel_skill = format!("skills/{dir_name}/SKILL.md");
                let raw = crate::extension::read_bounded_no_symlink_file_in_dir(
                    &canonical_src,
                    Path::new(&rel_skill),
                    crate::extension::MAX_SKILL_MARKDOWN_BYTES,
                    &rel_skill,
                )?
                .with_context(|| format!("missing {rel_skill}"))?;
                let _ = crate::extension::parse_skill_md_strict(dir_name, &raw)?;
                write_staged_file(dst_root, &rel_skill, raw.as_bytes())?;
                copied.skills.push(dir_name.to_owned());
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err).context("stat extension skills directory"),
    }

    Ok(copied)
}

/// Strictly validate all staged AI config, bundled `SKILL.md` files, and
/// `help.md`/`HELP.md` inside `staging_root` prior to installing.
pub(crate) fn validate_staged_community_assets(staging_root: &Path) -> Result<CopiedCommunityAssets> {
    let ai_config = crate::extension::load_optional_ai_config_file(staging_root)?
        .map(|(filename, _)| filename);
    let help_markdown = if crate::extension::read_extension_help_markdown_strict(staging_root)?
        .is_some()
    {
        find_exact_root_filename(staging_root, crate::extension::HELP_MARKDOWN_FILENAMES)?
    } else {
        None
    };
    let skills = crate::extension::validate_extension_skills_in_dir(staging_root)?
        .into_iter()
        .map(|s| s.name)
        .collect();
    Ok(CopiedCommunityAssets {
        ai_config,
        help_markdown,
        skills,
    })
}

fn file_size_limit_for_rel_path(rel_path: &str) -> Result<u64> {
    if crate::extension::AI_CONFIG_FILENAMES.contains(&rel_path) {
        return Ok(crate::extension::MAX_AI_CONFIG_BYTES);
    }
    if crate::extension::HELP_MARKDOWN_FILENAMES.contains(&rel_path) {
        return Ok(crate::extension::MAX_HELP_MARKDOWN_BYTES);
    }
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() == 3 && parts[0] == "skills" && parts[2] == "SKILL.md" {
        ensure!(
            crate::extension::is_valid_skill_name(parts[1]),
            "Invalid skill directory name '{}' in community extension",
            parts[1]
        );
        return Ok(crate::extension::MAX_SKILL_MARKDOWN_BYTES);
    }
    Ok(MAX_SINGLE_FILE_BYTES)
}

fn ensure_no_symlinks_in_ancestors(root: &Path, target: &Path) -> Result<()> {
    let canonical_root = root.canonicalize().context("canonicalize staging root")?;
    let rel = target
        .strip_prefix(root)
        .context("staged file escapes staging root")?;
    let mut cursor = canonical_root.clone();
    for component in rel.components() {
        let Component::Normal(seg) = component else {
            bail!("non-normal component in staged path");
        };
        cursor.push(seg);
        if let Ok(meta) = fs::symlink_metadata(&cursor) {
            ensure!(
                !meta.file_type().is_symlink(),
                "symlink rejected inside staged extension directory"
            );
        }
    }
    ensure!(
        cursor.starts_with(&canonical_root),
        "staged path escaped staging directory"
    );
    Ok(())
}

fn write_staged_file(staging_root: &Path, rel_path: &str, bytes: &[u8]) -> Result<PathBuf> {
    let clean_rel = validate_safe_relative_path(rel_path)?;
    let target = staging_root.join(&clean_rel);
    ensure_no_symlinks_in_ancestors(staging_root, &target)?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    ensure_no_symlinks_in_ancestors(staging_root, &target)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&target)
        .with_context(|| format!("write staged file '{}'", clean_rel.display()))?;
    file.write_all(bytes)?;
    Ok(target)
}

struct DownloadBudget {
    files: usize,
    dirs: usize,
    bytes: u64,
}

fn download_extension_tree(
    client: &reqwest::blocking::Client,
    ext: &GitHubExtensionRef,
    staging_root: &Path,
) -> Result<()> {
    let mut budget = DownloadBudget {
        files: 0,
        dirs: 0,
        bytes: 0,
    };
    let mut queue: Vec<(Option<String>, usize)> = vec![(None, 0)];
    let mut seen_files: HashSet<PathBuf> = HashSet::new();

    while let Some((rel_dir, depth)) = queue.pop() {
        ensure!(depth <= MAX_DIR_DEPTH, "Extension directory tree too deep");
        budget.dirs += 1;
        ensure!(
            budget.dirs <= MAX_EXTENSION_DIRS,
            "Extension contains too many subdirectories (limit {MAX_EXTENSION_DIRS})"
        );

        let api_url = ext.contents_api_url(rel_dir.as_deref())?;
        let resp = client
            .get(&api_url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .with_context(|| format!("fetch directory listing from GitHub ({api_url})"))?;
        let listing_bytes = read_bounded_response(resp, MAX_CONTENTS_JSON_BYTES)?;
        let entries: Vec<Value> = serde_json::from_slice(&listing_bytes)
            .context("GitHub contents API did not return a directory array")?;

        for entry in entries {
            let entry_type = entry["type"].as_str().unwrap_or("");
            let entry_name = entry["name"].as_str().unwrap_or("");
            ensure!(
                !entry_name.is_empty()
                    && entry_name != "."
                    && entry_name != ".."
                    && !entry_name.contains('/')
                    && !entry_name.contains('\\')
                    && !entry_name.contains('\0')
                    && !entry_name.chars().any(char::is_control),
                "Disallowed file name in GitHub repository: '{entry_name}'"
            );
            // Never download git metadata or committed node_modules; reject symlinks & submodules.
            if entry_name == ".git" || entry_name == "node_modules" {
                continue;
            }
            if entry_type == "symlink" || entry_type == "submodule" {
                bail!("Symlinks and submodules are rejected in community extensions: '{entry_name}'");
            }
            let rel_path = match &rel_dir {
                Some(prefix) => format!("{prefix}/{entry_name}"),
                None => entry_name.to_owned(),
            };
            let clean_rel = validate_safe_relative_path(&rel_path)?;

            if entry_type == "dir" {
                if rel_dir.as_deref() == Some("skills") {
                    ensure!(
                        crate::extension::is_valid_skill_name(entry_name),
                        "Invalid skill directory name '{entry_name}' in GitHub extension"
                    );
                }
                queue.push((Some(rel_path), depth + 1));
            } else if entry_type == "file" {
                ensure!(
                    seen_files.insert(clean_rel),
                    "Duplicate file path in extension download: '{rel_path}'"
                );
                budget.files += 1;
                ensure!(
                    budget.files <= MAX_EXTENSION_FILES,
                    "Extension exceeds maximum file count ({MAX_EXTENSION_FILES})"
                );
                let max_file_bytes = file_size_limit_for_rel_path(&rel_path)?;
                let declared_size = entry["size"].as_u64().unwrap_or(0);
                ensure!(
                    declared_size <= max_file_bytes,
                    "File '{rel_path}' exceeds {max_file_bytes} byte limit"
                );
                let raw_url = ext.raw_file_url(&rel_path)?;
                let file_resp = client
                    .get(&raw_url)
                    .send()
                    .with_context(|| format!("download '{rel_path}' from GitHub"))?;
                let file_bytes = read_bounded_response(file_resp, max_file_bytes)?;
                budget.bytes = budget
                    .bytes
                    .checked_add(file_bytes.len() as u64)
                    .context("extension total size overflow")?;
                ensure!(
                    budget.bytes <= MAX_TOTAL_INSTALL_BYTES,
                    "Extension total size exceeds 25 MiB limit"
                );
                write_staged_file(staging_root, &rel_path, &file_bytes)?;
            }
        }
    }

    ensure!(
        staging_root.join("package.json").is_file(),
        "Downloaded extension is missing package.json"
    );
    Ok(())
}

const MAX_NVM_VERSIONS: usize = 16;

fn parse_nvm_version(name: &str) -> Option<(u64, u64, u64)> {
    let trimmed = name
        .strip_prefix('v')
        .or_else(|| name.strip_prefix('V'))
        .unwrap_or(name);
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|p| p.split('-').next())
        .and_then(|p| p.parse::<u64>().ok())
        .unwrap_or(0);
    Some((major, minor, patch))
}

struct NvmVersionDir {
    semver: Option<(u64, u64, u64)>,
    name: String,
    bin_dir: PathBuf,
}

fn nvm_node_bin_dirs(home: &Path) -> Vec<PathBuf> {
    let versions_root = home.join(".nvm/versions/node");
    let Ok(entries) = fs::read_dir(&versions_root) else {
        return Vec::new();
    };
    let mut versions: Vec<NvmVersionDir> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let bin_dir = path.join("bin");
            if !bin_dir.is_dir() {
                return None;
            }
            let name = entry.file_name().to_str()?.to_owned();
            let semver = parse_nvm_version(&name);
            Some(NvmVersionDir {
                semver,
                name,
                bin_dir,
            })
        })
        .collect();
    versions.sort_by(|a, b| b.semver.cmp(&a.semver).then_with(|| b.name.cmp(&a.name)));
    versions
        .into_iter()
        .take(MAX_NVM_VERSIONS)
        .map(|entry| entry.bin_dir)
        .collect()
}

fn push_unique_dir(dirs: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, dir: PathBuf) {
    if !dir.as_os_str().is_empty() && seen.insert(dir.clone()) {
        dirs.push(dir);
    }
}

fn candidate_bin_dirs(
    exe_dir: Option<&Path>,
    path_env: Option<&std::ffi::OsStr>,
    home_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();

    if let Some(dir) = exe_dir {
        push_unique_dir(&mut dirs, &mut seen, dir.to_path_buf());
    }
    if let Some(path_var) = path_env {
        for dir in env::split_paths(path_var) {
            push_unique_dir(&mut dirs, &mut seen, dir);
        }
    }
    for fallback_dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
        push_unique_dir(&mut dirs, &mut seen, PathBuf::from(fallback_dir));
    }
    if let Some(home) = home_dir {
        for rel in [".volta/bin", ".asdf/shims", ".fnm/current/bin"] {
            push_unique_dir(&mut dirs, &mut seen, home.join(rel));
        }
        for nvm_bin in nvm_node_bin_dirs(home) {
            push_unique_dir(&mut dirs, &mut seen, nvm_bin);
        }
    }
    dirs
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_executable_in_dirs(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn find_executable(name: &str) -> Option<PathBuf> {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let path_env = env::var_os("PATH");
    let home_dir = env::var_os("HOME").map(PathBuf::from);
    let dirs = candidate_bin_dirs(
        exe_dir.as_deref(),
        path_env.as_deref(),
        home_dir.as_deref(),
    );
    find_executable_in_dirs(name, &dirs)
}

fn build_augmented_path(
    prepend_dirs: &[PathBuf],
    existing_path: Option<&std::ffi::OsStr>,
) -> Option<std::ffi::OsString> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();
    for dir in prepend_dirs {
        push_unique_dir(&mut dirs, &mut seen, dir.clone());
    }
    if let Some(path_var) = existing_path {
        for dir in env::split_paths(path_var) {
            push_unique_dir(&mut dirs, &mut seen, dir);
        }
    }
    if dirs.is_empty() {
        None
    } else {
        env::join_paths(dirs).ok()
    }
}

fn run_command_bounded(
    program: &Path,
    args: &[String],
    cwd: &Path,
    timeout: Duration,
    extra_env: &[(&str, &str)],
) -> Result<(String, String)> {
    let mut prepend_dirs = Vec::new();
    if let Some(node_bin) = find_executable("node") {
        if let Some(node_dir) = node_bin.parent() {
            prepend_dirs.push(node_dir.to_path_buf());
        }
    }
    if let Some(program_dir) = program.parent() {
        if !program_dir.as_os_str().is_empty() {
            prepend_dirs.push(program_dir.to_path_buf());
        }
    }
    let existing_path = env::var_os("PATH");
    let augmented_path = build_augmented_path(&prepend_dirs, existing_path.as_deref());

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("CI", "true");
    if let Some(path_val) = augmented_path {
        cmd.env("PATH", path_val);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    // Enforce after extra_env so lifecycle scripts can never be re-enabled.
    cmd.env("npm_config_ignore_scripts", "true");
    let mut child = cmd
        .spawn()
        .with_context(|| format!("spawn {}", program.display()))?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stdout_pipe {
            let _ = pipe.take(MAX_CHILD_OUTPUT_BYTES as u64).read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let stderr_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stderr_pipe {
            let _ = pipe.take(MAX_CHILD_OUTPUT_BYTES as u64).read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            bail!("{} timed out after {}s", program.display(), timeout.as_secs());
        }
        thread::sleep(Duration::from_millis(25));
    };

    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    if !status.success() {
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        let snippet: String = detail.chars().take(400).collect();
        bail!(
            "{} exited with {}: {}",
            program.display(),
            status,
            snippet
        );
    }
    Ok((stdout, stderr))
}

fn find_source_entry(staging_root: &Path, subdirs: &[&str], name: &str) -> Option<PathBuf> {
    for dir in subdirs {
        for ext in ["tsx", "ts", "jsx", "js"] {
            let rel = if dir.is_empty() {
                PathBuf::from(format!("{name}.{ext}"))
            } else {
                PathBuf::from(dir).join(format!("{name}.{ext}"))
            };
            if staging_root.join(&rel).is_file() {
                return Some(rel);
            }
        }
    }
    None
}

fn build_community_extension(
    staging_root: &Path,
    preview: &CommunityExtensionPreview,
) -> Result<()> {
    let manifest_bytes = fs::read(staging_root.join("package.json"))?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
    let is_esm = manifest["type"].as_str() == Some("module");

    // 1. Install npm dependencies strictly with --ignore-scripts (NEVER run lifecycle scripts).
    let has_deps = !preview.dependencies.is_empty()
        || manifest["devDependencies"]
            .as_object()
            .is_some_and(|m| !m.is_empty());
    let mut extra_entrypoints: Vec<String> = Vec::new();
    for candidate in [
        manifest["resourceProvider"].as_str(),
        manifest["ai"]["modelProvider"].as_str(),
    ]
    .into_iter()
    .flatten()
    {
        if is_safe_entry_name(candidate) && !extra_entrypoints.iter().any(|s| s == candidate) {
            extra_entrypoints.push(candidate.to_owned());
        }
    }
    let all_commands_prebuilt = preview
        .commands
        .iter()
        .all(|c| staging_root.join("dist").join(format!("{}.js", c.name)).is_file());
    let all_tools_prebuilt = preview
        .tools
        .iter()
        .all(|t| staging_root.join("dist").join(format!("{}.js", t.name)).is_file());
    let all_extra_prebuilt = extra_entrypoints
        .iter()
        .all(|name| staging_root.join("dist").join(format!("{name}.js")).is_file());

    if has_deps && !staging_root.join("node_modules").is_dir() {
        let npm = find_executable("npm")
            .context("npm not found in PATH; install Node.js/npm to install community extension dependencies")?;
        let args = vec![
            "install".to_owned(),
            "--ignore-scripts".to_owned(),
            "--no-audit".to_owned(),
            "--no-fund".to_owned(),
        ];
        run_command_bounded(&npm, &args, staging_root, NPM_TIMEOUT, &[])
            .context("npm install --ignore-scripts failed")?;
    }

    // 2. Skip build if dist/ already contains all required built command, tool, & provider bundles.
    if all_commands_prebuilt && all_tools_prebuilt && all_extra_prebuilt {
        return Ok(());
    }

    let mut targets: Vec<(String, PathBuf)> = Vec::new();
    for cmd in &preview.commands {
        let out_file = staging_root.join("dist").join(format!("{}.js", cmd.name));
        if out_file.is_file() {
            continue;
        }
        let src = find_source_entry(staging_root, &["src"], &cmd.name).with_context(|| {
            format!(
                "Command '{}' is missing both dist/{}.js and src/{}.{{ts,tsx,js,jsx}}",
                cmd.name, cmd.name, cmd.name
            )
        })?;
        targets.push((cmd.name.clone(), src));
    }
    for tool in &preview.tools {
        let out_file = staging_root.join("dist").join(format!("{}.js", tool.name));
        if out_file.is_file() {
            continue;
        }
        if let Some(src) = find_source_entry(staging_root, &["src/tools", "src"], &tool.name) {
            targets.push((tool.name.clone(), src));
        }
    }
    for entry in &extra_entrypoints {
        let out_file = staging_root.join("dist").join(format!("{entry}.js"));
        if out_file.is_file() {
            continue;
        }
        if let Some(src) = find_source_entry(staging_root, &["src"], entry) {
            targets.push((entry.clone(), src));
        }
    }

    if targets.is_empty() {
        return Ok(());
    }

    fs::create_dir_all(staging_root.join("dist"))?;

    let format_flag = if is_esm { "--format=esm" } else { "--format=cjs" };
    let local_esbuild = staging_root.join("node_modules/.bin/esbuild");
    let esbuild_cmd: Option<(PathBuf, Vec<String>)> = if local_esbuild.is_file() {
        Some((local_esbuild, Vec::new()))
    } else if let Some(global_esbuild) = find_executable("esbuild") {
        Some((global_esbuild, Vec::new()))
    } else if let Some(npx) = find_executable("npx") {
        // Check strictly with `--no-install` so npx NEVER downloads remote packages.
        if run_command_bounded(
            &npx,
            &[
                "--no-install".to_owned(),
                "esbuild".to_owned(),
                "--version".to_owned(),
            ],
            staging_root,
            Duration::from_secs(10),
            &[],
        )
        .is_ok()
        {
            Some((npx, vec!["--no-install".to_owned(), "esbuild".to_owned()]))
        } else {
            None
        }
    } else {
        None
    };

    if let Some((bin, prefix_args)) = esbuild_cmd {
        for (name, src_rel) in &targets {
            let mut args = prefix_args.clone();
            args.extend([
                src_rel.to_string_lossy().into_owned(),
                "--bundle".to_owned(),
                "--platform=node".to_owned(),
                format_flag.to_owned(),
                "--jsx=automatic".to_owned(),
                "--external:@raycast/api".to_owned(),
                "--external:@raycast/utils".to_owned(),
                "--external:react".to_owned(),
                "--external:react/*".to_owned(),
                "--external:react-dom".to_owned(),
                "--external:react-dom/*".to_owned(),
                format!("--outfile=dist/{name}.js"),
            ]);
            run_command_bounded(&bin, &args, staging_root, BUILD_TIMEOUT, &[])
                .with_context(|| format!("Build failed for entry '{name}'"))?;
        }
        return Ok(());
    }

    // Fallback without esbuild: copy plain JS entries or transpile TS via local node if supported.
    let node = find_executable("node");
    for (name, src_rel) in &targets {
        let ext = src_rel
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let src_full = staging_root.join(src_rel);
        let dist_full = staging_root.join("dist").join(format!("{name}.js"));
        if ext == "js" {
            fs::copy(&src_full, &dist_full)?;
        } else if let Some(node_bin) = &node {
            // Try local `typescript` compiler from node_modules if present (never executes extension code).
            let script = r#"
const fs = require('node:fs');
const ts = require('typescript');
const [srcPath, outPath, isEsm] = process.argv.slice(1);
const source = fs.readFileSync(srcPath, 'utf8');
const result = ts.transpileModule(source, {
  compilerOptions: {
    module: isEsm === '1' ? ts.ModuleKind.ESNext : ts.ModuleKind.CommonJS,
    target: ts.ScriptTarget.ES2022,
    jsx: ts.JsxEmit.ReactJSX,
    esModuleInterop: true,
  },
  fileName: srcPath,
});
fs.writeFileSync(outPath, result.outputText, 'utf8');
"#;
            let args = vec![
                "-e".to_owned(),
                script.to_owned(),
                src_full.to_string_lossy().into_owned(),
                dist_full.to_string_lossy().into_owned(),
                if is_esm { "1".to_owned() } else { "0".to_owned() },
            ];
            run_command_bounded(node_bin, &args, staging_root, BUILD_TIMEOUT, &[]).with_context(
                || {
                    format!(
                        "Cannot compile '{}' without esbuild or typescript installed locally. Install esbuild (e.g. `brew install esbuild`) and retry.",
                        src_rel.display()
                    )
                },
            )?;
        } else {
            bail!(
                "Cannot compile '{}' without esbuild or Node.js installed",
                src_rel.display()
            );
        }
    }

    Ok(())
}

/// Download, safely build (`npm install --ignore-scripts`), and register a confirmed community
/// extension under `~/Library/Application Support/XCast/community-extensions/<slug>` (or
/// `<XCAST_DATA_DIR>/community-extensions/<slug>`).
pub fn install_community_extension(
    store: &Store,
    preview: &CommunityExtensionPreview,
) -> Result<PathBuf> {
    let root = community_extensions_root()?;
    install_community_extension_at(store, preview, &root)
}

fn install_community_extension_at(
    store: &Store,
    preview: &CommunityExtensionPreview,
    root: &Path,
) -> Result<PathBuf> {
    // Re-validate source ref and slug before touching disk.
    let _ = parse_github_extension_url(&preview.source.canonical_url())?;
    let slug = sanitize_slug(&preview.name);
    ensure!(
        !slug.is_empty() && slug != "." && slug != "..",
        "Invalid community extension slug"
    );

    fs::create_dir_all(root)?;
    let staging = root.join(format!(".staging-{slug}-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&staging)?;

    let install_result = (|| -> Result<PathBuf> {
        let client = github_http_client(DOWNLOAD_TIMEOUT)?;
        download_extension_tree(&client, &preview.source, &staging)?;

        // Re-verify downloaded package.json + optional ai.yaml/ai.yml/ai.json5 and
        // strictly validate bundled skills & help.md before building or installing.
        let staged_assets = validate_staged_community_assets(&staging)?;
        let downloaded_manifest = fs::read(staging.join("package.json"))?;
        let staged_ai_bytes = match staged_assets.ai_config.as_deref() {
            Some(filename) => Some((filename.to_owned(), fs::read(staging.join(filename))?)),
            None => None,
        };
        let verified_preview = parse_extension_manifest_with_ai(
            preview.source.clone(),
            &downloaded_manifest,
            staged_ai_bytes
                .as_ref()
                .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
        )?;
        ensure!(
            verified_preview.name == preview.name,
            "Downloaded package.json name '{}' does not match previewed '{}'",
            verified_preview.name,
            preview.name
        );

        build_community_extension(&staging, &verified_preview)?;
        // Re-verify staged assets after build to guard against unexpected changes.
        let _ = validate_staged_community_assets(&staging)?;

        let receipt = CommunityInstallReceipt {
            source: preview.source.clone(),
            name: verified_preview.name.clone(),
            version: verified_preview.version.clone(),
            installed_at_unix: now_unix(),
        };
        let receipt_bytes = serde_json::to_vec_pretty(&receipt)?;
        write_staged_file(&staging, ".xcast-community.json", &receipt_bytes)?;

        let final_dir = root.join(&slug);
        let backup = if final_dir.exists() {
            let backup_path = root.join(format!(".backup-{slug}-{}", uuid::Uuid::new_v4()));
            fs::rename(&final_dir, &backup_path)?;
            Some(backup_path)
        } else {
            None
        };

        if let Err(err) = fs::rename(&staging, &final_dir) {
            if let Some(backup_path) = backup {
                let _ = fs::rename(backup_path, &final_dir);
            }
            return Err(err).context("move staged community extension into place");
        }

        match crate::extension::register(store, &final_dir) {
            Ok(_) => {
                if let Some(backup_path) = backup {
                    let _ = fs::remove_dir_all(backup_path);
                }
                Ok(final_dir)
            }
            Err(err) => {
                let _ = fs::remove_dir_all(&final_dir);
                if let Some(backup_path) = backup {
                    let _ = fs::rename(backup_path, &final_dir);
                }
                Err(err).context("register community extension commands")
            }
        }
    })();

    if install_result.is_err() && staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    install_result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_github_extension_url_accepts_valid_repo_and_subdir_urls() {
        let repo = parse_github_extension_url("https://github.com/acme/my-ext_1.0").unwrap();
        assert_eq!(repo.owner, "acme");
        assert_eq!(repo.repo, "my-ext_1.0");
        assert_eq!(repo.git_ref, "main");
        assert_eq!(repo.subdir, None);
        assert_eq!(
            repo.raw_manifest_url(),
            "https://raw.githubusercontent.com/acme/my-ext_1.0/main/package.json"
        );

        let subdir = parse_github_extension_url(
            "https://github.com/raycast/extensions/tree/main/extensions/linear/",
        )
        .unwrap();
        assert_eq!(subdir.owner, "raycast");
        assert_eq!(subdir.repo, "extensions");
        assert_eq!(subdir.git_ref, "main");
        assert_eq!(subdir.subdir.as_deref(), Some("extensions/linear"));
        assert_eq!(subdir.slug(), "linear");
        assert_eq!(
            subdir.raw_manifest_url(),
            "https://raw.githubusercontent.com/raycast/extensions/main/extensions/linear/package.json"
        );

        let branch_only =
            parse_github_extension_url("https://github.com/org/repo/tree/release-2.0").unwrap();
        assert_eq!(branch_only.git_ref, "release-2.0");
        assert_eq!(branch_only.subdir, None);
    }

    #[test]
    fn parse_github_extension_url_rejects_http_non_github_and_traversal() {
        for bad in [
            "",
            "http://github.com/raycast/extensions",
            "https://gitlab.com/raycast/extensions",
            "https://github.com.evil.example/raycast/extensions",
            "https://user:pass@github.com/raycast/extensions",
            "https://github.com:443/raycast/extensions",
            "https://github.com/raycast/extensions?tab=readme",
            "https://github.com/raycast/extensions#readme",
            "https://github.com/raycast",
            "https://github.com/raycast/extensions/blob/main/package.json",
            "https://github.com/raycast/extensions/tree/main/extensions/../secrets",
            "https://github.com/raycast/extensions/tree/main/..",
            "https://github.com/raycast/extensions/tree/main//etc/passwd",
            "https://github.com/raycast/extensions/tree/main/%2e%2e/secrets",
            "https://github.com/raycast/extensions/tree/main/a\\b",
            "https://github.com/bad owner/repo",
            "https://github.com/owner/repo/tree/bad$ref/sub",
        ] {
            assert!(
                parse_github_extension_url(bad).is_err(),
                "expected URL to be rejected: {bad}"
            );
        }
    }

    #[test]
    fn validate_paths_block_zip_and_tar_slip() {
        assert_eq!(
            validate_safe_relative_path("src/tools/search.ts").unwrap(),
            PathBuf::from("src/tools/search.ts")
        );
        for bad in [
            "",
            "/etc/passwd",
            "../outside",
            "src/../../etc/passwd",
            "src/./index.ts",
            "src\\index.ts",
            "src//index.ts",
        ] {
            assert!(
                validate_safe_relative_path(bad).is_err(),
                "expected relative path to be rejected: {bad}"
            );
        }

        assert_eq!(
            validate_archive_entry_path(
                "extensions-abc123/extensions/linear/src/index.tsx",
                Some("extensions/linear"),
            )
            .unwrap(),
            Some(PathBuf::from("src/index.tsx"))
        );
        assert_eq!(
            validate_archive_entry_path(
                "extensions-abc123/extensions/other/src/index.tsx",
                Some("extensions/linear"),
            )
            .unwrap(),
            None
        );
        assert!(validate_archive_entry_path("/etc/passwd", None).is_err());
        assert!(validate_archive_entry_path("repo-1/../../evil.js", None).is_err());
    }

    #[test]
    fn parse_extension_manifest_extracts_commands_tools_and_dependencies() {
        let source = parse_github_extension_url(
            "https://github.com/raycast/extensions/tree/main/extensions/linear",
        )
        .unwrap();
        let raw = serde_json::json!({
            "name": "linear",
            "title": "Linear",
            "author": "thomas",
            "version": "1.4.2",
            "description": "Manage Linear issues from XCast",
            "commands": [
                {"name": "search-issues", "title": "Search Issues", "mode": "view", "description": "Find issues"},
                {"name": "quick-create", "title": "Create Issue", "mode": "no-view"}
            ],
            "tools": [
                {"name": "list-issues", "title": "List Issues", "description": "List active Linear issues"}
            ],
            "dependencies": {
                "@raycast/api": "^1.80.0",
                "node-fetch": "^3.3.2"
            }
        });
        let preview =
            parse_extension_manifest(source.clone(), raw.to_string().as_bytes()).unwrap();
        assert_eq!(preview.source, source);
        assert_eq!(preview.name, "linear");
        assert_eq!(preview.title, "Linear");
        assert_eq!(preview.author, "thomas");
        assert_eq!(preview.version, "1.4.2");
        assert_eq!(preview.description, "Manage Linear issues from XCast");
        assert_eq!(preview.commands.len(), 2);
        assert_eq!(preview.commands[0].name, "search-issues");
        assert_eq!(preview.commands[0].mode, "view");
        assert_eq!(preview.tools.len(), 1);
        assert_eq!(preview.tools[0].name, "list-issues");
        assert_eq!(preview.dependencies.get("node-fetch").map(String::as_str), Some("^3.3.2"));
    }

    #[test]
    fn parse_extension_manifest_rejects_oversized_and_invalid_manifests() {
        let source = parse_github_extension_url("https://github.com/acme/demo").unwrap();
        let huge = vec![b' '; (MAX_MANIFEST_BYTES as usize) + 1];
        assert!(parse_extension_manifest(source.clone(), &huge).is_err());

        assert!(parse_extension_manifest(source.clone(), b"{}").is_err());
        assert!(parse_extension_manifest(
            source.clone(),
            br#"{"name":"demo","commands":[]}"#
        )
        .is_err());
        assert!(parse_extension_manifest(
            source.clone(),
            br#"{"name":"../evil","commands":[{"name":"cmd","mode":"view"}]}"#
        )
        .is_err());
        assert!(parse_extension_manifest(
            source,
            br#"{"name":"demo","commands":[{"name":"bad/cmd","mode":"view"}]}"#
        )
        .is_err());
    }

    #[test]
    fn parse_extension_manifest_allows_commandless_capabilities_and_safe_dotted_names() {
        let source = parse_github_extension_url("https://github.com/acme/prattle").unwrap();

        let tools_only = serde_json::json!({
            "name": "tools-only",
            "tools": [
                {"name": "search.v2", "title": "Search v2", "description": "Find items"}
            ]
        });
        let preview =
            parse_extension_manifest(source.clone(), tools_only.to_string().as_bytes()).unwrap();
        assert!(preview.commands.is_empty());
        assert_eq!(preview.tools.len(), 1);
        assert_eq!(preview.tools[0].name, "search.v2");

        let resource_only = serde_json::json!({
            "name": "resource-only",
            "commands": [],
            "resourceProvider": "read.item"
        });
        let preview =
            parse_extension_manifest(source.clone(), resource_only.to_string().as_bytes()).unwrap();
        assert!(preview.commands.is_empty());

        let ai_only = serde_json::json!({
            "name": "prattle",
            "ai": {
                "mcp": { "type": "http", "url": "https://example.com/mcp" },
                "modelProvider": "models.v2"
            },
            "widgets": [
                { "name": "status.widget", "title": "Status", "interval": "5m" }
            ]
        });
        let preview =
            parse_extension_manifest(source.clone(), ai_only.to_string().as_bytes()).unwrap();
        assert!(preview.commands.is_empty());

        let dotted_cmd = serde_json::json!({
            "name": "dotted-ext",
            "commands": [
                {"name": "search.v2.beta", "mode": "view", "title": "Search"}
            ]
        });
        let preview =
            parse_extension_manifest(source.clone(), dotted_cmd.to_string().as_bytes()).unwrap();
        assert_eq!(preview.commands[0].name, "search.v2.beta");

        // Empty ai / tools without commands are still rejected.
        assert!(parse_extension_manifest(
            source.clone(),
            br#"{"name":"empty-ai","ai":{}}"#
        )
        .is_err());
        assert!(parse_extension_manifest(
            source.clone(),
            br#"{"name":"empty-tools","tools":[]}"#
        )
        .is_err());

        // Traversal and malformed entry names must be strictly rejected across all entrypoints.
        for bad in [".", "..", ".hidden", "trailing.", "a..b", "../evil", "a/b", "a\\b", "a\0b"] {
            let bad_cmd = serde_json::json!({
                "name": "bad",
                "commands": [{"name": bad, "mode": "view"}]
            });
            assert!(
                parse_extension_manifest(source.clone(), bad_cmd.to_string().as_bytes()).is_err(),
                "expected command name to be rejected: {bad:?}"
            );
            let bad_tool = serde_json::json!({
                "name": "bad",
                "tools": [{"name": bad}]
            });
            assert!(
                parse_extension_manifest(source.clone(), bad_tool.to_string().as_bytes()).is_err(),
                "expected tool name to be rejected: {bad:?}"
            );
            let bad_resource = serde_json::json!({
                "name": "bad",
                "resourceProvider": bad
            });
            assert!(
                parse_extension_manifest(source.clone(), bad_resource.to_string().as_bytes()).is_err(),
                "expected resourceProvider name to be rejected: {bad:?}"
            );
            let bad_model = serde_json::json!({
                "name": "bad",
                "ai": {"modelProvider": bad}
            });
            assert!(
                parse_extension_manifest(source.clone(), bad_model.to_string().as_bytes()).is_err(),
                "expected ai.modelProvider name to be rejected: {bad:?}"
            );
        }
    }

    #[test]
    fn catalog_parsing_filtering_and_cache_roundtrip() {
        let raw = serde_json::json!([
            {"name": "linear", "type": "dir"},
            {"name": "github-search", "type": "dir"},
            {"name": "README.md", "type": "file"},
            {"name": "../bad", "type": "dir"}
        ]);
        let parsed = parse_catalog_response(raw.to_string().as_bytes()).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].slug, "github-search");
        assert_eq!(parsed[0].title, "Github Search");
        assert_eq!(parsed[1].slug, "linear");

        let filtered = filter_community_catalog(&parsed, "LIN");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].slug, "linear");

        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("community-cache/catalog.json");
        let now = now_unix();
        save_cached_catalog(&cache, &parsed, now).unwrap();
        assert_eq!(load_cached_catalog(&cache, now + 60).unwrap().len(), 2);
        assert!(load_cached_catalog(&cache, now + CATALOG_CACHE_TTL_SECS + 1).is_none());
    }

    #[test]
    fn candidate_bin_dirs_and_executable_resolution_cover_bundled_and_macos_managers() {
        use std::ffi::OsStr;
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;

        let make_exec = |path: &Path| {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, "#!/bin/sh\nexit 0\n").unwrap();
            #[cfg(unix)]
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        };

        let dir = tempfile::tempdir().unwrap();
        let app_macos = dir.path().join("XCast.app/Contents/MacOS");
        let fake_home = dir.path().join("home");

        let bundled_node = app_macos.join("node");
        let volta_esbuild = fake_home.join(".volta/bin/esbuild");
        let asdf_npx = fake_home.join(".asdf/shims/npx");
        let fnm_tool = fake_home.join(".fnm/current/bin/fnm-check");
        let nvm_v20_npm = fake_home.join(".nvm/versions/node/v20.18.0/bin/npm");
        let nvm_v22_9_npm = fake_home.join(".nvm/versions/node/v22.9.0/bin/npm");
        let nvm_v22_15_npm = fake_home.join(".nvm/versions/node/v22.15.0/bin/npm");

        make_exec(&bundled_node);
        make_exec(&volta_esbuild);
        make_exec(&asdf_npx);
        make_exec(&fnm_tool);
        make_exec(&nvm_v20_npm);
        make_exec(&nvm_v22_9_npm);
        make_exec(&nvm_v22_15_npm);

        let dirs = candidate_bin_dirs(
            Some(&app_macos),
            Some(OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")),
            Some(&fake_home),
        );

        assert_eq!(dirs[0], app_macos);
        let pos = |p: PathBuf| dirs.iter().position(|d| *d == p);
        assert!(pos(PathBuf::from("/opt/homebrew/bin")).is_some());
        assert!(pos(PathBuf::from("/usr/local/bin")).is_some());
        assert!(pos(fake_home.join(".volta/bin")).is_some());
        assert!(pos(fake_home.join(".asdf/shims")).is_some());
        assert!(pos(fake_home.join(".fnm/current/bin")).is_some());

        let pos_22_15 = pos(fake_home.join(".nvm/versions/node/v22.15.0/bin")).unwrap();
        let pos_22_9 = pos(fake_home.join(".nvm/versions/node/v22.9.0/bin")).unwrap();
        let pos_20_18 = pos(fake_home.join(".nvm/versions/node/v20.18.0/bin")).unwrap();
        assert!(
            pos_22_15 < pos_22_9 && pos_22_9 < pos_20_18,
            "nvm versions should be ordered newest semver first: {dirs:?}"
        );

        // Filter out host system dirs that might actually have npm/esbuild/npx installed
        // on the test machine so resolution deterministically exercises our synthetic tree.
        let synthetic_dirs: Vec<PathBuf> = dirs
            .iter()
            .filter(|d| d.starts_with(dir.path()))
            .cloned()
            .collect();
        assert_eq!(
            find_executable_in_dirs("node", &synthetic_dirs),
            Some(bundled_node)
        );
        assert_eq!(
            find_executable_in_dirs("npm", &synthetic_dirs),
            Some(nvm_v22_15_npm.clone())
        );
        assert_eq!(
            find_executable_in_dirs("esbuild", &synthetic_dirs),
            Some(volta_esbuild)
        );
        assert_eq!(
            find_executable_in_dirs("npx", &synthetic_dirs),
            Some(asdf_npx)
        );
        assert_eq!(
            find_executable_in_dirs("fnm-check", &synthetic_dirs),
            Some(fnm_tool)
        );

        let nvm_bin = nvm_v22_15_npm.parent().unwrap().to_path_buf();
        let augmented = build_augmented_path(
            &[app_macos.clone(), nvm_bin.clone()],
            Some(OsStr::new("/usr/bin:/bin")),
        )
        .unwrap();
        let split: Vec<PathBuf> = env::split_paths(&augmented).collect();
        assert_eq!(
            split,
            vec![
                app_macos,
                nvm_bin,
                PathBuf::from("/usr/bin"),
                PathBuf::from("/bin"),
            ]
        );
    }

    #[test]
    fn parse_extension_manifest_with_ai_merges_yaml_json5_and_rejects_unsafe_configs() {
        let source = parse_github_extension_url("https://github.com/acme/ai-ext").unwrap();
        let pkg = br#"{"name":"ai-ext","title":"AI Ext"}"#;

        let yaml = br#"
instructions: |
  Cite issue links.
skills:
  - name: triage-inbox
    title: Triage Inbox
mcp:
  type: http
  url: https://mcp.example.com/v1
"#;
        let preview =
            parse_extension_manifest_with_ai(source.clone(), pkg, Some(("ai.yaml", yaml))).unwrap();
        assert_eq!(preview.name, "ai-ext");
        assert!(preview.commands.is_empty());

        let json5 = br#"{
          // json5 comment
          instructions: 'Keep brief.',
          mcp: { command: 'npx', args: ['-y', '@example/mcp'], },
        }"#;
        let preview_j5 =
            parse_extension_manifest_with_ai(source.clone(), pkg, Some(("ai.json5", json5)))
                .unwrap();
        assert_eq!(preview_j5.name, "ai-ext");

        // Oversized ai.yaml (> 256 KiB) rejected
        let huge = vec![b'a'; (crate::extension::MAX_AI_CONFIG_BYTES as usize) + 1];
        assert!(
            parse_extension_manifest_with_ai(source.clone(), pkg, Some(("ai.yaml", &huge)))
                .is_err()
        );

        // Forbidden env var in ai.mcp rejected
        let bad_mcp = br#"
mcp:
  command: node
  env:
    DYLD_INSERT_LIBRARIES: /tmp/evil.dylib
"#;
        assert!(
            parse_extension_manifest_with_ai(source.clone(), pkg, Some(("ai.yaml", bad_mcp)))
                .is_err()
        );

        // Invalid skill name rejected
        let bad_skill = b"skills:\n  - name: ../escape\n";
        assert!(
            parse_extension_manifest_with_ai(source, pkg, Some(("ai.yaml", bad_skill))).is_err()
        );
    }

    #[test]
    fn copy_community_extension_assets_copies_safely_and_rejects_symlinks_oversize_and_bad_skills() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        let dst = root.path().join("dst");
        let outside = root.path().join("outside");
        fs::create_dir_all(src.join("skills/triage-inbox")).unwrap();
        fs::create_dir_all(&outside).unwrap();

        fs::write(
            src.join("package.json"),
            r#"{"name":"community-demo","title":"Community Demo"}"#,
        )
        .unwrap();
        fs::write(
            src.join("ai.yaml"),
            "instructions: |\n  Be helpful.\nskills:\n  - name: triage-inbox\n",
        )
        .unwrap();
        fs::write(src.join("HELP.md"), "# Setup\nEnter your API token.\n").unwrap();
        fs::write(
            src.join("skills/triage-inbox/SKILL.md"),
            "---\nname: triage-inbox\ndescription: Organize incoming alerts.\n---\n\nPrioritize P0 first.\n",
        )
        .unwrap();

        let copied = copy_community_extension_assets(&src, &dst).unwrap();
        assert_eq!(copied.ai_config.as_deref(), Some("ai.yaml"));
        assert_eq!(copied.help_markdown.as_deref(), Some("HELP.md"));
        assert_eq!(copied.skills, vec!["triage-inbox"]);
        assert!(dst.join("ai.yaml").is_file());
        assert!(dst.join("HELP.md").is_file());
        assert!(dst.join("skills/triage-inbox/SKILL.md").is_file());

        fs::copy(src.join("package.json"), dst.join("package.json")).unwrap();
        let validated = validate_staged_community_assets(&dst).unwrap();
        assert_eq!(validated, copied);

        // Size caps by relative path
        assert_eq!(
            file_size_limit_for_rel_path("ai.yaml").unwrap(),
            crate::extension::MAX_AI_CONFIG_BYTES
        );
        assert_eq!(
            file_size_limit_for_rel_path("ai.json5").unwrap(),
            crate::extension::MAX_AI_CONFIG_BYTES
        );
        assert_eq!(
            file_size_limit_for_rel_path("help.md").unwrap(),
            crate::extension::MAX_HELP_MARKDOWN_BYTES
        );
        assert_eq!(
            file_size_limit_for_rel_path("HELP.md").unwrap(),
            crate::extension::MAX_HELP_MARKDOWN_BYTES
        );
        assert_eq!(
            file_size_limit_for_rel_path("skills/triage-inbox/SKILL.md").unwrap(),
            crate::extension::MAX_SKILL_MARKDOWN_BYTES
        );
        assert!(file_size_limit_for_rel_path("skills/Bad_Name/SKILL.md").is_err());

        // 1. Escaping symlink ai.yaml rejected
        let bad_ai = root.path().join("bad-ai");
        fs::create_dir_all(&bad_ai).unwrap();
        fs::write(outside.join("leak.yaml"), "instructions: leaked\n").unwrap();
        std::os::unix::fs::symlink(outside.join("leak.yaml"), bad_ai.join("ai.yaml")).unwrap();
        assert!(copy_community_extension_assets(&bad_ai, &root.path().join("out-1")).is_err());

        // 2. Oversized help.md (> 64 KiB) rejected
        let bad_help = root.path().join("bad-help");
        fs::create_dir_all(&bad_help).unwrap();
        fs::write(bad_help.join("help.md"), "h".repeat(64 * 1024 + 1)).unwrap();
        assert!(copy_community_extension_assets(&bad_help, &root.path().join("out-2")).is_err());

        // 3. Symlinked help.md rejected
        let sym_help = root.path().join("sym-help");
        fs::create_dir_all(&sym_help).unwrap();
        fs::write(outside.join("secret.md"), "# Secret").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.md"), sym_help.join("help.md")).unwrap();
        assert!(copy_community_extension_assets(&sym_help, &root.path().join("out-3")).is_err());

        // 4. Symlinked SKILL.md rejected
        let sym_skill = root.path().join("sym-skill");
        fs::create_dir_all(sym_skill.join("skills/my-skill")).unwrap();
        fs::write(
            outside.join("SKILL.md"),
            "---\nname: my-skill\ndescription: Leak\n---\nBody\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(
            outside.join("SKILL.md"),
            sym_skill.join("skills/my-skill/SKILL.md"),
        )
        .unwrap();
        assert!(copy_community_extension_assets(&sym_skill, &root.path().join("out-4")).is_err());

        // 5. Frontmatter name mismatch & oversized SKILL.md rejected
        let bad_fm = root.path().join("bad-fm");
        fs::create_dir_all(bad_fm.join("skills/dir-a")).unwrap();
        fs::write(
            bad_fm.join("skills/dir-a/SKILL.md"),
            "---\nname: dir-b\ndescription: Mismatch\n---\nBody\n",
        )
        .unwrap();
        assert!(copy_community_extension_assets(&bad_fm, &root.path().join("out-5")).is_err());

        let big_skill = root.path().join("big-skill");
        fs::create_dir_all(big_skill.join("skills/big-one")).unwrap();
        fs::write(
            big_skill.join("skills/big-one/SKILL.md"),
            format!(
                "---\nname: big-one\ndescription: Big\n---\n{}\n",
                "x".repeat(64 * 1024 + 1)
            ),
        )
        .unwrap();
        assert!(copy_community_extension_assets(&big_skill, &root.path().join("out-6")).is_err());

        // 6. Pre-existing destination symlink `dst/skills -> outside` MUST be rejected BEFORE creating subdirs!
        let trapped_dst = root.path().join("trapped-dst");
        let victim_outside = root.path().join("victim-outside");
        fs::create_dir_all(&trapped_dst).unwrap();
        fs::create_dir_all(&victim_outside).unwrap();
        std::os::unix::fs::symlink(&victim_outside, trapped_dst.join("skills")).unwrap();
        assert!(copy_community_extension_assets(&src, &trapped_dst).is_err());
        assert!(
            !victim_outside.join("triage-inbox").exists(),
            "write_staged_file must never create subdirectories through a pre-existing symlink"
        );
    }
}
