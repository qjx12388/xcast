//! Hardened local Streamable HTTP / JSON-RPC 2.0 MCP server (`POST /mcp`).
//!
//! Security boundaries (enforced unconditionally in pure std, zero external server deps):
//! - Off by default (`McpServerConfig::default().enabled == false`).
//! - Binds strictly to `127.0.0.1:<port>`; any non-loopback bind host is rejected.
//! - Per-client CSPRNG bearer tokens stored solely as SHA-256 hashes (constant-time
//!   comparison, individually revocable; plaintext shown once at creation).
//! - Anti-DNS-rebinding (`Host` must strictly match `127.0.0.1:<port>` or `localhost:<port>`)
//!   and anti-CSRF (any request carrying an `Origin` header is rejected with `403 Forbidden`,
//!   and no `Access-Control-Allow-*` headers are ever emitted).
//! - Bounded HTTP parser (max 16 KiB headers, max 256 KiB body, 5s I/O timeouts, max 8
//!   concurrent handler threads).
//! - Default read-only tool and resource allowlist; optional mutating tools require BOTH
//!   `allow_mutations == true` AND an explicit host-side confirmation callback returning `true`
//!   (fail-closed when absent or returning `false`).
//! - Hard exclusions: Keychain/API keys, OAuth tokens, clipboard history (including concealed
//!   entries), unchecked shell/script execution, and raw filesystem read/write are NEVER exposed.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, RwLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const DEFAULT_MCP_SERVER_HOST: &str = "127.0.0.1";
pub const DEFAULT_MCP_SERVER_PORT: u16 = 8268;
pub const MCP_ENDPOINT_PATH: &str = "/mcp";
pub const MAX_CLIENT_TOKENS: usize = 64;
pub const MAX_CONFIG_BYTES: usize = 128 * 1024;
pub const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_HTTP_HEADERS: usize = 64;
pub const MAX_HTTP_BODY_BYTES: usize = 256 * 1024;
pub const MAX_CONCURRENT_CONNECTIONS: usize = 8;
pub const HTTP_IO_TIMEOUT: Duration = Duration::from_secs(5);

const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const DEFAULT_PROTOCOL_VERSION: &str = "2025-03-26";
const MAX_SEARCH_LIMIT: usize = 100;
const DEFAULT_SEARCH_LIMIT: usize = 25;
const MAX_QUERY_BYTES: usize = 256;
const MAX_TITLE_CHARS: usize = 256;
const MAX_NOTE_CREATE_BYTES: usize = 200 * 1024;
const MAX_SNIPPET_CREATE_BYTES: usize = 64 * 1024;
const MAX_QUICKLINK_TARGET_BYTES: usize = 4096;

pub const READ_ONLY_TOOL_NAMES: &[&str] = &[
    "snippets_search",
    "quicklinks_search",
    "notes_search",
    "notes_read",
    "calculator_eval",
    "apps_list",
];

pub const MUTATING_TOOL_NAMES: &[&str] = &[
    "notes_create",
    "quicklinks_create",
    "snippets_create",
];

pub const READ_ONLY_RESOURCE_URIS: &[&str] = &[
    "xcast://snippets",
    "xcast://quicklinks",
    "xcast://notes",
];

fn default_port() -> u16 {
    DEFAULT_MCP_SERVER_PORT
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpClientTokenRecord {
    pub id: String,
    pub label: String,
    /// Lowercase hex-encoded SHA-256 hash of the bearer token (64 hex chars).
    pub token_sha256: String,
    /// Non-secret prefix for UI display (never sufficient to authenticate).
    pub token_prefix: String,
    pub created_at_unix: i64,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at_unix: Option<i64>,
}

/// Returned once when a new per-client bearer token is created.
/// Intentionally does NOT derive `Serialize` to prevent accidental disk persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedClientToken {
    pub record: McpClientTokenRecord,
    pub plaintext_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub allow_mutations: bool,
    #[serde(default)]
    pub share_calendar: bool,
    #[serde(default)]
    pub share_browser_tabs: bool,
    #[serde(default)]
    pub share_ai_commands: bool,
    #[serde(default)]
    pub share_approved_mcp_tools: bool,
    #[serde(default)]
    pub allow_client_registration: bool,
    #[serde(default)]
    pub clients: Vec<McpClientTokenRecord>,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_MCP_SERVER_PORT,
            allow_mutations: false,
            share_calendar: false,
            share_browser_tabs: false,
            share_ai_commands: false,
            share_approved_mcp_tools: false,
            allow_client_registration: false,
            clients: Vec::new(),
        }
    }
}

impl McpServerConfig {
    pub fn create_client_token(&mut self, label: &str) -> Result<IssuedClientToken> {
        let label = label.trim();
        ensure!(
            !label.is_empty()
                && label.chars().count() <= 128
                && !label.chars().any(char::is_control),
            "MCP client label must be 1–128 non-control characters"
        );
        ensure!(
            self.clients.len() < MAX_CLIENT_TOKENS,
            "Maximum of {MAX_CLIENT_TOKENS} MCP client tokens reached"
        );
        let plaintext_token = generate_bearer_token()?;
        let token_sha256 = hash_bearer_token_hex(&plaintext_token);
        let token_prefix: String = plaintext_token.chars().take(16).collect();
        let record = McpClientTokenRecord {
            id: format!("mcp-client-{}", uuid::Uuid::new_v4()),
            label: label.to_owned(),
            token_sha256,
            token_prefix,
            created_at_unix: unix_now(),
            revoked: false,
            revoked_at_unix: None,
        };
        self.clients.push(record.clone());
        Ok(IssuedClientToken {
            record,
            plaintext_token,
        })
    }

    pub fn revoke_client_token(&mut self, client_id: &str) -> bool {
        if let Some(client) = self.clients.iter_mut().find(|c| c.id == client_id) {
            if !client.revoked {
                client.revoked = true;
                client.revoked_at_unix = Some(unix_now());
            }
            true
        } else {
            false
        }
    }

    pub fn remove_client_token(&mut self, client_id: &str) -> bool {
        let before = self.clients.len();
        self.clients.retain(|c| c.id != client_id);
        self.clients.len() < before
    }

    /// Authenticates a bearer token against active (non-revoked) client token hashes
    /// using SHA-256 and constant-time byte comparison across all active records.
    pub fn authenticate_bearer(&self, bearer_token: &str) -> Option<&McpClientTokenRecord> {
        if bearer_token.is_empty()
            || bearer_token.len() > 256
            || bearer_token.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        let presented_digest = hash_bearer_token(bearer_token);
        let mut matched: Option<&McpClientTokenRecord> = None;
        for client in &self.clients {
            if client.revoked {
                continue;
            }
            if let Some(expected_digest) = decode_sha256_hex(&client.token_sha256) {
                if constant_time_eq(&presented_digest, &expected_digest) && matched.is_none() {
                    matched = Some(client);
                }
            }
        }
        matched
    }
}

pub fn mcp_server_config_path() -> PathBuf {
    crate::default_db_path().with_file_name("mcp-server.json")
}

pub fn validate_config(config: &McpServerConfig) -> Result<()> {
    ensure!(
        config.clients.len() <= MAX_CLIENT_TOKENS,
        "Too many MCP client tokens (max {MAX_CLIENT_TOKENS})"
    );
    let mut seen_ids = std::collections::HashSet::new();
    for client in &config.clients {
        ensure!(
            !client.id.trim().is_empty()
                && client.id.len() <= 128
                && !client.id.chars().any(char::is_control),
            "Invalid MCP client token ID"
        );
        ensure!(seen_ids.insert(client.id.as_str()), "Duplicate MCP client token ID");
        ensure!(
            !client.label.trim().is_empty()
                && client.label.chars().count() <= 128
                && !client.label.chars().any(char::is_control),
            "Invalid MCP client token label"
        );
        ensure!(
            decode_sha256_hex(&client.token_sha256).is_some(),
            "Invalid SHA-256 token hash in MCP server config"
        );
        ensure!(
            client.token_prefix.len() <= 32 && !client.token_prefix.chars().any(char::is_control),
            "Invalid MCP client token prefix"
        );
    }
    Ok(())
}

pub fn load_config_at(path: &Path) -> Result<McpServerConfig> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(McpServerConfig::default());
        }
        Err(err) => return Err(err.into()),
    };
    ensure!(
        !metadata.file_type().is_symlink() && metadata.is_file(),
        "MCP server config must be a regular non-symlink file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            metadata.permissions().mode() & 0o077 == 0,
            "MCP server config must be private (chmod 600)"
        );
    }
    let file = fs::File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = file.metadata()?;
        ensure!(
            opened.is_file() && opened.dev() == metadata.dev() && opened.ino() == metadata.ino(),
            "MCP server config changed while opening"
        );
    }
    let mut bytes = Vec::new();
    file.take((MAX_CONFIG_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_CONFIG_BYTES, "MCP server config exceeds size limit");
    let config: McpServerConfig =
        serde_json::from_slice(&bytes).context("Invalid MCP server config JSON")?;
    validate_config(&config)?;
    Ok(config)
}

pub fn save_config_at(path: &Path, config: &McpServerConfig) -> Result<()> {
    validate_config(config)?;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(
                !meta.file_type().is_symlink() && meta.is_file(),
                "Refusing to overwrite symlink or non-regular MCP server config"
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    let bytes = serde_json::to_vec_pretty(config)?;
    ensure!(bytes.len() <= MAX_CONFIG_BYTES, "MCP server config exceeds size limit");
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .context("MCP server config parent directory missing")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".mcp-server.{}.tmp", uuid::Uuid::new_v4()));
    let res = (|| -> Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&temp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&temp);
    }
    res
}

pub fn load_config() -> Result<McpServerConfig> {
    load_config_at(&mcp_server_config_path())
}

pub fn save_config(config: &McpServerConfig) -> Result<()> {
    save_config_at(&mcp_server_config_path(), config)
}

/// Generates a 256-bit CSPRNG bearer token (`xcast_mcp_<64 lowercase hex chars>`).
pub fn generate_bearer_token() -> Result<String> {
    let mut raw = [0u8; 32];
    fill_csprng_bytes(&mut raw)?;
    Ok(format!("xcast_mcp_{}", encode_hex_lower(&raw)))
}

#[cfg(feature = "ai")]
fn fill_csprng_bytes(out: &mut [u8; 32]) -> Result<()> {
    use ring::rand::{SecureRandom, SystemRandom};
    SystemRandom::new()
        .fill(out)
        .map_err(|_| anyhow::anyhow!("OS CSPRNG unavailable for MCP bearer token"))
}

#[cfg(not(feature = "ai"))]
fn fill_csprng_bytes(out: &mut [u8; 32]) -> Result<()> {
    // Each `Uuid::new_v4()` pulls 122 bits directly from OS CSPRNG via `getrandom`.
    // Hashing 3 independent v4 UUIDs (366 bits of CSPRNG entropy) with domain separation
    // yields 256 uniform cryptographically random bits without extra Cargo dependencies.
    let mut hasher = Sha256::new();
    hasher.update(b"xcast-local-mcp-bearer-token-v1:");
    hasher.update(uuid::Uuid::new_v4().into_bytes());
    hasher.update(uuid::Uuid::new_v4().into_bytes());
    hasher.update(uuid::Uuid::new_v4().into_bytes());
    out.copy_from_slice(&hasher.finalize());
    Ok(())
}

