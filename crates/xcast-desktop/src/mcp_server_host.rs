//! Desktop host runtime for XCast's local Streamable HTTP MCP server (`127.0.0.1` only).
//!
//! Security boundaries:
//! - Off by default (`McpServerConfig::default().enabled == false`): zero sockets bound
//!   unless the user explicitly enables the local MCP server in Settings.
//! - Exposes strictly the read-only allowlist by default (`snippets_search`,
//!   `quicklinks_search`, `notes_search`, `notes_read`, `calculator_eval`, `apps_list`,
//!   and resources `xcast://snippets`, `xcast://quicklinks`, `xcast://notes`).
//! - Optional mutating tools (`notes_create`, `quicklinks_create`, `snippets_create`)
//!   require BOTH `allow_mutations == true` AND an explicit native macOS host-side
//!   confirmation dialog (`alert.applescript`); fail-closed on deny, error, timeout,
//!   malformed output, or headless/non-macOS environments.
//! - Hard exclusions: Keychain/API keys, OAuth tokens, clipboard history (including
//!   concealed entries), shell/script execution, and raw filesystem access are NEVER exposed.

use anyhow::Result;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime},
};
use xcast_core::mcp_server::{
    load_config_at, mcp_server_config_path, McpAppItem, McpHostProvider, McpMutationRequest,
    McpNoteDetail, McpNoteSummary, McpQuicklinkItem, McpServer, McpServerConfig, McpServerHandle,
    McpSnippetItem, MutationConfirmCallback, SqliteMcpHostProvider,
};

const MUTATION_CONFIRM_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_DIALOG_CLIENT_CHARS: usize = 80;
const MAX_DIALOG_TOOL_CHARS: usize = 64;
const MAX_DIALOG_SUMMARY_CHARS: usize = 200;
const MAX_DIALOG_ARGS_CHARS: usize = 500;

/// Lightweight metadata stamp used to avoid re-reading `mcp-server.json` on every keystroke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileStamp {
    pub exists: bool,
    pub is_symlink: bool,
    pub len: u64,
    pub modified: Option<SystemTime>,
    #[cfg(unix)]
    pub dev: u64,
    #[cfg(unix)]
    pub ino: u64,
}

impl FileStamp {
    pub(crate) fn for_path(path: &Path) -> Self {
        match fs::symlink_metadata(path) {
            Ok(meta) => Self {
                exists: true,
                is_symlink: meta.file_type().is_symlink(),
                len: meta.len(),
                modified: meta.modified().ok(),
                #[cfg(unix)]
                dev: {
                    use std::os::unix::fs::MetadataExt;
                    meta.dev()
                },
                #[cfg(unix)]
                ino: {
                    use std::os::unix::fs::MetadataExt;
                    meta.ino()
                },
            },
            Err(_) => Self {
                exists: false,
                is_symlink: false,
                len: 0,
                modified: None,
                #[cfg(unix)]
                dev: 0,
                #[cfg(unix)]
                ino: 0,
            },
        }
    }
}

/// Desktop SQLite-backed `McpHostProvider`.
///
/// Strictly allowlisted to local Snippets, Quicklinks, Notes, and Applications in the
/// XCast SQLite `Store`. Never touches clipboard history, Keychain, API keys, OAuth
/// tokens, shell commands, or raw filesystem paths.
pub struct DesktopMcpHostProvider {
    inner: SqliteMcpHostProvider,
    notes_revision: Arc<AtomicU64>,
    data_revision: Arc<AtomicU64>,
}

impl DesktopMcpHostProvider {
    pub fn new(
        db_path: PathBuf,
        notes_revision: Arc<AtomicU64>,
        data_revision: Arc<AtomicU64>,
    ) -> Self {
        Self {
            inner: SqliteMcpHostProvider::new(db_path),
            notes_revision,
            data_revision,
        }
    }
}

impl McpHostProvider for DesktopMcpHostProvider {
    fn search_snippets(&self, query: &str, limit: usize) -> Result<Vec<McpSnippetItem>> {
        self.inner.search_snippets(query, limit)
    }