pub fn hash_bearer_token(plaintext: &str) -> [u8; 32] {
    let digest = Sha256::digest(plaintext.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn hash_bearer_token_hex(plaintext: &str) -> String {
    encode_hex_lower(&hash_bearer_token(plaintext))
}

/// Constant-time byte-slice comparison using XOR accumulation.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_sha256_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    let bytes = hex.as_bytes();
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Strictly validates and parses the local bind address.
/// Only `127.0.0.1` is accepted; any non-loopback address or hostname is rejected.
pub fn parse_loopback_bind_addr(host: &str, port: u16) -> Result<SocketAddr> {
    let trimmed = host.trim();
    let ip: IpAddr = trimmed
        .parse()
        .map_err(|_| anyhow::anyhow!("MCP server bind host must be strict IPv4 loopback 127.0.0.1"))?;
    ensure!(
        ip == IpAddr::V4(Ipv4Addr::LOCALHOST),
        "Refusing to bind local MCP server to non-loopback address {ip}; only 127.0.0.1 is allowed"
    );
    Ok(SocketAddr::new(ip, port))
}

/// Validates the HTTP `Host` header strictly against `127.0.0.1:<port>` or `localhost:<port>`.
pub fn is_valid_host_header(host_header: &str, bound_port: u16) -> bool {
    let trimmed = host_header.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let Some((host, port_str)) = trimmed.rsplit_once(':') else {
        return false;
    };
    if port_str.is_empty()
        || !port_str.bytes().all(|b| b.is_ascii_digit())
        || (port_str.len() > 1 && port_str.starts_with('0'))
    {
        return false;
    }
    let Ok(port) = port_str.parse::<u16>() else {
        return false;
    };
    if port != bound_port {
        return false;
    }
    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost")
}

// ---------------------------------------------------------------------------
// Host provider trait & data types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpSnippetItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub keyword: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpQuicklinkItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpNoteSummary {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub excerpt: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpNoteDetail {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub body: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpAppItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpMutationRequest {
    pub client_id: String,
    pub client_label: String,
    pub tool_name: String,
    pub summary: String,
    pub arguments: Value,
}

pub type MutationConfirmCallback = Arc<dyn Fn(&McpMutationRequest) -> bool + Send + Sync>;

/// Host-side data provider injected by `xcast-desktop` or `xcast-launcher`.
///
/// Only strictly allowlisted local surfaces (snippets, quicklinks, notes, applications)
/// are represented here. Keychain/API keys, OAuth tokens, clipboard history, shell/script
/// execution, and raw filesystem access are intentionally excluded from this contract.
pub trait McpHostProvider: Send + Sync {
    fn search_snippets(&self, query: &str, limit: usize) -> Result<Vec<McpSnippetItem>>;
    fn search_quicklinks(&self, query: &str, limit: usize) -> Result<Vec<McpQuicklinkItem>>;
    fn search_notes(&self, query: &str, limit: usize) -> Result<Vec<McpNoteSummary>>;
    fn read_note(&self, id: &str) -> Result<Option<McpNoteDetail>>;
    fn list_apps(&self, query: &str, limit: usize) -> Result<Vec<McpAppItem>>;

    fn create_note(&self, _title: &str, _body: &str) -> Result<McpNoteDetail> {
        bail!("Note creation is not supported by this host provider")
    }

    fn create_quicklink(
        &self,
        _title: &str,
        _target: &str,
        _subtitle: Option<&str>,
    ) -> Result<McpQuicklinkItem> {
        bail!("Quicklink creation is not supported by this host provider")
    }

    fn create_snippet(
        &self,
        _title: &str,
        _content: &str,
        _keyword: Option<&str>,
    ) -> Result<McpSnippetItem> {
        bail!("Snippet creation is not supported by this host provider")
    }

    fn upcoming_calendar(&self, _days: u32) -> Result<Vec<Value>> {
        Ok(Vec::new())
    }

    fn list_browser_tabs(&self, _limit: usize) -> Result<Vec<Value>> {
        Ok(Vec::new())
    }

    fn list_ai_commands(&self) -> Result<Vec<Value>> {
        Ok(Vec::new())
    }

    fn list_approved_mcp_tools(&self) -> Result<Vec<Value>> {
        Ok(Vec::new())
    }
}

/// Built-in `Store`-backed `McpHostProvider` reading/writing only allowlisted local
/// SQLite tables (`entries` filtered to `Snippet`/`Quicklink`/`Note`/`Application`,
/// `snippet_keywords`, `note_metadata`). Never touches clipboard or secret stores.
pub struct SqliteMcpHostProvider {
    db_path: PathBuf,
}

impl SqliteMcpHostProvider {
    pub fn new(db_path: PathBuf) -> Self {
        Self { db_path }
    }

    fn open_store(&self) -> Result<crate::Store> {
        crate::Store::open(&self.db_path)
    }
}

fn text_matches_query(query_lower: &str, fields: &[&str]) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    fields
        .iter()
        .any(|f| f.to_lowercase().contains(query_lower))
}

impl McpHostProvider for SqliteMcpHostProvider {
    fn search_snippets(&self, query: &str, limit: usize) -> Result<Vec<McpSnippetItem>> {
        let store = self.open_store()?;
        let q = query.trim().to_lowercase();
        let mut out = Vec::new();
        for entry in store.list()? {
            if entry.kind != crate::EntryKind::Snippet {
                continue;
            }
            let keyword = store.snippet_keyword(&entry.id)?.unwrap_or_default();
            if text_matches_query(&q, &[&entry.title, &entry.subtitle, &keyword, &entry.target]) {
                out.push(McpSnippetItem {
                    id: entry.id,
                    title: entry.title,
                    keyword,
                    content: entry.target,
                });
            }
        }
        out.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.id.cmp(&b.id)));
        out.truncate(limit.min(MAX_SEARCH_LIMIT));
        Ok(out)
    }

    fn search_quicklinks(&self, query: &str, limit: usize) -> Result<Vec<McpQuicklinkItem>> {
        let store = self.open_store()?;
        let q = query.trim().to_lowercase();
        let mut out = Vec::new();
        for entry in store.list()? {
            if entry.kind != crate::EntryKind::Quicklink {
                continue;
            }
            if text_matches_query(&q, &[&entry.title, &entry.subtitle, &entry.target]) {
                out.push(McpQuicklinkItem {
                    id: entry.id,
                    title: entry.title,
                    subtitle: entry.subtitle,
                    target: entry.target,
                });
            }
        }
        out.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.id.cmp(&b.id)));
        out.truncate(limit.min(MAX_SEARCH_LIMIT));
        Ok(out)
    }

    fn search_notes(&self, query: &str, limit: usize) -> Result<Vec<McpNoteSummary>> {
        let store = self.open_store()?;
        let q = query.trim().to_lowercase();
        let mut out = Vec::new();
        for note in store.list_notes(crate::notes::NoteSort::UpdatedDesc)? {
            if text_matches_query(
                &q,
                &[&note.entry.title, &note.entry.subtitle, &note.entry.target],
            ) {
                let excerpt = note
                    .entry
                    .target
                    .chars()
                    .take(240)
                    .collect::<String>();
                out.push(McpNoteSummary {
                    id: note.entry.id,
                    title: note.entry.title,
                    subtitle: note.entry.subtitle,
                    excerpt,
                    pinned: note.pinned,
                    updated_at: note.updated_at,
                });
            }
        }
        out.truncate(limit.min(MAX_SEARCH_LIMIT));
        Ok(out)
    }

    fn read_note(&self, id: &str) -> Result<Option<McpNoteDetail>> {
        let store = self.open_store()?;
        let found = store
            .list_notes(crate::notes::NoteSort::UpdatedDesc)?
            .into_iter()
            .find(|n| n.entry.id == id);
        Ok(found.map(|note| McpNoteDetail {
            id: note.entry.id,
            title: note.entry.title,
            subtitle: note.entry.subtitle,
            body: note.entry.target,
            pinned: note.pinned,
            updated_at: note.updated_at,
        }))
    }

    fn list_apps(&self, query: &str, limit: usize) -> Result<Vec<McpAppItem>> {
        let store = self.open_store()?;
        let q = query.trim().to_lowercase();
        let mut out = Vec::new();
        for entry in store.list()? {
            if entry.kind != crate::EntryKind::Application {
                continue;
            }
            if text_matches_query(&q, &[&entry.title, &entry.subtitle, &entry.target]) {
                out.push(McpAppItem {
                    id: entry.id,
                    title: entry.title,
                    subtitle: entry.subtitle,
                    target: entry.target,
                });
            }
        }
        out.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.id.cmp(&b.id)));
        out.truncate(limit.min(MAX_SEARCH_LIMIT));
        Ok(out)
    }

    fn create_note(&self, title: &str, body: &str) -> Result<McpNoteDetail> {
        let store = self.open_store()?;
        let rec = store.save_note_record(None, title, body, Some(false))?;
        Ok(McpNoteDetail {
            id: rec.entry.id,
            title: rec.entry.title,
            subtitle: rec.entry.subtitle,
            body: rec.entry.target,
            pinned: rec.pinned,
            updated_at: rec.updated_at,
        })
    }

    fn create_quicklink(
        &self,
        title: &str,
        target: &str,
        subtitle: Option<&str>,
    ) -> Result<McpQuicklinkItem> {
        let store = self.open_store()?;
        let id = format!("quicklink:{}", uuid::Uuid::new_v4());
        let entry = crate::Entry {
            id: id.clone(),
            kind: crate::EntryKind::Quicklink,
            title: title.to_owned(),
            subtitle: subtitle.unwrap_or("").to_owned(),
            target: target.to_owned(),
        };
        store.upsert(&entry)?;
        Ok(McpQuicklinkItem {
            id: entry.id,
            title: entry.title,
            subtitle: entry.subtitle,
            target: entry.target,
        })
    }

    fn create_snippet(
        &self,
        title: &str,
        content: &str,
        keyword: Option<&str>,
    ) -> Result<McpSnippetItem> {
        let store = self.open_store()?;
        let id = format!("snippet:{}", uuid::Uuid::new_v4());
        let entry = crate::Entry {
            id: id.clone(),
            kind: crate::EntryKind::Snippet,
            title: title.to_owned(),
            subtitle: String::new(),
            target: content.to_owned(),
        };
        let kw = keyword.unwrap_or("").trim();
        if kw.is_empty() {
            store.upsert(&entry)?;
        } else {
            store.upsert_snippet_with_keyword(&entry, kw)?;
        }
        Ok(McpSnippetItem {
            id: entry.id,
            title: entry.title,
            keyword: kw.to_owned(),
            content: entry.target,
        })
    }
}

// ---------------------------------------------------------------------------
// Ready-to-paste client configuration snippets
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpClientTarget {
    ClaudeCode,
    Codex,
    Cursor,
    GeminiCli,
}

impl McpClientTarget {
    pub const ALL: [Self; 4] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Cursor,
        Self::GeminiCli,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientConfigSnippet {
    pub target: McpClientTarget,
    pub display_name: String,
    pub format: String,
    pub config_path_hint: String,
    pub snippet: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_command: Option<String>,
}

fn validate_config_snippet_token(bearer_token: &str) -> Result<()> {
    ensure!(
        !bearer_token.is_empty()
            && bearer_token.len() <= 256
            && bearer_token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')),
        "Bearer token contains unsupported characters for client config snippet"
    );
    Ok(())
}

pub fn generate_client_config(
    target: McpClientTarget,
    port: u16,
    bearer_token: &str,
) -> Result<ClientConfigSnippet> {
    ensure!(port > 0, "MCP server port must be non-zero");
    validate_config_snippet_token(bearer_token)?;
    let url = format!("http://{DEFAULT_MCP_SERVER_HOST}:{port}{MCP_ENDPOINT_PATH}");
    let auth_header = format!("Bearer {bearer_token}");

    match target {
        McpClientTarget::ClaudeCode => {
            let doc = json!({
                "mcpServers": {
                    "xcast": {
                        "type": "http",
                        "url": url,
                        "headers": {
                            "Authorization": auth_header
                        }
                    }
                }
            });
            Ok(ClientConfigSnippet {
                target,
                display_name: "Claude Code".into(),
                format: "json".into(),
                config_path_hint: "~/.claude.json or .mcp.json".into(),
                snippet: serde_json::to_string_pretty(&doc)?,
                cli_command: Some(format!(
                    "claude mcp add --transport http xcast {url} --header \"Authorization: {auth_header}\""
                )),
            })
        }
        McpClientTarget::Codex => {
            let toml = format!(
                "[mcp_servers.xcast]\nurl = \"{url}\"\nhttp_headers = {{ Authorization = \"{auth_header}\" }}\n"
            );
            Ok(ClientConfigSnippet {
                target,
                display_name: "Codex".into(),
                format: "toml".into(),
                config_path_hint: "~/.codex/config.toml".into(),
                snippet: toml,
                cli_command: None,
            })
        }
        McpClientTarget::Cursor => {
            let doc = json!({
                "mcpServers": {
                    "xcast": {
                        "url": url,
                        "headers": {
                            "Authorization": auth_header
                        }
                    }
                }
            });
            Ok(ClientConfigSnippet {
                target,
                display_name: "Cursor".into(),
                format: "json".into(),
                config_path_hint: "~/.cursor/mcp.json or .cursor/mcp.json".into(),
                snippet: serde_json::to_string_pretty(&doc)?,
                cli_command: None,
            })
        }
        McpClientTarget::GeminiCli => {
            let doc = json!({
                "mcpServers": {
                    "xcast": {
                        "httpUrl": url,
                        "headers": {
                            "Authorization": auth_header
                        }
                    }
                }
            });
            Ok(ClientConfigSnippet {
                target,
                display_name: "Gemini CLI".into(),
                format: "json".into(),
                config_path_hint: "~/.gemini/settings.json".into(),
                snippet: serde_json::to_string_pretty(&doc)?,
                cli_command: None,
            })
        }
    }
}

pub fn generate_all_client_configs(
    port: u16,
    bearer_token: &str,
) -> Result<Vec<ClientConfigSnippet>> {
    McpClientTarget::ALL
        .into_iter()
        .map(|target| generate_client_config(target, port, bearer_token))
        .collect()
}

// ---------------------------------------------------------------------------
// Server runtime & handle
// ---------------------------------------------------------------------------

struct ServerState {
    bound_port: u16,
    config: Arc<RwLock<McpServerConfig>>,
    provider: Arc<dyn McpHostProvider>,
    confirm_mutation: Option<MutationConfirmCallback>,
    active_connections: Arc<AtomicUsize>,
}

struct ActiveConnGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct McpServer;

pub struct McpServerHandle {
    addr: SocketAddr,
    config: Arc<RwLock<McpServerConfig>>,
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl McpServer {
    /// Starts the local MCP server bound strictly to `127.0.0.1:<config.port>`.
    /// Fails closed if `config.enabled` is `false`.
    pub fn start(
        config: McpServerConfig,
        provider: Arc<dyn McpHostProvider>,
        confirm_mutation: Option<MutationConfirmCallback>,
    ) -> Result<McpServerHandle> {
        Self::start_on_host(DEFAULT_MCP_SERVER_HOST, config, provider, confirm_mutation)
    }

    /// Starts the local MCP server after validating `bind_host` is strictly `127.0.0.1`.
    pub fn start_on_host(
        bind_host: &str,
        config: McpServerConfig,
        provider: Arc<dyn McpHostProvider>,
        confirm_mutation: Option<MutationConfirmCallback>,
    ) -> Result<McpServerHandle> {
        ensure!(
            config.enabled,
            "Local MCP server is disabled in configuration (enabled=false)"
        );
        validate_config(&config)?;
        let bind_addr = parse_loopback_bind_addr(bind_host, config.port)?;
        let listener = TcpListener::bind(bind_addr)
            .with_context(|| format!("Failed to bind local MCP server on {bind_addr}"))?;
        let local_addr = listener.local_addr()?;
        ensure!(
            local_addr.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST),
            "Bound address was not IPv4 loopback"
        );

        let shared_config = Arc::new(RwLock::new(config));
        let shutdown = Arc::new(AtomicBool::new(false));
        let state = Arc::new(ServerState {
            bound_port: local_addr.port(),
            config: Arc::clone(&shared_config),
            provider,
            confirm_mutation,
            active_connections: Arc::new(AtomicUsize::new(0)),
        });

        let accept_shutdown = Arc::clone(&shutdown);
        let accept_thread = thread::Builder::new()
            .name(format!("xcast-mcp-server-{}", local_addr.port()))
            .spawn(move || {
                for incoming in listener.incoming() {
                    if accept_shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut stream) = incoming else {
                        if accept_shutdown.load(Ordering::SeqCst) {
                            break;
                        }
                        continue;
                    };
                    if accept_shutdown.load(Ordering::SeqCst) {
                        break;
                    }

                    // Enforce bounded concurrent handler threads.
                    let acquired = loop {
                        let cur = state.active_connections.load(Ordering::SeqCst);
                        if cur >= MAX_CONCURRENT_CONNECTIONS {
                            break false;
                        }
                        if state
                            .active_connections
                            .compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            break true;
                        }
                    };
                    if !acquired {
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                        let _ = write_http_json_response(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            &[],
                            &json!({"error": "Local MCP server concurrency limit reached"}),
                        );
                        continue;
                    }

                    let worker_state = Arc::clone(&state);
                    let guard = ActiveConnGuard {
                        counter: Arc::clone(&state.active_connections),
                    };
                    if thread::Builder::new()
                        .name("xcast-mcp-worker".into())
                        .spawn(move || {
                            let _guard = guard;
                            handle_connection(stream, &worker_state);
                        })
                        .is_err()
                    {
                        // Guard drops automatically and decrements counter.
                    }
                }
            })
            .context("Failed to spawn MCP server accept thread")?;

        Ok(McpServerHandle {
            addr: local_addr,
            config: shared_config,
            shutdown,
            accept_thread: Some(accept_thread),
        })
    }
}

impl McpServerHandle {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn endpoint_url(&self) -> String {
        format!(
            "http://{}:{}{}",
            DEFAULT_MCP_SERVER_HOST,
            self.addr.port(),
            MCP_ENDPOINT_PATH
        )
    }

    pub fn config_snapshot(&self) -> McpServerConfig {
        self.config
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn update_config(&self, config: McpServerConfig) -> Result<()> {
        validate_config(&config)?;
        let mut guard = self
            .config
            .write()
            .map_err(|_| anyhow::anyhow!("MCP server config lock poisoned"))?;
        *guard = config;
        Ok(())
    }

    pub fn create_client_token(&self, label: &str) -> Result<IssuedClientToken> {
        let mut guard = self
            .config
            .write()
            .map_err(|_| anyhow::anyhow!("MCP server config lock poisoned"))?;
        guard.create_client_token(label)
    }

    pub fn revoke_client_token(&self, client_id: &str) -> bool {
        self.config
            .write()
            .map(|mut guard| guard.revoke_client_token(client_id))
            .unwrap_or(false)
    }

    pub fn stop(&mut self) {
        if !self.shutdown.swap(true, Ordering::SeqCst) {
            let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
        }
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for McpServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------------------------------------------------------
// Bounded HTTP/1.1 parser & response writer
// ---------------------------------------------------------------------------

struct ParsedHttpHead {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
}

enum HttpParseError {
    BadRequest(&'static str),
    HeadersTooLarge,
    PayloadTooLarge,
    LengthRequired,
    NotImplemented(&'static str),
    Io,
}

fn is_valid_header_token(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

fn read_bounded_http_line(
    reader: &mut impl BufRead,
    remaining: &mut usize,
) -> std::result::Result<Option<String>, HttpParseError> {
    let mut line = Vec::new();
    loop {
        let chunk = reader.fill_buf().map_err(|_| HttpParseError::Io)?;
        if chunk.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Err(HttpParseError::BadRequest("Unexpected EOF in HTTP header"));
        }
        if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if take > *remaining {
                return Err(HttpParseError::HeadersTooLarge);
            }
            *remaining -= take;
            line.extend_from_slice(&chunk[..pos]);
            reader.consume(take);
            break;
        }
        let len = chunk.len();
        if len > *remaining {
            return Err(HttpParseError::HeadersTooLarge);
        }
        *remaining -= len;
        line.extend_from_slice(chunk);
        reader.consume(len);
    }

    if line.ends_with(b"\r") {
        line.pop();
    }
    if line.contains(&b'\r') || line.contains(&0) {
        return Err(HttpParseError::BadRequest(
            "Invalid control byte in HTTP header",
        ));
    }
    let text = String::from_utf8(line)
        .map_err(|_| HttpParseError::BadRequest("HTTP header is not valid UTF-8"))?;
    Ok(Some(text))
}

fn read_http_head(reader: &mut impl BufRead) -> std::result::Result<ParsedHttpHead, HttpParseError> {
    let mut remaining = MAX_HTTP_HEADER_BYTES;
    let Some(request_line) = read_bounded_http_line(reader, &mut remaining)? else {
        return Err(HttpParseError::Io);
    };
    let mut parts = request_line.split(' ');
    let method = parts
        .next()
        .filter(|s| !s.is_empty() && is_valid_header_token(s))
        .ok_or(HttpParseError::BadRequest("Invalid HTTP method"))?;
    let target = parts
        .next()
        .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_control() || c.is_whitespace()))
        .ok_or(HttpParseError::BadRequest("Invalid HTTP target"))?;
    let version = parts
        .next()
        .ok_or(HttpParseError::BadRequest("Missing HTTP version"))?;
    if parts.next().is_some() || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return Err(HttpParseError::BadRequest("Unsupported HTTP request line"));
    }

    let mut headers = Vec::new();
    loop {
        let Some(line) = read_bounded_http_line(reader, &mut remaining)? else {
            return Err(HttpParseError::BadRequest("Incomplete HTTP headers"));
        };
        if line.is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(HttpParseError::BadRequest("Obsolete header folding rejected"));
        }
        if headers.len() >= MAX_HTTP_HEADERS {
            return Err(HttpParseError::HeadersTooLarge);
        }
        let Some((name, raw_val)) = line.split_once(':') else {
            return Err(HttpParseError::BadRequest("Malformed HTTP header"));
        };
        if !is_valid_header_token(name) {
            return Err(HttpParseError::BadRequest("Invalid HTTP header name"));
        }
        let val = raw_val.trim_matches(|c| c == ' ' || c == '\t');
        if val.chars().any(|c| c.is_control() && c != '\t') {
            return Err(HttpParseError::BadRequest("Invalid HTTP header value"));
        }
        headers.push((name.to_ascii_lowercase(), val.to_owned()));
    }

    Ok(ParsedHttpHead {
        method: method.to_owned(),
        target: target.to_owned(),
        headers,
    })
}

fn read_http_body(
    reader: &mut impl BufRead,
    headers: &[(String, String)],
) -> std::result::Result<Vec<u8>, HttpParseError> {
    let mut content_length: Option<usize> = None;
    let mut saw_transfer_encoding = false;
    let mut is_chunked = false;

    for (name, val) in headers {
        if name == "content-length" {
            if content_length.is_some() {
                return Err(HttpParseError::BadRequest("Duplicate Content-Length header"));
            }
            if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HttpParseError::BadRequest("Invalid Content-Length header"));
            }
            let parsed = val
                .parse::<usize>()
                .map_err(|_| HttpParseError::PayloadTooLarge)?;
            content_length = Some(parsed);
        } else if name == "transfer-encoding" {
            if saw_transfer_encoding {
                return Err(HttpParseError::BadRequest(
                    "Duplicate Transfer-Encoding header",
                ));
            }
            saw_transfer_encoding = true;
            if val.eq_ignore_ascii_case("chunked") {
                is_chunked = true;
            } else {
                return Err(HttpParseError::NotImplemented(
                    "Unsupported Transfer-Encoding",
                ));
            }
        }
    }

    if saw_transfer_encoding && content_length.is_some() {
        return Err(HttpParseError::BadRequest(
            "Both Transfer-Encoding and Content-Length present",
        ));
    }

    if is_chunked {
        return read_chunked_body(reader);
    }

    let Some(len) = content_length else {
        return Err(HttpParseError::LengthRequired);
    };
    if len > MAX_HTTP_BODY_BYTES {
        return Err(HttpParseError::PayloadTooLarge);
    }
    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .map_err(|_| HttpParseError::BadRequest("Truncated HTTP body"))?;
    Ok(body)
}

fn read_chunked_body(reader: &mut impl BufRead) -> std::result::Result<Vec<u8>, HttpParseError> {
    let mut out = Vec::new();
    let mut meta_budget = 4096usize;
    loop {
        let Some(size_line) = read_bounded_http_line(reader, &mut meta_budget)? else {
            return Err(HttpParseError::BadRequest("Unexpected EOF in chunk size"));
        };
        let hex_part = size_line
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        if hex_part.is_empty() || hex_part.len() > 8 || !hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(HttpParseError::BadRequest("Invalid chunk size"));
        }
        let chunk_len = usize::from_str_radix(hex_part, 16)
            .map_err(|_| HttpParseError::BadRequest("Invalid chunk size"))?;
        if chunk_len == 0 {
            // Consume optional trailers until empty line (bounded).
            while let Some(trailer) = read_bounded_http_line(reader, &mut meta_budget)? {
                if trailer.is_empty() {
                    break;
                }
            }
            break;
        }
        if out.len().saturating_add(chunk_len) > MAX_HTTP_BODY_BYTES {
            return Err(HttpParseError::PayloadTooLarge);
        }
        let start = out.len();
        out.resize(start + chunk_len, 0);
        reader
            .read_exact(&mut out[start..])
            .map_err(|_| HttpParseError::BadRequest("Truncated chunk data"))?;
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|_| HttpParseError::BadRequest("Missing chunk CRLF"))?;
        if &crlf != b"\r\n" {
            return Err(HttpParseError::BadRequest("Malformed chunk terminator"));
        }
    }
    Ok(out)
}

fn write_http_response(
    stream: &mut TcpStream,
    status_code: u16,
    reason: &str,
    extra_headers: &[(&str, &str)],
    content_type: Option<&str>,
    body: &[u8],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status_code} {reason}\r\n\
         Content-Length: {}\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n",
        body.len()
    );
    if let Some(ctype) = content_type {
        head.push_str(&format!("Content-Type: {ctype}\r\n"));
    }
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn write_http_json_response(
    stream: &mut TcpStream,
    status_code: u16,
    reason: &str,
    extra_headers: &[(&str, &str)],
    payload: &Value,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    write_http_response(
        stream,
        status_code,
        reason,
        extra_headers,
        Some("application/json"),
        &body,
    )
}