    fn search_quicklinks(&self, query: &str, limit: usize) -> Result<Vec<McpQuicklinkItem>> {
        self.inner.search_quicklinks(query, limit)
    }

    fn search_notes(&self, query: &str, limit: usize) -> Result<Vec<McpNoteSummary>> {
        self.inner.search_notes(query, limit)
    }

    fn read_note(&self, id: &str) -> Result<Option<McpNoteDetail>> {
        self.inner.read_note(id)
    }

    fn list_apps(&self, query: &str, limit: usize) -> Result<Vec<McpAppItem>> {
        self.inner.list_apps(query, limit)
    }

    fn create_note(&self, title: &str, body: &str) -> Result<McpNoteDetail> {
        let created = self.inner.create_note(title, body)?;
        self.notes_revision.fetch_add(1, Ordering::Relaxed);
        self.data_revision.fetch_add(1, Ordering::Relaxed);
        Ok(created)
    }

    fn create_quicklink(
        &self,
        title: &str,
        target: &str,
        subtitle: Option<&str>,
    ) -> Result<McpQuicklinkItem> {
        let created = self.inner.create_quicklink(title, target, subtitle)?;
        self.data_revision.fetch_add(1, Ordering::Relaxed);
        Ok(created)
    }

    fn create_snippet(
        &self,
        title: &str,
        content: &str,
        keyword: Option<&str>,
    ) -> Result<McpSnippetItem> {
        let created = self.inner.create_snippet(title, content, keyword)?;
        self.data_revision.fetch_add(1, Ordering::Relaxed);
        Ok(created)
    }

    fn upcoming_calendar(&self, days: u32) -> Result<Vec<serde_json::Value>> {
        let events = crate::native_apple::calendar_upcoming(days.clamp(1, 14))?;
        Ok(events
            .into_iter()
            .take(50)
            .map(|ev| {
                serde_json::json!({
                    "title": ev.title,
                    "start": ev.start,
                    "calendar": ev.calendar,
                    "location": ev.location,
                })
            })
            .collect())
    }

    fn list_browser_tabs(&self, limit: usize) -> Result<Vec<serde_json::Value>> {
        let raw = crate::browser_bridge::request("get_tabs", &serde_json::json!({}))?;
        let arr = raw
            .get("tabs")
            .and_then(serde_json::Value::as_array)
            .or_else(|| raw.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(arr
            .into_iter()
            .take(limit)
            .map(|tab| {
                serde_json::json!({
                    "title": tab["title"],
                    "url": tab["url"],
                    "active": tab["active"],
                })
            })
            .collect())
    }

    fn list_ai_commands(&self) -> Result<Vec<serde_json::Value>> {
        let cmds = xcast_core::ai_commands::load_all_commands()?;
        Ok(cmds
            .into_iter()
            .map(|cmd| {
                serde_json::json!({
                    "id": cmd.id,
                    "title": cmd.title,
                    "subtitle": cmd.subtitle,
                })
            })
            .collect())
    }

    fn list_approved_mcp_tools(&self) -> Result<Vec<serde_json::Value>> {
        let approvals = xcast_core::mcp::load_approvals()?;
        let mut out = Vec::new();
        for (server, tools) in approvals.approved {
            for tool in tools {
                out.push(serde_json::json!({
                    "server": server,
                    "tool": tool,
                }));
            }
        }
        Ok(out)
    }
}

fn sanitize_dialog_text(raw: &str, max_chars: usize, preserve_newlines: bool) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(max_chars));
    let mut count = 0usize;
    let mut truncated = false;
    for ch in raw.chars() {
        let mapped = if ch == '\0' {
            continue;
        } else if ch == '\n' && preserve_newlines {
            '\n'
        } else if ch.is_control() {
            ' '
        } else {
            ch
        };
        if count >= max_chars {
            truncated = true;
            break;
        }
        cleaned.push(mapped);
        count += 1;
    }
    let trimmed = cleaned.trim().to_owned();
    if truncated {
        format!("{trimmed}…")
    } else {
        trimmed
    }
}