fn handle_connection(mut stream: TcpStream, state: &ServerState) {
    let _ = stream.set_read_timeout(Some(HTTP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HTTP_IO_TIMEOUT));
    let Ok(read_clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_clone);

    let head = match read_http_head(&mut reader) {
        Ok(h) => h,
        Err(HttpParseError::Io) => return,
        Err(HttpParseError::HeadersTooLarge) => {
            let _ = write_http_json_response(
                &mut stream,
                431,
                "Request Header Fields Too Large",
                &[],
                &json!({"error": "HTTP headers exceed 16 KiB safety limit"}),
            );
            return;
        }
        Err(HttpParseError::BadRequest(msg)) => {
            let _ = write_http_json_response(
                &mut stream,
                400,
                "Bad Request",
                &[],
                &json!({"error": msg}),
            );
            return;
        }
        Err(_) => {
            let _ = write_http_json_response(
                &mut stream,
                400,
                "Bad Request",
                &[],
                &json!({"error": "Invalid HTTP request"}),
            );
            return;
        }
    };

    // 1. Anti-CSRF: reject ANY request carrying an `Origin` header immediately.
    if head.headers.iter().any(|(name, _)| name == "origin") {
        let _ = write_http_json_response(
            &mut stream,
            403,
            "Forbidden",
            &[],
            &json!({"error": "Requests carrying an Origin header are forbidden on XCast local MCP server"}),
        );
        return;
    }

    // 2. Anti-DNS-rebinding: strictly require a single `Host` matching
    //    `127.0.0.1:<port>` or `localhost:<port>`.
    let host_headers: Vec<&str> = head
        .headers
        .iter()
        .filter(|(name, _)| name == "host")
        .map(|(_, val)| val.as_str())
        .collect();
    if host_headers.len() != 1 || !is_valid_host_header(host_headers[0], state.bound_port) {
        let _ = write_http_json_response(
            &mut stream,
            403,
            "Forbidden",
            &[],
            &json!({"error": "Host header must strictly match 127.0.0.1:<port> or localhost:<port>"}),
        );
        return;
    }

    // 3. Enforce method and endpoint path.
    if head.method != "POST" {
        let _ = write_http_json_response(
            &mut stream,
            405,
            "Method Not Allowed",
            &[("Allow", "POST")],
            &json!({"error": "Only POST /mcp is supported"}),
        );
        return;
    }
    if head.target == "/mcp/register" {
        let cfg = match state.config.read() {
            Ok(guard) => guard.clone(),
            Err(_) => {
                let _ = write_http_json_response(
                    &mut stream,
                    500,
                    "Internal Server Error",
                    &[],
                    &json!({"error": "Configuration lock error"}),
                );
                return;
            }
        };
        if !cfg.enabled {
            let _ = write_http_json_response(
                &mut stream,
                503,
                "Service Unavailable",
                &[],
                &json!({"error": "Local MCP server is disabled"}),
            );
            return;
        }
        if !cfg.allow_client_registration {
            let _ = write_http_json_response(
                &mut stream,
                403,
                "Forbidden",
                &[],
                &json!({"error": "MCP client self-registration is disabled"}),
            );
            return;
        }
        let body = match read_http_body(&mut reader, &head.headers) {
            Ok(b) => b,
            Err(_) => {
                let _ = write_http_json_response(
                    &mut stream,
                    400,
                    "Bad Request",
                    &[],
                    &json!({"error": "Invalid registration request body"}),
                );
                return;
            }
        };
        let payload: Value = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => {
                let _ = write_http_json_response(
                    &mut stream,
                    400,
                    "Bad Request",
                    &[],
                    &json!({"error": "Registration body must be valid JSON"}),
                );
                return;
            }
        };
        let label = payload
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if label.is_empty() || label.chars().count() > 64 || label.chars().any(char::is_control) {
            let _ = write_http_json_response(
                &mut stream,
                400,
                "Bad Request",
                &[],
                &json!({"error": "Client label must be 1–64 non-control characters"}),
            );
            return;
        }
        let req = McpMutationRequest {
            client_id: "unregistered".to_owned(),
            client_label: label.to_owned(),
            tool_name: "mcp_client_register".to_owned(),
            summary: format!("Register external MCP client '{label}'"),
            arguments: json!({"label": label}),
        };
        let approved = state
            .confirm_mutation
            .as_deref()
            .is_some_and(|cb| cb(&req));
        if !approved {
            let _ = write_http_json_response(
                &mut stream,
                403,
                "Forbidden",
                &[],
                &json!({"error": "MCP client registration denied by host"}),
            );
            return;
        }
        let issued = {
            let Ok(mut guard) = state.config.write() else {
                let _ = write_http_json_response(
                    &mut stream,
                    500,
                    "Internal Server Error",
                    &[],
                    &json!({"error": "Configuration lock error"}),
                );
                return;
            };
            match guard.create_client_token(label) {
                Ok(tok) => tok,
                Err(err) => {
                    let _ = write_http_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &[],
                        &json!({"error": err.to_string()}),
                    );
                    return;
                }
            }
        };
        let _ = write_http_json_response(
            &mut stream,
            201,
            "Created",
            &[],
            &json!({
                "client_id": issued.record.id,
                "label": issued.record.label,
                "token": issued.plaintext_token,
            }),
        );
        return;
    }
    if head.target != MCP_ENDPOINT_PATH {
        let _ = write_http_json_response(
            &mut stream,
            404,
            "Not Found",
            &[],
            &json!({"error": "Endpoint not found; use POST /mcp"}),
        );
        return;
    }

    // 4. Snapshot live config; verify server is still enabled and authenticate bearer token.
    let cfg = match state.config.read() {
        Ok(guard) => guard.clone(),
        Err(_) => {
            let _ = write_http_json_response(
                &mut stream,
                500,
                "Internal Server Error",
                &[],
                &json!({"error": "Configuration lock error"}),
            );
            return;
        }
    };
    if !cfg.enabled {
        let _ = write_http_json_response(
            &mut stream,
            503,
            "Service Unavailable",
            &[],
            &json!({"error": "Local MCP server is disabled"}),
        );
        return;
    }

    let auth_headers: Vec<&str> = head
        .headers
        .iter()
        .filter(|(name, _)| name == "authorization")
        .map(|(_, val)| val.as_str())
        .collect();
    let authenticated_client = if auth_headers.len() == 1 {
        extract_bearer_token(auth_headers[0])
            .and_then(|tok| cfg.authenticate_bearer(tok))
            .cloned()
    } else {
        None
    };
    let Some(client_record) = authenticated_client else {
        let _ = write_http_json_response(
            &mut stream,
            401,
            "Unauthorized",
            &[("WWW-Authenticate", "Bearer realm=\"xcast-mcp\"")],
            &json!({"error": "Valid Bearer token required"}),
        );
        return;
    };

    // 5. Require `Content-Type: application/json` (extra defense-in-depth vs simple forms).
    let content_type_ok = head
        .headers
        .iter()
        .find(|(name, _)| name == "content-type")
        .is_some_and(|(_, val)| {
            val.split(';')
                .next()
                .map(str::trim)
                .is_some_and(|mime| mime.eq_ignore_ascii_case("application/json"))
        });
    if !content_type_ok {
        let _ = write_http_json_response(
            &mut stream,
            415,
            "Unsupported Media Type",
            &[],
            &json!({"error": "Content-Type must be application/json"}),
        );
        return;
    }

    // 6. Read bounded HTTP body (max 256 KiB).
    let body = match read_http_body(&mut reader, &head.headers) {
        Ok(b) => b,
        Err(HttpParseError::PayloadTooLarge) => {
            let _ = write_http_json_response(
                &mut stream,
                413,
                "Payload Too Large",
                &[],
                &json!({"error": "Request body exceeds 256 KiB safety limit"}),
            );
            return;
        }
        Err(HttpParseError::LengthRequired) => {
            let _ = write_http_json_response(
                &mut stream,
                411,
                "Length Required",
                &[],
                &json!({"error": "Content-Length header is required"}),
            );
            return;
        }
        Err(HttpParseError::NotImplemented(msg)) => {
            let _ = write_http_json_response(
                &mut stream,
                501,
                "Not Implemented",
                &[],
                &json!({"error": msg}),
            );
            return;
        }
        Err(HttpParseError::BadRequest(msg)) => {
            let _ = write_http_json_response(
                &mut stream,
                400,
                "Bad Request",
                &[],
                &json!({"error": msg}),
            );
            return;
        }
        Err(_) => {
            let _ = write_http_json_response(
                &mut stream,
                400,
                "Bad Request",
                &[],
                &json!({"error": "Failed to read HTTP body"}),
            );
            return;
        }
    };

    // 7. Parse & dispatch JSON-RPC 2.0 request/notification.
    let rpc_value: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            let _ = write_http_json_response(
                &mut stream,
                400,
                "Bad Request",
                &[],
                &jsonrpc_error(Value::Null, -32700, "Parse error: invalid JSON"),
            );
            return;
        }
    };

    match dispatch_jsonrpc(
        &rpc_value,
        &cfg,
        &client_record,
        state.provider.as_ref(),
        state.confirm_mutation.as_deref(),
    ) {
        RpcDispatchOutcome::Response(resp) => {
            let _ = write_http_json_response(&mut stream, 200, "OK", &[], &resp);
        }
        RpcDispatchOutcome::NotificationAccepted => {
            let _ = write_http_response(&mut stream, 202, "Accepted", &[], None, &[]);
        }
        RpcDispatchOutcome::BadRequest(resp) => {
            let _ = write_http_json_response(&mut stream, 400, "Bad Request", &[], &resp);
        }
    }
}

fn extract_bearer_token(header_val: &str) -> Option<&str> {
    let trimmed = header_val.trim();
    let (scheme, rest) = trimmed.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return None;
    }
    Some(token)
}

// ---------------------------------------------------------------------------
// JSON-RPC 2.0 / MCP protocol dispatch
// ---------------------------------------------------------------------------

enum RpcDispatchOutcome {
    Response(Value),
    NotificationAccepted,
    BadRequest(Value),
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        }
    })
}

fn dispatch_jsonrpc(
    req: &Value,
    config: &McpServerConfig,
    client: &McpClientTokenRecord,
    provider: &dyn McpHostProvider,
    confirm_mutation: Option<&(dyn Fn(&McpMutationRequest) -> bool + Send + Sync)>,
) -> RpcDispatchOutcome {
    let Some(obj) = req.as_object() else {
        return RpcDispatchOutcome::BadRequest(jsonrpc_error(
            Value::Null,
            -32600,
            "Invalid Request: JSON-RPC payload must be a JSON object",
        ));
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return RpcDispatchOutcome::BadRequest(jsonrpc_error(
            obj.get("id").cloned().unwrap_or(Value::Null),
            -32600,
            "Invalid Request: jsonrpc must be \"2.0\"",
        ));
    }
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return RpcDispatchOutcome::BadRequest(jsonrpc_error(
            obj.get("id").cloned().unwrap_or(Value::Null),
            -32600,
            "Invalid Request: method must be a string",
        ));
    };

    // Notifications carry no `id` member.
    let id = match obj.get("id") {
        None => {
            if matches!(
                method,
                "notifications/initialized" | "notifications/cancelled"
            ) {
                return RpcDispatchOutcome::NotificationAccepted;
            }
            // Per JSON-RPC 2.0, unknown notifications are accepted without a response body.
            return RpcDispatchOutcome::NotificationAccepted;
        }
        Some(v) if v.is_string() || v.is_number() => v.clone(),
        Some(_) => {
            return RpcDispatchOutcome::BadRequest(jsonrpc_error(
                Value::Null,
                -32600,
                "Invalid Request: id must be a string or number",
            ));
        }
    };

    let params = obj
        .get("params")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let resp = match method {
        "initialize" => handle_initialize(id, &params),
        "ping" => jsonrpc_result(id, json!({})),
        "tools/list" => {
            let mutations_available = config.allow_mutations && confirm_mutation.is_some();
            jsonrpc_result(
                id,
                json!({ "tools": tool_definitions_for_config(config, mutations_available) }),
            )
        }
        "tools/call" => handle_tools_call(id, &params, config, client, provider, confirm_mutation),
        "resources/list" => jsonrpc_result(id, json!({ "resources": resource_definitions() })),
        "resources/read" => handle_resources_read(id, &params, provider),
        _ => jsonrpc_error(id, -32601, format!("Method not found: {method}")),
    };
    RpcDispatchOutcome::Response(resp)
}

fn handle_initialize(id: Value, params: &Value) -> Value {
    let requested = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_PROTOCOL_VERSION);
    let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        DEFAULT_PROTOCOL_VERSION
    };
    jsonrpc_result(
        id,
        json!({
            "protocolVersion": negotiated,
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false }
            },
            "serverInfo": {
                "name": "XCast",
                "version": env!("CARGO_PKG_VERSION")
            },
            "instructions": "Local XCast MCP server (127.0.0.1 only). Read-only tools are enabled by default. Mutating tools require explicit opt-in and XCast host confirmation. Secrets, clipboard entries, shell execution, and raw filesystem access are never exposed."
        }),
    )
}

pub fn tool_definitions(include_mutations: bool) -> Vec<Value> {
    tool_definitions_for_config(&McpServerConfig::default(), include_mutations)
}

pub fn tool_definitions_for_config(
    config: &McpServerConfig,
    include_mutations: bool,
) -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "snippets_search",
            "description": "Search local XCast snippets by title, keyword, or content (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional search filter" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_SEARCH_LIMIT }
                },
                "additionalProperties": false
            },
            "annotations": {
                "title": "Search Snippets",
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
        }),
        json!({
            "name": "quicklinks_search",
            "description": "Search local XCast quicklinks by title, subtitle, or target URL (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional search filter" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_SEARCH_LIMIT }
                },
                "additionalProperties": false
            },
            "annotations": {
                "title": "Search Quicklinks",
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
        }),
        json!({
            "name": "notes_search",
            "description": "Search local XCast notes by title or content and return summaries (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional search filter" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_SEARCH_LIMIT }
                },
                "additionalProperties": false
            },
            "annotations": {
                "title": "Search Notes",
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
        }),
        json!({
            "name": "notes_read",
            "description": "Read the full Markdown body of a single local XCast note by ID (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Note ID returned by notes_search" }
                },
                "required": ["id"],
                "additionalProperties": false
            },
            "annotations": {
                "title": "Read Note",
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
        }),
        json!({
            "name": "calculator_eval",
            "description": "Evaluate an offline math, unit conversion, date, base, or color expression with XCast's built-in calculator (read-only, offline).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "expression": { "type": "string", "description": "Expression to evaluate offline" }
                },
                "required": ["expression"],
                "additionalProperties": false
            },
            "annotations": {
                "title": "Evaluate Calculator Expression",
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
        }),
        json!({
            "name": "apps_list",
            "description": "List indexed local applications in XCast matching an optional search query (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional application filter" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_SEARCH_LIMIT }
                },
                "additionalProperties": false
            },
            "annotations": {
                "title": "List Applications",
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
        }),
    ];

    if include_mutations {
        tools.extend([
            json!({
                "name": "notes_create",
                "description": "Create a new local XCast note. Requires explicit host confirmation in XCast.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "Note title" },
                        "body": { "type": "string", "description": "Markdown note body" }
                    },
                    "required": ["title", "body"],
                    "additionalProperties": false
                },
                "annotations": {
                    "title": "Create Note",
                    "readOnlyHint": false,
                    "destructiveHint": false,
                    "idempotentHint": false,
                    "openWorldHint": false
                }
            }),
            json!({
                "name": "quicklinks_create",
                "description": "Create a new local XCast quicklink. Requires explicit host confirmation in XCast.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "Quicklink display title" },
                        "target": { "type": "string", "description": "Quicklink URL or template target" },
                        "subtitle": { "type": "string", "description": "Optional subtitle" }
                    },
                    "required": ["title", "target"],
                    "additionalProperties": false
                },
                "annotations": {
                    "title": "Create Quicklink",
                    "readOnlyHint": false,
                    "destructiveHint": false,
                    "idempotentHint": false,
                    "openWorldHint": false
                }
            }),
            json!({
                "name": "snippets_create",
                "description": "Create a new local XCast snippet. Requires explicit host confirmation in XCast.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "Snippet title" },
                        "content": { "type": "string", "description": "Snippet text content" },
                        "keyword": { "type": "string", "description": "Optional text-expansion keyword" }
                    },
                    "required": ["title", "content"],
                    "additionalProperties": false
                },
                "annotations": {
                    "title": "Create Snippet",
                    "readOnlyHint": false,
                    "destructiveHint": false,
                    "idempotentHint": false,
                    "openWorldHint": false
                }
            }),
        ]);
    }
    if config.share_calendar {
        tools.push(json!({
            "name": "calendar_upcoming",
            "description": "List upcoming local calendar events (opt-in read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "days": { "type": "integer", "minimum": 1, "maximum": 14 }
                },
                "additionalProperties": false
            },
            "annotations": { "title": "Upcoming Calendar", "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }));
    }
    if config.share_browser_tabs {
        tools.push(json!({
            "name": "browser_tabs",
            "description": "List open browser tabs excluding blocked websites (opt-in read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_SEARCH_LIMIT }
                },
                "additionalProperties": false
            },
            "annotations": { "title": "Browser Tabs", "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }));
    }
    if config.share_ai_commands {
        tools.push(json!({
            "name": "ai_commands_list",
            "description": "List saved AI command titles and IDs (opt-in read-only).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "title": "List AI Commands", "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }));
    }
    if config.share_approved_mcp_tools {
        tools.push(json!({
            "name": "approved_mcp_tools_list",
            "description": "List names of user-approved MCP server tools (opt-in read-only; no secrets or headers).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "title": "List Approved MCP Tools", "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }));
    }
    tools
}

pub fn resource_definitions() -> Vec<Value> {
    vec![
        json!({
            "uri": "xcast://snippets",
            "name": "Snippets",
            "description": "Read-only JSON list of local XCast snippets",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "xcast://quicklinks",
            "name": "Quicklinks",
            "description": "Read-only JSON list of local XCast quicklinks",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "xcast://notes",
            "name": "Notes",
            "description": "Read-only JSON summary list of local XCast notes",
            "mimeType": "application/json"
        }),
    ]
}

fn tool_text_result(payload: Value, is_error: bool) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into());
    json!({
        "content": [
            { "type": "text", "text": text }
        ],
        "structuredContent": payload,
        "isError": is_error
    })
}

fn parse_query_and_limit(args: &Value) -> Result<(String, usize)> {
    let query = match args.get("query") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            ensure!(
                trimmed.len() <= MAX_QUERY_BYTES && !trimmed.chars().any(char::is_control),
                "query must be at most {MAX_QUERY_BYTES} bytes without control characters"
            );
            trimmed.to_owned()
        }
        Some(_) => bail!("query must be a string"),
    };
    let limit = match args.get("limit") {
        None | Some(Value::Null) => DEFAULT_SEARCH_LIMIT,
        Some(v) => {
            let n = v.as_u64().context("limit must be a positive integer")?;
            ensure!(n >= 1, "limit must be at least 1");
            (n as usize).min(MAX_SEARCH_LIMIT)
        }
    };
    Ok((query, limit))
}

fn parse_required_string<'a>(
    args: &'a Value,
    key: &str,
    max_bytes: usize,
    allow_newlines: bool,
) -> Result<&'a str> {
    let raw = args
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("Missing required string argument '{key}'"))?;
    ensure!(!raw.trim().is_empty(), "Argument '{key}' must not be empty");
    ensure!(
        raw.len() <= max_bytes,
        "Argument '{key}' exceeds {max_bytes} bytes limit"
    );
    let bad_ctrl = raw.chars().any(|c| {
        if allow_newlines {
            c.is_control() && !matches!(c, '\n' | '\r' | '\t')
        } else {
            c.is_control()
        }
    });
    ensure!(!bad_ctrl, "Argument '{key}' contains forbidden control characters");
    Ok(raw)
}

fn validate_quicklink_target(target: &str) -> Result<()> {
    let trimmed = target.trim();
    ensure!(
        !trimmed.is_empty()
            && trimmed.len() <= MAX_QUICKLINK_TARGET_BYTES
            && !trimmed.chars().any(char::is_control),
        "Invalid quicklink target"
    );
    let lower = trimmed.to_ascii_lowercase();
    for blocked in ["javascript:", "vbscript:", "data:"] {
        ensure!(
            !lower.starts_with(blocked),
            "Unsupported quicklink scheme '{blocked}'"
        );
    }
    Ok(())
}