fn build_mutation_dialog_copy(req: &McpMutationRequest) -> (String, String) {
    let client_label = {
        let s = sanitize_dialog_text(&req.client_label, MAX_DIALOG_CLIENT_CHARS, false);
        if s.is_empty() {
            "External MCP client".to_owned()
        } else {
            s
        }
    };
    let tool_name = {
        let s = sanitize_dialog_text(&req.tool_name, MAX_DIALOG_TOOL_CHARS, false);
        if s.is_empty() {
            "unknown tool".to_owned()
        } else {
            s
        }
    };
    let summary = sanitize_dialog_text(&req.summary, MAX_DIALOG_SUMMARY_CHARS, false);
    let args_raw = serde_json::to_string_pretty(&req.arguments).unwrap_or_else(|_| "{}".into());
    let args_preview = sanitize_dialog_text(&args_raw, MAX_DIALOG_ARGS_CHARS, true);
    let title = format!("Allow MCP client \"{client_label}\" to run {tool_name}?");
    let message = format!(
        "An external local MCP client requested a write action in XCast.\n\n\
         Action: {summary}\n\
         Client: {client_label}\n\
         Arguments:\n{args_preview}\n\n\
         Click Deny unless you initiated and expect this change."
    );
    (title, message)
}

/// Strictly parses `alert.applescript` output (`"<bool>,<bool>"`).
/// Because `remember` is always `"false"`, ONLY exact `"true,false"` is accepted.
fn parse_alert_confirmation(stdout: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(stdout) else {
        return false;
    };
    text.trim() == "true,false"
}

fn confirm_mcp_mutation_with<F>(req: &McpMutationRequest, runner: F) -> bool
where
    F: FnOnce(&str, &str) -> Result<Vec<u8>>,
{
    let (title, message) = build_mutation_dialog_copy(req);
    match runner(&title, &message) {
        Ok(stdout) => parse_alert_confirmation(&stdout),
        Err(_) => false,
    }
}