fn handle_tools_call(
    id: Value,
    params: &Value,
    config: &McpServerConfig,
    client: &McpClientTokenRecord,
    provider: &dyn McpHostProvider,
    confirm_mutation: Option<&(dyn Fn(&McpMutationRequest) -> bool + Send + Sync)>,
) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return jsonrpc_error(id, -32602, "Invalid params: missing tool name");
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return jsonrpc_error(id, -32602, "Invalid params: arguments must be a JSON object");
    }

    match name {
        "snippets_search" => {
            let (query, limit) = match parse_query_and_limit(&args) {
                Ok(v) => v,
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            match provider.search_snippets(&query, limit) {
                Ok(items) => jsonrpc_result(id, tool_text_result(json!({ "snippets": items }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "quicklinks_search" => {
            let (query, limit) = match parse_query_and_limit(&args) {
                Ok(v) => v,
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            match provider.search_quicklinks(&query, limit) {
                Ok(items) => {
                    jsonrpc_result(id, tool_text_result(json!({ "quicklinks": items }), false))
                }
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "notes_search" => {
            let (query, limit) = match parse_query_and_limit(&args) {
                Ok(v) => v,
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            match provider.search_notes(&query, limit) {
                Ok(items) => jsonrpc_result(id, tool_text_result(json!({ "notes": items }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "notes_read" => {
            let note_id = match parse_required_string(&args, "id", 256, false) {
                Ok(v) => v.trim(),
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            match provider.read_note(note_id) {
                Ok(Some(note)) => jsonrpc_result(id, tool_text_result(json!({ "note": note }), false)),
                Ok(None) => jsonrpc_result(
                    id,
                    tool_text_result(json!({ "error": format!("Note not found: {note_id}") }), true),
                ),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "calculator_eval" => {
            let expr = match parse_required_string(&args, "expression", 512, false) {
                Ok(v) => v.trim(),
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            match crate::calculator_entry(expr) {
                Some(entry) => jsonrpc_result(
                    id,
                    tool_text_result(
                        json!({
                            "expression": expr,
                            "result": entry.target,
                            "formatted": entry.title,
                        }),
                        false,
                    ),
                ),
                None => jsonrpc_result(
                    id,
                    tool_text_result(
                        json!({ "error": "Unsupported or invalid offline calculator expression" }),
                        true,
                    ),
                ),
            }
        }
        "apps_list" => {
            let (query, limit) = match parse_query_and_limit(&args) {
                Ok(v) => v,
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            match provider.list_apps(&query, limit) {
                Ok(items) => jsonrpc_result(id, tool_text_result(json!({ "apps": items }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "calendar_upcoming" => {
            if !config.share_calendar {
                return jsonrpc_error(id, -32002, "Calendar sharing is disabled in XCast MCP settings");
            }
            let days = args
                .get("days")
                .and_then(Value::as_u64)
                .unwrap_or(2)
                .clamp(1, 14) as u32;
            match provider.upcoming_calendar(days) {
                Ok(events) => jsonrpc_result(id, tool_text_result(json!({ "events": events }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "browser_tabs" => {
            if !config.share_browser_tabs {
                return jsonrpc_error(id, -32002, "Browser tabs sharing is disabled in XCast MCP settings");
            }
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, MAX_SEARCH_LIMIT as u64) as usize;
            match provider.list_browser_tabs(limit) {
                Ok(tabs) => jsonrpc_result(id, tool_text_result(json!({ "tabs": tabs }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "ai_commands_list" => {
            if !config.share_ai_commands {
                return jsonrpc_error(id, -32002, "AI commands sharing is disabled in XCast MCP settings");
            }
            match provider.list_ai_commands() {
                Ok(commands) => jsonrpc_result(id, tool_text_result(json!({ "commands": commands }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "approved_mcp_tools_list" => {
            if !config.share_approved_mcp_tools {
                return jsonrpc_error(id, -32002, "Approved MCP tools sharing is disabled in XCast MCP settings");
            }
            match provider.list_approved_mcp_tools() {
                Ok(tools) => jsonrpc_result(id, tool_text_result(json!({ "tools": tools }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "notes_create" | "quicklinks_create" | "snippets_create" => {
            handle_mutating_tool_call(id, name, &args, config, client, provider, confirm_mutation)
        }
        _ => jsonrpc_error(id, -32602, format!("Unknown or disallowed MCP tool: {name}")),
    }
}

fn handle_mutating_tool_call(
    id: Value,
    name: &str,
    args: &Value,
    config: &McpServerConfig,
    client: &McpClientTokenRecord,
    provider: &dyn McpHostProvider,
    confirm_mutation: Option<&(dyn Fn(&McpMutationRequest) -> bool + Send + Sync)>,
) -> Value {
    if !config.allow_mutations {
        return jsonrpc_error(
            id,
            -32001,
            "Mutating MCP tools are disabled in XCast settings (read-only mode)",
        );
    }
    let Some(confirm_cb) = confirm_mutation else {
        return jsonrpc_error(
            id,
            -32002,
            "Host confirmation handler is unavailable; mutating tool denied (fail-closed)",
        );
    };

    match name {
        "notes_create" => {
            let title = match parse_required_string(args, "title", MAX_TITLE_CHARS * 4, false) {
                Ok(v) if v.trim().chars().count() <= MAX_TITLE_CHARS => v.trim(),
                Ok(_) => return jsonrpc_error(id, -32602, "Note title exceeds 256 characters"),
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            let body = match args.get("body").and_then(Value::as_str) {
                Some(b)
                    if b.len() <= MAX_NOTE_CREATE_BYTES
                        && !b.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) =>
                {
                    b
                }
                Some(_) => {
                    return jsonrpc_error(
                        id,
                        -32602,
                        "Note body exceeds limit or contains forbidden control characters",
                    )
                }
                None => return jsonrpc_error(id, -32602, "Missing required string argument 'body'"),
            };
            let req = McpMutationRequest {
                client_id: client.id.clone(),
                client_label: client.label.clone(),
                tool_name: name.to_owned(),
                summary: format!("Create local note \"{title}\""),
                arguments: json!({ "title": title, "body": body }),
            };
            if !confirm_cb(&req) {
                return jsonrpc_error(
                    id,
                    -32003,
                    "Mutation denied by XCast host confirmation",
                );
            }
            match provider.create_note(title, body) {
                Ok(note) => jsonrpc_result(id, tool_text_result(json!({ "note": note }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "quicklinks_create" => {
            let title = match parse_required_string(args, "title", MAX_TITLE_CHARS * 4, false) {
                Ok(v) if v.trim().chars().count() <= MAX_TITLE_CHARS => v.trim(),
                Ok(_) => return jsonrpc_error(id, -32602, "Quicklink title exceeds 256 characters"),
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            let target = match parse_required_string(args, "target", MAX_QUICKLINK_TARGET_BYTES, false) {
                Ok(v) => v.trim(),
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            if let Err(e) = validate_quicklink_target(target) {
                return jsonrpc_error(id, -32602, e.to_string());
            }
            let subtitle = match args.get("subtitle") {
                None | Some(Value::Null) => None,
                Some(Value::String(s))
                    if s.chars().count() <= 256 && !s.chars().any(char::is_control) =>
                {
                    Some(s.trim())
                }
                Some(_) => {
                    return jsonrpc_error(
                        id,
                        -32602,
                        "Quicklink subtitle must be at most 256 non-control characters",
                    )
                }
            };
            let req = McpMutationRequest {
                client_id: client.id.clone(),
                client_label: client.label.clone(),
                tool_name: name.to_owned(),
                summary: format!("Create local quicklink \"{title}\" -> {target}"),
                arguments: json!({ "title": title, "target": target, "subtitle": subtitle }),
            };
            if !confirm_cb(&req) {
                return jsonrpc_error(
                    id,
                    -32003,
                    "Mutation denied by XCast host confirmation",
                );
            }
            match provider.create_quicklink(title, target, subtitle) {
                Ok(link) => jsonrpc_result(id, tool_text_result(json!({ "quicklink": link }), false)),
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        "snippets_create" => {
            let title = match parse_required_string(args, "title", MAX_TITLE_CHARS * 4, false) {
                Ok(v) if v.trim().chars().count() <= MAX_TITLE_CHARS => v.trim(),
                Ok(_) => return jsonrpc_error(id, -32602, "Snippet title exceeds 256 characters"),
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            let content = match parse_required_string(args, "content", MAX_SNIPPET_CREATE_BYTES, true) {
                Ok(v) => v,
                Err(e) => return jsonrpc_error(id, -32602, e.to_string()),
            };
            let keyword = match args.get("keyword") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => {
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        None
                    } else if let Err(e) = crate::text_expansion::validate_keyword(trimmed, content) {
                        return jsonrpc_error(id, -32602, e.to_string());
                    } else {
                        Some(trimmed)
                    }
                }
                Some(_) => return jsonrpc_error(id, -32602, "Snippet keyword must be a string"),
            };
            let req = McpMutationRequest {
                client_id: client.id.clone(),
                client_label: client.label.clone(),
                tool_name: name.to_owned(),
                summary: format!("Create local snippet \"{title}\""),
                arguments: json!({ "title": title, "content": content, "keyword": keyword }),
            };
            if !confirm_cb(&req) {
                return jsonrpc_error(
                    id,
                    -32003,
                    "Mutation denied by XCast host confirmation",
                );
            }
            match provider.create_snippet(title, content, keyword) {
                Ok(snippet) => {
                    jsonrpc_result(id, tool_text_result(json!({ "snippet": snippet }), false))
                }
                Err(e) => jsonrpc_result(id, tool_text_result(json!({ "error": e.to_string() }), true)),
            }
        }
        _ => jsonrpc_error(id, -32602, format!("Unknown mutating tool: {name}")),
    }
}

fn handle_resources_read(id: Value, params: &Value, provider: &dyn McpHostProvider) -> Value {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return jsonrpc_error(id, -32602, "Invalid params: missing resource uri");
    };
    let result = match uri {
        "xcast://snippets" => provider
            .search_snippets("", MAX_SEARCH_LIMIT)
            .map(|items| json!({ "snippets": items })),
        "xcast://quicklinks" => provider
            .search_quicklinks("", MAX_SEARCH_LIMIT)
            .map(|items| json!({ "quicklinks": items })),
        "xcast://notes" => provider
            .search_notes("", MAX_SEARCH_LIMIT)
            .map(|items| json!({ "notes": items })),
        _ => {
            return jsonrpc_error(
                id,
                -32602,
                format!("Unsupported or disallowed MCP resource URI: {uri}"),
            );
        }
    };

    match result {
        Ok(payload) => {
            let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into());
            jsonrpc_result(
                id,
                json!({
                    "contents": [
                        {
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": text
                        }
                    ]
                }),
            )
        }
        Err(e) => jsonrpc_error(id, -32603, format!("Failed to read resource {uri}: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Unit & Integration Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct MemoryHostProvider {
        snippets: Mutex<Vec<McpSnippetItem>>,
        quicklinks: Mutex<Vec<McpQuicklinkItem>>,
        notes: Mutex<Vec<McpNoteDetail>>,
        apps: Mutex<Vec<McpAppItem>>,
    }

    impl MemoryHostProvider {
        fn seeded() -> Self {
            Self {
                snippets: Mutex::new(vec![McpSnippetItem {
                    id: "snip-1".into(),
                    title: "Email Signoff".into(),
                    keyword: ";sign".into(),
                    content: "Best regards, XCast".into(),
                }]),
                quicklinks: Mutex::new(vec![McpQuicklinkItem {
                    id: "ql-1".into(),
                    title: "Rust Docs".into(),
                    subtitle: "Stdlib reference".into(),
                    target: "https://doc.rust-lang.org/std/".into(),
                }]),
                notes: Mutex::new(vec![McpNoteDetail {
                    id: "note-1".into(),
                    title: "Release Checklist".into(),
                    subtitle: "Ship Wave 2".into(),
                    body: "# Release\n- Run cargo test\n- Verify MCP boundaries".into(),
                    pinned: true,
                    updated_at: 1_700_000_000,
                }]),
                apps: Mutex::new(vec![McpAppItem {
                    id: "app-1".into(),
                    title: "Safari".into(),
                    subtitle: "Web Browser".into(),
                    target: "/Applications/Safari.app".into(),
                }]),
            }
        }
    }

    impl McpHostProvider for MemoryHostProvider {
        fn search_snippets(&self, query: &str, limit: usize) -> Result<Vec<McpSnippetItem>> {
            let q = query.to_lowercase();
            Ok(self
                .snippets
                .lock()
                .unwrap()
                .iter()
                .filter(|s| text_matches_query(&q, &[&s.title, &s.keyword, &s.content]))
                .take(limit)
                .cloned()
                .collect())
        }

        fn search_quicklinks(&self, query: &str, limit: usize) -> Result<Vec<McpQuicklinkItem>> {
            let q = query.to_lowercase();
            Ok(self
                .quicklinks
                .lock()
                .unwrap()
                .iter()
                .filter(|l| text_matches_query(&q, &[&l.title, &l.subtitle, &l.target]))
                .take(limit)
                .cloned()
                .collect())
        }

        fn search_notes(&self, query: &str, limit: usize) -> Result<Vec<McpNoteSummary>> {
            let q = query.to_lowercase();
            Ok(self
                .notes
                .lock()
                .unwrap()
                .iter()
                .filter(|n| text_matches_query(&q, &[&n.title, &n.subtitle, &n.body]))
                .take(limit)
                .map(|n| McpNoteSummary {
                    id: n.id.clone(),
                    title: n.title.clone(),
                    subtitle: n.subtitle.clone(),
                    excerpt: n.body.chars().take(120).collect(),
                    pinned: n.pinned,
                    updated_at: n.updated_at,
                })
                .collect())
        }

        fn read_note(&self, id: &str) -> Result<Option<McpNoteDetail>> {
            Ok(self
                .notes
                .lock()
                .unwrap()
                .iter()
                .find(|n| n.id == id)
                .cloned())
        }

        fn list_apps(&self, query: &str, limit: usize) -> Result<Vec<McpAppItem>> {
            let q = query.to_lowercase();
            Ok(self
                .apps
                .lock()
                .unwrap()
                .iter()
                .filter(|a| text_matches_query(&q, &[&a.title, &a.subtitle, &a.target]))
                .take(limit)
                .cloned()
                .collect())
        }

        fn create_note(&self, title: &str, body: &str) -> Result<McpNoteDetail> {
            let mut guard = self.notes.lock().unwrap();
            let item = McpNoteDetail {
                id: format!("note-{}", guard.len() + 1),
                title: title.to_owned(),
                subtitle: String::new(),
                body: body.to_owned(),
                pinned: false,
                updated_at: unix_now(),
            };
            guard.push(item.clone());
            Ok(item)
        }

        fn create_quicklink(
            &self,
            title: &str,
            target: &str,
            subtitle: Option<&str>,
        ) -> Result<McpQuicklinkItem> {
            let mut guard = self.quicklinks.lock().unwrap();
            let item = McpQuicklinkItem {
                id: format!("ql-{}", guard.len() + 1),
                title: title.to_owned(),
                subtitle: subtitle.unwrap_or("").to_owned(),
                target: target.to_owned(),
            };
            guard.push(item.clone());
            Ok(item)
        }

        fn create_snippet(
            &self,
            title: &str,
            content: &str,
            keyword: Option<&str>,
        ) -> Result<McpSnippetItem> {
            let mut guard = self.snippets.lock().unwrap();
            let item = McpSnippetItem {
                id: format!("snip-{}", guard.len() + 1),
                title: title.to_owned(),
                keyword: keyword.unwrap_or("").to_owned(),
                content: content.to_owned(),
            };
            guard.push(item.clone());
            Ok(item)
        }
    }

    struct RawHttpResponse {
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    }

    fn send_raw_http(addr: SocketAddr, raw_request: &[u8]) -> RawHttpResponse {
        let mut stream = TcpStream::connect(addr).expect("connect local MCP server");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(raw_request).unwrap();
        stream.flush().unwrap();
        let mut resp_bytes = Vec::new();
        stream.read_to_end(&mut resp_bytes).unwrap();
        let resp_str = String::from_utf8(resp_bytes).expect("UTF-8 HTTP response");
        let (head, body) = resp_str.split_once("\r\n\r\n").expect("HTTP head/body");
        let mut lines = head.lines();
        let status_line = lines.next().expect("status line");
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .expect("status code")
            .parse()
            .expect("u16 status");
        let headers = lines
            .filter_map(|line| {
                let (k, v) = line.split_once(':')?;
                Some((k.trim().to_ascii_lowercase(), v.trim().to_owned()))
            })
            .collect();
        RawHttpResponse {
            status,
            headers,
            body: body.to_owned(),
        }
    }

    fn post_mcp(
        addr: SocketAddr,
        host_header: Option<&str>,
        origin_header: Option<&str>,
        bearer_token: Option<&str>,
        payload: &Value,
    ) -> RawHttpResponse {
        let body = payload.to_string();
        let mut req = String::from("POST /mcp HTTP/1.1\r\n");
        if let Some(h) = host_header {
            req.push_str(&format!("Host: {h}\r\n"));
        }
        if let Some(o) = origin_header {
            req.push_str(&format!("Origin: {o}\r\n"));
        }
        if let Some(tok) = bearer_token {
            req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
        }
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        ));
        send_raw_http(addr, req.as_bytes())
    }

    #[test]
    fn config_is_off_by_default_persists_0600_hashes_only_and_rejects_non_loopback() {
        let defaults = McpServerConfig::default();
        assert!(!defaults.enabled);
        assert_eq!(defaults.port, 8268);
        assert!(!defaults.allow_mutations);
        assert!(defaults.clients.is_empty());

        // Starting with default (enabled = false) must fail closed.
        let provider: Arc<dyn McpHostProvider> = Arc::new(MemoryHostProvider::seeded());
        assert!(McpServer::start(defaults.clone(), Arc::clone(&provider), None).is_err());

        // Non-loopback bind attempts must always be rejected.
        for bad_host in ["0.0.0.0", "192.168.1.50", "::", "::1", "example.com", "localhost"] {
            assert!(
                parse_loopback_bind_addr(bad_host, 8268).is_err(),
                "expected {bad_host} to be rejected"
            );
            let mut cfg = defaults.clone();
            cfg.enabled = true;
            cfg.port = 0;
            assert!(
                McpServer::start_on_host(bad_host, cfg, Arc::clone(&provider), None).is_err(),
                "start_on_host({bad_host}) must fail"
            );
        }
        assert!(parse_loopback_bind_addr("127.0.0.1", 8268).is_ok());

        // Persist config atomically with 0o600 and verify plaintext token is never stored.
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("mcp-server.json");
        let mut cfg = McpServerConfig::default();
        let issued = cfg.create_client_token("Claude Code").unwrap();
        assert!(issued.plaintext_token.starts_with("xcast_mcp_"));
        assert_eq!(issued.plaintext_token.len(), "xcast_mcp_".len() + 64);
        assert_eq!(
            issued.record.token_sha256,
            hash_bearer_token_hex(&issued.plaintext_token)
        );
        assert!(cfg.authenticate_bearer(&issued.plaintext_token).is_some());
        assert!(cfg.authenticate_bearer("xcast_mcp_wrong").is_none());

        save_config_at(&cfg_path, &cfg).unwrap();
        let raw_on_disk = fs::read_to_string(&cfg_path).unwrap();
        assert!(
            !raw_on_disk.contains(&issued.plaintext_token),
            "plaintext bearer token must NEVER be written to disk"
        );
        assert!(raw_on_disk.contains(&issued.record.token_sha256));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);

            // Symlinks must be rejected on load and save.
            let link_path = dir.path().join("symlink-mcp.json");
            std::os::unix::fs::symlink(&cfg_path, &link_path).unwrap();
            assert!(load_config_at(&link_path).is_err());
            assert!(save_config_at(&link_path, &cfg).is_err());
        }

        let reloaded = load_config_at(&cfg_path).unwrap();
        assert_eq!(reloaded, cfg);
        assert!(reloaded.authenticate_bearer(&issued.plaintext_token).is_some());

        // Constant-time equality sanity checks.
        assert!(constant_time_eq(b"same-bytes", b"same-bytes"));
        assert!(!constant_time_eq(b"same-bytes", b"same-bytez"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn http_security_boundaries_enforce_host_origin_auth_revocation_and_limits() {
        let mut cfg = McpServerConfig {
            enabled: true,
            port: 0,
            allow_mutations: false,
            clients: Vec::new(),
            ..McpServerConfig::default()
        };
        let client_a = cfg.create_client_token("Client A").unwrap();
        let client_b = cfg.create_client_token("Client B").unwrap();
        assert_ne!(client_a.plaintext_token, client_b.plaintext_token);

        let provider: Arc<dyn McpHostProvider> = Arc::new(MemoryHostProvider::seeded());
        let mut handle = McpServer::start(cfg, provider, None).unwrap();
        let addr = handle.addr();
        let valid_host = format!("127.0.0.1:{}", addr.port());
        let localhost_host = format!("localhost:{}", addr.port());
        let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});

        // 1. Missing bearer token -> 401
        let r = post_mcp(addr, Some(&valid_host), None, None, &ping);
        assert_eq!(r.status, 401);
        assert!(r.headers.iter().any(|(k, _)| k == "www-authenticate"));
        assert!(!r.headers.iter().any(|(k, _)| k.starts_with("access-control-")));

        // 2. Bad bearer token -> 401
        let r = post_mcp(addr, Some(&valid_host), None, Some("xcast_mcp_badtoken"), &ping);
        assert_eq!(r.status, 401);

        // 3. Wrong Host header (DNS rebinding attempts) -> 403
        for bad_host in [
            "evil.example:8268",
            "127.0.0.1.evil.example:8268",
            "127.0.0.1:1",
            "localhost",
            "[::1]:8268",
        ] {
            let r = post_mcp(
                addr,
                Some(bad_host),
                None,
                Some(&client_a.plaintext_token),
                &ping,
            );
            assert_eq!(r.status, 403, "Host={bad_host} must be rejected with 403");
        }
        // Missing Host header -> 403
        let r = post_mcp(addr, None, None, Some(&client_a.plaintext_token), &ping);
        assert_eq!(r.status, 403);

        // Duplicate Host header -> 403
        let dup_host_req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {valid_host}\r\nHost: evil.com:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}",
            addr.port(),
            client_a.plaintext_token
        );
        assert_eq!(send_raw_http(addr, dup_host_req.as_bytes()).status, 403);

        // 4. Present Origin header (even localhost / null) -> 403
        for origin in [
            "https://evil.example",
            "null",
            "",
            &format!("http://127.0.0.1:{}", addr.port()),
            &format!("http://localhost:{}", addr.port()),
        ] {
            let r = post_mcp(
                addr,
                Some(&valid_host),
                Some(origin),
                Some(&client_a.plaintext_token),
                &ping,
            );
            assert_eq!(r.status, 403, "Origin='{origin}' must be rejected with 403");
            assert!(!r.headers.iter().any(|(k, _)| k.starts_with("access-control-")));
        }

        // 5. Valid Host (`localhost:<port>` and `127.0.0.1:<port>`) + active token -> 200
        let r = post_mcp(
            addr,
            Some(&localhost_host),
            None,
            Some(&client_a.plaintext_token),
            &ping,
        );
        assert_eq!(r.status, 200);

        // 6. Revoking Client A immediately causes 401 while Client B still succeeds!
        assert!(handle.revoke_client_token(&client_a.record.id));
        let r = post_mcp(
            addr,
            Some(&valid_host),
            None,
            Some(&client_a.plaintext_token),
            &ping,
        );
        assert_eq!(r.status, 401);
        let r = post_mcp(
            addr,
            Some(&valid_host),
            None,
            Some(&client_b.plaintext_token),
            &ping,
        );
        assert_eq!(r.status, 200);

        // 7. Method / path / Content-Type / body size / header size / smuggling limits
        let get_req = format!("GET /mcp HTTP/1.1\r\nHost: {valid_host}\r\n\r\n");
        assert_eq!(send_raw_http(addr, get_req.as_bytes()).status, 405);

        let wrong_path = format!(
            "POST /other HTTP/1.1\r\nHost: {valid_host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}",
            client_b.plaintext_token
        );
        assert_eq!(send_raw_http(addr, wrong_path.as_bytes()).status, 404);

        let text_plain = format!(
            "POST /mcp HTTP/1.1\r\nHost: {valid_host}\r\nAuthorization: Bearer {}\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\n{{}}",
            client_b.plaintext_token
        );
        assert_eq!(send_raw_http(addr, text_plain.as_bytes()).status, 415);

        let oversized_body = format!(
            "POST /mcp HTTP/1.1\r\nHost: {valid_host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            client_b.plaintext_token,
            MAX_HTTP_BODY_BYTES + 1
        );
        assert_eq!(send_raw_http(addr, oversized_body.as_bytes()).status, 413);

        let oversized_headers = format!(
            "POST /mcp HTTP/1.1\r\nHost: {valid_host}\r\nX-Pad: {}\r\n\r\n",
            "a".repeat(MAX_HTTP_HEADER_BYTES + 64)
        );
        assert_eq!(send_raw_http(addr, oversized_headers.as_bytes()).status, 431);

        // Simultaneous Transfer-Encoding + Content-Length -> 400 (anti-smuggling)
        let smuggle = format!(
            "POST /mcp HTTP/1.1\r\nHost: {valid_host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nContent-Length: 5\r\n\r\n0\r\n\r\n",
            client_b.plaintext_token
        );
        assert_eq!(send_raw_http(addr, smuggle.as_bytes()).status, 400);

        handle.stop();
    }

    #[test]
    fn mcp_happy_paths_read_only_tools_resources_annotations_and_hard_exclusions() {
        let mut cfg = McpServerConfig {
            enabled: true,
            port: 0,
            allow_mutations: false,
            clients: Vec::new(),
            ..McpServerConfig::default()
        };
        let issued = cfg.create_client_token("Cursor").unwrap();
        let provider: Arc<dyn McpHostProvider> = Arc::new(MemoryHostProvider::seeded());
        let mut handle = McpServer::start(cfg, provider, None).unwrap();
        let addr = handle.addr();
        let host = format!("127.0.0.1:{}", addr.port());
        let tok = issued.plaintext_token.as_str();

        // initialize
        let init_resp = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": { "name": "test-client", "version": "1.0" }
                }
            }),
        );
        assert_eq!(init_resp.status, 200);
        let init_json: Value = serde_json::from_str(&init_resp.body).unwrap();
        assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init_json["result"]["serverInfo"]["name"], "XCast");

        // notifications/initialized -> 202 Accepted (empty body)
        let notif_resp = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}),
        );
        assert_eq!(notif_resp.status, 202);
        assert!(notif_resp.body.is_empty());

        // tools/list -> strictly the 6 read-only tools with accurate annotations; NO mutations, NO secrets/shell/clipboard
        let tools_resp = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
        );
        assert_eq!(tools_resp.status, 200);
        let tools_json: Value = serde_json::from_str(&tools_resp.body).unwrap();
        let tools = tools_json["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, READ_ONLY_TOOL_NAMES);
        for tool in tools {
            assert_eq!(tool["annotations"]["readOnlyHint"], json!(true));
            assert_eq!(tool["annotations"]["destructiveHint"], json!(false));
            assert_eq!(tool["annotations"]["idempotentHint"], json!(true));
            assert_eq!(tool["annotations"]["openWorldHint"], json!(false));
        }

        // tools/call for all 6 read-only tools
        let call = |id: u64, name: &str, arguments: Value| -> Value {
            let r = post_mcp(
                addr,
                Some(&host),
                None,
                Some(tok),
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "method": "tools/call",
                    "params": { "name": name, "arguments": arguments }
                }),
            );
            assert_eq!(r.status, 200);
            serde_json::from_str(&r.body).unwrap()
        };

        let snips = call(10, "snippets_search", json!({"query": "signoff"}));
        assert_eq!(snips["result"]["isError"], json!(false));
        assert_eq!(snips["result"]["structuredContent"]["snippets"][0]["keyword"], ";sign");

        let links = call(11, "quicklinks_search", json!({"query": "rust"}));
        assert_eq!(links["result"]["structuredContent"]["quicklinks"][0]["title"], "Rust Docs");

        let notes = call(12, "notes_search", json!({"query": "Release"}));
        assert_eq!(notes["result"]["structuredContent"]["notes"][0]["id"], "note-1");

        let note = call(13, "notes_read", json!({"id": "note-1"}));
        assert!(note["result"]["structuredContent"]["note"]["body"]
            .as_str()
            .unwrap()
            .contains("Verify MCP boundaries"));

        let calc = call(14, "calculator_eval", json!({"expression": "2 + 3 * 4"}));
        assert_eq!(calc["result"]["isError"], json!(false));
        assert_eq!(calc["result"]["structuredContent"]["result"], "14");

        let apps = call(15, "apps_list", json!({"query": "safari"}));
        assert_eq!(apps["result"]["structuredContent"]["apps"][0]["title"], "Safari");

        // Default denial of mutating tools
        for (idx, mut_tool) in MUTATING_TOOL_NAMES.iter().enumerate() {
            let resp = call(20 + idx as u64, mut_tool, json!({"title": "x", "body": "y", "target": "https://example.com", "content": "z"}));
            assert_eq!(resp["error"]["code"], json!(-32001), "{mut_tool} must be denied by default");
        }

        // Disallowed tools (shell, keychain, clipboard, fs) must never exist
        for forbidden in ["shell_exec", "clipboard_read", "keychain_get", "fs_read"] {
            let resp = call(30, forbidden, json!({}));
            assert_eq!(resp["error"]["code"], json!(-32602));
        }

        // resources/list & resources/read
        let res_list = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({"jsonrpc": "2.0", "id": 40, "method": "resources/list", "params": {}}),
        );
        assert_eq!(res_list.status, 200);
        let res_list_json: Value = serde_json::from_str(&res_list.body).unwrap();
        let uris: Vec<&str> = res_list_json["result"]["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["uri"].as_str().unwrap())
            .collect();
        assert_eq!(uris, READ_ONLY_RESOURCE_URIS);

        for (i, uri) in READ_ONLY_RESOURCE_URIS.iter().enumerate() {
            let r = post_mcp(
                addr,
                Some(&host),
                None,
                Some(tok),
                &json!({"jsonrpc": "2.0", "id": 50 + i, "method": "resources/read", "params": {"uri": uri}}),
            );
            assert_eq!(r.status, 200);
            let body: Value = serde_json::from_str(&r.body).unwrap();
            assert_eq!(body["result"]["contents"][0]["uri"], *uri);
            assert_eq!(body["result"]["contents"][0]["mimeType"], "application/json");
            assert!(!body["result"]["contents"][0]["text"].as_str().unwrap().is_empty());
        }

        // Forbidden resource URIs must fail closed
        for bad_uri in ["file:///etc/passwd", "xcast://clipboard", "xcast://keychain", "xcast://oauth"] {
            let r = post_mcp(
                addr,
                Some(&host),
                None,
                Some(tok),
                &json!({"jsonrpc": "2.0", "id": 60, "method": "resources/read", "params": {"uri": bad_uri}}),
            );
            let body: Value = serde_json::from_str(&r.body).unwrap();
            assert_eq!(body["error"]["code"], json!(-32602), "{bad_uri} must be rejected");
        }

        handle.stop();
    }

    #[test]
    fn mutating_tools_fail_closed_without_callback_and_enforce_host_confirmation() {
        let provider = Arc::new(MemoryHostProvider::seeded());

        // Case 1: allow_mutations == true, but callback is None -> MUST fail closed!
        {
            let mut cfg = McpServerConfig {
                enabled: true,
                port: 0,
                allow_mutations: true,
                clients: Vec::new(),
                ..McpServerConfig::default()
            };
            let issued = cfg.create_client_token("NoCallbackClient").unwrap();
            let mut handle = McpServer::start(
                cfg,
                Arc::clone(&provider) as Arc<dyn McpHostProvider>,
                None,
            )
            .unwrap();
            let addr = handle.addr();
            let host = format!("127.0.0.1:{}", addr.port());

            // tools/list must NOT advertise mutating tools when callback is absent.
            let list = post_mcp(
                addr,
                Some(&host),
                None,
                Some(&issued.plaintext_token),
                &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
            );
            let list_json: Value = serde_json::from_str(&list.body).unwrap();
            let names: Vec<&str> = list_json["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap())
                .collect();
            assert_eq!(names, READ_ONLY_TOOL_NAMES);

            // Direct tools/call must fail closed (-32002).
            let call = post_mcp(
                addr,
                Some(&host),
                None,
                Some(&issued.plaintext_token),
                &json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/call",
                    "params": { "name": "notes_create", "arguments": { "title": "Sneak", "body": "Nope" } }
                }),
            );
            let call_json: Value = serde_json::from_str(&call.body).unwrap();
            assert_eq!(call_json["error"]["code"], json!(-32002));
            assert_eq!(provider.notes.lock().unwrap().len(), 1);
            handle.stop();
        }

        // Case 2: allow_mutations == true AND host callback installed -> toggle approve/deny!
        let approve_flag = Arc::new(AtomicBool::new(false));
        let seen_requests: Arc<Mutex<Vec<McpMutationRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let cb_flag = Arc::clone(&approve_flag);
        let cb_seen = Arc::clone(&seen_requests);
        let confirm_cb: MutationConfirmCallback = Arc::new(move |req: &McpMutationRequest| {
            cb_seen.lock().unwrap().push(req.clone());
            cb_flag.load(Ordering::SeqCst)
        });

        let mut cfg = McpServerConfig {
            enabled: true,
            port: 0,
            allow_mutations: true,
            clients: Vec::new(),
            ..McpServerConfig::default()
        };
        let issued = cfg.create_client_token("Claude Code").unwrap();
        let mut handle = McpServer::start(
            cfg,
            Arc::clone(&provider) as Arc<dyn McpHostProvider>,
            Some(confirm_cb),
        )
        .unwrap();
        let addr = handle.addr();
        let host = format!("127.0.0.1:{}", addr.port());
        let tok = issued.plaintext_token.as_str();

        // tools/list now exposes the 3 mutating tools with readOnlyHint: false.
        let list = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        );
        let list_json: Value = serde_json::from_str(&list.body).unwrap();
        let tools = list_json["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), READ_ONLY_TOOL_NAMES.len() + MUTATING_TOOL_NAMES.len());
        let notes_create = tools.iter().find(|t| t["name"] == "notes_create").unwrap();
        assert_eq!(notes_create["annotations"]["readOnlyHint"], json!(false));
        assert_eq!(notes_create["annotations"]["destructiveHint"], json!(false));
        assert_eq!(notes_create["annotations"]["idempotentHint"], json!(false));
        assert_eq!(notes_create["annotations"]["openWorldHint"], json!(false));

        // Denied by host confirmation callback -> -32003, no mutation performed!
        approve_flag.store(false, Ordering::SeqCst);
        let denied = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "notes_create", "arguments": { "title": "Denied Note", "body": "Body" } }
            }),
        );
        let denied_json: Value = serde_json::from_str(&denied.body).unwrap();
        assert_eq!(denied_json["error"]["code"], json!(-32003));
        assert_eq!(provider.notes.lock().unwrap().len(), 1);
        assert_eq!(seen_requests.lock().unwrap().len(), 1);
        assert_eq!(seen_requests.lock().unwrap()[0].client_label, "Claude Code");

        // Approved by host confirmation callback -> succeeds for note, quicklink, snippet!
        approve_flag.store(true, Ordering::SeqCst);
        let ok_note = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "notes_create", "arguments": { "title": "Approved Note", "body": "Hello" } }
            }),
        );
        let ok_note_json: Value = serde_json::from_str(&ok_note.body).unwrap();
        assert_eq!(ok_note_json["result"]["isError"], json!(false));
        assert_eq!(ok_note_json["result"]["structuredContent"]["note"]["title"], "Approved Note");
        assert_eq!(provider.notes.lock().unwrap().len(), 2);

        let ok_ql = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "quicklinks_create", "arguments": { "title": "XCast", "target": "https://example.com" } }
            }),
        );
        let ok_ql_json: Value = serde_json::from_str(&ok_ql.body).unwrap();
        assert_eq!(ok_ql_json["result"]["isError"], json!(false));
        assert_eq!(provider.quicklinks.lock().unwrap().len(), 2);

        // Dangerous javascript: quicklink target rejected before confirmation!
        let bad_ql = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "quicklinks_create", "arguments": { "title": "XSS", "target": "javascript:alert(1)" } }
            }),
        );
        let bad_ql_json: Value = serde_json::from_str(&bad_ql.body).unwrap();
        assert_eq!(bad_ql_json["error"]["code"], json!(-32602));

        let ok_snip = post_mcp(
            addr,
            Some(&host),
            None,
            Some(tok),
            &json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": { "name": "snippets_create", "arguments": { "title": "Thanks", "content": "Thank you!", "keyword": ";ty" } }
            }),
        );
        let ok_snip_json: Value = serde_json::from_str(&ok_snip.body).unwrap();
        assert_eq!(ok_snip_json["result"]["isError"], json!(false));
        assert_eq!(provider.snippets.lock().unwrap().len(), 2);

        handle.stop();
    }

    #[test]
    fn sqlite_provider_and_client_config_snippets_work_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("xcast.sqlite");
        let store = crate::Store::open(&db_path).unwrap();
        store
            .upsert_snippet_with_keyword(
                &crate::Entry {
                    id: "snippet:1".into(),
                    kind: crate::EntryKind::Snippet,
                    title: "Greeting".into(),
                    subtitle: String::new(),
                    target: "Hello from XCast".into(),
                },
                ";hi",
            )
            .unwrap();
        store
            .upsert(&crate::Entry {
                id: "quicklink:1".into(),
                kind: crate::EntryKind::Quicklink,
                title: "GitHub".into(),
                subtitle: "Code".into(),
                target: "https://github.com".into(),
            })
            .unwrap();
        let note = store
            .save_note_record(None, "Local Note", "Note body text", Some(true))
            .unwrap();
        store
            .upsert(&crate::Entry {
                id: "app:finder".into(),
                kind: crate::EntryKind::Application,
                title: "Finder".into(),
                subtitle: "System".into(),
                target: "/System/Library/CoreServices/Finder.app".into(),
            })
            .unwrap();
        // Record a clipboard entry to confirm provider never surfaces clipboard items.
        store
            .set_clipboard_settings(&crate::ClipboardSettings {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let clip = crate::ClipboardItem {
            text: Some("super-secret-clipboard-password".into()),
            ..Default::default()
        };
        store.capture_clipboard(&clip, unix_now()).unwrap();

        let provider = SqliteMcpHostProvider::new(db_path);
        assert_eq!(provider.search_snippets("greet", 10).unwrap().len(), 1);
        assert_eq!(provider.search_quicklinks("git", 10).unwrap().len(), 1);
        assert_eq!(provider.search_notes("Local", 10).unwrap().len(), 1);
        assert_eq!(
            provider.read_note(&note.entry.id).unwrap().unwrap().body,
            "Note body text"
        );
        assert_eq!(provider.list_apps("find", 10).unwrap().len(), 1);
        // Searching for clipboard secret across every exposed search returns empty.
        assert!(provider.search_snippets("super-secret", 10).unwrap().is_empty());
        assert!(provider.search_quicklinks("super-secret", 10).unwrap().is_empty());
        assert!(provider.search_notes("super-secret", 10).unwrap().is_empty());
        assert!(provider.list_apps("super-secret", 10).unwrap().is_empty());

        // Ready-to-paste configs for Claude Code, Codex, Cursor, Gemini CLI.
        let tok = generate_bearer_token().unwrap();
        let all = generate_all_client_configs(8268, &tok).unwrap();
        assert_eq!(all.len(), 4);
        assert!(all[0].snippet.contains("http://127.0.0.1:8268/mcp"));
        assert!(all[0].cli_command.as_deref().unwrap().contains("claude mcp add"));
        assert!(all[1].snippet.contains("[mcp_servers.xcast]"));
        assert!(all[2].snippet.contains("\"mcpServers\""));
        assert!(all[3].snippet.contains("\"httpUrl\""));
        // Reject tokens with quotes/newlines to prevent snippet injection.
        assert!(generate_client_config(McpClientTarget::Codex, 8268, "bad\"token").is_err());
        assert!(generate_client_config(McpClientTarget::ClaudeCode, 8268, "bad\ntoken").is_err());
    }

    #[test]
    fn chunked_transfer_encoding_is_supported_and_bounded() {
        let mut cfg = McpServerConfig {
            enabled: true,
            port: 0,
            allow_mutations: false,
            clients: Vec::new(),
            ..McpServerConfig::default()
        };
        let issued = cfg.create_client_token("ChunkedClient").unwrap();
        let provider: Arc<dyn McpHostProvider> = Arc::new(MemoryHostProvider::seeded());
        let mut handle = McpServer::start(cfg, provider, None).unwrap();
        let addr = handle.addr();
        let host = format!("127.0.0.1:{}", addr.port());

        let payload = r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#;
        let part1 = &payload[..15];
        let part2 = &payload[15..];
        let raw_chunked = format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            issued.plaintext_token,
            part1.len(),
            part1,
            part2.len(),
            part2
        );
        let resp = send_raw_http(addr, raw_chunked.as_bytes());
        assert_eq!(resp.status, 200);
        let json_body: Value = serde_json::from_str(&resp.body).unwrap();
        assert_eq!(json_body["id"], 7);

        // Oversized chunked payload -> 413 Payload Too Large.
        let big_chunk = format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n",
            issued.plaintext_token,
            MAX_HTTP_BODY_BYTES + 1
        );
        let resp_big = send_raw_http(addr, big_chunk.as_bytes());
        assert_eq!(resp_big.status, 413);

        handle.stop();
    }

    #[cfg(feature = "ai")]
    #[test]
    fn xcast_mcp_client_interoperates_with_local_mcp_server() {
        use std::collections::BTreeMap;

        let mut cfg = McpServerConfig {
            enabled: true,
            port: 0,
            allow_mutations: false,
            clients: Vec::new(),
            ..McpServerConfig::default()
        };
        let issued = cfg.create_client_token("XCastClient").unwrap();
        let provider: Arc<dyn McpHostProvider> = Arc::new(MemoryHostProvider::seeded());
        let mut handle = McpServer::start(cfg, provider, None).unwrap();

        let client_cfg = crate::mcp::McpServerConfig {
            name: "xcast-local".into(),
            transport: "streamable_http".into(),
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            url: Some(handle.endpoint_url()),
            headers: BTreeMap::from([(
                "Authorization".into(),
                format!("Bearer {}", issued.plaintext_token),
            )]),
            description: None,
            source: None,
        };
        let tools = crate::mcp::list_tools(&client_cfg, Duration::from_secs(5)).unwrap();
        assert_eq!(tools.len(), READ_ONLY_TOOL_NAMES.len());

        let (out, is_err) = crate::mcp::call_tool(
            &client_cfg,
            "calculator_eval",
            json!({"expression": "10 * 4 + 2"}),
            Duration::from_secs(5),
        )
        .unwrap();
        assert!(!is_err);
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["result"], "42");

        handle.stop();
    }

    #[test]
    fn opt_in_sharing_flags_default_off_and_register_endpoint_requires_approval() {
        let mut cfg = McpServerConfig::default();
        assert!(!cfg.share_calendar);
        assert!(!cfg.share_browser_tabs);
        assert!(!cfg.share_ai_commands);
        assert!(!cfg.share_approved_mcp_tools);
        assert!(!cfg.allow_client_registration);

        cfg.enabled = true;
        cfg.port = 0;
        let issued = cfg.create_client_token("Tester").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let provider = Arc::new(SqliteMcpHostProvider::new(dir.path().join("xcast.db")));
        let mut handle = McpServer::start(cfg.clone(), provider.clone(), None).unwrap();
        let host = format!("127.0.0.1:{}", handle.port());

        // Disabled sharing tools must fail closed (-32002).
        let call_body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"calendar_upcoming"}}"#;
        let resp = send_raw_http(
            handle.addr(),
            format!(
                "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{call_body}",
                issued.plaintext_token,
                call_body.len()
            )
            .as_bytes(),
        );
        assert_eq!(resp.status, 200);
        assert!(resp.body.contains("-32002"), "{}", resp.body);

        // Registration disabled by default -> 403
        let reg_body = r#"{"label":"ClaudeCLI"}"#;
        let reg_resp = send_raw_http(
            handle.addr(),
            format!(
                "POST /mcp/register HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reg_body}",
                reg_body.len()
            )
            .as_bytes(),
        );
        assert_eq!(reg_resp.status, 403);
        handle.stop();

        // Enable registration + sharing with deny callback -> 403
        cfg.share_calendar = true;
        cfg.allow_client_registration = true;
        let mut deny_handle = McpServer::start(
            cfg.clone(),
            provider.clone(),
            Some(Arc::new(|_| false)),
        )
        .unwrap();
        let deny_host = format!("127.0.0.1:{}", deny_handle.port());
        let deny_resp = send_raw_http(
            deny_handle.addr(),
            format!(
                "POST /mcp/register HTTP/1.1\r\nHost: {deny_host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reg_body}",
                reg_body.len()
            )
            .as_bytes(),
        );
        assert_eq!(deny_resp.status, 403);
        deny_handle.stop();

        // Approve callback -> 201 with usable Bearer token
        let mut approve_handle = McpServer::start(
            cfg,
            provider,
            Some(Arc::new(|req| req.tool_name == "mcp_client_register")),
        )
        .unwrap();
        let approve_host = format!("127.0.0.1:{}", approve_handle.port());
        let ok_resp = send_raw_http(
            approve_handle.addr(),
            format!(
                "POST /mcp/register HTTP/1.1\r\nHost: {approve_host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reg_body}",
                reg_body.len()
            )
            .as_bytes(),
        );
        assert_eq!(ok_resp.status, 201, "{}", ok_resp.body);
        let reg: Value = serde_json::from_str(&ok_resp.body).unwrap();
        let new_token = reg["token"].as_str().unwrap();
        assert!(approve_handle.config_snapshot().authenticate_bearer(new_token).is_some());
        approve_handle.stop();
    }
}