#[cfg(target_os = "macos")]
fn run_native_alert_confirmation(title: &str, message: &str) -> Result<Vec<u8>> {
    if std::env::var_os("XCAST_HEADLESS").is_some() {
        anyhow::bail!("Headless environment cannot display native mutation confirmation");
    }
    let _guard = crate::window_lifecycle::suppress_inactive_hide();
    let mut child = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(include_str!("alert.applescript"))
        .args([
            title,
            message,
            "Allow Mutation",
            "Deny",
            "false",
            "default",
            "default",
            "",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + MUTATION_CONFIRM_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait()? {
            let output = child.wait_with_output()?;
            if !status.success() {
                anyhow::bail!("Native mutation alert exited with {status}");
            }
            return Ok(output.stdout);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Native mutation confirmation timed out");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(not(target_os = "macos"))]
fn run_native_alert_confirmation(_title: &str, _message: &str) -> Result<Vec<u8>> {
    anyhow::bail!("Native macOS confirmation dialog unavailable on this platform")
}

/// Fail-closed native macOS host confirmation callback for local MCP server mutations.
pub fn confirm_mcp_mutation(req: &McpMutationRequest) -> bool {
    if cfg!(test) {
        return false;
    }
    confirm_mcp_mutation_with(req, run_native_alert_confirmation)
}

/// Fail-closed native macOS confirmation dialog for host-initiated sensitive mutations
/// (such as AI Chat updating or deleting a local macOS Contact).
pub fn confirm_host_mutation_dialog(title: &str, message: &str) -> bool {
    if cfg!(test) || std::env::var_os("XCAST_HEADLESS").is_some() {
        return false;
    }
    let clean_title: String = title
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    let clean_msg: String = message
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(1200)
        .collect();
    match run_native_alert_confirmation(&clean_title, &clean_msg) {
        Ok(stdout) => parse_alert_confirmation(&stdout),
        Err(_) => false,
    }
}

/// Manages the lifecycle of XCast's optional local `127.0.0.1` MCP server against `mcp-server.json`.
pub struct LocalMcpHost {
    config_path: PathBuf,
    db_path: PathBuf,
    notes_revision: Arc<AtomicU64>,
    data_revision: Arc<AtomicU64>,
    confirm_cb: MutationConfirmCallback,
    handle: Option<McpServerHandle>,
    active_config: Option<McpServerConfig>,
    last_stamp: Option<FileStamp>,
    initialized: bool,
    last_error: Option<String>,
}

impl LocalMcpHost {
    pub fn new(
        config_path: PathBuf,
        db_path: PathBuf,
        notes_revision: Arc<AtomicU64>,
        data_revision: Arc<AtomicU64>,
    ) -> Self {
        Self {
            config_path,
            db_path,
            notes_revision,
            data_revision,
            confirm_cb: Arc::new(confirm_mcp_mutation),
            handle: None,
            active_config: None,
            last_stamp: None,
            initialized: false,
            last_error: None,
        }
    }

    pub fn new_default(
        notes_revision: Arc<AtomicU64>,
        data_revision: Arc<AtomicU64>,
    ) -> Self {
        Self::new(
            mcp_server_config_path(),
            xcast_core::default_db_path(),
            notes_revision,
            data_revision,
        )
    }

    #[cfg(test)]
    pub fn with_confirm_callback(mut self, cb: MutationConfirmCallback) -> Self {
        self.confirm_cb = cb;
        self
    }

    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.handle.is_some()
    }

    #[cfg(test)]
    pub fn bound_port(&self) -> Option<u16> {
        self.handle.as_ref().map(McpServerHandle::port)
    }

    #[cfg(test)]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Reconciles live server state only when `mcp-server.json` metadata changed (or on first run).
    pub fn reconcile_if_changed(&mut self) -> Option<String> {
        let stamp = FileStamp::for_path(&self.config_path);
        if self.initialized && self.last_stamp.as_ref() == Some(&stamp) {
            return None;
        }
        self.reconcile()
    }

    /// Loads `mcp-server.json` and reconciles startup, live config updates, port changes, or shutdown.
    /// Always fails closed if the config is missing/disabled/invalid/symlinked.
    pub fn reconcile(&mut self) -> Option<String> {
        self.initialized = true;
        self.last_stamp = Some(FileStamp::for_path(&self.config_path));

        let config = match load_config_at(&self.config_path) {
            Ok(cfg) => cfg,
            Err(err) => {
                // Fail closed: stop any running server if config became unreadable, symlinked, or non-600.
                self.stop();
                let msg = format!("Local MCP server config invalid: {err}");
                self.last_error = Some(msg.clone());
                return Some(msg);
            }
        };

        if !config.enabled {
            self.stop();
            self.last_error = None;
            return None;
        }

        let same_port = self
            .active_config
            .as_ref()
            .is_some_and(|prev| prev.port == config.port);
        if same_port {
            if let Some(handle) = self.handle.as_ref() {
                match handle.update_config(config.clone()) {
                    Ok(()) => {
                        self.active_config = Some(config);
                        self.last_error = None;
                        return None;
                    }
                    Err(err) => {
                        self.stop();
                        let msg = format!("Local MCP server reload failed: {err}");
                        self.last_error = Some(msg.clone());
                        return Some(msg);
                    }
                }
            }
        }

        // Not running or port changed: cleanly stop any existing listener before binding.
        self.stop();
        let provider: Arc<dyn McpHostProvider> = Arc::new(DesktopMcpHostProvider::new(
            self.db_path.clone(),
            Arc::clone(&self.notes_revision),
            Arc::clone(&self.data_revision),
        ));
        match McpServer::start(config.clone(), provider, Some(Arc::clone(&self.confirm_cb))) {
            Ok(handle) => {
                self.handle = Some(handle);
                self.active_config = Some(config);
                self.last_error = None;
                None
            }
            Err(err) => {
                let msg = format!("Failed to start Local MCP server: {err}");
                self.last_error = Some(msg.clone());
                Some(msg)
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut handle) = self.handle.take() {
            handle.stop();
        }
        self.active_config = None;
    }
}

impl Drop for LocalMcpHost {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use xcast_core::{
        mcp_server::{save_config_at, MUTATING_TOOL_NAMES, READ_ONLY_RESOURCE_URIS, READ_ONLY_TOOL_NAMES},
        ClipboardItem, Entry, EntryKind, Store,
    };

    fn post_mcp(port: u16, token: &str, body: &Value) -> (u16, Value) {
        let payload = serde_json::to_vec(body).unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let req = format!(
            "POST /mcp HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Authorization: Bearer {token}\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\r\n",
            payload.len()
        );
        let mut frame = req.into_bytes();
        frame.extend_from_slice(&payload);
        stream.write_all(&frame).unwrap();
        let _ = stream.flush();
        let mut raw = Vec::new();
        match stream.read_to_end(&mut raw) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset && !raw.is_empty() => {}
            Err(err) => panic!("failed to read HTTP response: {err}"),
        }
        let text = String::from_utf8(raw).unwrap();
        let (head, body_str) = text.split_once("\r\n\r\n").unwrap();
        let status = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let json: Value = serde_json::from_str(body_str).unwrap();
        (status, json)
    }

    #[test]
    fn host_provider_exposes_only_allowlisted_local_surfaces_and_never_clipboard() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("xcast.db");
        let store = Store::open(&db_path).unwrap();

        store
            .upsert_snippet_with_keyword(
                &Entry {
                    id: "snippet:sig".into(),
                    kind: EntryKind::Snippet,
                    title: "Signature".into(),
                    subtitle: String::new(),
                    target: "Best regards, XCast".into(),
                },
                ";sig",
            )
            .unwrap();
        store
            .upsert(&Entry {
                id: "quicklink:rust".into(),
                kind: EntryKind::Quicklink,
                title: "Rust Docs".into(),
                subtitle: "docs".into(),
                target: "https://docs.rs".into(),
            })
            .unwrap();
        let note = store
            .save_note_record(None, "Roadmap", "Ship Wave 2B", Some(true))
            .unwrap();
        store
            .upsert(&Entry {
                id: "app:safari".into(),
                kind: EntryKind::Application,
                title: "Safari".into(),
                subtitle: "Application".into(),
                target: "/Applications/Safari.app".into(),
            })
            .unwrap();
        // Store a secret-like clipboard entry in the same SQLite DB; MCP host must NEVER expose it.
        store
            .capture_clipboard(
                &ClipboardItem {
                    text: Some("SUPER_SECRET_CLIPBOARD_TOKEN_XYZ".into()),
                    ..Default::default()
                },
                1_700_000_000,
            )
            .unwrap();

        let notes_rev = Arc::new(AtomicU64::new(0));
        let data_rev = Arc::new(AtomicU64::new(0));
        let provider = DesktopMcpHostProvider::new(db_path, notes_rev.clone(), data_rev.clone());

        let snippets = provider.search_snippets("sig", 10).unwrap();
        assert_eq!(snippets.len(), 1);
        assert_eq!(snippets[0].keyword, ";sig");
        assert_eq!(snippets[0].content, "Best regards, XCast");

        let quicklinks = provider.search_quicklinks("rust", 10).unwrap();
        assert_eq!(quicklinks.len(), 1);
        assert_eq!(quicklinks[0].target, "https://docs.rs");

        let notes = provider.search_notes("Wave", 10).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, note.entry.id);
        let detail = provider.read_note(&note.entry.id).unwrap().unwrap();
        assert_eq!(detail.body, "Ship Wave 2B");

        let apps = provider.list_apps("Safari", 10).unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].title, "Safari");

        // Clipboard content must never appear in any provider search.
        assert!(provider.search_snippets("SUPER_SECRET", 50).unwrap().is_empty());
        assert!(provider.search_quicklinks("SUPER_SECRET", 50).unwrap().is_empty());
        assert!(provider.search_notes("SUPER_SECRET", 50).unwrap().is_empty());
        assert!(provider.list_apps("SUPER_SECRET", 50).unwrap().is_empty());

        // Mutations bump revision counters so UI stays in sync.
        let created = provider.create_note("MCP Note", "Created via MCP").unwrap();
        assert_eq!(created.title, "MCP Note");
        assert_eq!(notes_rev.load(Ordering::Relaxed), 1);
        assert_eq!(data_rev.load(Ordering::Relaxed), 1);

        let created_ql = provider
            .create_quicklink("Crates", "https://crates.io", Some("Rust"))
            .unwrap();
        assert_eq!(created_ql.title, "Crates");
        assert_eq!(data_rev.load(Ordering::Relaxed), 2);

        let created_snip = provider
            .create_snippet("Hello", "Hello world", Some(";hi"))
            .unwrap();
        assert_eq!(created_snip.keyword, ";hi");
        assert_eq!(data_rev.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn mutation_confirmation_is_strictly_fail_closed() {
        let req = McpMutationRequest {
            client_id: "client-1".into(),
            client_label: "Claude\u{0007}Code".into(),
            tool_name: "notes_create".into(),
            summary: "Create note 'Test'".into(),
            arguments: json!({"title": "Test", "body": "Body"}),
        };

        // Direct test invocation fails closed without ever spawning osascript.
        assert!(!confirm_mcp_mutation(&req));

        // Explicit allow ("true,false") succeeds.
        assert!(confirm_mcp_mutation_with(&req, |title, msg| {
            assert!(!title.contains('\u{0007}'));
            assert!(title.contains("notes_create"));
            assert!(msg.contains("Create note"));
            Ok(b"true,false\n".to_vec())
        }));

        // Deny, unexpected remember=true, empty, malformed, non-UTF-8, or error all fail closed.
        for bad in [
            b"false,false\n".as_slice(),
            b"true,true\n".as_slice(),
            b"true".as_slice(),
            b"".as_slice(),
            b"yes,no".as_slice(),
            &[0xff, 0xfe],
        ] {
            assert!(!confirm_mcp_mutation_with(&req, |_, _| Ok(bad.to_vec())));
        }
        assert!(!confirm_mcp_mutation_with(&req, |_, _| {
            anyhow::bail!("headless / osascript unavailable")
        }));
    }

    #[test]
    fn local_mcp_host_off_by_default_live_reconcile_and_mutation_gate() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("mcp-server.json");
        let db_path = dir.path().join("xcast.db");
        let _store = Store::open(&db_path).unwrap();
        let notes_rev = Arc::new(AtomicU64::new(0));
        let data_rev = Arc::new(AtomicU64::new(0));

        // 1. Default (missing config => enabled: false): zero ports opened!
        let deny_cb: MutationConfirmCallback = Arc::new(|_| false);
        let mut host = LocalMcpHost::new(
            cfg_path.clone(),
            db_path.clone(),
            notes_rev.clone(),
            data_rev.clone(),
        )
        .with_confirm_callback(deny_cb);
        assert!(host.reconcile().is_none());
        assert!(!host.is_running());
        assert_eq!(host.bound_port(), None);

        // 2. Enable with port=0 (ephemeral loopback) and 1 token, read-only default (allow_mutations=false).
        let mut cfg = McpServerConfig {
            enabled: true,
            port: 0,
            allow_mutations: false,
            clients: Vec::new(),
            ..McpServerConfig::default()
        };
        let issued = cfg.create_client_token("Test Client").unwrap();
        save_config_at(&cfg_path, &cfg).unwrap();
        assert!(host.reconcile_if_changed().is_none());
        assert!(host.is_running());
        let port = host.bound_port().unwrap();

        // tools/list returns ONLY read-only allowlist when allow_mutations=false.
        let (status, tools_resp) = post_mcp(
            port,
            &issued.plaintext_token,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}),
        );
        assert_eq!(status, 200);
        let names: Vec<&str> = tools_resp["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        for ro in READ_ONLY_TOOL_NAMES {
            assert!(names.contains(ro), "missing read-only tool {ro}");
        }
        for mut_tool in MUTATING_TOOL_NAMES {
            assert!(!names.contains(mut_tool), "unexpected mutating tool {mut_tool}");
        }

        // resources/list returns ONLY read-only allowlisted URIs.
        let (status, res_resp) = post_mcp(
            port,
            &issued.plaintext_token,
            &json!({"jsonrpc": "2.0", "id": 2, "method": "resources/list", "params": {}}),
        );
        assert_eq!(status, 200);
        let uris: Vec<&str> = res_resp["result"]["resources"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["uri"].as_str())
            .collect();
        assert_eq!(uris, READ_ONLY_RESOURCE_URIS);

        // 3. Enable allow_mutations=true, but confirmation callback denies -> fail-closed!
        cfg.allow_mutations = true;
        save_config_at(&cfg_path, &cfg).unwrap();
        assert!(host.reconcile_if_changed().is_none());
        // Same port=0 config updated live without restarting socket!
        assert_eq!(host.bound_port(), Some(port));

        let (status, denied_resp) = post_mcp(
            port,
            &issued.plaintext_token,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "notes_create",
                    "arguments": {"title": "Blocked", "body": "Must not persist"}
                }
            }),
        );
        assert_eq!(status, 200);
        assert_eq!(denied_resp["error"]["code"], -32003);
        assert!(denied_resp["error"]["message"]
            .as_str()
            .unwrap()
            .contains("denied"));
        assert_eq!(notes_rev.load(Ordering::Relaxed), 0);

        // 4. Live token revocation without restarting socket -> 401 Unauthorized.
        assert!(cfg.revoke_client_token(&issued.record.id));
        save_config_at(&cfg_path, &cfg).unwrap();
        assert!(host.reconcile_if_changed().is_none());
        let (status, _) = post_mcp(
            port,
            &issued.plaintext_token,
            &json!({"jsonrpc": "2.0", "id": 4, "method": "ping", "params": {}}),
        );
        assert_eq!(status, 401);

        // 5. Disable server -> cleanly stops listener and closes port.
        cfg.enabled = false;
        save_config_at(&cfg_path, &cfg).unwrap();
        assert!(host.reconcile_if_changed().is_none());
        assert!(!host.is_running());
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());

        // 6. Explicit allow confirmation + allow_mutations=true allows notes_create.
        let allow_cb: MutationConfirmCallback = Arc::new(|_| true);
        let mut host2 = LocalMcpHost::new(
            cfg_path.clone(),
            db_path.clone(),
            notes_rev.clone(),
            data_rev.clone(),
        )
        .with_confirm_callback(allow_cb);
        let mut cfg2 = McpServerConfig {
            enabled: true,
            port: 0,
            allow_mutations: true,
            clients: Vec::new(),
            ..McpServerConfig::default()
        };
        let issued2 = cfg2.create_client_token("Approved Client").unwrap();
        save_config_at(&cfg_path, &cfg2).unwrap();
        assert!(host2.reconcile().is_none());
        let port2 = host2.bound_port().unwrap();
        let (status, ok_resp) = post_mcp(
            port2,
            &issued2.plaintext_token,
            &json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "notes_create",
                    "arguments": {"title": "Allowed Note", "body": "Approved by host"}
                }
            }),
        );
        assert_eq!(status, 200);
        assert_eq!(ok_resp["result"]["isError"], false);
        assert_eq!(notes_rev.load(Ordering::Relaxed), 1);

        // 7. Invalid / symlinked config fails closed and stops running server.
        #[cfg(unix)]
        {
            let target = dir.path().join("other.json");
            fs::write(&target, "{}").unwrap();
            fs::remove_file(&cfg_path).unwrap();
            std::os::unix::fs::symlink(&target, &cfg_path).unwrap();
            assert!(host2.reconcile().is_some());
            assert!(!host2.is_running());
            assert!(host2.last_error().is_some());
        }
    }
}
