use crate::{browser_bridge, session};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use xcast_core::{Entry, EntryKind, Store};

#[path = "remote_extensions.rs"]
pub mod remote_extensions;

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_HOST_TASKS: usize = 32;
const MAX_EXTENSION_SESSIONS: usize = 16;
static ACTIVE_SESSIONS: AtomicUsize = AtomicUsize::new(0);

struct SessionPermit<'a>(&'a AtomicUsize);

impl<'a> SessionPermit<'a> {
    fn acquire(active: &'a AtomicUsize) -> Result<Self> {
        active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_EXTENSION_SESSIONS).then_some(count + 1)
            })
            .map_err(|_| anyhow::anyhow!("too many active extension sessions"))?;
        Ok(Self(active))
    }
}

impl Drop for SessionPermit<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn host_task_available(tasks: &mut Vec<thread::JoinHandle<()>>) -> bool {
    tasks.retain(|task| !task.is_finished());
    tasks.len() < MAX_HOST_TASKS
}

// A worker may stop reading; even shutdown must not block on its stdin pipe.
struct WorkerInput<T> {
    pipe: T,
    timeout: Duration,
}

impl<T: Write + std::os::fd::AsRawFd> WorkerInput<T> {
    fn new(pipe: T, timeout: Duration) -> std::io::Result<Self> {
        let fd = pipe.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self { pipe, timeout })
    }
}

impl<T: Write> Write for WorkerInput<T> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.pipe.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.pipe.flush()
    }

    fn write_all(&mut self, mut bytes: &[u8]) -> std::io::Result<()> {
        let deadline = Instant::now() + self.timeout;
        while !bytes.is_empty() {
            if Instant::now() >= deadline {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "extension stdin timed out",
                ));
            }
            match self.pipe.write(bytes) {
                Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
                Ok(count) => bytes = &bytes[count..],
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> std::io::Result<()> {
        // One deadline for the complete JSON line, including partial progress.
        self.write_all(std::fmt::format(args).as_bytes())
    }
}

#[derive(Default)]
pub(crate) struct QuickLook {
    preview: Option<(PathBuf, Child)>,
    hide_guard: Option<crate::window_lifecycle::InactiveHideGuard>,
}

impl QuickLook {
    pub(crate) fn is_open(&self) -> bool {
        self.preview.is_some()
    }

    fn toggle(&mut self, path: &Path) -> Result<()> {
        self.toggle_guarded(path, || true)
    }

    pub(crate) fn toggle_guarded(&mut self, path: &Path, active: impl FnOnce() -> bool) -> Result<()> {
        self.toggle_with(path, |path| {
            let executable = env::current_exe()?;
            if !active() { bail!("Quick Look request cancelled"); }
            Command::new(executable)
                .arg("__quick-look-monitor")
                .arg(path)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .context("start Quick Look")
        })
    }

    fn toggle_with(
        &mut self,
        path: &Path,
        spawn: impl FnOnce(&Path) -> Result<Child>,
    ) -> Result<()> {
        if !path.is_absolute() || path.to_string_lossy().len() > 4096 {
            bail!("invalid Quick Look path");
        }
        if !path.is_file() {
            bail!("Quick Look supports existing files only, not folders");
        }
        let path = path.canonicalize().context("resolve Quick Look path")?;
        let same_preview = match self.preview.as_mut() {
            Some((current, child)) => child.try_wait()?.is_none() && *current == path,
            None => false,
        };
        self.close()?;
        if !same_preview {
            self.preview = Some((path.clone(), spawn(&path)?));
            self.hide_guard = Some(crate::window_lifecycle::suppress_inactive_hide());
        }
        Ok(())
    }

    // None means the monitor is still running; Some reports its natural exit.
    pub(crate) fn poll(&mut self) -> Option<Result<()>> {
        let Some((_, child)) = self.preview.as_mut() else { return Some(Ok(())); };
        match child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => {
                self.preview.take();
                self.hide_guard = None;
                Some(if status.success() { Ok(()) } else { Err(anyhow::anyhow!("Quick Look monitor exited with {status}")) })
            }
            Err(error) => Some(Err(error.into())),
        }
    }

    pub(crate) fn close(&mut self) -> Result<()> {
        if let Some((_, mut child)) = self.preview.take() {
            self.hide_guard = None;
            if child.try_wait()?.is_none() {
                if let Some(stdin) = child.stdin.take() {
                    drop(stdin);
                } else {
                    child.kill().context("close Quick Look")?;
                }
            }
            child.wait().context("reap Quick Look")?;
        }
        self.hide_guard = None;
        Ok(())
    }
}

pub fn quick_look_monitor(path: &std::ffi::OsStr) -> Result<()> {
    let child = Command::new("/usr/bin/qlmanage")
        .args(["-p", "--"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("start Quick Look")?;
    monitor_preview(child, std::io::stdin())
}

fn monitor_preview(mut child: Child, mut input: impl Read + Send + 'static) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut byte = [0];
        let _ = input.read(&mut byte);
        let _ = tx.send(());
    });
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() { return Ok(()); }
            bail!("Quick Look exited with {status}");
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                // The child remains unreaped until this process kills or waits for it.
                let _ = child.kill();
                child.wait().context("reap Quick Look")?;
                return Ok(());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

impl Drop for QuickLook {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

pub(crate) fn window_management_request(operation: &str, payload: &Value) -> Result<Value> {
    if matches!(operation, "set" | "focus") {
        let id = payload["id"].as_str().context("window id required")?;
        let (pid, number) = id.split_once(':').context("invalid window id")?;
        pid.parse::<u32>().context("invalid window id")?;
        number.parse::<u32>().context("invalid window id")?;
    }
    if operation == "set" {
        if let Some(desktop_id) = payload.get("desktopId") {
            let desktop_id = desktop_id.as_str().context("invalid desktop id")?;
            if !(desktop_id.starts_with("space:") || desktop_id.starts_with("screen:"))
                || desktop_id.len() <= "space:".len()
            {
                bail!("invalid desktop id");
            }
        }
        if payload.get("desktopId").is_some() && payload.get("bounds").is_none() {
            // Desktop-only move; Raycast's type permits omitting bounds.
        } else if payload["bounds"] == "fullscreen" {
            // The Accessibility helper checks whether this window permits fullscreen.
        } else if !payload["bounds"].is_object() {
            bail!("invalid window bounds");
        } else {
            let mut changed = false;
            for key in ["position", "size"] {
                if let Some(fields) = payload["bounds"].get(key) {
                    let fields = fields.as_object().context("invalid window bounds")?;
                    for (name, value) in fields {
                        let valid = match key {
                            "position" => matches!(name.as_str(), "x" | "y"),
                            _ => matches!(name.as_str(), "width" | "height"),
                        };
                        let number = value.as_f64().context("invalid window bounds")?;
                        if !valid
                            || !number.is_finite()
                            || number.abs() > 100_000.0
                            || (key == "size" && number <= 0.0)
                        {
                            bail!("invalid window bounds");
                        }
                        changed = true;
                    }
                }
            }
            // Raycast permits a desktop-only move with an empty bounds object.
            // The desktopId is validated above and by the native helper.
            if !changed && payload.get("desktopId").is_none() {
                bail!("window bounds are empty");
            }
        }
    }
    static HELPER: OnceLock<std::result::Result<PathBuf, String>> = OnceLock::new();
    let helper = HELPER
        .get_or_init(|| {
            let result = (|| -> Result<PathBuf> {
                if let Some(path) = bundled_helper("xcast-window-management") {
                    return Ok(path);
                }
                let directory =
                    env::temp_dir().join(format!("xcast-window-{}", uuid::Uuid::new_v4()));
                fs::create_dir(&directory)?;
                let path = directory.join("helper");
                fs::write(
                    &path,
                    include_bytes!(concat!(env!("OUT_DIR"), "/xcast-window-management")),
                )?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
                }
                Ok(path)
            })();
            result.map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| anyhow::anyhow!("window helper unavailable: {error}"))?;
    let output = Command::new(helper)
        .arg(operation)
        .arg(std::process::id().to_string())
        .arg(serde_json::to_string(payload)?)
        .output();
    let output = output?;
    if !output.status.success() {
        bail!(
            "window management failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

use crate::clipboard::request as clipboard_request;

fn supported_control(kind: &str) -> bool {
    matches!(
        kind,
        "action"
            | "toast_action"
            | "link"
            | "metadata_link"
            | "pop"
            | "close"
            | "search"
            | "selection"
            | "load_more"
            | "dropdown"
            | "field"
            | "focus"
            | "invoke_tool"
            | "tool"
            | "resource"
    )
}

#[derive(Serialize, Deserialize)]
pub struct ExtensionTarget {
    pub directory: PathBuf,
    pub command: String,
}

fn supports_current_platform(manifest: &Value) -> Result<bool> {
    let Some(platforms) = manifest.get("platforms") else {
        return Ok(true);
    };
    let platforms = platforms
        .as_array()
        .context("manifest platforms must be an array")?;
    let mut supports_macos = false;
    for platform in platforms {
        let platform = platform
            .as_str()
            .context("manifest platforms must contain strings")?;
        if !matches!(platform, "macOS" | "Windows") {
            bail!("manifest platforms must contain only macOS or Windows");
        }
        supports_macos |= platform == "macOS";
    }
    Ok(supports_macos)
}

fn validate_command_interval(command: &Value) -> Result<()> {
    let Some(interval) = command.get("interval") else {
        return Ok(());
    };
    let value = interval
        .as_str()
        .context("command interval must be a string")?;
    let (number, unit) = value.split_at(
        value
            .len()
            .checked_sub(1)
            .context("invalid command interval")?,
    );
    let number = number.parse::<u64>().context("invalid command interval")?;
    let multiplier = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 60 * 60,
        "d" => 24 * 60 * 60,
        _ => bail!("invalid command interval"),
    };
    let seconds = number
        .checked_mul(multiplier)
        .context("invalid command interval")?;
    if seconds < 60 {
        bail!("command interval must be at least 1m");
    }
    if command["mode"] == "view" {
        bail!("command interval requires no-view or menu-bar mode");
    }
    Ok(())
}

fn is_valid_entry_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn validate_named_entries(value: Option<&Value>, label: &str) -> Result<usize> {
    let Some(value) = value else {
        return Ok(0);
    };
    if value.is_null() {
        return Ok(0);
    }
    let items = value
        .as_array()
        .with_context(|| format!("{label} must be an array"))?;
    let mut seen = HashSet::new();
    for item in items {
        let name = item["name"]
            .as_str()
            .with_context(|| format!("{label} item name required"))?;
        if !is_valid_entry_name(name) {
            bail!("invalid {label} name: {name}");
        }
        if !seen.insert(name) {
            bail!("duplicate {label} name: {name}");
        }
    }
    Ok(items.len())
}

pub fn register(store: &Store, directory: &Path) -> Result<usize> {
    let directory = directory.canonicalize().context("extension directory")?;
    let manifest = load_merged_manifest_value(&directory)?;
    if !supports_current_platform(&manifest)? {
        bail!("extension does not support macOS");
    }
    let name = manifest["name"]
        .as_str()
        .context("extension name required")?;
    if name.is_empty() {
        bail!("extension name required");
    }
    // Tolerate manifest.widgets without failing manifest loading.
    let _ = manifest.get("widgets");
    validate_named_entries(manifest.get("preferences"), "preference")?;
    let tool_count = validate_named_entries(manifest.get("tools"), "tool")?;
    let has_resource_provider = match manifest.get("resourceProvider") {
        None | Some(Value::Null) => false,
        Some(Value::String(provider)) => {
            if !is_valid_entry_name(provider) {
                bail!("invalid resourceProvider name: {provider}");
            }
            true
        }
        Some(_) => bail!("resourceProvider must be a string"),
    };
    let has_ai = match manifest.get("ai") {
        None | Some(Value::Null) => false,
        Some(ai_val) => {
            let ai_obj = ai_val.as_object().context("manifest ai must be an object")?;
            // Validate ai.instructions, ai.modelProvider, ai.evals, ai.skills, and ai.mcp.
            // CRITICAL SECURITY BOUNDARY: Never auto-start or silently register ai.mcp servers!
            let _ = parse_extension_ai_config(ai_val, name)?;
            !ai_obj.is_empty()
        }
    };
    let empty_commands = Vec::new();
    let commands = match manifest.get("commands") {
        None | Some(Value::Null) => &empty_commands,
        Some(value) => value
            .as_array()
            .context("extension commands must be an array")?,
    };
    let prefix = format!(
        "extension:{:x}:",
        Sha256::digest(directory.to_string_lossy().as_bytes())
    );
    let mut entries = Vec::new();
    let mut names = std::collections::HashSet::new();
    for item in commands {
        if !matches!(item["mode"].as_str(), Some("no-view" | "view" | "menu-bar")) {
            bail!("unsupported command mode");
        }
        validate_command_interval(item)?;
        let command = item["name"].as_str().context("command name required")?;
        if !is_valid_entry_name(command) {
            bail!("invalid command name: {command}");
        }
        validate_named_entries(item.get("preferences"), "command preference")?;
        validate_named_entries(item.get("arguments"), "command argument")?;
        if !names.insert(command) {
            bail!("duplicate command name: {command}");
        }
        if !directory
            .join("dist")
            .join(format!("{command}.js"))
            .is_file()
        {
            bail!("built command missing: {command}");
        }
        let title = item["title"].as_str().unwrap_or(command);
        let subtitle = item["subtitle"].as_str().unwrap_or(name);
        let target = serde_json::to_string(&ExtensionTarget {
            directory: directory.clone(),
            command: command.to_owned(),
        })?;
        entries.push(Entry {
            id: format!("{prefix}{command}"),
            kind: EntryKind::Extension,
            title: title.to_owned(),
            subtitle: format!("{subtitle} · extension"),
            target,
        });
    }
    if entries.is_empty() && tool_count == 0 && !has_resource_provider && !has_ai {
        bail!("extension has no supported commands");
    }
    store.replace_extension_entries(&prefix, &entries)?;
    Ok(entries.len())
}

pub fn run(directory: &Path, command: &str) -> Result<()> {
    let selected_text = capture_selected_text();
    run_inner(directory, command, None, None, selected_text, None, None)
}

pub fn run_with_launch(directory: &Path, command: &str, launch: Value) -> Result<()> {
    run_inner(directory, command, None, None, None, Some(launch), None)
}

pub fn run_tool_value(directory: &Path, tool: &str, input: Value) -> Result<Value> {
    if !is_valid_entry_name(tool) {
        bail!("invalid tool name: {tool}");
    }
    let (tx, rx) = mpsc::channel();
    run_inner(
        directory,
        "",
        None,
        Some(tx),
        None,
        None,
        Some(json!({"type":"invoke_tool", "request_id":"1", "tool":tool, "input":input})),
    )?;
    let message = rx
        .recv_timeout(TIMEOUT)
        .context("tool produced no result")?;
    if message["type"] == "result" && message["ok"] == true {
        return Ok(message["value"].clone());
    }
    bail!(
        "tool failed: {}",
        message["error"].as_str().unwrap_or("unknown error")
    );
}

pub fn run_resource_value(directory: &Path, uri: &str) -> Result<Value> {
    let (tx, rx) = mpsc::channel();
    run_inner(
        directory,
        "",
        None,
        Some(tx),
        None,
        None,
        Some(json!({"type":"resource", "request_id":"1", "uri":uri})),
    )?;
    let message = rx
        .recv_timeout(TIMEOUT)
        .context("resource provider produced no result")?;
    if message["type"] == "result" && message["ok"] == true {
        return Ok(message["value"].clone());
    }
    bail!(
        "resource provider failed: {}",
        message["error"].as_str().unwrap_or("unknown error")
    );
}

#[cfg(test)]
pub fn run_interactive(
    directory: &Path,
    command: &str,
    controls: mpsc::Receiver<Value>,
    events: mpsc::Sender<Value>,
) -> Result<()> {
    run_interactive_with_selection(directory, command, controls, events, None)
}

#[cfg(test)]
pub fn run_interactive_with_selection(
    directory: &Path,
    command: &str,
    controls: mpsc::Receiver<Value>,
    events: mpsc::Sender<Value>,
    selected_text: Option<String>,
) -> Result<()> {
    run_interactive_with_launch(directory, command, controls, events, selected_text, None)
}

pub fn run_interactive_with_launch(
    directory: &Path,
    command: &str,
    controls: mpsc::Receiver<Value>,
    events: mpsc::Sender<Value>,
    selected_text: Option<String>,
    launch: Option<Value>,
) -> Result<()> {
    run_inner(
        directory,
        command,
        Some(controls),
        Some(events),
        selected_text,
        launch,
        None,
    )
}

fn bundled_bridge(executable: &Path) -> Option<PathBuf> {
    let contents = executable.parent()?.parent()?;
    let bridge = contents.join("Resources/bridge");
    (contents.file_name().is_some_and(|name| name == "Contents")
        && contents.join("Info.plist").is_file()
        && bridge.join("worker.mjs").is_file())
    .then_some(bridge)
}

fn bundled_helper_at(executable: &Path, name: &str) -> Option<PathBuf> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let helper = macos.join(name);
    (macos.file_name().is_some_and(|part| part == "MacOS")
        && contents.file_name().is_some_and(|part| part == "Contents")
        && contents.join("Info.plist").is_file()
        && helper.is_file())
    .then_some(helper)
}

pub(crate) fn bundled_helper(name: &str) -> Option<PathBuf> {
    env::current_exe()
        .ok()
        .and_then(|path| bundled_helper_at(&path, name))
}

pub fn bridge_root() -> PathBuf {
    static BRIDGE_ROOT: OnceLock<PathBuf> = OnceLock::new();
    BRIDGE_ROOT
        .get_or_init(|| {
            if let Some(bridge) = env::current_exe()
                .ok()
                .and_then(|path| bundled_bridge(&path))
            {
                return bridge;
            }
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/bridge")
        })
        .clone()
}

fn run_inner(
    directory: &Path,
    command: &str,
    controls: Option<mpsc::Receiver<Value>>,
    events: Option<mpsc::Sender<Value>>,
    selected_text: Option<String>,
    launch: Option<Value>,
    initial: Option<Value>,
) -> Result<()> {
    let _session = SessionPermit::acquire(&ACTIVE_SESSIONS)?;
    let directory = directory.canonicalize().context("extension directory")?;
    if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
        let pkg = fs::read_to_string(directory.join("package.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
        let ext_name = pkg
            .as_ref()
            .and_then(|p| p["name"].as_str().map(str::to_owned))
            .unwrap_or_else(|| {
                directory
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        let ext_version = pkg
            .as_ref()
            .and_then(|p| p["version"].as_str().map(str::to_owned));
        let sha256 = crate::extension_store::installed_manifest_for(&directory).map(|m| m.sha256);
        managed.enforce_extension_with_version(
            &ext_name,
            ext_version.as_deref(),
            sha256.as_deref(),
            xcast_core::enterprise_policy::unix_now(),
        )?;
    }
    let _store_lock = crate::extension_store::worker_lock(&directory)?;
    crate::extension_safety::check_archive(&directory)?;
    let bridge = bridge_root().canonicalize().context("extension bridge")?;
    let node = find_node()?;
    let data = env::var_os("XCAST_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").unwrap_or_default())
                .join("Library/Application Support/XCast")
        });
    let id = format!(
        "{:x}",
        Sha256::digest(directory.to_string_lossy().as_bytes())
    );
    let storage = data.join("extensions").join(id);
    fs::create_dir_all(&storage).context("create extension storage")?;
    let storage = storage.canonicalize()?;
    let preference_values = effective_preferences_for(&directory, &storage, command)?;
    let host_environment = host_environment_payload();
    let profile = format!(
        "(version 1)(deny default)(allow process*)(allow file-read*)(allow file-write* (subpath {}))(allow mach-lookup)(allow sysctl-read)",
        sandbox_string(&storage)
    );
    let mut worker = Command::new("/usr/bin/sandbox-exec");
    if env::var("XCAST_MEMORY_REPORTING").as_deref() == Ok("1") {
        worker.env("XCAST_MEMORY_REPORTING", "1");
    }
    let mut child = worker
        .arg("-p")
        .arg(profile)
        .arg(node)
        .arg("--permission")
        .arg(format!("--allow-fs-read={}", directory.display()))
        .arg(format!("--allow-fs-read={}", bridge.display()))
        .arg(format!("--allow-fs-read={}", storage.display()))
        .arg(format!("--allow-fs-write={}", storage.display()))
        .arg(bridge.join("worker.mjs"))
        .arg(&directory)
        .env_clear()
        .env(
            "XCAST_DATA_DIR",
            data.canonicalize()
                .context("canonicalize extension data directory")?,
        )
        .env(
            "XCAST_BROWSER_AVAILABLE",
            if browser_bridge::available() {
                "1"
            } else {
                "0"
            },
        )
        .env(
            "XCAST_AI_AVAILABLE",
            match env::var("XCAST_AI_AVAILABLE").as_deref() {
                // An explicit host override is useful for isolated test
                // sessions and lets callers avoid a synchronous Keychain
                // probe during window startup. The actual ai_ask operation
                // still authenticates through the normal session path.
                Ok("1") => "1",
                Ok("0") => "0",
                _ => {
                    if ai_available_for_worker() {
                        "1"
                    } else {
                        "0"
                    }
                }
            },
        )
        .env(
            "XCAST_TEAM_ID",
            env::var("XCAST_TEAM_ID").unwrap_or_default(),
        )
        .env(
            "XCAST_SYNC_URL",
            crate::cloud::setting("XCAST_SYNC_URL").unwrap_or_default(),
        )
        .env(
            "XCAST_SAAS_KEYCHAIN_SERVICE",
            env::var("XCAST_SAAS_KEYCHAIN_SERVICE").unwrap_or_default(),
        )
        .env(
            "XCAST_OAUTH_WEB_REDIRECT",
            env::var("XCAST_OAUTH_WEB_REDIRECT").unwrap_or_default(),
        )
        .env(
            "XCAST_OAUTH_CLIENT_METADATA_URL",
            env::var("XCAST_OAUTH_CLIENT_METADATA_URL").unwrap_or_default(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("start sandboxed extension bridge (macOS and Node.js 22.15+ required)")?;
    let stdout = child.stdout.take().context("extension stdout")?;
    let (tx, rx) = mpsc::sync_channel(16);
    let ai_tx = tx.clone();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut bytes = Vec::new();
            let read = (&mut reader).take(1_048_577).read_until(b'\n', &mut bytes);
            let line = match read {
                Ok(0) => {
                    let _ = tx.send(BridgeOutput::WorkerClosed);
                    break;
                }
                Ok(_) if bytes.last() == Some(&b'\n') => String::from_utf8(bytes)
                    .map(|line| line.trim_end_matches('\n').to_owned())
                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
                Ok(_) => Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "extension response exceeds 1 MiB",
                )),
                Err(error) => Err(error),
            };
            let failed = line.is_err();
            if tx.send(BridgeOutput::Worker(line)).is_err() || failed {
                break;
            }
        }
    });

    let mut stdin = match WorkerInput::new(
        child.stdin.take().context("extension stdin")?,
        Duration::from_secs(1),
    ) {
        Ok(stdin) => stdin,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error).context("configure extension stdin");
        }
    };
    let oauth_cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut oauth_reservations = crate::oauth::LoopbackReservations::default();
    let mut http_requests = crate::extension_http::Requests::default();
    let processes = std::sync::Arc::new(crate::extension_process::Processes::default());
    let child = std::sync::Arc::new(std::sync::Mutex::new(child));
    let (safety_done, safety_wait) = mpsc::channel();
    let safety_thread = if _store_lock.is_some() {
        let directory = directory.clone();
        let child = child.clone();
        let processes = processes.clone();
        Some(thread::spawn(move || {
            loop {
                match safety_wait.recv_timeout(Duration::from_secs(15)) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if let Err(error) = crate::extension_safety::check_archive(&directory) {
                    processes.cancel_all();
                    // Keep the Child owned until cleanup, so the PID cannot be reused.
                    let _ = child.lock().unwrap().kill();
                    return Err(error);
                }
            }
        }))
    } else { None };
    let mut sql_databases = crate::extension_sql::Databases::default();
    let mut quick_look = QuickLook::default();
    let mut host_tasks = Vec::new();
    let result = (|| {
        let mut deadline = Instant::now() + TIMEOUT;
        let ready = receive(&rx, deadline)?.0;
        if ready["type"] != "ready" || ready["protocol"] != 1 {
            bail!("extension bridge did not announce protocol 1");
        }
        let mode = ready["manifest"]["commands"]
            .as_array()
            .and_then(|commands| commands.iter().find(|item| item["name"] == command))
            .and_then(|item| item["mode"].as_str());
        if initial.is_none() && !matches!(mode, Some("no-view" | "view" | "menu-bar")) {
            bail!("command is missing or has an unsupported mode");
        }
        let mut request = initial
            .unwrap_or_else(|| json!({"type":"invoke", "request_id":"1", "command":command}));
        request["preferences"] = preference_values.clone();
        request["raycastVersion"] = host_environment["raycastVersion"].clone();
        request["appearance"] = host_environment["appearance"].clone();
        request["textSize"] = host_environment["textSize"].clone();
        request["isDevelopment"] = host_environment["isDevelopment"].clone();
        if let Some(launch) = launch {
            request["arguments"] = launch["arguments"].clone();
            request["draftValues"] = launch["draftValues"].clone();
            request["launchContext"] = launch["context"].clone();
            request["launchType"] = launch["type"].clone();
        }
        writeln!(stdin, "{request}")?;
        let has_controls = controls.is_some();
        if let Some(controls_rx) = controls {
            let control_tx = ai_tx.clone();
            thread::spawn(move || {
                while let Ok(control) = controls_rx.recv() {
                    if control_tx.send(BridgeOutput::Control(control)).is_err() {
                        return;
                    }
                }
                let _ = control_tx.send(BridgeOutput::ControlDisconnected);
            });
        }
        let mut response_bytes = 0usize;
        let mut request_count = 1usize;
        let mut started = false;
        let mut action_deadline = None;
        let mut pending_hud_action_deadline: Option<Instant> = None;
        let mut no_view_finished = false;
        let mut hud_action_count: u64 = 0;
        let mut dispatched_hud_count: Option<u64> = None;
        let mut deferred_controls: std::collections::VecDeque<Value> =
            std::collections::VecDeque::new();
        let mut approved_launches = Vec::new();
        let mut selected_file_paths = HashSet::new();
        loop {
            oauth_reservations.prune();
            let _ = quick_look.poll();
            if has_controls
                && ((!started && Instant::now() >= deadline)
                    || action_deadline.is_some_and(|until| Instant::now() >= until))
            {
                bail!("extension timed out");
            }
            if has_controls
                && no_view_finished
                && action_deadline.is_none()
                && pending_hud_action_deadline.is_some_and(|until| Instant::now() >= until)
            {
                return Ok(());
            }
            if has_controls && action_deadline.is_none() {
                if let Some(mut control) = deferred_controls.pop_front() {
                    if control["type"] == "toast_action" {
                        dispatched_hud_count = Some(hud_action_count);
                    }
                    request_count += 1;
                    control["request_id"] = json!(request_count.to_string());
                    writeln!(stdin, "{control}")?;
                    action_deadline = Some(Instant::now() + TIMEOUT);
                }
            }
            let (message, from_host) = if has_controls {
                let wait_for = if !started {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        bail!("extension timed out");
                    }
                    remaining
                } else if let Some(until) = action_deadline {
                    let remaining = until.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        bail!("extension timed out");
                    }
                    remaining
                } else if no_view_finished {
                    if let Some(until) = pending_hud_action_deadline {
                        let remaining = until.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Ok(());
                        }
                        remaining
                    } else {
                        return Ok(());
                    }
                } else {
                    // Idle interactive session: wake immediately (<1ms) on any control,
                    // worker message, host result, or worker exit; only wake periodically
                    // to prune stale OAuth loopback reservations (or faster while Quick Look is open).
                    if quick_look.is_open() {
                        Duration::from_millis(200)
                    } else {
                        Duration::from_secs(5)
                    }
                };
                match rx.recv_timeout(wait_for) {
                    Ok(BridgeOutput::Control(control)) => {
                        if !control["type"].as_str().is_some_and(supported_control) {
                            bail!("unsupported extension control");
                        }
                        // Only the trusted native FilePicker path may create a
                        // read grant. A worker stdout message is never
                        // accepted as proof of user selection.
                        if control["type"] == "field" && control["file_picker"] == true {
                            grant_file_read_paths(
                                &json!({"paths": control["value"].clone()}),
                                &mut selected_file_paths,
                            )?;
                        }
                        if control["type"] == "close" {
                            return Ok(());
                        }
                        deferred_controls.push_back(control);
                        continue;
                    }
                    Ok(BridgeOutput::ControlDisconnected) => return Ok(()),
                    Ok(BridgeOutput::WorkerClosed) => bail!("extension bridge exited"),
                    Ok(output) => parse_bridge_output(output)?,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if !started || action_deadline.is_some() {
                            bail!("extension timed out");
                        }
                        if no_view_finished
                            && pending_hud_action_deadline
                                .is_some_and(|until| Instant::now() >= until)
                        {
                            return Ok(());
                        }
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => bail!("extension bridge exited"),
                }
            } else {
                receive(&rx, deadline)?
            };
            if from_host {
                writeln!(stdin, "{message}")?;
                continue;
            }
            response_bytes += message.to_string().len();
            if response_bytes > 4 * 1_048_576 {
                bail!("extension output exceeds 4 MiB");
            }
            match message["type"].as_str() {
                Some("tool_confirmation") => {
                    let confirmation = &message["confirmation"];
                    let title = confirmation["message"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| crate::i18n::text("Allow extension tool?"));
                    // Raycast's Tool.Confirmation image is an ImageLike value;
                    // the host alert already handles both regular image sources
                    // and file-icon sources through its normal icon resolver.
                    let confirmation_icon = confirmation["image"]
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| {
                            confirmation["image"]["fileIcon"]
                                .as_str()
                                .map(str::to_owned)
                        });
                    let details = confirmation["info"]
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| {
                                    let name = item["name"].as_str()?;
                                    let value = item["value"].as_str()?;
                                    Some(format!("{name}: {value}"))
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default();
                    let answer = confirm_alert(
                        &json!({
                            "title": title,
                            "message": if details.is_empty() { crate::i18n::text(&format!("Tool {} requested permission.", message["tool"].as_str().unwrap_or("unknown"))) } else { details },
                            "primaryTitle":crate::i18n::text("Allow"),
                            "dismissTitle":crate::i18n::text("Cancel"),
                            "primaryStyle": if confirmation["style"] == "destructive" { "destructive" } else { "default" },
                            "dismissStyle": "cancel",
                            "icon": confirmation_icon
                        }),
                        &storage,
                        &directory,
                    )?;
                    writeln!(
                        stdin,
                        "{}",
                        json!({"type":"tool_confirmation_result", "request_id":message["request_id"], "approved":answer == true})
                    )?;
                    deadline = Instant::now() + TIMEOUT;
                }
                Some("launch_command") => {
                    let approved = approved_launches
                        .iter()
                        .position(|launch| launch == &message["launch"])
                        .context("command launch was not authorized by the host")?;
                    approved_launches.remove(approved);
                    launch_command(&message["launch"], &directory, events.as_ref(), true)?;
                }
                Some("diagnostic") => {
                    save_diagnostic(&data, &directory, command, &message)?;
                }
                Some("result") if message["request_id"] == "1" => {
                    started = true;
                    if message["ok"] == true {
                        if let Some(events) = &events {
                            let _ = events.send(message);
                        }
                        // Headless callers consume the first result and then
                        // close the worker. Interactive hosts keep view and
                        // menu-bar sessions alive for controls/effects, and
                        // briefly keep no-view sessions alive when an
                        // actionable HUD is awaiting user click.
                        if !has_controls
                            || (mode == Some("no-view") && pending_hud_action_deadline.is_none())
                        {
                            return Ok(());
                        }
                        if mode == Some("no-view") {
                            no_view_finished = true;
                        }
                        continue;
                    }
                    bail!(
                        "extension failed: {}",
                        message["error"].as_str().unwrap_or("unknown error")
                    );
                }
                Some("result") if has_controls => {
                    action_deadline = None;
                    if message["ok"] != true {
                        if let Some(events) = &events {
                            let _ = events.send(message);
                        }
                    }
                    if no_view_finished
                        && deferred_controls.is_empty()
                        && dispatched_hud_count == Some(hud_action_count)
                    {
                        return Ok(());
                    }
                }
                Some(
                    "toast"
                    | "toast_hide"
                    | "hud"
                    | "window_closed"
                    | "view"
                    | "focus_request"
                    | "field_reset"
                    | "search_clear_request"
                    | "create_entry",
                ) => {
                    if message["type"] == "hud" && crate::notification::has_actions(&message) {
                        hud_action_count += 1;
                        pending_hud_action_deadline = Some(Instant::now() + Duration::from_secs(10));
                    }
                    if let Some(events) = &events {
                        if events.send(message).is_err() {
                            return Ok(());
                        }
                    } else {
                        println!("{message}");
                    }
                }
                Some("host_call") => {
                    crate::extension_safety::check_archive(&directory)?;
                    if matches!(
                        message["method"].as_str(),
                        Some(
                            "process_exec"
                                | "apple_script"
                                | "http_fetch"
                                | "oauth_authorize"
                                | "ai_ask"
                        )
                    ) && !host_task_available(&mut host_tasks)
                    {
                        writeln!(
                            stdin,
                            "{}",
                            json!({"type":"host_result", "call_id":message["call_id"], "ok":false, "error":"too many pending host operations"})
                        )?;
                        continue;
                    }
                    if matches!(
                        message["method"].as_str(),
                        Some("process_exec" | "apple_script")
                    ) {
                        let call_id = message["call_id"].clone();
                        let method = message["method"].as_str().unwrap().to_owned();
                        let payload = message["payload"].clone();
                        let approved =
                            approve_sensitive_operation(&method, &payload, &storage, &directory);
                        if !matches!(approved, Ok(true)) {
                            let error = match approved {
                                Ok(_) => "Process execution was declined".to_owned(),
                                Err(error) => error.to_string(),
                            };
                            writeln!(
                                stdin,
                                "{}",
                                json!({"type":"host_result", "call_id":call_id, "ok":false,"error":error})
                            )?;
                            deadline = Instant::now() + TIMEOUT;
                            continue;
                        }
                        let processes = processes.clone();
                        let tx = ai_tx.clone();
                        host_tasks.push(thread::spawn(move || {
                            let answer = if method == "apple_script" {
                                processes.start_apple_script(&payload)
                            } else {
                                processes.start(&payload)
                            };
                            let response = match answer {
                                Ok(value) => {
                                    json!({"type":"host_result", "call_id":call_id, "ok":true,"value":value})
                                }
                                Err(error) => {
                                    json!({"type":"host_result", "call_id":call_id, "ok":false,"error":error.to_string()})
                                }
                            };
                            let _ = tx.send(BridgeOutput::Host(response));
                        }));
                        deadline = Instant::now() + Duration::from_secs(125);
                        if action_deadline.is_some() {
                            action_deadline = Some(deadline);
                        }
                        continue;
                    }
                    if message["method"] == "quick_look" {
                        let result = decode_path(&message["payload"]["path"])
                            .and_then(|path| quick_look.toggle(&path));
                        let response = match result {
                            Ok(()) => {
                                json!({"type":"host_result", "call_id":message["call_id"], "ok":true, "value":null})
                            }
                            Err(error) => {
                                json!({"type":"host_result", "call_id":message["call_id"], "ok":false, "error":error.to_string()})
                            }
                        };
                        writeln!(stdin, "{response}")?;
                        deadline = Instant::now() + TIMEOUT;
                        continue;
                    }
                    if message["method"] == "process_cancel" {
                        let response = match processes.cancel(&message["payload"]) {
                            Ok(value) => {
                                json!({"type":"host_result", "call_id":message["call_id"],"ok":true,"value":value})
                            }
                            Err(error) => {
                                json!({"type":"host_result", "call_id":message["call_id"],"ok":false,"error":error.to_string()})
                            }
                        };
                        writeln!(stdin, "{response}")?;
                        continue;
                    }
                    if message["method"] == "sql_query" {
                        let result = sql_databases.query(&message["payload"], |path, priming| {
                            let source: Value = serde_json::from_slice(&fs::read(directory.join("package.json"))?)?;
                            Ok(confirm_alert(&json!({"title":crate::i18n::text("Allow database read?"),
                                "message":crate::i18n::text(&format!("Extension {} wants to read {}.\n{}\nOnly read-only queries are allowed. Access lasts for this command session.",
                                    source["name"].as_str().unwrap_or("Unknown"), path.display(), priming)),
                                "primaryTitle":crate::i18n::text("Allow"), "dismissTitle":crate::i18n::text("Cancel"), "primaryStyle":"default", "dismissStyle":"cancel"}),
                                &storage, &directory)? == true)
                        });
                        let response = match result {
                            Ok(value) => {
                                json!({"type":"host_result", "call_id":message["call_id"], "ok":true, "value":value})
                            }
                            Err(error) => {
                                json!({"type":"host_result", "call_id":message["call_id"], "ok":false, "error":error.to_string()})
                            }
                        };
                        writeln!(stdin, "{response}")?;
                        deadline = Instant::now() + TIMEOUT;
                        continue;
                    }
                    if message["method"] == "http_fetch" {
                        let call_id = message["call_id"].clone();
                        let streaming = message["payload"]["stream"] == true;
                        let allow_private = crate::extension_http::env_allows_private_network();
                        let request = match http_requests
                            .start_with_private_network(&message["payload"], allow_private)
                        {
                            Ok(request) => request,
                            Err(error) => {
                                writeln!(
                                    stdin,
                                    "{}",
                                    json!({"type":"host_result", "call_id":call_id, "ok":false, "error":error.to_string()})
                                )?;
                                continue;
                            }
                        };
                        let tx = ai_tx.clone();
                        host_tasks.push(thread::spawn(move || {
                            let answer = if streaming {
                                request.run_stream(|chunk| {
                                    tx.send(BridgeOutput::Host(json!({"type":"host_chunk", "call_id":call_id, "value":chunk})))
                                        .map_err(|_| anyhow::anyhow!("extension session closed"))
                                })
                            } else {
                                request.run()
                            };
                            let result = match answer {
                                Ok(value) => {
                                    json!({"type":"host_result", "call_id":call_id, "ok":true, "value":value})
                                }
                                Err(error) => {
                                    json!({"type":"host_result", "call_id":call_id, "ok":false, "error":error.to_string()})
                                }
                            };
                            let _ = tx.send(BridgeOutput::Host(result));
                        }));
                        deadline = Instant::now() + Duration::from_secs(20);
                        if action_deadline.is_some() {
                            action_deadline = Some(deadline);
                        }
                        continue;
                    }
                    if message["method"] == "http_cancel" {
                        let response = match http_requests.cancel(&message["payload"]) {
                            Ok(value) => {
                                json!({"type":"host_result", "call_id":message["call_id"], "ok":true, "value":value})
                            }
                            Err(error) => {
                                json!({"type":"host_result", "call_id":message["call_id"], "ok":false, "error":error.to_string()})
                            }
                        };
                        writeln!(stdin, "{response}")?;
                        continue;
                    }
                    if message["method"] == "oauth_prepare_loopback" {
                        let answer = oauth_reservations.prepare(&message["payload"]);
                        let response = match answer {
                            Ok(value) => json!({"type":"host_result","call_id":message["call_id"],"ok":true,"value":value}),
                            Err(error) => json!({"type":"host_result","call_id":message["call_id"],"ok":false,"error":error.to_string()}),
                        };
                        writeln!(stdin, "{response}")?;
                        continue;
                    }
                    if message["method"] == "oauth_authorize" {
                        let call_id = message["call_id"].clone();
                        let payload = message["payload"].clone();
                        let tx = ai_tx.clone();
                        let cancelled = oauth_cancelled.clone();
                        let reserved = oauth_reservations.take(&payload);
                        host_tasks.push(thread::spawn(move || {
                            let answer = reserved.and_then(|listener| crate::oauth::authorize_reserved(&payload, &cancelled, listener));
                            let response = match answer {
                                Ok(value) => {
                                    json!({"type":"host_result", "call_id":call_id, "ok":true, "value":value})
                                }
                                Err(error) => {
                                    json!({"type":"host_result", "call_id":call_id, "ok":false, "error":error.to_string()})
                                }
                            };
                            let _ = tx.send(BridgeOutput::Host(response));
                        }));
                        deadline = Instant::now() + Duration::from_secs(125);
                        if action_deadline.is_some() {
                            action_deadline = Some(deadline);
                        }
                        continue;
                    }

                    if message["method"] == "ai_ask" {
                        let call_id = message["call_id"].clone();
                        let payload = message["payload"].clone();
                        let tx = ai_tx.clone();
                        host_tasks.push(thread::spawn(move || {
                            let answer = ai_ask(&payload, |chunk| {
                                tx.send(BridgeOutput::Host(
                                    json!({"type":"host_chunk", "call_id":call_id, "value":chunk}),
                                ))
                                .map_err(|_| anyhow::anyhow!("extension session closed"))?;
                                Ok(())
                            });
                            let result = match answer {
                                Ok(value) => {
                                    json!({"type":"host_result", "call_id":call_id, "ok":true, "value":value})
                                }
                                Err(error) => {
                                    json!({"type":"host_result", "call_id":call_id, "ok":false, "error":error.to_string()})
                                }
                            };
                            let _ = tx.send(BridgeOutput::Host(result));
                        }));
                        deadline = Instant::now() + Duration::from_secs(65);
                        if action_deadline.is_some() {
                            action_deadline = Some(deadline);
                        }
                        continue;
                    }
                    if message["method"] == "file_read_grant" {
                        let response = json!({"type":"host_result", "call_id":message["call_id"], "ok":false, "error":"FilePicker grants are only issued by the native picker"});
                        writeln!(stdin, "{response}")?;
                        deadline = Instant::now() + TIMEOUT;
                        continue;
                    }
                    if message["method"] == "file_read" {
                        let value = read_granted_file(&message["payload"], &selected_file_paths);
                        let response = match value {
                            Ok(value) => {
                                json!({"type":"host_result", "call_id":message["call_id"], "ok":true, "value":value})
                            }
                            Err(error) => {
                                json!({"type":"host_result", "call_id":message["call_id"], "ok":false, "error":error.to_string()})
                            }
                        };
                        writeln!(stdin, "{response}")?;
                        deadline = Instant::now() + TIMEOUT;
                        continue;
                    }
                    let response = match if message["method"] == "launch_command" {
                        if approved_launches.len() >= 64 {
                            Err(anyhow::anyhow!("too many pending command launches"))
                        } else {
                            launch_command(&message["payload"], &directory, events.as_ref(), false)
                                .inspect(|_| {
                                    if message["payload"]["type"] == "userInitiated" {
                                        approved_launches.push(message["payload"].clone());
                                    }
                                })
                        }
                    } else if message["method"] == "update_command_metadata" {
                        update_command_metadata(&data, &directory, command, &message["payload"])
                            .inspect(|_| {
                                if let Some(events) = &events {
                                    let _ = events.send(json!({"type":"command_metadata_updated"}));
                                }
                            })
                    } else {
                        host_call(
                            &message,
                            selected_text.as_deref(),
                            &directory,
                            command,
                            &storage,
                            &data,
                        )
                    } {
                        Ok(value) => {
                            json!({"type":"host_result", "call_id":message["call_id"], "ok":true, "value":value})
                        }
                        Err(error) => {
                            json!({"type":"host_result", "call_id":message["call_id"], "ok":false, "error":error.to_string()})
                        }
                    };
                    writeln!(stdin, "{response}")?;
                    // Time spent in a host-owned dialog is user interaction, not extension execution.
                    deadline = Instant::now() + TIMEOUT;
                    if action_deadline.is_some() {
                        action_deadline = Some(deadline);
                    }
                }
                _ => bail!("unexpected extension bridge message: {message}"),
            }
        }
    })();
    oauth_cancelled.store(true, std::sync::atomic::Ordering::Release);
    processes.cancel_all();
    drop(http_requests);
    drop(quick_look);
    // Unmount React before terminating the untrusted worker so debounced cache
    // writes can finish. Never execute new host operations during shutdown.
    let _ = close_worker(&mut stdin, &rx, Duration::from_secs(1));
    let _ = safety_done.send(());
    let safety_result = safety_thread.map(|watcher| watcher.join().unwrap_or_else(|_| Err(anyhow::anyhow!("store safety monitor failed")))).transpose();
    let mut child = child.lock().unwrap();
    let _ = child.kill();
    let _ = child.wait();
    safety_result?;
    result
}

fn close_worker(
    stdin: &mut impl Write,
    output: &mpsc::Receiver<BridgeOutput>,
    timeout: Duration,
) -> Result<()> {
    writeln!(
        stdin,
        "{}",
        json!({"type":"close", "request_id":"shutdown"})
    )?;
    let deadline = Instant::now() + timeout;
    loop {
        let (message, from_host) = receive(output, deadline)?;
        if from_host {
            continue;
        }
        if message["type"] == "closed" && message["request_id"] == "shutdown" {
            if message["ok"] != true {
                bail!("extension cleanup failed");
            }
            return Ok(());
        }
        if message["type"] == "host_call" {
            writeln!(
                stdin,
                "{}",
                json!({"type":"host_result", "call_id":message["call_id"],
                "ok":false, "error":"extension is closing"})
            )?;
        }
    }
}

fn update_command_metadata(
    data: &Path,
    directory: &Path,
    command: &str,
    payload: &Value,
) -> Result<Value> {
    let subtitle = match payload.get("subtitle") {
        Some(Value::String(value)) if value.len() <= 4096 => Some(value.as_str()),
        Some(Value::Null) => None,
        _ => bail!("command subtitle must be a string or null of at most 4096 bytes"),
    };
    let manifest: Value = serde_json::from_slice(&fs::read(directory.join("package.json"))?)?;
    let name = manifest["name"]
        .as_str()
        .context("extension name required")?;
    let registered = manifest["commands"]
        .as_array()
        .is_some_and(|commands| commands.iter().any(|item| item["name"] == command));
    if !registered {
        bail!("command is not in the extension manifest");
    }
    let id = format!(
        "extension:{:x}:{command}",
        Sha256::digest(directory.to_string_lossy().as_bytes())
    );
    let store = Store::open(&data.join("xcast.sqlite"))?;
    let entry = store
        .get(&id)?
        .context("extension command is not registered")?;
    let target: ExtensionTarget = serde_json::from_str(&entry.target)?;
    if entry.kind != EntryKind::Extension
        || target.directory != directory
        || target.command != command
    {
        bail!("extension command identity mismatch");
    }
    store.update_extension_subtitle(&id, subtitle, &format!("{name} · extension"))?;
    Ok(Value::Null)
}

#[derive(Debug, PartialEq, Eq)]
enum AxSelectedText {
    Text(String),
    BlockedSecure,
    None,
}

#[cfg(target_os = "macos")]
mod macos_ax {
    use super::AxSelectedText;
    use std::ffi::c_void;

    type CFTypeRef = *const c_void;
    type CFStringRef = *const c_void;
    type AXUIElementRef = *const c_void;
    type AXValueRef = *const c_void;
    type CFTypeID = usize;
    type CFIndex = isize;
    type AXError = i32;

    const K_AX_ERROR_SUCCESS: AXError = 0;
    const K_AX_VALUE_TYPE_CF_RANGE: u32 = 4;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const MAX_SELECTED_TEXT_BYTES: usize = 1_048_576;
    const AX_LOOKUP_TIMEOUT_SECS: f32 = 0.08;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CFRange {
        location: CFIndex,
        length: CFIndex,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
        fn CFStringGetTypeID() -> CFTypeID;
        fn CFStringCreateWithBytes(
            alloc: CFTypeRef,
            bytes: *const u8,
            num_bytes: CFIndex,
            encoding: u32,
            is_external_representation: u8,
        ) -> CFStringRef;
        fn CFStringGetLength(the_string: CFStringRef) -> CFIndex;
        fn CFStringGetBytes(
            the_string: CFStringRef,
            range: CFRange,
            encoding: u32,
            loss_byte: u8,
            is_external_representation: u8,
            buffer: *mut u8,
            max_buf_len: CFIndex,
            used_buf_len: *mut CFIndex,
        ) -> CFIndex;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
        fn AXUIElementGetTypeID() -> CFTypeID;
        fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        fn AXUIElementCreateSystemWide() -> AXUIElementRef;
        fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut i32) -> AXError;
        fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout_in_seconds: f32) -> AXError;
        fn AXUIElementCopyAttributeValue(
            element: AXUIElementRef,
            attribute: CFStringRef,
            value: *mut CFTypeRef,
        ) -> AXError;
        fn AXUIElementCopyParameterizedAttributeValue(
            element: AXUIElementRef,
            parameterized_attribute: CFStringRef,
            parameter: CFTypeRef,
            result: *mut CFTypeRef,
        ) -> AXError;
        fn AXValueGetTypeID() -> CFTypeID;
        fn AXValueGetType(value: AXValueRef) -> u32;
        fn AXValueGetValue(value: AXValueRef, the_type: u32, value_ptr: *mut c_void) -> u8;
    }

    struct CfOwned(CFTypeRef);

    impl CfOwned {
        fn new(ptr: CFTypeRef) -> Option<Self> {
            (!ptr.is_null()).then_some(Self(ptr))
        }

        fn as_ptr(&self) -> CFTypeRef {
            self.0
        }
    }

    impl Drop for CfOwned {
        fn drop(&mut self) {
            unsafe { CFRelease(self.0) };
        }
    }

    unsafe fn cf_string(text: &str) -> Option<CfOwned> {
        CfOwned::new(CFStringCreateWithBytes(
            std::ptr::null(),
            text.as_ptr(),
            text.len() as CFIndex,
            K_CF_STRING_ENCODING_UTF8,
            0,
        ))
    }

    unsafe fn cf_string_range_to_rust(
        raw: CFTypeRef,
        range: Option<CFRange>,
        max_bytes: usize,
    ) -> Option<String> {
        if raw.is_null() || CFGetTypeID(raw) != CFStringGetTypeID() {
            return None;
        }
        let cf_str = raw as CFStringRef;
        let total_len = CFStringGetLength(cf_str);
        let range = match range {
            Some(r) => {
                if r.location < 0
                    || r.length <= 0
                    || r.location > total_len
                    || r.length > total_len - r.location
                {
                    return None;
                }
                r
            }
            None => {
                if total_len <= 0 {
                    return Some(String::new());
                }
                CFRange {
                    location: 0,
                    length: total_len,
                }
            }
        };
        if (range.length as usize) > max_bytes {
            return None;
        }
        let mut used_len: CFIndex = 0;
        let converted = CFStringGetBytes(
            cf_str,
            range,
            K_CF_STRING_ENCODING_UTF8,
            0,
            0,
            std::ptr::null_mut(),
            0,
            &mut used_len,
        );
        if converted != range.length || used_len <= 0 || (used_len as usize) > max_bytes {
            return None;
        }
        let mut buf = vec![0u8; used_len as usize];
        let mut written: CFIndex = 0;
        let converted_copy = CFStringGetBytes(
            cf_str,
            range,
            K_CF_STRING_ENCODING_UTF8,
            0,
            0,
            buf.as_mut_ptr(),
            used_len,
            &mut written,
        );
        if converted_copy != range.length || written <= 0 || (written as usize) > buf.len() {
            return None;
        }
        buf.truncate(written as usize);
        String::from_utf8(buf).ok()
    }

    unsafe fn ax_copy_attr(elem: AXUIElementRef, name: &str) -> Option<CfOwned> {
        let key = cf_string(name)?;
        let mut out: CFTypeRef = std::ptr::null();
        if AXUIElementCopyAttributeValue(elem, key.as_ptr(), &mut out) == K_AX_ERROR_SUCCESS {
            CfOwned::new(out)
        } else {
            None
        }
    }

    unsafe fn ax_string_attr(elem: AXUIElementRef, name: &str, max_bytes: usize) -> Option<String> {
        let raw = ax_copy_attr(elem, name)?;
        cf_string_range_to_rust(raw.as_ptr(), None, max_bytes)
    }

    pub(super) fn is_secure_role_or_subrole(role: Option<&str>, subrole: Option<&str>) -> bool {
        role == Some("AXSecureTextField") || subrole == Some("AXSecureTextField")
    }

    pub(super) fn capture_selected_text_in_process(target_pid: Option<u32>) -> AxSelectedText {
        unsafe {
            if AXIsProcessTrusted() == 0 {
                return AxSelectedText::None;
            }
            let self_pid = std::process::id();
            let frontmost_pid = crate::window_lifecycle::frontmost_app_pid();
            let resolved_pid = target_pid
                .filter(|&pid| pid != 0 && pid != self_pid)
                .or(frontmost_pid)
                .or_else(crate::window_lifecycle::last_external_app_pid);
            let Some(pid) = resolved_pid.and_then(|pid| i32::try_from(pid).ok()) else {
                return AxSelectedText::None;
            };

            let focused = (|| -> Option<CfOwned> {
                if let Some(app_elem) = CfOwned::new(AXUIElementCreateApplication(pid)) {
                    let _ = AXUIElementSetMessagingTimeout(app_elem.as_ptr(), AX_LOOKUP_TIMEOUT_SECS);
                    if let Some(raw) = ax_copy_attr(app_elem.as_ptr(), "AXFocusedUIElement") {
                        if CFGetTypeID(raw.as_ptr()) == AXUIElementGetTypeID() {
                            return Some(raw);
                        }
                    }
                }
                if frontmost_pid == Some(pid as u32) {
                    if let Some(sys_elem) = CfOwned::new(AXUIElementCreateSystemWide()) {
                        let _ = AXUIElementSetMessagingTimeout(
                            sys_elem.as_ptr(),
                            AX_LOOKUP_TIMEOUT_SECS,
                        );
                        if let Some(raw) = ax_copy_attr(sys_elem.as_ptr(), "AXFocusedUIElement") {
                            if CFGetTypeID(raw.as_ptr()) == AXUIElementGetTypeID() {
                                let mut focused_pid: i32 = 0;
                                if AXUIElementGetPid(raw.as_ptr(), &mut focused_pid)
                                    == K_AX_ERROR_SUCCESS
                                    && focused_pid != self_pid as i32
                                {
                                    return Some(raw);
                                }
                            }
                        }
                    }
                }
                None
            })();

            let Some(focused) = focused else {
                return AxSelectedText::None;
            };
            let _ = AXUIElementSetMessagingTimeout(focused.as_ptr(), AX_LOOKUP_TIMEOUT_SECS);

            // Never extract text from secure password fields.
            let role = ax_string_attr(focused.as_ptr(), "AXRole", 128);
            let subrole = ax_string_attr(focused.as_ptr(), "AXSubrole", 128);
            if is_secure_role_or_subrole(role.as_deref(), subrole.as_deref()) {
                return AxSelectedText::BlockedSecure;
            }

            if let Some(selected) =
                ax_string_attr(focused.as_ptr(), "AXSelectedText", MAX_SELECTED_TEXT_BYTES)
            {
                if !selected.is_empty() {
                    return AxSelectedText::Text(selected);
                }
            }

            // Fallback for controls that expose AXSelectedTextRange + AXStringForRange / AXValue.
            if let Some(range_val) = ax_copy_attr(focused.as_ptr(), "AXSelectedTextRange") {
                if CFGetTypeID(range_val.as_ptr()) == AXValueGetTypeID()
                    && AXValueGetType(range_val.as_ptr()) == K_AX_VALUE_TYPE_CF_RANGE
                {
                    let mut cf_range = CFRange {
                        location: 0,
                        length: 0,
                    };
                    if AXValueGetValue(
                        range_val.as_ptr(),
                        K_AX_VALUE_TYPE_CF_RANGE,
                        (&mut cf_range as *mut CFRange).cast(),
                    ) != 0
                        && cf_range.location >= 0
                        && cf_range.length > 0
                    {
                        if let Some(param_key) = cf_string("AXStringForRange") {
                            let mut param_out: CFTypeRef = std::ptr::null();
                            if AXUIElementCopyParameterizedAttributeValue(
                                focused.as_ptr(),
                                param_key.as_ptr(),
                                range_val.as_ptr(),
                                &mut param_out,
                            ) == K_AX_ERROR_SUCCESS
                            {
                                if let Some(param_owned) = CfOwned::new(param_out) {
                                    if let Some(ranged) = cf_string_range_to_rust(
                                        param_owned.as_ptr(),
                                        None,
                                        MAX_SELECTED_TEXT_BYTES,
                                    ) {
                                        if !ranged.is_empty() {
                                            return AxSelectedText::Text(ranged);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(full_val) = ax_copy_attr(focused.as_ptr(), "AXValue") {
                            if let Some(slice) = cf_string_range_to_rust(
                                full_val.as_ptr(),
                                Some(cf_range),
                                MAX_SELECTED_TEXT_BYTES,
                            ) {
                                if !slice.is_empty() {
                                    return AxSelectedText::Text(slice);
                                }
                            }
                        }
                    }
                }
            }

            AxSelectedText::None
        }
    }
}

pub fn capture_selected_text_for_pid(target_pid: Option<u32>) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        match macos_ax::capture_selected_text_in_process(target_pid) {
            AxSelectedText::Text(text) => Some(text),
            AxSelectedText::BlockedSecure | AxSelectedText::None => None,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = target_pid;
        None
    }
}

/// Fast in-process AX selected-text capture with optional Cmd+C copy fallback
/// (preserving secure-field blocking even when `allow_copy_fallback` is true).
#[allow(dead_code)]
pub fn capture_selected_text_with_fallback(
    target_pid: Option<u32>,
    allow_copy_fallback: bool,
) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        match macos_ax::capture_selected_text_in_process(target_pid) {
            AxSelectedText::Text(text) => return Some(text),
            AxSelectedText::BlockedSecure => return None,
            AxSelectedText::None => {}
        }
        if !allow_copy_fallback {
            return None;
        }
        match crate::native_apple::capture_selected_text(target_pid, true, None) {
            Ok(cap) if cap.method != "blocked-secure" && !cap.text.is_empty() => Some(cap.text),
            _ => None,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (target_pid, allow_copy_fallback);
        None
    }
}

pub fn capture_selected_text() -> Option<String> {
    capture_selected_text_for_pid(None)
}

/// Return the PID of the application that owns the current keyboard focus.
/// This is captured before XCast activates its launcher and is later used to
/// route `Clipboard.paste({closeMainWindow:false})` safely.
pub fn capture_frontmost_pid() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        crate::window_lifecycle::frontmost_app_pid()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let script = "tell application \"System Events\" to unix id of first application process whose frontmost is true";
        let output = Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(script)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout)
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|pid| *pid != std::process::id())
    }
}

fn resolve_launch_target(
    payload: &Value,
    directory: &Path,
    store: Option<&Store>,
) -> Result<ExtensionTarget> {
    let name = payload["name"].as_str().context("command name required")?;
    let directory = match payload.get("extensionName") {
        None | Some(Value::Null) => directory.to_owned(),
        Some(Value::String(extension)) if !extension.is_empty() => {
            let owner = payload["ownerOrAuthorName"]
                .as_str()
                .filter(|value| !value.is_empty())
                .context("cross-extension launch requires ownerOrAuthorName")?;
            let request = crate::deeplink::Request::Extension {
                owner: owner.to_owned(),
                extension: extension.clone(),
                command: name.to_owned(),
                launch: payload.clone(),
            };
            let entry =
                crate::deeplink::resolve(store.context("extension registry required")?, &request)?;
            serde_json::from_str::<ExtensionTarget>(&entry.target)?.directory
        }
        _ => bail!("invalid extension name"),
    };
    let manifest: Value = serde_json::from_slice(&fs::read(directory.join("package.json"))?)?;
    let target = manifest["commands"]
        .as_array()
        .and_then(|commands| commands.iter().find(|item| item["name"] == name))
        .context("command does not exist")?;
    if !matches!(
        target["mode"].as_str(),
        Some("view" | "no-view" | "menu-bar")
    ) || !directory.join("dist").join(format!("{name}.js")).is_file()
    {
        bail!("command is not enabled or built");
    }
    Ok(ExtensionTarget {
        directory,
        command: name.to_owned(),
    })
}

fn launch_command(
    payload: &Value,
    directory: &Path,
    events: Option<&mpsc::Sender<Value>>,
    dispatch: bool,
) -> Result<Value> {
    let name = payload["name"].as_str().context("command name required")?;
    if !is_valid_entry_name(name) {
        bail!("invalid command name");
    }
    let mode = payload["type"].as_str().context("launch type required")?;
    if mode != "background" && mode != "userInitiated" {
        bail!("invalid launch type");
    }
    if !payload["context"].is_object()
        || !payload["arguments"].is_object()
        || payload["arguments"]
            .as_object()
            .unwrap()
            .values()
            .any(|value| !value.is_string())
        || (!payload["draftValues"].is_null() && !payload["draftValues"].is_object())
        || (!payload["fallbackText"].is_null() && !payload["fallbackText"].is_string())
        || payload.to_string().len() > 65_536
    {
        bail!("invalid launch properties");
    }
    let store = if payload["extensionName"].is_string() {
        Some(Store::open(&xcast_core::default_db_path())?)
    } else {
        None
    };
    let target = resolve_launch_target(payload, directory, store.as_ref())?;
    if !dispatch && target.directory != directory {
        let source: Value = serde_json::from_slice(&fs::read(directory.join("package.json"))?)?;
        let data = xcast_core::default_db_path()
            .parent()
            .context("data directory required")?
            .to_owned();
        let storage = data.join("extensions").join(format!(
            "{:x}",
            Sha256::digest(directory.to_string_lossy().as_bytes())
        ));
        let approved = confirm_alert(
            &json!({"title":crate::i18n::text("Allow command launch?"),
            "message":crate::i18n::text(&format!("Extension {} wants to run {} / {} / {}.", source["name"].as_str().unwrap_or("Unknown"),
                payload["ownerOrAuthorName"].as_str().unwrap_or(""), payload["extensionName"].as_str().unwrap_or(""), name)),
            "primaryTitle":crate::i18n::text("Allow"), "dismissTitle":crate::i18n::text("Cancel"), "primaryStyle":"default", "dismissStyle":"cancel"}),
            &storage,
            directory,
        )?;
        if approved != true {
            bail!("command launch was cancelled");
        }
    }
    if mode == "background" && !dispatch {
        let manifest: Value =
            serde_json::from_slice(&fs::read(target.directory.join("package.json"))?)?;
        let menu_bar = manifest["commands"].as_array().is_some_and(|commands| {
            commands
                .iter()
                .any(|command| command["name"] == name && command["mode"] == "menu-bar")
        });
        if let Some(events) = events.filter(|_| menu_bar) {
            events.send(
                json!({"type":"launch_command", "name":name, "target":target, "launch":payload}),
            )?;
            return Ok(Value::Null);
        }
        let directory = target.directory;
        let name = name.to_owned();
        let launch = payload.clone();
        thread::spawn(move || {
            if let Err(error) = run_inner(&directory, &name, None, None, None, Some(launch), None) {
                eprintln!("background extension command failed: {error:#}");
            }
        });
    } else if mode == "userInitiated" && dispatch {
        let events = events.context("user-initiated launch needs an interactive host")?;
        events.send(
            json!({"type":"launch_command", "name":name, "target":target, "launch":payload}),
        )?;
    } else if mode == "userInitiated" && events.is_none() {
        bail!("user-initiated launch needs an interactive host");
    }
    Ok(Value::Null)
}

fn save_diagnostic(data: &Path, directory: &Path, command: &str, message: &Value) -> Result<()> {
    let kind = message["kind"]
        .as_str()
        .context("diagnostic kind required")?;
    if kind != "exception" && kind != "memory" {
        bail!("invalid diagnostic kind");
    }
    let detail = message["detail"]
        .as_str()
        .context("diagnostic detail required")?;
    if detail.len() > 16_384 {
        bail!("diagnostic is too large");
    }
    let path = data.join("diagnostics.jsonl");
    let record = json!({"time": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs(),
        "extension": directory.display().to_string(), "command": command, "kind": kind, "detail": detail});
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&path)?;
    writeln!(file, "{record}")?;
    Ok(())
}

fn preference_record(storage: &Path) -> Result<Value> {
    let path = storage.join("preferences.json");
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            bail!("invalid preference file")
        }
        Ok(metadata) if metadata.len() > 1_048_576 => bail!("preference file exceeds 1 MiB"),
        Ok(_) => Ok(serde_json::from_slice(&fs::read(path)?)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(error) => Err(error.into()),
    }
}

fn effective_preferences(storage: &Path, command: &str) -> Result<Value> {
    let record = preference_record(storage)?;
    let mut values = serde_json::Map::new();
    for scope in [&record["extension"], &record["commands"][command]] {
        if let Some(object) = scope.as_object() {
            values.extend(object.clone());
        }
    }
    Ok(Value::Object(values))
}

fn platform_preference_default(declaration: &Value) -> Option<Value> {
    let default = declaration.get("default")?;
    if let Some(platform_defaults) = default.as_object() {
        platform_defaults.get("macOS").cloned()
    } else {
        Some(default.clone())
    }
}

fn preference_keychain_service(directory: &Path) -> String {
    format!(
        "xcast.preferences.{:x}",
        Sha256::digest(directory.to_string_lossy().as_bytes())
    )
}

fn preference_keychain_account(scope: &str, command: &str, name: &str) -> String {
    format!(
        "{}:{:x}",
        scope,
        Sha256::digest(format!("{command}\0{name}").as_bytes())
    )
}

fn preference_keychain_get(
    directory: &Path,
    scope: &str,
    command: &str,
    name: &str,
) -> Result<Option<String>> {
    let service = preference_keychain_service(directory);
    let account = preference_keychain_account(scope, command, name);
    match security_framework::passwords::get_generic_password(&service, &account) {
        Ok(bytes) => Ok(Some(
            String::from_utf8(bytes).context("invalid Keychain preference")?,
        )),
        Err(error) if error.code() == -25300 => Ok(None),
        Err(error) => Err(error).context("preference Keychain lookup failed"),
    }
}

fn preference_keychain_set(
    directory: &Path,
    scope: &str,
    command: &str,
    name: &str,
    value: &str,
) -> Result<()> {
    let service = preference_keychain_service(directory);
    let account = preference_keychain_account(scope, command, name);
    security_framework::passwords::set_generic_password(&service, &account, value.as_bytes())
        .context("preference Keychain storage failed")
}

fn host_environment_payload() -> Value {
    let appearance = match env::var("XCAST_APPEARANCE").ok().as_deref() {
        Some("light") => "light",
        _ => "dark",
    };
    let text_size = match env::var("XCAST_TEXT_SIZE").ok().as_deref() {
        Some("large") => "large",
        _ => "medium",
    };
    let is_development = !matches!(
        env::var("XCAST_DEVELOPMENT").ok().as_deref(),
        Some("0" | "false")
    );
    json!({
        "raycastVersion": env::var("XCAST_RAYCAST_VERSION")
            .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_owned()),
        "appearance": appearance,
        "textSize": text_size,
        "isDevelopment": is_development,
    })
}

fn effective_preferences_for(directory: &Path, storage: &Path, command: &str) -> Result<Value> {
    let mut record = preference_record(storage)?;
    let manifest: Value = serde_json::from_slice(&fs::read(directory.join("package.json"))?)?;
    let saved = effective_preferences(storage, command)?;
    let mut values = serde_json::Map::new();
    let mut migrated = false;
    let mut declarations = Vec::new();
    if let Some(items) = manifest["preferences"].as_array() {
        declarations.extend(items.iter().map(|item| ("extension", item)));
    }
    if let Some(items) = manifest["commands"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["name"] == command))
        .and_then(|item| item["preferences"].as_array())
    {
        declarations.extend(items.iter().map(|item| ("command", item)));
    }
    for (_, declaration) in &declarations {
        if let (Some(name), Some(default)) = (
            declaration["name"].as_str(),
            platform_preference_default(declaration),
        ) {
            values.entry(name.to_owned()).or_insert(default);
        }
    }
    if let Some(saved) = saved.as_object() {
        values.extend(saved.clone());
    }
    for (scope, declaration) in declarations {
        if declaration["type"].as_str() != Some("password") {
            continue;
        }
        let name = declaration["name"]
            .as_str()
            .context("password preference name required")?;
        let object = if scope == "extension" {
            record["extension"].as_object_mut()
        } else {
            record["commands"][command].as_object_mut()
        };
        if let Some(object) = object {
            if let Some(value) = object.get(name).and_then(Value::as_str).map(str::to_owned) {
                preference_keychain_set(directory, scope, command, name, &value)?;
                object.remove(name);
                // Keep the value in this invocation's result. Keychain writes are
                // successful before the security daemon necessarily makes the item
                // visible to a subsequent read (notably under parallel test/workload
                // pressure), and the migrated plaintext is no longer in `record`.
                // The next invocation will read it from Keychain normally.
                values.insert(name.to_owned(), Value::String(value));
                migrated = true;
            }
        }
        if let Some(value) = preference_keychain_get(directory, scope, command, name)? {
            values.insert(name.to_owned(), Value::String(value));
        }
    }
    if migrated {
        save_preference_record(storage, &record)?;
    }
    Ok(Value::Object(values))
}

fn save_preference_record(storage: &Path, record: &Value) -> Result<()> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    let bytes = serde_json::to_vec(record)?;
    if bytes.len() > 1_048_576 {
        bail!("preference file exceeds 1 MiB");
    }
    let temporary = storage.join(format!("preferences-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, storage.join("preferences.json"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn edit_preferences(
    directory: &Path,
    command: &str,
    storage: &Path,
    payload: &Value,
) -> Result<Value> {
    let scope = payload["scope"]
        .as_str()
        .context("preference scope required")?;
    if !matches!(scope, "extension" | "command") {
        bail!("invalid preference scope");
    }
    let manifest: Value = serde_json::from_slice(&fs::read(directory.join("package.json"))?)?;
    let declarations = if scope == "extension" {
        &manifest["preferences"]
    } else {
        &manifest["commands"]
            .as_array()
            .and_then(|items| items.iter().find(|item| item["name"] == command))
            .context("command is not in manifest")?["preferences"]
    };
    let mut record = preference_record(storage)?;
    if !record.is_object() {
        bail!("invalid preference record");
    }
    if scope == "extension" && !record["extension"].is_object() {
        record["extension"] = json!({});
    } else if scope == "command" && !record["commands"][command].is_object() {
        record["commands"][command] = json!({});
    }
    let Some(declarations) = declarations.as_array() else {
        return Ok(Value::Null);
    };
    for declaration in declarations {
        let name = declaration["name"]
            .as_str()
            .context("preference name required")?;
        if !is_valid_entry_name(name) {
            bail!("invalid preference name");
        }
        let title = declaration["title"].as_str().unwrap_or(name);
        let target = if scope == "extension" {
            &record["extension"]
        } else {
            &record["commands"][command]
        };
        let default = platform_preference_default(declaration).unwrap_or(Value::Null);
        let current = target.get(name).unwrap_or(&default);
        let kind = declaration["type"].as_str().unwrap_or("textfield");
        let output = match kind {
            "textfield" | "password" => {
                let script = if kind == "password" {
                    "on run argv\nreturn text returned of (display dialog (item 1 of argv) default answer (item 2 of argv) with hidden answer buttons {item 3 of argv, item 4 of argv} default button (item 4 of argv) cancel button (item 3 of argv))\nend run"
                } else {
                    "on run argv\nreturn text returned of (display dialog (item 1 of argv) default answer (item 2 of argv) buttons {item 3 of argv, item 4 of argv} default button (item 4 of argv) cancel button (item 3 of argv))\nend run"
                };
                let value = current.as_str().unwrap_or("");
                Command::new("/usr/bin/osascript")
                    .arg("-e")
                    .arg(script)
                    .args([title, value, &crate::i18n::text("Cancel"), &crate::i18n::text("Save")])
                    .output()?
            }
            "checkbox" => {
                let script = "on run argv\nreturn button returned of (display dialog (item 1 of argv) buttons {item 3 of argv, item 4 of argv, item 5 of argv} default button (item 2 of argv) cancel button (item 3 of argv))\nend run";
                Command::new("/usr/bin/osascript")
                    .arg("-e")
                    .arg(script)
                    .args([
                        title.to_owned(),
                        if current.as_bool().unwrap_or(false) {
                            crate::i18n::text("On")
                        } else {
                            crate::i18n::text("Off")
                        },
                        crate::i18n::text("Cancel"), crate::i18n::text("Off"), crate::i18n::text("On"),
                    ])
                    .output()?
            }
            "dropdown" => {
                let choices = declaration["data"]
                    .as_array()
                    .context("dropdown preference requires data")?;
                let labels: Vec<_> = choices
                    .iter()
                    .filter_map(|item| item["title"].as_str())
                    .collect();
                if labels.is_empty() {
                    bail!("dropdown preference has no choices");
                }
                let script = "on run argv\nset choices to items 4 thru -1 of argv\nset selected to choose from list choices with title (item 1 of argv) with prompt (item 1 of argv) OK button name (item 2 of argv) cancel button name (item 3 of argv)\nif selected is false then error number -128\nreturn item 1 of selected\nend run";
                Command::new("/usr/bin/osascript")
                    .arg("-e")
                    .arg(script)
                    .arg(title)
                    .arg(crate::i18n::text("Save"))
                    .arg(crate::i18n::text("Cancel"))
                    .args(&labels)
                    .output()?
            }
            _ => bail!("unsupported preference type: {kind}"),
        };
        if !output.status.success() {
            if String::from_utf8_lossy(&output.stderr).contains("(-128)") {
                return Ok(Value::Null);
            }
            bail!(
                "preference editor failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let answer = String::from_utf8(output.stdout)?
            .trim_end_matches('\n')
            .to_owned();
        let value = match kind {
            "checkbox" => Value::Bool(answer == crate::i18n::text("On")),
            "dropdown" => declaration["data"]
                .as_array()
                .and_then(|items| items.iter().find(|item| item["title"] == answer))
                .map(|item| item["value"].clone())
                .context("dropdown answer is not a choice")?,
            _ => Value::String(answer),
        };
        if kind == "password" {
            let value = value.as_str().context("password preference must be text")?;
            preference_keychain_set(directory, scope, command, name, value)?;
            if scope == "extension" {
                record["extension"]
                    .as_object_mut()
                    .map(|object| object.remove(name));
            } else {
                record["commands"][command]
                    .as_object_mut()
                    .map(|object| object.remove(name));
            }
        } else if scope == "extension" {
            record["extension"][name] = value;
        } else {
            record["commands"][command][name] = value;
        }
        save_preference_record(storage, &record)?;
    }
    Ok(Value::Null)
}

fn alert_choice_path(storage: &Path, fields: &[&str; 6]) -> PathBuf {
    let mut hasher = Sha256::new();
    for field in fields {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field.as_bytes());
    }
    storage.join(format!("alert-choice-{:x}.json", hasher.finalize()))
}

fn saved_alert_choice(path: &Path) -> Result<Option<bool>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            bail!("invalid alert choice file")
        }
        Ok(metadata) if metadata.len() > 16 => bail!("invalid alert choice file"),
        Ok(_) => Ok(Some(serde_json::from_slice::<bool>(&fs::read(path)?)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn save_alert_choice(path: &Path, choice: bool) -> Result<()> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(if choice { b"true" } else { b"false" })?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn approve_sensitive_operation(
    method: &str,
    payload: &Value,
    storage: &Path,
    directory: &Path,
) -> Result<bool> {
    let allowed = confirm_alert(
        &sensitive_operation_alert(method, payload, directory)?, storage, directory,
    )? == true;
    crate::extension_safety::check_archive(directory)?;
    Ok(allowed)
}

fn sensitive_operation_alert(method: &str, payload: &Value, directory: &Path) -> Result<Value> {
    let mut details = serde_json::Map::new();
    for key in [
        "file",
        "arguments",
        "script",
        "language",
        "cwd",
        "env",
        "shell",
        "input",
        "timeout",
        "target",
        "application",
        "paths",
    ] {
        if let Some(value) = payload.get(key) {
            details.insert(key.to_owned(), value.clone());
        }
    }
    let details = serde_json::to_string_pretty(&details)?;
    let message = crate::i18n::text(&format!(
        "Extension at {} requests {}.\nThis runs as your macOS user, with access beyond the extension sandbox. Approval applies only to this invocation.\n\n{}",
        directory.display(),
        if method == "trash" {
            crate::i18n::text("moving the listed paths to Trash")
        } else if method == "open" {
            crate::i18n::text("opening a file, application, or URL handler")
        } else if method == "apple_script" {
            crate::i18n::text("AppleScript execution")
        } else {
            crate::i18n::text("process execution")
        },
        details
    ));
    if message.len() > 4096 {
        bail!(
            "Execution request is too large to display completely in the approval dialog (4 KiB limit)"
        );
    }
    Ok(
        json!({"title": if method == "trash" { crate::i18n::text("Move extension files to Trash?") } else { crate::i18n::text("Allow extension execution?") },
        "message":message, "primaryTitle":if method == "trash" { crate::i18n::text("Move to Trash") } else { crate::i18n::text("Run") },
        "dismissTitle":crate::i18n::text("Cancel"), "primaryStyle":if method == "trash" { "destructive" } else { "default" }, "dismissStyle":"cancel"}),
    )
}

fn confirm_alert(payload: &Value, storage: &Path, directory: &Path) -> Result<Value> {
    let title = payload["title"].as_str().context("alert title required")?;
    let message = payload["message"]
        .as_str()
        .context("alert message required")?;
    let primary = payload["primaryTitle"]
        .as_str()
        .context("primary action title required")?;
    let dismiss = payload["dismissTitle"]
        .as_str()
        .context("dismiss action title required")?;
    let primary_style = payload["primaryStyle"]
        .as_str()
        .context("primary action style required")?;
    let dismiss_style = payload["dismissStyle"]
        .as_str()
        .context("dismiss action style required")?;
    if title.is_empty()
        || primary.is_empty()
        || dismiss.is_empty()
        || primary == dismiss
        || [title, message, primary, dismiss]
            .iter()
            .any(|value| value.len() > 4096)
        || !matches!(primary_style, "default" | "cancel" | "destructive")
        || !matches!(dismiss_style, "default" | "cancel" | "destructive")
    {
        bail!("invalid alert options");
    }
    let remember = payload["rememberUserChoice"] == true;
    let path = alert_choice_path(
        storage,
        &[
            title,
            message,
            primary,
            dismiss,
            primary_style,
            dismiss_style,
        ],
    );
    if remember {
        if let Some(choice) = saved_alert_choice(&path)? {
            return Ok(Value::Bool(choice));
        }
    }
    let image_cache =
        std::env::temp_dir().join(format!("xcast-alert-image-{}", uuid::Uuid::new_v4()));
    let resolve_icon = |source: &str| {
        super::resolve_extension_icon(directory, source).or_else(|| {
            super::remote_image::valid_source(source)
                .then(|| super::remote_image::load(source, &image_cache).ok())
                .flatten()
                .map(|path| path.to_string_lossy().into_owned())
        })
    };
    let icon = payload["icon"]
        .as_str()
        .and_then(resolve_icon)
        .or_else(|| payload["iconFallback"].as_str().and_then(resolve_icon));
    let icon = match (
        icon,
        payload["iconTint"]
            .as_str()
            .and_then(super::grid_color_rgba),
    ) {
        (Some(path), Some(color)) => Some(
            super::tinted_image::render_rgba(Path::new(&path), color, &image_cache)
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or(path),
        ),
        (icon, _) => icon,
    };
    let output = {
        let _guard = crate::window_lifecycle::suppress_inactive_hide();
        Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(include_str!("alert.applescript"))
            .args([
                title,
                message,
                primary,
                dismiss,
                if remember { "true" } else { "false" },
                primary_style,
                dismiss_style,
                icon.as_deref().unwrap_or(""),
            ])
            .output()
    };
    let _ = fs::remove_dir_all(image_cache);
    let output = output?;
    crate::extension_safety::check_archive(directory)?;
    if !output.status.success() {
        if String::from_utf8_lossy(&output.stderr).contains("(-128)") {
            return Ok(Value::Bool(false));
        }
        bail!(
            "alert failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let answer = String::from_utf8(output.stdout)?;
    let answer = answer.trim();
    let (choice, checked) = answer.split_once(',').context("invalid alert response")?;
    if !matches!(choice, "true" | "false") || !matches!(checked, "true" | "false") {
        bail!("invalid alert response");
    }
    let choice = choice == "true";
    if remember && checked == "true" {
        save_alert_choice(&path, choice)?;
    }
    Ok(Value::Bool(choice))
}

use std::os::unix::ffi::{OsStrExt, OsStringExt};

pub(crate) fn encode_path(path: &Path) -> Value {
    match path.to_str() {
        Some(text) => json!(text),
        None => {
            json!({"base64": base64::engine::general_purpose::STANDARD.encode(path.as_os_str().as_bytes())})
        }
    }
}

pub(crate) fn decode_path(value: &Value) -> Result<PathBuf> {
    let bytes = if let Some(path) = value.as_str() {
        path.as_bytes().to_vec()
    } else {
        let object = value
            .as_object()
            .context("path must be a string or encoded bytes")?;
        if object.len() != 1 {
            bail!("invalid encoded path");
        }
        let encoded = object
            .get("base64")
            .and_then(Value::as_str)
            .context("invalid encoded path")?;
        if encoded.len() > 5464 {
            bail!("path too long");
        }
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .context("invalid encoded path")?
    };
    if bytes.is_empty() || bytes.len() > 4096 || bytes.contains(&0) {
        bail!("invalid path");
    }
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

fn absolute_path(value: &Value) -> Result<PathBuf> {
    let path = decode_path(value)?;
    if !path.is_absolute() {
        bail!("path must be absolute");
    }
    Ok(path)
}

pub(crate) fn path_from_file_url(value: &str) -> Result<PathBuf> {
    let url = reqwest::Url::parse(value).context("invalid file URL")?;
    if url.scheme() != "file" || url.host_str().is_some_and(|host| host != "localhost") {
        bail!("invalid file URL");
    }
    let bytes = percent_encoding::percent_decode_str(url.path()).collect::<Vec<_>>();
    if bytes.contains(&0) || bytes.len() > 4096 {
        bail!("invalid file URL path");
    }
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: *const std::ffi::c_void,
        bytes: *const u8,
        length: isize,
        is_directory: bool,
    ) -> *const std::ffi::c_void;
    fn CFURLGetFileSystemRepresentation(
        url: *const std::ffi::c_void,
        resolve: bool,
        buffer: *mut u8,
        length: isize,
    ) -> bool;
    fn CFRelease(object: *const std::ffi::c_void);
}

struct FileSystemUrl(*const std::ffi::c_void);
impl FileSystemUrl {
    fn new(path: &Path) -> Result<Self> {
        let bytes = path.as_os_str().as_bytes();
        let url = unsafe {
            CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                false,
            )
        };
        if url.is_null() {
            bail!("cannot create file URL");
        }
        let result = Self(url);
        if file_url_path(url)? != path {
            bail!("file URL did not preserve path bytes");
        }
        Ok(result)
    }
}
impl Drop for FileSystemUrl {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.0);
        }
    }
}

fn file_url_path(url: *const std::ffi::c_void) -> Result<PathBuf> {
    let mut bytes = [0u8; 8192];
    if url.is_null()
        || !unsafe {
            CFURLGetFileSystemRepresentation(url, true, bytes.as_mut_ptr(), bytes.len() as isize)
        }
    {
        bail!("cannot recover file URL path");
    }
    let end = bytes
        .iter()
        .position(|b| *b == 0)
        .context("invalid file URL path")?;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(
        bytes[..end].to_vec(),
    )))
}

pub(crate) fn path_file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(byte) {
            url.push(*byte as char);
        } else {
            use std::fmt::Write;
            write!(&mut url, "%{byte:02X}").unwrap();
        }
    }
    url
}

const MAX_SELECTED_FILE_READ: u64 = 16 * 1024 * 1024;

fn grant_file_read_paths(payload: &Value, grants: &mut HashSet<PathBuf>) -> Result<()> {
    let paths = payload["paths"]
        .as_array()
        .context("file read paths required")?;
    if paths.len() > 64 {
        bail!("too many selected file paths");
    }
    for value in paths {
        let canonical = absolute_path(value)?
            .canonicalize()
            .context("selected file path")?;
        if !canonical.is_file() && !canonical.is_dir() {
            bail!("selected file path does not exist");
        }
        grants.insert(canonical);
    }
    Ok(())
}

fn read_granted_file(payload: &Value, grants: &HashSet<PathBuf>) -> Result<Value> {
    let canonical = absolute_path(&payload["path"])?
        .canonicalize()
        .context("file read path")?;
    if !grants.contains(&canonical) {
        bail!("file path was not selected in FilePicker");
    }
    let metadata = fs::metadata(&canonical)?;
    if !metadata.is_file() {
        bail!("selected path is not a regular file");
    }
    let mut reader = fs::File::open(&canonical)?.take(MAX_SELECTED_FILE_READ + 1);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SELECTED_FILE_READ {
        bail!("selected file exceeds 16 MiB read limit");
    }
    Ok(json!({
        "data": base64::engine::general_purpose::STANDARD.encode(bytes)
    }))
}

fn install_mcp_server(storage: &Path, payload: &Value) -> Result<Value> {
    let server = payload.get("server").context("MCP server is required")?;
    let object = server.as_object().context("MCP server must be an object")?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .context("MCP server name is required")?;
    if name.is_empty() || name.len() > 256 {
        bail!("invalid MCP server name");
    }
    let transport = object
        .get("transport")
        .and_then(Value::as_str)
        .context("MCP server transport is required")?;
    match transport {
        "stdio" => {
            let command = object
                .get("command")
                .and_then(Value::as_str)
                .context("stdio MCP server command is required")?;
            if command.is_empty() || command.len() > 4096 {
                bail!("invalid MCP server command");
            }
            if let Some(args) = object.get("args") {
                let args = args
                    .as_array()
                    .context("MCP server args must be an array")?;
                if args.len() > 256 || args.iter().any(|value| value.as_str().is_none()) {
                    bail!("invalid MCP server args");
                }
            }
            if let Some(env) = object.get("env") {
                let env = env
                    .as_object()
                    .context("MCP server env must be an object")?;
                if env.len() > 256
                    || env.iter().any(|(key, value)| {
                        key.is_empty() || key.len() > 256 || value.as_str().is_none()
                    })
                {
                    bail!("invalid MCP server environment");
                }
            }
        }
        "sse" => {
            let url = object
                .get("url")
                .and_then(Value::as_str)
                .context("SSE MCP server URL is required")?;
            let parsed = reqwest::Url::parse(url).context("invalid MCP server URL")?;
            if !matches!(parsed.scheme(), "http" | "https") || url.len() > 4096 {
                bail!("MCP server URL must use http or https");
            }
            if parsed.scheme() == "http"
                && !parsed
                    .host_str()
                    .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "::1"))
            {
                bail!("non-loopback MCP SSE URLs must use https");
            }
            if let Some(headers) = object.get("headers") {
                let headers = headers
                    .as_object()
                    .context("MCP server headers must be an object")?;
                if headers.len() > 256
                    || headers.iter().any(|(key, value)| {
                        key.is_empty() || key.len() > 256 || value.as_str().is_none()
                    })
                {
                    bail!("invalid MCP server headers");
                }
            }
        }
        _ => bail!("unsupported MCP server transport"),
    }
    if let Some(description) = object.get("description") {
        if description.as_str().is_none()
            || description.as_str().is_some_and(|value| value.len() > 4096)
        {
            bail!("invalid MCP server description");
        }
    }

    let path = storage.join("mcp-servers.json");
    let mut servers = if path.is_file() {
        let value: Value = serde_json::from_slice(&fs::read(&path)?)?;
        value
            .as_array()
            .cloned()
            .context("invalid MCP server registry")?
    } else {
        Vec::new()
    };
    servers.retain(|entry| entry["name"] != name);
    servers.push(server.clone());
    write_mcp_servers(storage, &servers)?;
    Ok(Value::Null)
}

fn read_mcp_servers(storage: &Path) -> Result<Vec<Value>> {
    let path = storage.join("mcp-servers.json");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_slice(&fs::read(path)?)?;
    value
        .as_array()
        .cloned()
        .context("invalid MCP server registry")
}

fn write_mcp_servers(storage: &Path, servers: &[Value]) -> Result<()> {
    let path = storage.join("mcp-servers.json");
    let temporary = storage.join(format!("mcp-servers.{}.tmp", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(servers)?;
    let result = (|| -> Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn manage_mcp_server(method: &str, storage: &Path, payload: &Value) -> Result<Value> {
    let mut servers = read_mcp_servers(storage)?;
    match method {
        "mcp_list_servers" | "mcp_export_servers" => Ok(Value::Array(servers)),
        "mcp_remove_server" => {
            let name = payload["name"]
                .as_str()
                .context("MCP server name is required")?;
            if name.is_empty() || name.len() > 256 {
                bail!("invalid MCP server name");
            }
            let before = servers.len();
            servers.retain(|server| server["name"] != name);
            if before != servers.len() {
                write_mcp_servers(storage, &servers)?;
            }
            Ok(json!({"removed": before != servers.len(), "name": name}))
        }
        _ => bail!("unsupported MCP management method"),
    }
}

fn open_requires_approval(payload: &Value) -> Result<bool> {
    let target = decode_path(&payload["target"])?;
    if let Some(application) = payload.get("application") {
        let application = application
            .as_str()
            .context("application must be a string")?;
        if application.is_empty() || application.len() > 4096 || application.contains('\0') {
            bail!("invalid application");
        }
        return Ok(true);
    }
    // Launch Services can execute apps and custom URL handlers outside Node's sandbox.
    Ok(!target.to_str().is_some_and(|target| {
        (target.starts_with("https://") || target.starts_with("http://"))
            && reqwest::Url::parse(target).is_ok_and(|url| {
                url.host_str().is_some() && url.username().is_empty() && url.password().is_none()
            })
    }))
}

const BROWSER_CONSENT_MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrowserConsentPromptOutcome {
    Allow { remember: bool },
    Deny { remember: bool },
    Headless,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BrowserConsentEntry {
    name: String,
    allowed: bool,
    updated_at_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct BrowserConsentStore {
    version: u32,
    #[serde(default)]
    extensions: std::collections::BTreeMap<String, BrowserConsentEntry>,
}

fn browser_consent_store_path(data: &Path) -> PathBuf {
    // Stored strictly in host-only `data` (never inside worker-writable `storage`)
    // so untrusted extensions cannot forge or tamper with consent decisions.
    data.join("browser-extension-consent.json")
}

fn extension_identity_key(directory: &Path) -> Result<String> {
    let canonical = directory.canonicalize().context("extension directory")?;
    Ok(format!(
        "{:x}",
        Sha256::digest(canonical.to_string_lossy().as_bytes())
    ))
}

fn extension_display_name(directory: &Path) -> String {
    fs::read(directory.join("package.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        .and_then(|manifest| {
            manifest["title"]
                .as_str()
                .or_else(|| manifest["name"].as_str())
                .map(str::to_owned)
        })
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| {
            directory
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Unknown".to_owned())
        })
}

fn read_browser_consent_store(data: &Path) -> Result<BrowserConsentStore> {
    let path = browser_consent_store_path(data);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                bail!("invalid browser consent file");
            }
            if meta.len() > BROWSER_CONSENT_MAX_BYTES {
                bail!("browser consent file exceeds 256 KiB limit");
            }
            let bytes = fs::read(&path)?;
            if bytes.len() as u64 > BROWSER_CONSENT_MAX_BYTES {
                bail!("browser consent file exceeds 256 KiB limit");
            }
            serde_json::from_slice(&bytes).context("invalid browser consent JSON")
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(BrowserConsentStore {
            version: 1,
            extensions: std::collections::BTreeMap::new(),
        }),
        Err(err) => Err(err.into()),
    }
}

fn write_browser_consent_store(data: &Path, store: &BrowserConsentStore) -> Result<()> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    fs::create_dir_all(data)?;
    let path = browser_consent_store_path(data);
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if meta.file_type().is_symlink() || !meta.is_file() {
            bail!("refusing to overwrite non-regular browser consent file");
        }
    }
    let bytes = serde_json::to_vec_pretty(store)?;
    if bytes.len() as u64 > BROWSER_CONSENT_MAX_BYTES {
        bail!("browser consent file exceeds 256 KiB limit");
    }
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn browser_extension_consent(data: &Path, directory: &Path) -> Result<Option<bool>> {
    let key = extension_identity_key(directory)?;
    let store = read_browser_consent_store(data)?;
    Ok(store.extensions.get(&key).map(|entry| entry.allowed))
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn set_browser_extension_consent(data: &Path, directory: &Path, allowed: bool) -> Result<()> {
    let key = extension_identity_key(directory)?;
    let mut store = read_browser_consent_store(data)?;
    store.version = 1;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    store.extensions.insert(
        key,
        BrowserConsentEntry {
            name: extension_display_name(directory),
            allowed,
            updated_at_unix: now,
        },
    );
    write_browser_consent_store(data, &store)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn clear_browser_extension_consent(data: &Path, directory: &Path) -> Result<()> {
    let key = extension_identity_key(directory)?;
    let mut store = read_browser_consent_store(data)?;
    if store.extensions.remove(&key).is_some() {
        write_browser_consent_store(data, &store)?;
    }
    Ok(())
}

fn is_headless_session() -> bool {
    cfg!(test)
        || env::var("XCAST_HEADLESS").ok().as_deref() == Some("1")
        || env::var("CI")
            .ok()
            .is_some_and(|val| !val.is_empty() && val != "0")
}

const BROWSER_CONSENT_TITLE_KEY: &str = "Allow Browser Extension Access?";
const BROWSER_CONSENT_SCOPE_TABS_KEY: &str = "read your list of open browser tabs";
const BROWSER_CONSENT_SCOPE_CONTENT_KEY: &str =
    "read content from your active or specified browser tab";
const BROWSER_CONSENT_MESSAGE_KEY: &str = "Extension \"{name}\" ({directory}) wants to {scope}.\nBlocked websites remain protected and are never shared.\nCheck \"Do not show this message again\" to remember this decision for this extension.";

/// Single-pass placeholder substitution so untrusted values containing `{...}`
/// tokens cannot trigger secondary replacement.
fn format_i18n_template(template: &str, replacements: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open..];
        let Some(close_rel) = after_open.find('}') else {
            out.push_str(after_open);
            return out;
        };
        let token = &after_open[..=close_rel];
        if let Some((_, value)) = replacements.iter().find(|(key, _)| *key == token) {
            out.push_str(value);
        } else {
            out.push_str(token);
        }
        rest = &after_open[close_rel + 1..];
    }
    out.push_str(rest);
    out
}

fn browser_consent_prompt_copy(
    ext_name: &str,
    directory: &Path,
    operation: &str,
) -> (String, String) {
    let scope_key = if operation == "browser_get_tabs" {
        BROWSER_CONSENT_SCOPE_TABS_KEY
    } else {
        BROWSER_CONSENT_SCOPE_CONTENT_KEY
    };
    let scope_desc = crate::i18n::text(scope_key);
    let title = crate::i18n::text(BROWSER_CONSENT_TITLE_KEY);
    let template = crate::i18n::text(BROWSER_CONSENT_MESSAGE_KEY);
    let dir_display = directory.display().to_string();
    let message = format_i18n_template(
        &template,
        &[
            ("{name}", ext_name),
            ("{directory}", &dir_display),
            ("{scope}", &scope_desc),
        ],
    );
    (title, message)
}

fn prompt_browser_extension_consent(
    ext_name: &str,
    directory: &Path,
    operation: &str,
) -> Result<BrowserConsentPromptOutcome> {
    if is_headless_session() {
        return Ok(BrowserConsentPromptOutcome::Headless);
    }
    let (title, message) = browser_consent_prompt_copy(ext_name, directory, operation);
    let output = {
        let _guard = crate::window_lifecycle::suppress_inactive_hide();
        Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(include_str!("alert.applescript"))
            .args([
                title.as_str(),
                message.as_str(),
                &crate::i18n::text("Allow"),
                &crate::i18n::text("Deny"),
                "true",
                "default",
                "cancel",
                "",
            ])
            .output()
    };
    let Ok(output) = output else {
        return Ok(BrowserConsentPromptOutcome::Headless);
    };
    if !output.status.success() {
        if String::from_utf8_lossy(&output.stderr).contains("(-128)") {
            return Ok(BrowserConsentPromptOutcome::Deny { remember: false });
        }
        return Ok(BrowserConsentPromptOutcome::Headless);
    }
    let answer = String::from_utf8(output.stdout)?;
    let Some((choice, checked)) = answer.trim().split_once(',') else {
        return Ok(BrowserConsentPromptOutcome::Headless);
    };
    let remember = checked == "true";
    match choice {
        "true" => Ok(BrowserConsentPromptOutcome::Allow { remember }),
        "false" => Ok(BrowserConsentPromptOutcome::Deny { remember }),
        _ => Ok(BrowserConsentPromptOutcome::Headless),
    }
}

fn ensure_browser_extension_consent_with<F>(
    data: &Path,
    directory: &Path,
    operation: &str,
    prompt: F,
) -> Result<()>
where
    F: FnOnce(&str, &Path, &str) -> Result<BrowserConsentPromptOutcome>,
{
    let canonical = directory.canonicalize().context("extension directory")?;
    let ext_name = extension_display_name(&canonical);
    if let Some(decision) = browser_extension_consent(data, &canonical)? {
        if decision {
            return Ok(());
        }
        bail!("Browser access was denied for extension '{ext_name}'");
    }
    match prompt(&ext_name, &canonical, operation)? {
        BrowserConsentPromptOutcome::Allow { remember } => {
            crate::extension_safety::check_archive(&canonical)?;
            if remember {
                set_browser_extension_consent(data, &canonical, true)?;
            }
            Ok(())
        }
        BrowserConsentPromptOutcome::Deny { remember } => {
            if remember {
                set_browser_extension_consent(data, &canonical, false)?;
            }
            bail!("Browser access was denied for extension '{ext_name}'");
        }
        BrowserConsentPromptOutcome::Headless => {
            bail!(
                "Browser access for extension '{ext_name}' requires explicit user consent (headless session denied)"
            );
        }
    }
}

fn extension_browser_call(
    data: &Path,
    directory: &Path,
    method: &str,
    payload: &Value,
) -> Result<Value> {
    extension_browser_call_with(data, directory, method, payload, prompt_browser_extension_consent)
}

fn extension_browser_call_with<F>(
    data: &Path,
    directory: &Path,
    method: &str,
    payload: &Value,
    prompt: F,
) -> Result<Value>
where
    F: FnOnce(&str, &Path, &str) -> Result<BrowserConsentPromptOutcome>,
{
    ensure_browser_extension_consent_with(data, directory, method, prompt)?;
    let blocked = browser_bridge::effective_blocked_websites()?;
    match method {
        "browser_get_tabs" => {
            let result = browser_bridge::request("get_tabs", &Value::Null)?;
            if blocked.is_empty() {
                return Ok(result);
            }
            let tabs = result
                .as_array()
                .context("expected array from browser get_tabs")?;
            let filtered: Vec<Value> = tabs
                .iter()
                .filter(|tab| {
                    tab.get("url").and_then(Value::as_str).is_some_and(|url| {
                        !xcast_core::enterprise_policy::url_matches_blocked_websites(url, &blocked)
                    })
                })
                .cloned()
                .collect();
            Ok(Value::Array(filtered))
        }
        "browser_get_content" => browser_bridge::request("get_content", payload),
        _ => bail!("unsupported browser extension method"),
    }
}

fn host_call(
    message: &Value,
    selected_text: Option<&str>,
    directory: &Path,
    command: &str,
    storage: &Path,
    data: &Path,
) -> Result<Value> {
    let payload = &message["payload"];
    match message["method"].as_str() {
        Some("open_preferences") => edit_preferences(directory, command, storage, payload),
        Some("install_mcp_server") => {
            let server = payload.get("server").context("MCP server is required")?;
            let name = server["name"]
                .as_str()
                .context("MCP server name is required")?;
            let transport = server["transport"]
                .as_str()
                .context("MCP server transport is required")?;
            let mut message = format!(
                "Extension: {}\nServer: {name}\nTransport: {transport}\n",
                directory.display()
            );
            match transport {
                "stdio" => {
                    if let Some(command) = server["command"].as_str() {
                        message.push_str(&format!("Command: {command}\n"));
                    }
                    if let Some(args) = server["args"].as_array() {
                        message.push_str(&format!("Arguments: {}\n", serde_json::to_string(args)?));
                    }
                    if let Some(env) = server["env"].as_object() {
                        message.push_str(&format!("Environment: {} variable(s)\n", env.len()));
                    }
                }
                "sse" => {
                    if let Some(url) = server["url"].as_str() {
                        message.push_str(&format!("URL: {url}\n"));
                    }
                    if let Some(headers) = server["headers"].as_object() {
                        message.push_str(&format!("Headers: {} header(s)\n", headers.len()));
                    }
                }
                _ => {}
            }
            message.push_str(&crate::i18n::text("\nXCast saves this configuration but does not start it. Future tool use may require separate approval."));
            if confirm_alert(
                &json!({"title":crate::i18n::text("Install MCP Server?"),"message":message,"primaryTitle":crate::i18n::text("Install"),"dismissTitle":crate::i18n::text("Cancel"),"primaryStyle":"default","dismissStyle":"cancel"}),
                storage,
                directory,
            )? != true
            {
                return Ok(json!({"installed": false, "cancelled": true}));
            }
            install_mcp_server(storage, payload)
        }
        Some("mcp_list_servers" | "mcp_remove_server" | "mcp_export_servers") => {
            manage_mcp_server(message["method"].as_str().unwrap(), storage, payload)
        }
        Some("ai_refresh_models") => Ok(Value::Null),
        Some("oauth_authorize") => oauth_authorize(payload),
        Some("oauth_exchange_code") => oauth_exchange_code(payload),
        Some("oauth_refresh_tokens") => oauth_token_request(payload, true),
        Some("oauth_get_tokens" | "oauth_set_tokens" | "oauth_remove_tokens") => oauth_tokens(
            message["method"].as_str().unwrap_or_default(),
            payload,
            directory,
        ),
        Some("get_selected_text") => Ok(Value::String(
            selected_text
                .context("no text was selected in the previous application")?
                .to_owned(),
        )),
        Some("window_get_active") => window_management_request("active", payload),
        Some("browser_get_tabs") => {
            extension_browser_call(data, directory, "browser_get_tabs", &Value::Null)
        }
        Some("browser_get_content") => {
            extension_browser_call(data, directory, "browser_get_content", payload)
        }
        Some("window_get_windows") => window_management_request("windows", payload),
        Some("window_get_desktops") => window_management_request("desktops", payload),
        Some("window_set_bounds") => window_management_request("set", payload),
        Some("confirm_alert") => confirm_alert(payload, storage, directory),
        Some("close_main_window") => {
            #[cfg(test)]
            {
                Ok(Value::Null)
            }
            #[cfg(not(test))]
            {
                let script = "on run argv\ntell application \"System Events\" to set visible of first application process whose unix id is (item 1 of argv as integer) to false\nend run";
                let output = Command::new("/usr/bin/osascript")
                    .arg("-e")
                    .arg(script)
                    .arg(std::process::id().to_string())
                    .output()?;
                if !output.status.success() {
                    bail!(
                        "close main window failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    );
                }
                Ok(Value::Null)
            }
        }
        Some("clipboard_copy" | "clipboard_paste") => {
            let keep_launcher_open =
                message["method"] == "clipboard_paste" && payload["closeMainWindow"] == false;
            let content = if let Some(file) = payload.get("file") {
                let path = absolute_path(file)?;
                if !path
                    .try_exists()
                    .map_err(|error| anyhow::anyhow!("cannot inspect clipboard file: {error}"))?
                {
                    bail!("clipboard file must be an existing absolute path");
                }
                json!({"method":"write", "fileUrl":path_file_url(&path)})
            } else if let Some(html) = payload["html"].as_str() {
                let mut content = json!({"method":"write", "html":html});
                if let Some(text) = payload["text"].as_str() {
                    content["text"] = json!(text);
                }
                content
            } else {
                json!({"method":"write", "text":payload["text"].as_str().context("clipboard text required")?})
            };
            let mut content = content;
            for marker in ["concealed", "transient"] {
                if payload[marker] == true {
                    content[marker] = Value::Bool(true);
                }
            }
            clipboard_request(&content)?;
            if message["method"] == "clipboard_paste" {
                if keep_launcher_open {
                    crate::clipboard::paste_keep_open()?;
                } else {
                    crate::clipboard::paste()?;
                }
            }
            Ok(Value::Null)
        }
        Some("clipboard_read") => {
            crate::clipboard::read(&Store::open(&xcast_core::default_db_path())?, payload)
        }
        Some("clipboard_clear") => clipboard_request(&json!({"method":"clear"})),
        Some("open") => {
            if open_requires_approval(payload)?
                && !approve_sensitive_operation("open", payload, storage, directory)?
            {
                bail!("Opening target was declined");
            }
            let target = decode_path(&payload["target"])?;
            let mut command = Command::new("/usr/bin/open");
            if let Some(application) = payload["application"].as_str() {
                command.arg("-a").arg(application);
            }
            if !command.arg("--").arg(target).status()?.success() {
                bail!("open failed");
            }
            Ok(Value::Null)
        }
        Some("show_in_finder") => {
            let path = absolute_path(&payload["path"])?;
            if !Command::new("/usr/bin/open")
                .arg("-R")
                .arg("--")
                .arg(path)
                .status()?
                .success()
            {
                bail!("show in Finder failed");
            }
            Ok(Value::Null)
        }
        Some("get_applications") => {
            if let Some(path) = payload.get("path") {
                return workspace_applications(path, false);
            }
            installed_applications()
        }
        Some("get_default_application") => workspace_applications(&payload["path"], true),
        Some("get_frontmost_application") => frontmost_application_info(),
        Some("get_selected_finder_items") => {
            let script = r#"function run() {
  var processes = Application('System Events').applicationProcesses.whose({frontmost: true})();
  if (!processes.length || processes[0].name() !== 'Finder') throw Error('Finder is not the frontmost application');
  return JSON.stringify(Application('Finder').selection().map(function(item) { return item.url(); }));
}"#;
            let output = Command::new("/usr/bin/osascript")
                .args(["-l", "JavaScript", "-e", script])
                .output()?;
            if !output.status.success() {
                bail!(
                    "Finder selection lookup failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
            let urls: Vec<String> =
                serde_json::from_slice(&output.stdout).context("invalid Finder selection")?;
            let paths = urls
                .iter()
                .map(|url| path_from_file_url(url).map(|path| json!({"path": encode_path(&path)})))
                .collect::<Result<Vec<_>>>()?;
            Ok(Value::Array(paths))
        }

        Some("trash") => trash_with_approval(payload, |details| {
            approve_sensitive_operation("trash", details, storage, directory)
        }),
        _ => bail!("unsupported extension host method"),
    }
}

fn frontmost_application_info() -> Result<Value> {
    #[cfg(target_os = "macos")]
    {
        use objc::{class, msg_send, sel, sel_impl};

        unsafe fn nsstring_to_rust(obj: cocoa::base::id) -> Option<String> {
            if obj.is_null() {
                return None;
            }
            let raw: *const std::os::raw::c_char = msg_send![obj, UTF8String];
            if raw.is_null() {
                return None;
            }
            let value = std::ffi::CStr::from_ptr(raw).to_string_lossy().into_owned();
            (!value.is_empty()).then_some(value)
        }

        unsafe {
            let pool: cocoa::base::id = msg_send![class!(NSAutoreleasePool), new];
            let result = (|| -> Result<Value> {
                let workspace: cocoa::base::id = msg_send![class!(NSWorkspace), sharedWorkspace];
                if workspace.is_null() {
                    bail!("frontmost application lookup failed: workspace unavailable");
                }
                let app: cocoa::base::id = msg_send![workspace, frontmostApplication];
                if app.is_null() {
                    bail!("frontmost application lookup failed: no frontmost application");
                }
                let bundle_url: cocoa::base::id = msg_send![app, bundleURL];
                let ns_path: cocoa::base::id = if !bundle_url.is_null() {
                    msg_send![bundle_url, path]
                } else {
                    std::ptr::null_mut()
                };
                let path = nsstring_to_rust(ns_path)
                    .context("frontmost application lookup failed: bundle path unavailable")?;
                let localized: cocoa::base::id = msg_send![app, localizedName];
                let name = nsstring_to_rust(localized).unwrap_or_else(|| {
                    Path::new(&path)
                        .file_name()
                        .map(|part| part.to_string_lossy().into_owned())
                        .map(|part| part.strip_suffix(".app").unwrap_or(&part).to_owned())
                        .unwrap_or_default()
                });
                let app_bundle_id: cocoa::base::id = msg_send![app, bundleIdentifier];
                let bundle_id = nsstring_to_rust(app_bundle_id).or_else(|| {
                    let bundle: cocoa::base::id = msg_send![class!(NSBundle), bundleWithPath: ns_path];
                    if bundle.is_null() {
                        return None;
                    }
                    let id_obj: cocoa::base::id = msg_send![bundle, bundleIdentifier];
                    nsstring_to_rust(id_obj)
                });
                let mut map = serde_json::Map::new();
                map.insert("name".into(), Value::String(name));
                map.insert("path".into(), Value::String(path));
                if let Some(bundle_id) = bundle_id {
                    map.insert("bundleId".into(), Value::String(bundle_id));
                }
                Ok(Value::Object(map))
            })();
            let _: () = msg_send![pool, drain];
            result
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        bail!("frontmost application lookup is only supported on macOS")
    }
}

pub(crate) fn trash_item(path: &Path) -> Result<()> {
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let pool: cocoa::base::id = msg_send![class!(NSAutoreleasePool), new];
        let result = (|| -> Result<()> {
            let manager: cocoa::base::id = msg_send![class!(NSFileManager), defaultManager];
            let url = FileSystemUrl::new(path)?;
            let mut moved: cocoa::base::id = std::ptr::null_mut();
            let mut error: cocoa::base::id = std::ptr::null_mut();
            let success: cocoa::base::BOOL = msg_send![manager, trashItemAtURL:url.0 resultingItemURL:&mut moved error:&mut error];
            if success == cocoa::base::NO {
                if !error.is_null() {
                    let description: cocoa::base::id = msg_send![error, localizedDescription];
                    if !description.is_null() {
                        let raw: *const std::os::raw::c_char =
                            msg_send![description, UTF8String];
                        if !raw.is_null() {
                            let message = std::ffi::CStr::from_ptr(raw).to_string_lossy();
                            if !message.is_empty() {
                                bail!("{message}");
                            }
                        }
                    }
                }
                bail!("cannot move item to Trash");
            }
            Ok(())
        })();
        let _: () = msg_send![pool, drain];
        result
    }
}

fn trash_with_approval(
    payload: &Value,
    approve: impl FnOnce(&Value) -> Result<bool>,
) -> Result<Value> {
    let paths = payload["paths"]
        .as_array()
        .context("trash paths required")?;
    if paths.len() > 100 {
        bail!("too many trash paths");
    }
    let paths = paths
        .iter()
        .map(absolute_path)
        .collect::<Result<Vec<_>>>()?;
    if paths.is_empty() {
        return Ok(Value::Null);
    }
    // File URLs preserve non-UTF-8 bytes and control characters in the approval details.
    let details =
        json!({"paths": paths.iter().map(|path| path_file_url(path)).collect::<Vec<_>>()});
    if !approve(&details)? {
        bail!("Moving files to Trash was declined");
    }
    for path in &paths {
        trash_item(path)?;
    }
    Ok(Value::Null)
}

fn oauth_authorize(payload: &Value) -> Result<Value> {
    crate::oauth::authorize(payload)
}

pub(crate) fn oauth_tokens(method: &str, payload: &Value, directory: &Path) -> Result<Value> {
    crate::oauth_accounts::tokens(method,payload,directory)
}

fn oauth_exchange_code(payload: &Value) -> Result<Value> {
    oauth_token_request(payload, false)
}

pub(crate) fn oauth_token_request(payload: &Value, refresh: bool) -> Result<Value> {
    let endpoint = payload["endpoint"]
        .as_str()
        .context("OAuth token endpoint required")?;
    let url = crate::oauth::endpoint(endpoint)?;
    let client_id = payload["clientId"]
        .as_str()
        .context("OAuth client ID required")?;
    if client_id.is_empty() || client_id.len() > 2048 {
        bail!("invalid OAuth client ID");
    }
    let mut form = if refresh {
        let token = payload["refreshToken"]
            .as_str()
            .context("OAuth refresh token required")?;
        if token.is_empty() || token.len() > 16_384 {
            bail!("invalid OAuth refresh token");
        }
        std::collections::HashMap::from([
            ("grant_type".to_owned(), "refresh_token".to_owned()),
            ("refresh_token".to_owned(), token.to_owned()),
            ("client_id".to_owned(), client_id.to_owned()),
        ])
    } else {
        let redirect = crate::oauth::redirect(
            payload["redirectURI"]
                .as_str()
                .context("OAuth redirect URI required")?,
        )?;
        let code = payload["authorizationCode"]
            .as_str()
            .context("OAuth code required")?;
        let verifier = payload["codeVerifier"]
            .as_str()
            .context("OAuth verifier required")?;
        if code.is_empty()
            || code.len() > 8192
            || client_id.is_empty()
            || client_id.len() > 2048
            || verifier.len() < 43
            || verifier.len() > 128
            || !verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        {
            bail!("invalid OAuth token request");
        }
        std::collections::HashMap::from([
            ("grant_type".to_owned(), "authorization_code".to_owned()),
            ("code".to_owned(), code.to_owned()),
            ("client_id".to_owned(), client_id.to_owned()),
            ("code_verifier".to_owned(), verifier.to_owned()),
            ("redirect_uri".to_owned(), redirect.to_string()),
        ])
    };
    if let Some(extra) = payload["extraParameters"].as_object() {
        for (key, value) in extra {
            if [
                "grant_type",
                "code",
                "client_id",
                "code_verifier",
                "redirect_uri",
                "refresh_token",
                "client_secret",
            ]
            .contains(&key.as_str())
                || key.len() > 128
                || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                bail!("invalid OAuth token parameter");
            }
            form.insert(
                key.clone(),
                value
                    .as_str()
                    .context("OAuth token parameter must be a string")?
                    .to_owned(),
            );
        }
    }
    if serde_json::to_vec(&form)?.len() > 32_768 {
        bail!("OAuth token request too large");
    }
    let request = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .post(url)
        .header(reqwest::header::ACCEPT, "application/json");
    let request = match payload["bodyEncoding"].as_str().unwrap_or("url-encoded") {
        "url-encoded" => request.form(&form),
        "json" => request.json(&form),
        _ => bail!("unsupported OAuth body encoding"),
    };
    let mut response = request.send()?;
    let status = response.status();
    let mut bytes = Vec::new();
    (&mut response).take(65_537).read_to_end(&mut bytes)?;
    if bytes.len() > 65_536 {
        bail!("OAuth token response too large");
    }
    if !status.is_success() {
        // Return only a bounded OAuth error identifier, never provider error
        // descriptions or bodies which could contain credentials.
        let error = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
        let code = error["error"].as_str().filter(|code| {
            !code.is_empty()
                && code.len() <= 64
                && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
        bail!(
            "OAuth token endpoint returned {status}{}",
            code.map(|code| format!(" ({code})")).unwrap_or_default()
        );
    }
    let tokens: Value = serde_json::from_slice(&bytes)?;
    if payload["rawResponse"] != true
        && !tokens["access_token"]
            .as_str()
            .is_some_and(|token| !token.is_empty() && token.len() <= 16_384)
    {
        bail!("OAuth token response is missing a valid access_token");
    }
    Ok(tokens)
}

fn ai_configuration_available(endpoint: Option<&str>, model: Option<&str>) -> bool {
    let Some(model) = model else { return false };
    if model.trim().is_empty() || model.len() > 256 {
        return false;
    }
    let Some(url) = endpoint.and_then(|value| reqwest::Url::parse(value).ok()) else {
        return false;
    };
    url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && (url.scheme() == "https"
            || (url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
}

fn ai_available_for_worker() -> bool {
    if let (Some(team), Ok(sync)) = (
        env::var("XCAST_TEAM_ID")
            .ok()
            .filter(|value| !value.is_empty()),
        crate::cloud::setting("XCAST_SYNC_URL"),
    ) {
        // Capability probing must remain side-effect free. In particular, do
        // not synchronously read the Keychain here: a locked item or an ACL
        // prompt must not block launcher/window startup. Authentication is
        // performed by `ai_ask` when the extension actually requests AI.
        return saas_ai_endpoint(&sync, &team)
            .ok()
            .is_some_and(|endpoint| ai_configuration_available(Some(&endpoint), Some("saas")));
    }
    ai_configuration_available(
        env::var("XCAST_AI_ENDPOINT").ok().as_deref(),
        env::var("XCAST_AI_MODEL").ok().as_deref(),
    )
}

fn read_bounded_sse_line<R: Read>(reader: &mut R, line: &mut String) -> Result<usize> {
    const MAX_LINE: usize = 262_144;
    let mut bytes = Vec::with_capacity(256);
    loop {
        let mut byte = [0u8; 1];
        let read = reader.read(&mut byte)?;
        if read == 0 {
            break;
        }
        if bytes.len() == MAX_LINE {
            bail!("AI stream line too large");
        }
        bytes.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
    }
    *line = String::from_utf8(bytes).context("AI stream is not UTF-8")?;
    Ok(line.len())
}

fn saas_ai_endpoint(sync: &str, team: &str) -> Result<String> {
    if team.is_empty() || team.len() > 256 {
        bail!("invalid SaaS team");
    }
    let mut base = reqwest::Url::parse(sync).context("invalid SaaS URL")?;
    if base.query().is_some()
        || base.fragment().is_some()
        || !base.username().is_empty()
        || base.password().is_some()
    {
        bail!("invalid SaaS URL");
    }
    if base.host_str().is_none()
        || !(base.scheme() == "https"
            || (base.scheme() == "http"
                && matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
    {
        bail!("invalid SaaS URL");
    }
    base.path_segments_mut()
        .map_err(|_| anyhow::anyhow!("invalid SaaS URL"))?
        .pop_if_empty()
        .extend(["v1", "teams", team, "ai", "chat"]);
    Ok(base.to_string())
}

fn ai_ask(payload: &Value, mut on_chunk: impl FnMut(&str) -> Result<()>) -> Result<Value> {
    let prompt = payload["prompt"].as_str().context("AI prompt required")?;
    if prompt.trim().is_empty() || prompt.len() > 50_000 {
        bail!("invalid AI prompt");
    }
    let team = env::var("XCAST_TEAM_ID")
        .ok()
        .filter(|value| !value.is_empty());
    let (endpoint, bearer) = if let (Some(team), Ok(sync)) = (team, crate::cloud::setting("XCAST_SYNC_URL")) {
        let token = session::load(&reqwest::Url::parse(&sync)?).context("SaaS session unavailable")?;
        (saas_ai_endpoint(&sync, &team)?, Some(token))
    } else {
        (
            env::var("XCAST_AI_ENDPOINT").context("AI endpoint is not configured")?,
            None,
        )
    };
    let url = reqwest::Url::parse(&endpoint).context("invalid AI endpoint")?;
    let model = payload["model"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| env::var("XCAST_AI_MODEL").ok());
    if bearer.is_none() && model.is_none() {
        bail!("AI model is not configured");
    }
    if !ai_configuration_available(
        Some(&endpoint),
        model.as_deref().or(bearer.as_ref().map(|_| "saas")),
    ) {
        bail!(
            "AI requires a model and an HTTPS or local loopback endpoint without credentials or fragment"
        );
    }
    if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
        let protocol = if bearer.is_some() { "saas" } else { "openai" };
        managed.enforce_ai_request(
            protocol,
            &endpoint,
            model.as_deref().unwrap_or(""),
            xcast_core::enterprise_policy::unix_now(),
        )?;
    }
    let creativity = payload["creativity"]
        .as_f64()
        .map(|value| value.clamp(0.0, 2.0));
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut request_body = json!({
        "messages": [{ "role": "user", "content": prompt }],
        "stream": true
    });
    if let Some(model) = model {
        request_body["model"] = json!(model);
    }
    if let Some(creativity) = creativity {
        request_body["temperature"] = json!(creativity);
    }
    let mut request = client.post(url).json(&request_body);
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    } else if let Ok(key) = env::var("XCAST_AI_API_KEY") {
        request = request.bearer_auth(key);
    }
    let mut response = request.send().context("AI provider unavailable")?;
    if !response.status().is_success() {
        bail!("AI provider returned {}", response.status());
    }
    let is_stream = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"));
    if is_stream {
        let mut reader = BufReader::new((&mut response).take(2_097_153));
        let mut answer = String::new();
        let mut line = String::new();
        let mut event_data = String::new();
        loop {
            line.clear();
            if read_bounded_sse_line(&mut reader, &mut line)? == 0 {
                break;
            }
            if line.trim().is_empty() {
                if event_data == "[DONE]" {
                    return Ok(Value::String(answer));
                }
                if !event_data.is_empty() {
                    let event: Value =
                        serde_json::from_str(&event_data).context("invalid AI stream event")?;
                    if let Some(error) = event.get("error") {
                        bail!("AI provider error: {error}");
                    }
                    if let Some(chunk) = event["choices"][0]["delta"]["content"].as_str() {
                        if answer.len() + chunk.len() > 2_097_152 {
                            bail!("AI response exceeds 2 MiB");
                        }
                        answer.push_str(chunk);
                        on_chunk(chunk)?;
                    }
                    event_data.clear();
                }
            } else if let Some(data) = line.strip_prefix("data:") {
                if !event_data.is_empty() {
                    event_data.push('\n');
                }
                if event_data.len() + data.trim().len() > 2_097_152 {
                    bail!("AI stream event exceeds 2 MiB");
                }
                event_data.push_str(data.trim());
            }
        }
        if reader.get_ref().limit() == 0 {
            bail!("AI stream exceeds 2 MiB");
        }
        if !event_data.is_empty() && event_data != "[DONE]" {
            let event: Value =
                serde_json::from_str(&event_data).context("invalid AI stream event")?;
            if let Some(chunk) = event["choices"][0]["delta"]["content"].as_str() {
                if answer.len() + chunk.len() > 2_097_152 {
                    bail!("AI response exceeds 2 MiB");
                }
                answer.push_str(chunk);
                on_chunk(chunk)?;
            }
        }
        return Ok(Value::String(answer));
    }
    let mut bytes = Vec::new();
    (&mut response).take(2_097_153).read_to_end(&mut bytes)?;
    if bytes.len() > 2_097_152 {
        bail!("AI response exceeds 2 MiB");
    }
    let body: Value = serde_json::from_slice(&bytes).context("invalid AI response")?;
    let text = body["choices"][0]["message"]["content"]
        .as_str()
        .context("AI response has no text completion")?;
    on_chunk(text)?;
    Ok(Value::String(text.to_owned()))
}

fn workspace_applications(path: &Value, default_only: bool) -> Result<Value> {
    use objc::{class, msg_send, sel, sel_impl};
    let path = absolute_path(path)?;
    let url = FileSystemUrl::new(&path)?;
    unsafe {
        let pool: cocoa::base::id = msg_send![class!(NSAutoreleasePool), new];
        let result = (|| -> Result<Value> {
            let workspace: cocoa::base::id = msg_send![class!(NSWorkspace), sharedWorkspace];
            let urls: Vec<cocoa::base::id> = if default_only {
                let app: cocoa::base::id = msg_send![workspace, URLForApplicationToOpenURL:url.0];
                if app.is_null() {
                    bail!("no default application found");
                }
                vec![app]
            } else {
                let array: cocoa::base::id =
                    msg_send![workspace, URLsForApplicationsToOpenURL:url.0];
                if array.is_null() {
                    Vec::new()
                } else {
                    let count: usize = msg_send![array, count];
                    (0..count)
                        .map(|i| {
                            let app: cocoa::base::id = msg_send![array, objectAtIndex:i];
                            app
                        })
                        .collect()
                }
            };
            let mut applications = Vec::new();
            for app in urls {
                let path = file_url_path(app.cast())?;
                let path_string = path.to_str().context("application path is not UTF-8")?;
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(path_string);
                let mut result = json!({"name":name, "path":path_string});
                let bundle: cocoa::base::id = msg_send![class!(NSBundle), bundleWithURL:app];
                if !bundle.is_null() {
                    let identifier: cocoa::base::id = msg_send![bundle, bundleIdentifier];
                    if !identifier.is_null() {
                        let raw: *const std::os::raw::c_char = msg_send![identifier, UTF8String];
                        if !raw.is_null() {
                            result["bundleId"] = std::ffi::CStr::from_ptr(raw)
                                .to_string_lossy()
                                .into_owned()
                                .into();
                        }
                    }
                }
                applications.push(result);
            }
            Ok(if default_only {
                applications.into_iter().next().unwrap()
            } else {
                Value::Array(applications)
            })
        })();
        let _: () = msg_send![pool, drain];
        result
    }
}

#[cfg(test)]
fn scan_applications(directory: &Path, depth: usize, apps: &mut Vec<Value>) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "app") {
            let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            apps.push(serde_json::json!({ "name": name, "path": path }));
        } else if path.is_dir() && !path.is_symlink() {
            scan_applications(&path, depth + 1, apps);
        }
    }
}

fn installed_applications() -> Result<Value> {
    static HELPER: OnceLock<std::result::Result<PathBuf, String>> = OnceLock::new();
    let helper = HELPER
        .get_or_init(|| {
            let result = (|| -> Result<PathBuf> {
                if let Some(path) = bundled_helper("xcast-app-registry") {
                    return Ok(path);
                }
                let directory =
                    env::temp_dir().join(format!("xcast-app-registry-{}", uuid::Uuid::new_v4()));
                fs::create_dir(&directory)?;
                let path = directory.join("helper");
                fs::write(
                    &path,
                    include_bytes!(concat!(env!("OUT_DIR"), "/xcast-app-registry")),
                )?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
                }
                Ok(path)
            })();
            result.map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| anyhow::anyhow!("application registry helper unavailable: {error}"))?;
    let output = Command::new(helper).output()?;
    if !output.status.success() {
        bail!(
            "application registry lookup failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut apps: Vec<Value> =
        serde_json::from_slice(&output.stdout).context("invalid application registry result")?;
    apps.sort_by(|left, right| {
        left["name"]
            .as_str()
            .unwrap_or_default()
            .cmp(right["name"].as_str().unwrap_or_default())
            .then_with(|| left["path"].as_str().cmp(&right["path"].as_str()))
    });
    apps.dedup_by(|left, right| left["path"] == right["path"]);
    Ok(Value::Array(apps))
}

fn find_node() -> Result<PathBuf> {
    if let Ok(executable) = env::current_exe() {
        if let Some(parent) = executable.parent() {
            let candidate = parent.join("node");
            if candidate.is_file() {
                return candidate
                    .canonicalize()
                    .context("resolve bundled Node.js executable");
            }
        }
    }
    for directory in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        let candidate = directory.join("node");
        if candidate.is_file() {
            return candidate
                .canonicalize()
                .context("resolve Node.js executable");
        }
    }
    bail!("Node.js executable not found in PATH")
}

fn sandbox_string(path: &Path) -> String {
    let escaped = path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{escaped}\"")
}

enum BridgeOutput {
    Worker(std::io::Result<String>),
    Host(Value),
    Control(Value),
    ControlDisconnected,
    WorkerClosed,
}

fn parse_bridge_output(output: BridgeOutput) -> Result<(Value, bool)> {
    match output {
        BridgeOutput::Worker(Ok(line)) => Ok((
            serde_json::from_str(&line).context("invalid extension bridge response")?,
            false,
        )),
        BridgeOutput::Worker(Err(error)) => Err(error).context("read extension bridge"),
        BridgeOutput::Host(value) => Ok((value, true)),
        BridgeOutput::Control(_) | BridgeOutput::ControlDisconnected => {
            bail!("unexpected extension control message")
        }
        BridgeOutput::WorkerClosed => bail!("extension bridge exited"),
    }
}

fn receive(rx: &mpsc::Receiver<BridgeOutput>, deadline: Instant) -> Result<(Value, bool)> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            bail!("extension timed out");
        }
        let output = match rx.recv_timeout(remaining) {
            Ok(output) => output,
            Err(mpsc::RecvTimeoutError::Timeout) => bail!("extension timed out"),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                bail!("extension bridge exited without a result")
            }
        };
        match output {
            BridgeOutput::Control(_) | BridgeOutput::ControlDisconnected => continue,
            BridgeOutput::WorkerClosed => bail!("extension bridge exited without a result"),
            other => return parse_bridge_output(other),
        }
    }
}

// ===========================================================================
// Wave 2A Ecosystem Parity: ai.yaml/ai.yml/ai.json5, Bundled Agent Skills,
// Sanitized help.md, Approval-Gated Declarative ai.mcp, & Mention Search APIs
// ===========================================================================

pub(crate) const MAX_AI_CONFIG_BYTES: u64 = 256 * 1024;
pub(crate) const MAX_SKILL_MARKDOWN_BYTES: u64 = 64 * 1024;
pub(crate) const MAX_HELP_MARKDOWN_BYTES: u64 = 64 * 1024;
const MAX_AI_INSTRUCTIONS_BYTES: usize = 64 * 1024;
const MAX_SKILL_NAME_LEN: usize = 64;
const MAX_SKILL_DESCRIPTION_CHARS: usize = 1024;
const MAX_SKILLS_PER_EXTENSION: usize = 32;
const MAX_DISCOVERED_EXTENSION_SKILLS: usize = 128;
const MAX_DECLARED_MCP_SERVERS: usize = 16;
const MAX_AI_EVALS: usize = 128;
const MAX_PARSE_DEPTH: usize = 32;
const MAX_PARSE_NODES: usize = 8192;
const MAX_MENTION_SEARCH_ITEMS: usize = 50;
const MAX_MENTION_SEARCH_BYTES: usize = 1_048_576;
const MAX_MCP_APPROVALS_BYTES: u64 = 256 * 1024;

pub(crate) const AI_CONFIG_FILENAMES: &[&str] = &["ai.yaml", "ai.yml", "ai.json5"];
pub(crate) const HELP_MARKDOWN_FILENAMES: &[&str] = &["help.md", "HELP.md"];

const FORBIDDEN_PARSE_KEYS: &[&str] = &["__proto__", "prototype", "constructor"];
const FORBIDDEN_MCP_ENV_KEYS: &[&str] = &[
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "DYLD_FRAMEWORK_PATH",
];

pub(crate) fn is_valid_skill_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SKILL_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn check_parse_key(key: &str) -> Result<()> {
    ensure!(
        !FORBIDDEN_PARSE_KEYS.contains(&key),
        "disallowed key '{key}' in AI config"
    );
    Ok(())
}

/// Read a bounded regular file strictly contained inside `root_dir`, rejecting
/// symlinks (both on ancestors and the target via `O_NOFOLLOW`), non-regular
/// files, oversized payloads, invalid UTF-8, and NUL bytes.
pub(crate) fn read_bounded_no_symlink_file_in_dir(
    root_dir: &Path,
    rel_path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<Option<String>> {
    ensure!(
        rel_path.components().all(|c| matches!(c, Component::Normal(_))),
        "{label} path must be a safe relative path"
    );
    let canonical_root = root_dir
        .canonicalize()
        .with_context(|| format!("canonicalize extension root for {label}"))?;
    let mut cursor = canonical_root.clone();
    let components: Vec<_> = rel_path.components().collect();
    for (idx, comp) in components.iter().enumerate() {
        let Component::Normal(seg) = comp else {
            bail!("{label} contains non-normal path component");
        };
        cursor.push(seg);
        let is_last = idx + 1 == components.len();
        match fs::symlink_metadata(&cursor) {
            Ok(meta) => {
                ensure!(
                    !meta.file_type().is_symlink(),
                    "{label} must not be a symlink or escape extension directory"
                );
                if is_last {
                    ensure!(meta.file_type().is_file(), "{label} must be a regular file");
                    ensure!(
                        meta.len() <= max_bytes,
                        "{label} exceeds {max_bytes} byte limit"
                    );
                } else {
                    ensure!(meta.file_type().is_dir(), "{label} parent must be a directory");
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err).with_context(|| format!("stat {label}")),
        }
    }
    let canonical_target = cursor
        .canonicalize()
        .with_context(|| format!("canonicalize {label}"))?;
    ensure!(
        canonical_target.starts_with(&canonical_root),
        "{label} escapes extension directory"
    );
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts
        .open(&cursor)
        .with_context(|| format!("open {label}"))?;
    let meta = file.metadata().with_context(|| format!("stat opened {label}"))?;
    ensure!(meta.file_type().is_file(), "{label} must be a regular file");
    ensure!(
        meta.len() <= max_bytes,
        "{label} exceeds {max_bytes} byte limit"
    );
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("read {label}"))?;
    ensure!(
        (bytes.len() as u64) <= max_bytes,
        "{label} exceeds {max_bytes} byte limit"
    );
    ensure!(!bytes.contains(&0), "{label} contains NUL byte");
    let text = String::from_utf8(bytes).with_context(|| format!("{label} must be valid UTF-8"))?;
    Ok(Some(text))
}

// ---------------------------------------------------------------------------
// Bounded Zero-Dep JSON5 Parser
// ---------------------------------------------------------------------------

struct Json5Parser<'a> {
    src: &'a str,
    pos: usize,
    nodes: usize,
}

impl<'a> Json5Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            nodes: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn tick_node(&mut self) -> Result<()> {
        self.nodes += 1;
        ensure!(
            self.nodes <= MAX_PARSE_NODES,
            "AI config exceeds maximum parsed node limit"
        );
        Ok(())
    }

    fn is_ws(ch: char) -> bool {
        matches!(
            ch,
            ' ' | '\t'
                | '\r'
                | '\n'
                | '\u{000B}'
                | '\u{000C}'
                | '\u{00A0}'
                | '\u{FEFF}'
                | '\u{2028}'
                | '\u{2029}'
        )
    }

    fn is_ident_start(ch: char) -> bool {
        ch.is_ascii_alphabetic() || matches!(ch, '_' | '$')
    }

    fn is_ident_part(ch: char) -> bool {
        Self::is_ident_start(ch) || ch.is_ascii_digit()
    }

    fn skip_ignored(&mut self) -> Result<()> {
        loop {
            if let Some(ch) = self.peek() {
                if Self::is_ws(ch) {
                    self.bump();
                    continue;
                }
            }
            if self.rest().starts_with("//") {
                self.pos += 2;
                while let Some(ch) = self.peek() {
                    if matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
                        break;
                    }
                    self.bump();
                }
                continue;
            }
            if self.rest().starts_with("/*") {
                self.pos += 2;
                let end = self
                    .rest()
                    .find("*/")
                    .context("unterminated block comment in JSON5")?;
                self.pos += end + 2;
                continue;
            }
            break;
        }
        Ok(())
    }

    fn parse_hex_digits(&mut self, count: usize) -> Result<u32> {
        let rest = self.rest();
        ensure!(rest.len() >= count, "unterminated hex escape in JSON5");
        let slice = &rest[..count];
        ensure!(
            slice.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid hex escape in JSON5"
        );
        self.pos += count;
        u32::from_str_radix(slice, 16).context("invalid hex escape in JSON5")
    }

    fn parse_string(&mut self) -> Result<String> {
        let quote = self.bump().context("expected string quote in JSON5")?;
        let mut out = String::new();
        while let Some(ch) = self.bump() {
            if ch == quote {
                return Ok(out);
            }
            if matches!(ch, '\n' | '\r') {
                bail!("unescaped newline in JSON5 string");
            }
            if ch == '\\' {
                let esc = self.bump().context("unterminated escape in JSON5 string")?;
                match esc {
                    '\r' => {
                        if self.peek() == Some('\n') {
                            self.bump();
                        }
                    }
                    '\n' | '\u{2028}' | '\u{2029}' => {}
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{0008}'),
                    'f' => out.push('\u{000C}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'v' => out.push('\u{000B}'),
                    '0' => bail!("NUL or octal escape is not allowed in JSON5"),
                    'x' => {
                        let code = self.parse_hex_digits(2)?;
                        ensure!(code != 0, "NUL escape is not allowed in JSON5");
                        out.push(char::from_u32(code).context("invalid \\x escape")?);
                    }
                    'u' => {
                        let code = self.parse_hex_digits(4)?;
                        ensure!(code != 0, "NUL escape is not allowed in JSON5");
                        if (0xD800..=0xDBFF).contains(&code) && self.rest().starts_with("\\u") {
                            self.pos += 2;
                            let low = self.parse_hex_digits(4)?;
                            ensure!(
                                (0xDC00..=0xDFFF).contains(&low),
                                "invalid surrogate pair in JSON5"
                            );
                            let combined =
                                0x10000 + (((code - 0xD800) << 10) | (low - 0xDC00));
                            out.push(
                                char::from_u32(combined).context("invalid Unicode surrogate")?,
                            );
                        } else {
                            out.push(char::from_u32(code).context("invalid \\u escape")?);
                        }
                    }
                    other => out.push(other),
                }
            } else {
                out.push(ch);
            }
        }
        bail!("unterminated JSON5 string")
    }

    fn parse_identifier_key(&mut self) -> Result<String> {
        let start = self.pos;
        let first = self
            .peek()
            .filter(|&c| Self::is_ident_start(c))
            .context("invalid JSON5 object key")?;
        self.pos += first.len_utf8();
        while let Some(ch) = self.peek() {
            if Self::is_ident_part(ch) {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        Ok(self.src[start..self.pos].to_owned())
    }

    fn parse_number(&mut self) -> Result<Value> {
        let start = self.pos;
        let negative = if self.peek() == Some('-') {
            self.bump();
            true
        } else {
            if self.peek() == Some('+') {
                self.bump();
            }
            false
        };
        if self.rest().starts_with("0x") || self.rest().starts_with("0X") {
            self.pos += 2;
            let hex_start = self.pos;
            while let Some(ch) = self.peek() {
                if ch.is_ascii_hexdigit() {
                    self.bump();
                } else {
                    break;
                }
            }
            ensure!(self.pos > hex_start, "invalid hex number in JSON5");
            let magnitude =
                u64::from_str_radix(&self.src[hex_start..self.pos], 16).context("invalid hex")?;
            if negative {
                let signed = i64::try_from(magnitude)
                    .ok()
                    .and_then(|v| v.checked_neg())
                    .context("hex number out of range")?;
                return Ok(Value::Number(signed.into()));
            }
            return Ok(Value::Number(magnitude.into()));
        }
        let mut saw_digit = false;
        let mut is_float = false;
        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() {
                saw_digit = true;
                self.bump();
            } else {
                break;
            }
        }
        if self.peek() == Some('.') {
            is_float = true;
            self.bump();
            while let Some(ch) = self.peek() {
                if ch.is_ascii_digit() {
                    saw_digit = true;
                    self.bump();
                } else {
                    break;
                }
            }
        }
        ensure!(saw_digit, "invalid number in JSON5");
        if matches!(self.peek(), Some('e' | 'E')) {
            is_float = true;
            self.bump();
            if matches!(self.peek(), Some('+' | '-')) {
                self.bump();
            }
            let exp_start = self.pos;
            while let Some(ch) = self.peek() {
                if ch.is_ascii_digit() {
                    self.bump();
                } else {
                    break;
                }
            }
            ensure!(self.pos > exp_start, "invalid exponent in JSON5 number");
        }
        let raw = &self.src[start..self.pos];
        let normalized = raw.strip_prefix('+').unwrap_or(raw);
        if !is_float {
            if let Ok(int_val) = normalized.parse::<i64>() {
                return Ok(Value::Number(int_val.into()));
            }
            if let Ok(uint_val) = normalized.parse::<u64>() {
                return Ok(Value::Number(uint_val.into()));
            }
        }
        let float_str = if normalized.starts_with('.') {
            format!("0{normalized}")
        } else if normalized.starts_with("-.") {
            format!("-0{}", &normalized[1..])
        } else if normalized.ends_with('.') {
            format!("{normalized}0")
        } else {
            normalized.to_owned()
        };
        let float_val = float_str.parse::<f64>().context("invalid float in JSON5")?;
        ensure!(float_val.is_finite(), "non-finite number in JSON5");
        let num =
            serde_json::Number::from_f64(float_val).context("non-finite number in JSON5")?;
        Ok(Value::Number(num))
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value> {
        ensure!(
            depth <= MAX_PARSE_DEPTH,
            "AI config exceeds maximum nesting depth"
        );
        self.tick_node()?;
        self.skip_ignored()?;
        let ch = self.peek().context("unexpected end of JSON5 input")?;
        match ch {
            '{' => {
                self.bump();
                let mut map = serde_json::Map::new();
                self.skip_ignored()?;
                if self.peek() == Some('}') {
                    self.bump();
                    return Ok(Value::Object(map));
                }
                loop {
                    self.skip_ignored()?;
                    if self.peek() == Some('}') {
                        self.bump();
                        return Ok(Value::Object(map));
                    }
                    let key = if matches!(self.peek(), Some('"' | '\'')) {
                        self.parse_string()?
                    } else {
                        self.parse_identifier_key()?
                    };
                    check_parse_key(&key)?;
                    self.skip_ignored()?;
                    ensure!(
                        self.bump() == Some(':'),
                        "expected ':' after JSON5 object key"
                    );
                    let value = self.parse_value(depth + 1)?;
                    map.insert(key, value);
                    self.skip_ignored()?;
                    match self.peek() {
                        Some(',') => {
                            self.bump();
                        }
                        Some('}') => {
                            self.bump();
                            return Ok(Value::Object(map));
                        }
                        _ => bail!("expected ',' or '}}' in JSON5 object"),
                    }
                }
            }
            '[' => {
                self.bump();
                let mut arr = Vec::new();
                self.skip_ignored()?;
                if self.peek() == Some(']') {
                    self.bump();
                    return Ok(Value::Array(arr));
                }
                loop {
                    self.skip_ignored()?;
                    if self.peek() == Some(']') {
                        self.bump();
                        return Ok(Value::Array(arr));
                    }
                    arr.push(self.parse_value(depth + 1)?);
                    self.skip_ignored()?;
                    match self.peek() {
                        Some(',') => {
                            self.bump();
                        }
                        Some(']') => {
                            self.bump();
                            return Ok(Value::Array(arr));
                        }
                        _ => bail!("expected ',' or ']' in JSON5 array"),
                    }
                }
            }
            '"' | '\'' => Ok(Value::String(self.parse_string()?)),
            _ if self.rest().starts_with("true")
                && !self.rest()[4..]
                    .chars()
                    .next()
                    .is_some_and(Self::is_ident_part) =>
            {
                self.pos += 4;
                Ok(Value::Bool(true))
            }
            _ if self.rest().starts_with("false")
                && !self.rest()[5..]
                    .chars()
                    .next()
                    .is_some_and(Self::is_ident_part) =>
            {
                self.pos += 5;
                Ok(Value::Bool(false))
            }
            _ if self.rest().starts_with("null")
                && !self.rest()[4..]
                    .chars()
                    .next()
                    .is_some_and(Self::is_ident_part) =>
            {
                self.pos += 4;
                Ok(Value::Null)
            }
            '-' | '+' | '.' | '0'..='9' => self.parse_number(),
            other => bail!("unexpected token '{other}' in JSON5"),
        }
    }
}

pub(crate) fn parse_json5_value(raw: &str, max_bytes: usize) -> Result<Value> {
    ensure!(
        raw.len() <= max_bytes,
        "AI config exceeds {max_bytes} byte limit"
    );
    ensure!(!raw.contains('\0'), "AI config contains NUL byte");
    let src = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let mut parser = Json5Parser::new(src);
    parser.skip_ignored()?;
    if parser.peek().is_none() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    let val = parser.parse_value(0)?;
    parser.skip_ignored()?;
    ensure!(
        parser.peek().is_none(),
        "trailing content in JSON5 document"
    );
    Ok(val)
}

// ---------------------------------------------------------------------------
// Bounded Zero-Dep YAML Parser (Raycast ai.yaml & SKILL.md frontmatter)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum YamlBlockChomp {
    Strip,
    Clip,
    Keep,
}

#[derive(Clone, Copy)]
struct YamlBlockHeader {
    folded: bool,
    chomp: YamlBlockChomp,
    explicit_indent: Option<usize>,
}

fn yaml_count_indent(line: &str) -> Result<usize> {
    let mut count = 0usize;
    for b in line.bytes() {
        match b {
            b' ' => count += 1,
            b'\t' => bail!("tabs are not allowed for YAML indentation"),
            _ => break,
        }
    }
    Ok(count)
}

fn yaml_is_blank_or_comment(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty() || trimmed.starts_with('#')
}

fn yaml_is_sequence_line(trimmed: &str) -> bool {
    trimmed == "-" || trimmed.starts_with("- ") || trimmed.starts_with("-\t")
}

fn yaml_strip_inline_comment(text: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut prev_ws = true;
    let mut chars = text.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            prev_ws = false;
            continue;
        }
        if in_single {
            if ch == '\'' {
                if chars.peek().is_some_and(|&(_, next)| next == '\'') {
                    chars.next();
                } else {
                    in_single = false;
                }
            }
            prev_ws = false;
            continue;
        }
        match ch {
            '"' => {
                in_double = true;
                prev_ws = false;
            }
            '\'' => {
                in_single = true;
                prev_ws = false;
            }
            '#' if prev_ws => return text[..idx].trim_end(),
            ' ' | '\t' => prev_ws = true,
            _ => prev_ws = false,
        }
    }
    text.trim_end()
}

fn yaml_reject_dangerous_token(token: &str) -> Result<()> {
    ensure!(
        !token.starts_with('&') && !token.starts_with('*') && !token.starts_with('!'),
        "YAML anchors, aliases, and custom tags are not supported"
    );
    Ok(())
}

fn yaml_parse_double_quoted(raw: &str) -> Result<String> {
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .context("unterminated double-quoted YAML string")?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let esc = chars
            .next()
            .context("unterminated escape in YAML string")?;
        match esc {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            'b' => out.push('\u{0008}'),
            'f' => out.push('\u{000C}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'u' => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    hex.push(chars.next().context("invalid \\u escape in YAML string")?);
                }
                ensure!(
                    hex.bytes().all(|b| b.is_ascii_hexdigit()),
                    "invalid \\u escape in YAML string"
                );
                let code = u32::from_str_radix(&hex, 16)?;
                ensure!(code != 0, "NUL escape is not allowed in YAML");
                out.push(char::from_u32(code).context("invalid Unicode escape in YAML")?);
            }
            other => bail!("unsupported escape \\{other} in YAML string"),
        }
    }
    Ok(out)
}

fn yaml_parse_single_quoted(raw: &str) -> Result<String> {
    let inner = raw
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .context("unterminated single-quoted YAML string")?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                out.push('\'');
            } else {
                bail!("unescaped single quote in YAML string");
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn yaml_looks_like_number(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut i = if bytes[0] == b'-' { 1 } else { 0 };
    if i >= bytes.len() {
        return false;
    }
    if bytes[i] == b'0' {
        i += 1;
        if i < bytes.len() && bytes[i].is_ascii_digit() {
            return false;
        }
    } else if bytes[i].is_ascii_digit() {
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    } else {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == frac_start {
            return false;
        }
    }
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        i += 1;
        if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            return false;
        }
    }
    i == bytes.len()
}

fn yaml_parse_scalar(raw: &str) -> Result<Value> {
    let cleaned = yaml_strip_inline_comment(raw).trim();
    if cleaned.is_empty() {
        return Ok(Value::Null);
    }
    if cleaned.starts_with('"') {
        return Ok(Value::String(yaml_parse_double_quoted(cleaned)?));
    }
    if cleaned.starts_with('\'') {
        return Ok(Value::String(yaml_parse_single_quoted(cleaned)?));
    }
    yaml_reject_dangerous_token(cleaned)?;
    match cleaned {
        "null" | "~" | "Null" | "NULL" => return Ok(Value::Null),
        "true" | "True" | "TRUE" => return Ok(Value::Bool(true)),
        "false" | "False" | "FALSE" => return Ok(Value::Bool(false)),
        _ => {}
    }
    if yaml_looks_like_number(cleaned) {
        if !cleaned.contains(['.', 'e', 'E']) {
            if let Ok(iv) = cleaned.parse::<i64>() {
                return Ok(Value::Number(iv.into()));
            }
            if let Ok(uv) = cleaned.parse::<u64>() {
                return Ok(Value::Number(uv.into()));
            }
        }
        if let Ok(fv) = cleaned.parse::<f64>() {
            if let Some(num) = serde_json::Number::from_f64(fv) {
                return Ok(Value::Number(num));
            }
        }
    }
    Ok(Value::String(cleaned.to_owned()))
}

fn yaml_split_key_value(content: &str) -> Result<Option<(String, String)>> {
    if content.starts_with('"') || content.starts_with('\'') {
        let quote = content.as_bytes()[0] as char;
        let mut chars = content.char_indices();
        chars.next();
        let mut escaped = false;
        let mut end_idx = None;
        while let Some((idx, ch)) = chars.next() {
            if quote == '"' {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    end_idx = Some(idx);
                    break;
                }
            } else if ch == '\'' {
                if chars.clone().next().is_some_and(|(_, next)| next == '\'') {
                    chars.next();
                    continue;
                }
                end_idx = Some(idx);
                break;
            }
        }
        let Some(end_idx) = end_idx else {
            return Ok(None);
        };
        let raw_key = &content[..=end_idx];
        let after_key = content[end_idx + 1..].trim_start_matches(' ');
        let Some(after_colon) = after_key.strip_prefix(':') else {
            return Ok(None);
        };
        if !after_colon.is_empty()
            && !after_colon.starts_with(' ')
            && !after_colon.starts_with('\t')
        {
            return Ok(None);
        }
        let key = if quote == '"' {
            yaml_parse_double_quoted(raw_key)?
        } else {
            yaml_parse_single_quoted(raw_key)?
        };
        check_parse_key(&key)?;
        return Ok(Some((key, after_colon.trim_start().to_owned())));
    }

    if yaml_is_sequence_line(content) || content.starts_with('[') || content.starts_with('{') {
        return Ok(None);
    }
    for (idx, ch) in content.char_indices() {
        if ch == ':' {
            let after = &content[idx + 1..];
            if after.is_empty() || after.starts_with(' ') || after.starts_with('\t') {
                let key = content[..idx].trim();
                if key.is_empty() {
                    return Ok(None);
                }
                ensure!(key != "<<", "YAML merge keys (<<) are not supported");
                yaml_reject_dangerous_token(key)?;
                check_parse_key(key)?;
                return Ok(Some((key.to_owned(), after.trim_start().to_owned())));
            }
        }
    }
    Ok(None)
}

fn yaml_parse_block_scalar_header(text: &str) -> Option<YamlBlockHeader> {
    let cleaned = yaml_strip_inline_comment(text).trim();
    let mut chars = cleaned.chars();
    let style = chars.next()?;
    if !matches!(style, '|' | '>') {
        return None;
    }
    let mut chomp = YamlBlockChomp::Clip;
    let mut saw_chomp = false;
    let mut explicit_indent = None;
    for ch in chars {
        match ch {
            '-' if !saw_chomp => {
                chomp = YamlBlockChomp::Strip;
                saw_chomp = true;
            }
            '+' if !saw_chomp => {
                chomp = YamlBlockChomp::Keep;
                saw_chomp = true;
            }
            '1'..='9' if explicit_indent.is_none() => {
                explicit_indent = Some((ch as u8 - b'0') as usize);
            }
            _ => return None,
        }
    }
    Some(YamlBlockHeader {
        folded: style == '>',
        chomp,
        explicit_indent,
    })
}

struct YamlFlowParser<'a> {
    src: &'a str,
    pos: usize,
    nodes: &'a mut usize,
}

impl<'a> YamlFlowParser<'a> {
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn skip_ws(&mut self) {
        while let Some(ch) = self.peek() {
            if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn tick(&mut self) -> Result<()> {
        *self.nodes += 1;
        ensure!(
            *self.nodes <= MAX_PARSE_NODES,
            "AI config exceeds maximum parsed node limit"
        );
        Ok(())
    }

    fn read_quoted(&mut self) -> Result<String> {
        let start = self.pos;
        let quote = self.peek().context("expected quote")?;
        self.pos += quote.len_utf8();
        let mut escaped = false;
        while let Some(ch) = self.peek() {
            self.pos += ch.len_utf8();
            if quote == '"' {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    return yaml_parse_double_quoted(&self.src[start..self.pos]);
                }
            } else if ch == '\'' {
                if self.peek() == Some('\'') {
                    self.pos += 1;
                } else {
                    return yaml_parse_single_quoted(&self.src[start..self.pos]);
                }
            }
        }
        bail!("unterminated quoted string in YAML flow collection")
    }

    fn read_plain_until(&mut self, stop: &[char]) -> &'a str {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if stop.contains(&ch) {
                break;
            }
            self.pos += ch.len_utf8();
        }
        self.src[start..self.pos].trim()
    }

    fn parse_node(&mut self, depth: usize) -> Result<Value> {
        ensure!(
            depth <= MAX_PARSE_DEPTH,
            "AI config exceeds maximum nesting depth"
        );
        self.tick()?;
        self.skip_ws();
        let ch = self
            .peek()
            .context("unexpected end of YAML flow collection")?;
        match ch {
            '[' => {
                self.pos += 1;
                let mut arr = Vec::new();
                self.skip_ws();
                if self.peek() == Some(']') {
                    self.pos += 1;
                    return Ok(Value::Array(arr));
                }
                loop {
                    self.skip_ws();
                    if self.peek() == Some(']') {
                        self.pos += 1;
                        return Ok(Value::Array(arr));
                    }
                    arr.push(self.parse_node(depth + 1)?);
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some(']') => {
                            self.pos += 1;
                            return Ok(Value::Array(arr));
                        }
                        _ => bail!("expected ',' or ']' in YAML flow array"),
                    }
                }
            }
            '{' => {
                self.pos += 1;
                let mut map = serde_json::Map::new();
                self.skip_ws();
                if self.peek() == Some('}') {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                loop {
                    self.skip_ws();
                    if self.peek() == Some('}') {
                        self.pos += 1;
                        return Ok(Value::Object(map));
                    }
                    let key = if matches!(self.peek(), Some('"' | '\'')) {
                        self.read_quoted()?
                    } else {
                        let raw_key = self.read_plain_until(&[':', ',', '}', ']']);
                        ensure!(!raw_key.is_empty(), "expected key in YAML flow mapping");
                        ensure!(raw_key != "<<", "YAML merge keys (<<) are not supported");
                        yaml_reject_dangerous_token(raw_key)?;
                        raw_key.to_owned()
                    };
                    check_parse_key(&key)?;
                    self.skip_ws();
                    ensure!(self.peek() == Some(':'), "expected ':' in YAML flow mapping");
                    self.pos += 1;
                    let val = self.parse_node(depth + 1)?;
                    map.insert(key, val);
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some('}') => {
                            self.pos += 1;
                            return Ok(Value::Object(map));
                        }
                        _ => bail!("expected ',' or '}}' in YAML flow mapping"),
                    }
                }
            }
            '"' | '\'' => Ok(Value::String(self.read_quoted()?)),
            _ => {
                let raw = self.read_plain_until(&[',', ']', '}']);
                ensure!(!raw.is_empty(), "unexpected empty value in YAML flow collection");
                yaml_parse_scalar(raw)
            }
        }
    }
}

struct YamlParser {
    lines: Vec<String>,
    index: usize,
    nodes: usize,
}

impl YamlParser {
    fn new(src: &str) -> Self {
        let normalized = src.replace("\r\n", "\n").replace('\r', "\n");
        let lines = normalized.split('\n').map(str::to_owned).collect();
        Self {
            lines,
            index: 0,
            nodes: 0,
        }
    }

    fn tick(&mut self) -> Result<()> {
        self.nodes += 1;
        ensure!(
            self.nodes <= MAX_PARSE_NODES,
            "AI config exceeds maximum parsed node limit"
        );
        Ok(())
    }

    fn is_doc_end(&self, idx: usize) -> Result<bool> {
        if idx >= self.lines.len() {
            return Ok(true);
        }
        let line = &self.lines[idx];
        Ok(yaml_count_indent(line)? == 0 && line.trim() == "...")
    }

    fn skip_ignored_top(&mut self) -> Result<()> {
        while self.index < self.lines.len() {
            let line = &self.lines[self.index];
            if yaml_is_blank_or_comment(line) {
                self.index += 1;
                continue;
            }
            let trimmed = line.trim();
            if yaml_count_indent(line)? == 0
                && (trimmed == "---" || trimmed.starts_with("--- "))
            {
                self.index += 1;
                continue;
            }
            break;
        }
        Ok(())
    }

    fn next_significant(&self, mut i: usize) -> Result<Option<usize>> {
        while i < self.lines.len() {
            if yaml_is_blank_or_comment(&self.lines[i]) {
                i += 1;
                continue;
            }
            if self.is_doc_end(i)? {
                return Ok(None);
            }
            return Ok(Some(i));
        }
        Ok(None)
    }

    fn consume_flow(&mut self, first: &str) -> Result<String> {
        let mut combined = yaml_strip_inline_comment(first).trim().to_owned();
        let mut balance: i32 = 0;
        let mut in_single = false;
        let mut in_double = false;
        let mut escaped = false;

        let scan = |chunk: &str,
                    balance: &mut i32,
                    in_single: &mut bool,
                    in_double: &mut bool,
                    escaped: &mut bool| {
            let mut chars = chunk.chars().peekable();
            while let Some(ch) = chars.next() {
                if *in_double {
                    if *escaped {
                        *escaped = false;
                    } else if ch == '\\' {
                        *escaped = true;
                    } else if ch == '"' {
                        *in_double = false;
                    }
                    continue;
                }
                if *in_single {
                    if ch == '\'' {
                        if chars.peek() == Some(&'\'') {
                            chars.next();
                        } else {
                            *in_single = false;
                        }
                    }
                    continue;
                }
                match ch {
                    '"' => *in_double = true,
                    '\'' => *in_single = true,
                    '[' | '{' => *balance += 1,
                    ']' | '}' => *balance -= 1,
                    _ => {}
                }
            }
        };

        scan(&combined, &mut balance, &mut in_single, &mut in_double, &mut escaped);
        while balance > 0 && self.index < self.lines.len() {
            let extra = yaml_strip_inline_comment(&self.lines[self.index]).trim();
            self.index += 1;
            if extra.is_empty() {
                continue;
            }
            combined.push(' ');
            combined.push_str(extra);
            scan(extra, &mut balance, &mut in_single, &mut in_double, &mut escaped);
        }
        ensure!(
            balance == 0 && !in_single && !in_double,
            "unterminated YAML flow collection"
        );
        Ok(combined)
    }

    fn consume_block_scalar(
        &mut self,
        header: YamlBlockHeader,
        parent_indent: usize,
    ) -> Result<String> {
        let mut raw_lines = Vec::new();
        let mut content_indent = header.explicit_indent.map(|d| parent_indent + d);

        while self.index < self.lines.len() {
            let line = &self.lines[self.index];
            if line.trim().is_empty() {
                raw_lines.push(line.clone());
                self.index += 1;
                continue;
            }
            let ind = yaml_count_indent(line)?;
            match content_indent {
                None => {
                    if ind <= parent_indent {
                        break;
                    }
                    content_indent = Some(ind);
                }
                Some(ci) if ind < ci => break,
                Some(_) => {}
            }
            raw_lines.push(line.clone());
            self.index += 1;
        }

        let Some(content_indent) = content_indent else {
            return Ok(match header.chomp {
                YamlBlockChomp::Keep => "\n".repeat(raw_lines.len()),
                YamlBlockChomp::Strip | YamlBlockChomp::Clip => String::new(),
            });
        };

        let stripped: Vec<&str> = raw_lines
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    ""
                } else {
                    &line[content_indent..]
                }
            })
            .collect();

        let mut trailing_blanks = 0usize;
        while trailing_blanks < stripped.len()
            && stripped[stripped.len() - 1 - trailing_blanks].is_empty()
        {
            trailing_blanks += 1;
        }
        let core = &stripped[..stripped.len() - trailing_blanks];

        let mut body = if !header.folded {
            core.join("\n")
        } else {
            let mut out = String::new();
            let mut prev_normal = false;
            let mut pending_blanks = 0usize;
            for line in core {
                if line.is_empty() {
                    pending_blanks += 1;
                    continue;
                }
                let more_indented = line.starts_with(' ') || line.starts_with('\t');
                if !out.is_empty() {
                    if pending_blanks > 0 {
                        let extra = usize::from(more_indented || !prev_normal);
                        for _ in 0..(pending_blanks + extra) {
                            out.push('\n');
                        }
                    } else if more_indented || !prev_normal {
                        out.push('\n');
                    } else {
                        out.push(' ');
                    }
                }
                pending_blanks = 0;
                out.push_str(line);
                prev_normal = !more_indented;
            }
            out
        };

        match header.chomp {
            YamlBlockChomp::Strip => Ok(body),
            YamlBlockChomp::Keep => {
                for _ in 0..(1 + trailing_blanks) {
                    body.push('\n');
                }
                Ok(body)
            }
            YamlBlockChomp::Clip => {
                if !core.is_empty() {
                    body.push('\n');
                }
                Ok(body)
            }
        }
    }

    fn consume_plain_continuation(&mut self, first: &str, min_indent: usize) -> Result<Value> {
        let mut out = yaml_strip_inline_comment(first).trim().to_owned();
        if out.starts_with('"') || out.starts_with('\'') {
            return yaml_parse_scalar(&out);
        }
        while self.index < self.lines.len() {
            let line = &self.lines[self.index];
            if yaml_is_blank_or_comment(line) || self.is_doc_end(self.index)? {
                break;
            }
            let ind = yaml_count_indent(line)?;
            if ind < min_indent {
                break;
            }
            let trimmed = &line[ind..];
            if yaml_is_sequence_line(trimmed) || yaml_split_key_value(trimmed)?.is_some() {
                break;
            }
            out.push(' ');
            out.push_str(yaml_strip_inline_comment(trimmed).trim());
            self.index += 1;
        }
        yaml_parse_scalar(&out)
    }

    fn parse_inline_or_nested(
        &mut self,
        rest: &str,
        parent_indent: usize,
        depth: usize,
    ) -> Result<Value> {
        let cleaned = yaml_strip_inline_comment(rest).trim();
        if cleaned.is_empty() {
            let Some(next_idx) = self.next_significant(self.index)? else {
                return Ok(Value::Null);
            };
            let next_indent = yaml_count_indent(&self.lines[next_idx])?;
            let next_trimmed = &self.lines[next_idx][next_indent..];
            if next_indent > parent_indent {
                self.index = next_idx;
                return self.parse_block(next_indent, depth + 1);
            }
            if next_indent == parent_indent && yaml_is_sequence_line(next_trimmed) {
                self.index = next_idx;
                return self.parse_sequence(parent_indent, depth + 1);
            }
            return Ok(Value::Null);
        }
        if let Some(header) = yaml_parse_block_scalar_header(rest) {
            return Ok(Value::String(
                self.consume_block_scalar(header, parent_indent)?,
            ));
        }
        if cleaned.starts_with('[') || cleaned.starts_with('{') {
            let flow = self.consume_flow(rest)?;
            let mut flow_parser = YamlFlowParser {
                src: &flow,
                pos: 0,
                nodes: &mut self.nodes,
            };
            let val = flow_parser.parse_node(depth + 1)?;
            flow_parser.skip_ws();
            ensure!(
                flow_parser.peek().is_none(),
                "trailing content after YAML flow collection"
            );
            return Ok(val);
        }
        self.consume_plain_continuation(rest, parent_indent + 1)
    }

    fn parse_mapping(
        &mut self,
        map_indent: usize,
        depth: usize,
        initial: Option<(String, String)>,
    ) -> Result<Value> {
        ensure!(
            depth <= MAX_PARSE_DEPTH,
            "AI config exceeds maximum nesting depth"
        );
        self.tick()?;
        let mut map = serde_json::Map::new();
        if let Some((key, rest)) = initial {
            let val = self.parse_inline_or_nested(&rest, map_indent, depth)?;
            map.insert(key, val);
        }
        loop {
            let Some(next_idx) = self.next_significant(self.index)? else {
                break;
            };
            let ind = yaml_count_indent(&self.lines[next_idx])?;
            if ind < map_indent {
                break;
            }
            ensure!(
                ind == map_indent,
                "unexpected YAML indentation at line {}",
                next_idx + 1
            );
            let content = self.lines[next_idx][ind..].to_owned();
            if yaml_is_sequence_line(&content) {
                break;
            }
            let Some((key, rest)) = yaml_split_key_value(&content)? else {
                bail!("expected YAML mapping entry at line {}", next_idx + 1);
            };
            self.index = next_idx + 1;
            let val = self.parse_inline_or_nested(&rest, map_indent, depth)?;
            map.insert(key, val);
        }
        Ok(Value::Object(map))
    }

    fn parse_sequence(&mut self, seq_indent: usize, depth: usize) -> Result<Value> {
        ensure!(
            depth <= MAX_PARSE_DEPTH,
            "AI config exceeds maximum nesting depth"
        );
        self.tick()?;
        let mut arr = Vec::new();
        loop {
            let Some(next_idx) = self.next_significant(self.index)? else {
                break;
            };
            let ind = yaml_count_indent(&self.lines[next_idx])?;
            if ind < seq_indent {
                break;
            }
            ensure!(
                ind == seq_indent,
                "unexpected YAML sequence indentation at line {}",
                next_idx + 1
            );
            let content = self.lines[next_idx][ind..].to_owned();
            if !yaml_is_sequence_line(&content) {
                break;
            }
            self.index = next_idx + 1;
            let after_dash = &content[1..];
            let extra_spaces = after_dash.bytes().take_while(|&b| b == b' ').count();
            let rest = &after_dash[extra_spaces..];
            let item_indent = seq_indent + 1 + extra_spaces;
            let cleaned = yaml_strip_inline_comment(rest).trim();
            if cleaned.is_empty() {
                if let Some(sub_idx) = self.next_significant(self.index)? {
                    let sub_indent = yaml_count_indent(&self.lines[sub_idx])?;
                    if sub_indent > seq_indent {
                        self.index = sub_idx;
                        arr.push(self.parse_block(sub_indent, depth + 1)?);
                        continue;
                    }
                }
                arr.push(Value::Null);
                continue;
            }
            if let Some(header) = yaml_parse_block_scalar_header(rest) {
                arr.push(Value::String(
                    self.consume_block_scalar(header, seq_indent)?,
                ));
                continue;
            }
            if cleaned.starts_with('[') || cleaned.starts_with('{') {
                let flow = self.consume_flow(rest)?;
                let mut flow_parser = YamlFlowParser {
                    src: &flow,
                    pos: 0,
                    nodes: &mut self.nodes,
                };
                let val = flow_parser.parse_node(depth + 1)?;
                flow_parser.skip_ws();
                ensure!(
                    flow_parser.peek().is_none(),
                    "trailing content after YAML flow collection"
                );
                arr.push(val);
                continue;
            }
            if yaml_is_sequence_line(rest) {
                self.lines[next_idx] = format!("{}{rest}", " ".repeat(item_indent));
                self.index = next_idx;
                arr.push(self.parse_sequence(item_indent, depth + 1)?);
                continue;
            }
            if let Some(kv) = yaml_split_key_value(rest)? {
                arr.push(self.parse_mapping(item_indent, depth + 1, Some(kv))?);
                continue;
            }
            arr.push(self.consume_plain_continuation(rest, item_indent)?);
        }
        Ok(Value::Array(arr))
    }

    fn parse_block(&mut self, indent: usize, depth: usize) -> Result<Value> {
        ensure!(
            depth <= MAX_PARSE_DEPTH,
            "AI config exceeds maximum nesting depth"
        );
        let Some(next_idx) = self.next_significant(self.index)? else {
            return Ok(Value::Object(serde_json::Map::new()));
        };
        self.index = next_idx;
        let ind = yaml_count_indent(&self.lines[self.index])?;
        if ind < indent {
            return Ok(Value::Null);
        }
        let content = self.lines[self.index][ind..].to_owned();
        if yaml_is_sequence_line(&content) {
            return self.parse_sequence(ind, depth);
        }
        if yaml_split_key_value(&content)?.is_some() {
            return self.parse_mapping(ind, depth, None);
        }
        let cleaned = yaml_strip_inline_comment(&content).trim();
        if cleaned.starts_with('[') || cleaned.starts_with('{') {
            self.index += 1;
            let flow = self.consume_flow(&content)?;
            let mut flow_parser = YamlFlowParser {
                src: &flow,
                pos: 0,
                nodes: &mut self.nodes,
            };
            let val = flow_parser.parse_node(depth)?;
            flow_parser.skip_ws();
            ensure!(
                flow_parser.peek().is_none(),
                "trailing content after YAML flow collection"
            );
            return Ok(val);
        }
        self.index += 1;
        self.consume_plain_continuation(&content, ind + 1)
    }
}

pub(crate) fn parse_yaml_value(raw: &str, max_bytes: usize) -> Result<Value> {
    ensure!(
        raw.len() <= max_bytes,
        "AI config exceeds {max_bytes} byte limit"
    );
    ensure!(!raw.contains('\0'), "AI config contains NUL byte");
    let src = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let mut parser = YamlParser::new(src);
    parser.skip_ignored_top()?;
    if parser.next_significant(parser.index)?.is_none() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    let val = parser.parse_block(0, 0)?;
    if let Some(trailing) = parser.next_significant(parser.index)? {
        bail!("unexpected trailing YAML content at line {}", trailing + 1);
    }
    Ok(val)
}

// ---------------------------------------------------------------------------
// Extension Manifest, Merged AI Config, & Extension Discovery
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionCommandManifest {
    pub name: String,
    pub title: String,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionToolManifest {
    pub name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functionalities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionSkillDeclaration {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaredMcpServer {
    pub name: String,
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl DeclaredMcpServer {
    #[allow(dead_code)]
    pub fn env_keys(&self) -> Vec<String> {
        self.env.keys().cloned().collect()
    }

    #[allow(dead_code)]
    pub fn header_keys(&self) -> Vec<String> {
        self.headers.keys().cloned().collect()
    }

    /// Stable SHA-256 fingerprint over every execution-relevant field so any
    /// later manifest change invalidates prior approval and forces re-review.
    #[allow(dead_code)]
    pub fn config_fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        let feed = |h: &mut Sha256, tag: &str, value: &str| {
            h.update((tag.len() as u64).to_be_bytes());
            h.update(tag.as_bytes());
            h.update((value.len() as u64).to_be_bytes());
            h.update(value.as_bytes());
        };
        feed(&mut hasher, "name", &self.name);
        feed(&mut hasher, "transport", &self.transport);
        feed(&mut hasher, "command", self.command.as_deref().unwrap_or(""));
        hasher.update((self.args.len() as u64).to_be_bytes());
        for arg in &self.args {
            feed(&mut hasher, "arg", arg);
        }
        hasher.update((self.env.len() as u64).to_be_bytes());
        for (k, v) in &self.env {
            feed(&mut hasher, "env_k", k);
            feed(&mut hasher, "env_v", v);
        }
        feed(&mut hasher, "url", self.url.as_deref().unwrap_or(""));
        hasher.update((self.headers.len() as u64).to_be_bytes());
        for (k, v) in &self.headers {
            feed(&mut hasher, "hdr_k", k);
            feed(&mut hasher, "hdr_v", v);
        }
        format!("{:x}", hasher.finalize())
    }

    #[allow(dead_code)]
    pub fn to_mcp_server_config(
        &self,
        registered_name: &str,
    ) -> Result<xcast_core::mcp::McpServerConfig> {
        let config = xcast_core::mcp::McpServerConfig {
            name: registered_name.to_owned(),
            transport: self.transport.clone(),
            command: self.command.clone(),
            args: self.args.clone(),
            env: self.env.clone(),
            url: self.url.clone(),
            headers: self.headers.clone(),
            description: self.description.clone(),
            source: None,
        };
        xcast_core::mcp::validate_server(&config)?;
        Ok(config)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtensionAiConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evals: Vec<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<ExtensionSkillDeclaration>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp: Vec<DeclaredMcpServer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub directory: PathBuf,
    pub extension_id: String,
    pub name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<ExtensionCommandManifest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ExtensionToolManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<ExtensionAiConfig>,
    pub has_help_markdown: bool,
}

fn parse_declared_mcp_entry(raw: &Value, fallback_name: &str) -> Result<DeclaredMcpServer> {
    let obj = raw
        .as_object()
        .context("ai.mcp server entry must be an object")?;
    let name = match obj.get("name").filter(|v| !v.is_null()) {
        Some(val) => val
            .as_str()
            .context("ai.mcp server name must be a string")?
            .trim()
            .to_owned(),
        None => fallback_name.trim().to_owned(),
    };
    ensure!(
        !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control),
        "ai.mcp server name must be 1–128 non-control characters"
    );

    let explicit_transport = obj
        .get("transport")
        .or_else(|| obj.get("type"))
        .filter(|v| !v.is_null());
    let transport = match explicit_transport {
        Some(val) => {
            let t = val
                .as_str()
                .context("ai.mcp transport/type must be a string")?;
            ensure!(
                matches!(t, "stdio" | "http" | "sse" | "streamable_http"),
                "unsupported ai.mcp transport: {t}"
            );
            t.to_owned()
        }
        None if obj.get("command").is_some_and(|v| !v.is_null())
            && obj.get("url").is_none_or(Value::is_null) =>
        {
            "stdio".to_owned()
        }
        None if obj.get("url").is_some_and(|v| !v.is_null())
            && obj.get("command").is_none_or(Value::is_null) =>
        {
            "http".to_owned()
        }
        None => bail!("ai.mcp server requires transport/type or unambiguous command/url"),
    };

    let description = match obj.get("description").filter(|v| !v.is_null()) {
        Some(val) => {
            let desc = val
                .as_str()
                .context("ai.mcp description must be a string")?;
            ensure!(
                desc.len() <= 512 && !desc.chars().any(char::is_control),
                "invalid ai.mcp server description"
            );
            Some(desc.to_owned())
        }
        None => None,
    };

    let server = if transport == "stdio" {
        let command = obj
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .context("stdio ai.mcp server command is required")?;
        ensure!(
            !command.is_empty() && command.len() <= 1024 && !command.chars().any(char::is_control),
            "invalid stdio ai.mcp command"
        );
        let mut args = Vec::new();
        if let Some(raw_args) = obj.get("args").filter(|v| !v.is_null()) {
            let arr = raw_args
                .as_array()
                .context("ai.mcp args must be an array")?;
            ensure!(arr.len() <= 32, "too many ai.mcp arguments (max 32)");
            for arg in arr {
                let s = arg.as_str().context("ai.mcp arg must be a string")?;
                ensure!(
                    s.len() <= 4096 && !s.contains('\0'),
                    "invalid ai.mcp stdio argument"
                );
                args.push(s.to_owned());
            }
        }
        let mut env = BTreeMap::new();
        if let Some(raw_env) = obj.get("env").filter(|v| !v.is_null()) {
            let map = raw_env
                .as_object()
                .context("ai.mcp env must be an object")?;
            ensure!(map.len() <= 32, "too many ai.mcp env variables (max 32)");
            for (k, v) in map {
                ensure!(
                    !k.is_empty()
                        && k.len() <= 128
                        && !k.contains('=')
                        && !k.chars().any(char::is_control),
                    "invalid ai.mcp environment variable name"
                );
                ensure!(
                    !FORBIDDEN_MCP_ENV_KEYS
                        .iter()
                        .any(|blocked| k.eq_ignore_ascii_case(blocked)),
                    "forbidden loader override environment variable: {k}"
                );
                let val = v.as_str().context("ai.mcp env value must be a string")?;
                ensure!(
                    val.len() <= 4096 && !val.contains('\0'),
                    "invalid ai.mcp environment variable value"
                );
                env.insert(k.clone(), val.to_owned());
            }
        }
        DeclaredMcpServer {
            name,
            transport,
            command: Some(command.to_owned()),
            args,
            env,
            url: None,
            headers: BTreeMap::new(),
            description,
        }
    } else {
        let url = obj
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .context("HTTP/SSE ai.mcp server URL is required")?;
        ensure!(
            !url.is_empty() && url.len() <= 4096,
            "invalid ai.mcp server URL"
        );
        xcast_core::ai::origin(url).context(
            "ai.mcp URL must use HTTPS or loopback HTTP without credentials, query, or fragment",
        )?;
        let mut headers = BTreeMap::new();
        if let Some(raw_headers) = obj.get("headers").filter(|v| !v.is_null()) {
            let map = raw_headers
                .as_object()
                .context("ai.mcp headers must be an object")?;
            ensure!(map.len() <= 16, "too many ai.mcp headers (max 16)");
            for (k, v) in map {
                ensure!(
                    !k.is_empty()
                        && k.len() <= 128
                        && !k.chars().any(char::is_control)
                        && !k.eq_ignore_ascii_case("host")
                        && !k.eq_ignore_ascii_case("content-length"),
                    "invalid ai.mcp header name"
                );
                let val = v.as_str().context("ai.mcp header value must be a string")?;
                ensure!(
                    val.len() <= 4096 && !val.chars().any(|c| matches!(c, '\r' | '\n' | '\0')),
                    "invalid ai.mcp header value"
                );
                headers.insert(k.clone(), val.to_owned());
            }
        }
        DeclaredMcpServer {
            name,
            transport,
            command: None,
            args: Vec::new(),
            env: BTreeMap::new(),
            url: Some(url.to_owned()),
            headers,
            description,
        }
    };

    // Cross-validate against xcast-core's MCP server contract so approved servers
    // are guaranteed compatible with `mcp-servers.json`.
    let _ = server.to_mcp_server_config(&server.name)?;
    Ok(server)
}

pub fn parse_declared_mcp_servers(
    value: &Value,
    default_server_name: &str,
) -> Result<Vec<DeclaredMcpServer>> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let mut raw_entries: Vec<(String, &Value)> = Vec::new();
    if let Some(arr) = value.as_array() {
        for item in arr {
            raw_entries.push((default_server_name.to_owned(), item));
        }
    } else if let Some(obj) = value.as_object() {
        let is_single = obj.contains_key("command")
            || obj.contains_key("url")
            || obj.contains_key("type")
            || obj.contains_key("transport");
        if !is_single {
            if let Some(nested) = obj.get("mcpServers").and_then(Value::as_object) {
                for (k, v) in nested {
                    raw_entries.push((k.clone(), v));
                }
            } else {
                for (k, v) in obj {
                    raw_entries.push((k.clone(), v));
                }
            }
        } else {
            raw_entries.push((default_server_name.to_owned(), value));
        }
    } else {
        bail!("ai.mcp must be an object or array of server entries");
    }

    ensure!(
        raw_entries.len() <= MAX_DECLARED_MCP_SERVERS,
        "ai.mcp declares more than {MAX_DECLARED_MCP_SERVERS} servers"
    );
    let mut servers = Vec::with_capacity(raw_entries.len());
    let mut seen = HashSet::new();
    for (fallback_name, entry) in raw_entries {
        let server = parse_declared_mcp_entry(entry, &fallback_name)?;
        ensure!(
            seen.insert(server.name.clone()),
            "duplicate ai.mcp server name: {}",
            server.name
        );
        servers.push(server);
    }
    Ok(servers)
}

pub(crate) fn parse_extension_ai_config(
    ai_val: &Value,
    extension_name: &str,
) -> Result<ExtensionAiConfig> {
    let ai_obj = ai_val
        .as_object()
        .context("manifest ai must be an object")?;

    let instructions = match ai_obj.get("instructions").filter(|v| !v.is_null()) {
        Some(val) => {
            let text = val
                .as_str()
                .context("ai.instructions must be a string")?;
            ensure!(
                text.len() <= MAX_AI_INSTRUCTIONS_BYTES && !text.contains('\0'),
                "ai.instructions exceeds 64 KiB limit or contains NUL"
            );
            Some(text.to_owned())
        }
        None => None,
    };

    let model_provider = match ai_obj.get("modelProvider").filter(|v| !v.is_null()) {
        Some(val) => {
            let provider = val
                .as_str()
                .context("ai.modelProvider must be a string")?;
            ensure!(
                is_valid_entry_name(provider),
                "invalid ai.modelProvider name: {provider}"
            );
            Some(provider.to_owned())
        }
        None => None,
    };

    let mut evals = Vec::new();
    if let Some(raw_evals) = ai_obj.get("evals").filter(|v| !v.is_null()) {
        let arr = raw_evals
            .as_array()
            .context("ai.evals must be an array")?;
        ensure!(
            arr.len() <= MAX_AI_EVALS,
            "ai.evals exceeds maximum {MAX_AI_EVALS} entries"
        );
        for item in arr {
            let obj = item
                .as_object()
                .context("ai.evals entries must be objects")?;
            if let Some(input) = obj.get("input").filter(|v| !v.is_null()) {
                let s = input
                    .as_str()
                    .context("ai.evals input must be a string")?;
                ensure!(
                    s.len() <= 16 * 1024 && !s.contains('\0'),
                    "ai.evals input exceeds 16 KiB limit"
                );
            }
            if let Some(mocks) = obj.get("mocks").filter(|v| !v.is_null()) {
                ensure!(mocks.is_object(), "ai.evals mocks must be an object");
            }
            if let Some(expected) = obj.get("expected").filter(|v| !v.is_null()) {
                ensure!(expected.is_array(), "ai.evals expected must be an array");
            }
            evals.push(item.clone());
        }
    }

    let mut skills = Vec::new();
    if let Some(raw_skills) = ai_obj.get("skills").filter(|v| !v.is_null()) {
        let arr = raw_skills
            .as_array()
            .context("ai.skills must be an array")?;
        ensure!(
            arr.len() <= MAX_SKILLS_PER_EXTENSION,
            "ai.skills exceeds maximum {MAX_SKILLS_PER_EXTENSION} skills"
        );
        let mut seen = HashSet::new();
        for item in arr {
            let decl = if let Some(s) = item.as_str() {
                ensure!(is_valid_skill_name(s), "invalid ai.skills name: {s}");
                ExtensionSkillDeclaration {
                    name: s.to_owned(),
                    title: None,
                    description: None,
                    icon: None,
                }
            } else if let Some(obj) = item.as_object() {
                let name = obj
                    .get("name")
                    .and_then(Value::as_str)
                    .context("ai.skills item name is required")?;
                ensure!(
                    is_valid_skill_name(name),
                    "ai.skills item name must match ^[a-z0-9-]+$ (<= 64 chars): {name}"
                );
                let title = match obj.get("title").filter(|v| !v.is_null()) {
                    Some(v) => {
                        let s = v.as_str().context("ai.skills title must be a string")?;
                        ensure!(
                            s.len() <= 128 && !s.chars().any(char::is_control),
                            "invalid ai.skills title"
                        );
                        Some(s.to_owned())
                    }
                    None => None,
                };
                let description = match obj.get("description").filter(|v| !v.is_null()) {
                    Some(v) => {
                        let s = v
                            .as_str()
                            .context("ai.skills description must be a string")?;
                        ensure!(
                            s.chars().count() <= MAX_SKILL_DESCRIPTION_CHARS && !s.contains('\0'),
                            "ai.skills description exceeds 1024 characters"
                        );
                        Some(s.to_owned())
                    }
                    None => None,
                };
                let icon = match obj.get("icon").filter(|v| !v.is_null()) {
                    Some(v) => {
                        let s = v.as_str().context("ai.skills icon must be a string")?;
                        ensure!(
                            s.len() <= 512 && !s.chars().any(char::is_control),
                            "invalid ai.skills icon"
                        );
                        Some(s.to_owned())
                    }
                    None => None,
                };
                ExtensionSkillDeclaration {
                    name: name.to_owned(),
                    title,
                    description,
                    icon,
                }
            } else {
                bail!("ai.skills items must be strings or objects");
            };
            ensure!(
                seen.insert(decl.name.clone()),
                "duplicate ai.skills name: {}",
                decl.name
            );
            skills.push(decl);
        }
    }

    let mcp = match ai_obj.get("mcp").filter(|v| !v.is_null()) {
        Some(raw_mcp) => parse_declared_mcp_servers(raw_mcp, extension_name)?,
        None => Vec::new(),
    };

    Ok(ExtensionAiConfig {
        instructions,
        model_provider,
        evals,
        skills,
        mcp,
    })
}

/// Load optional `ai.yaml`, `ai.yml`, or `ai.json5` beside `package.json`,
/// rejecting oversized files (>256 KiB) and symlinks escaping the extension dir.
pub(crate) fn load_optional_ai_config_file(
    directory: &Path,
) -> Result<Option<(String, serde_json::Map<String, Value>)>> {
    for filename in AI_CONFIG_FILENAMES {
        let Some(raw) = read_bounded_no_symlink_file_in_dir(
            directory,
            Path::new(filename),
            MAX_AI_CONFIG_BYTES,
            filename,
        )?
        else {
            continue;
        };
        let parsed = if filename.ends_with(".json5") {
            parse_json5_value(&raw, MAX_AI_CONFIG_BYTES as usize)?
        } else {
            parse_yaml_value(&raw, MAX_AI_CONFIG_BYTES as usize)?
        };
        let obj = parsed
            .as_object()
            .cloned()
            .with_context(|| format!("{filename} root value must be an object"))?;
        return Ok(Some(((*filename).to_owned(), obj)));
    }
    Ok(None)
}

/// Parse `package.json` and merge any optional `ai.yaml` / `ai.yml` / `ai.json5`
/// on top of `package.json`'s `ai` block.
pub fn load_merged_manifest_value(directory: &Path) -> Result<Value> {
    let raw_pkg = read_bounded_no_symlink_file_in_dir(
        directory,
        Path::new("package.json"),
        MAX_AI_CONFIG_BYTES,
        "package.json",
    )?
    .context("package.json not found in extension directory")?;
    let mut manifest: Value =
        serde_json::from_str(&raw_pkg).context("extension package.json is not valid JSON")?;
    let pkg_obj = manifest
        .as_object_mut()
        .context("extension package.json must be a JSON object")?;
    if let Some(existing_ai) = pkg_obj.get("ai") {
        ensure!(
            existing_ai.is_null() || existing_ai.is_object(),
            "manifest ai must be an object"
        );
    }
    if let Some((_, file_ai)) = load_optional_ai_config_file(directory)? {
        let mut merged = pkg_obj
            .get("ai")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (k, v) in file_ai {
            merged.insert(k, v);
        }
        pkg_obj.insert("ai".to_owned(), Value::Object(merged));
    }
    Ok(manifest)
}

#[allow(dead_code)]
pub fn load_extension_manifest(directory: &Path) -> Result<ExtensionManifest> {
    let canonical = directory.canonicalize().context("extension directory")?;
    let manifest = load_merged_manifest_value(&canonical)?;
    ensure!(
        supports_current_platform(&manifest)?,
        "extension does not support macOS"
    );
    let name = manifest["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("extension name required")?
        .to_owned();
    let title = manifest["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(&name)
        .to_owned();
    let description = manifest["description"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let author = manifest["author"]
        .as_str()
        .or_else(|| manifest["author"]["name"].as_str())
        .unwrap_or("")
        .to_owned();
    let owner = manifest["owner"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let mut commands = Vec::new();
    if let Some(raw_commands) = manifest.get("commands").filter(|v| !v.is_null()) {
        let arr = raw_commands
            .as_array()
            .context("extension commands must be an array")?;
        let mut seen = HashSet::new();
        for item in arr {
            let cmd_name = item["name"].as_str().context("command name required")?;
            ensure!(is_valid_entry_name(cmd_name), "invalid command name: {cmd_name}");
            ensure!(seen.insert(cmd_name), "duplicate command name: {cmd_name}");
            let mode = item["mode"]
                .as_str()
                .filter(|m| matches!(*m, "view" | "no-view" | "menu-bar"))
                .context("unsupported command mode")?;
            validate_command_interval(item)?;
            commands.push(ExtensionCommandManifest {
                name: cmd_name.to_owned(),
                title: item["title"].as_str().unwrap_or(cmd_name).to_owned(),
                mode: mode.to_owned(),
                description: item["description"].as_str().map(str::to_owned),
                interval: item["interval"].as_str().map(str::to_owned),
            });
        }
    }

    let mut tools = Vec::new();
    if let Some(raw_tools) = manifest.get("tools").filter(|v| !v.is_null()) {
        let arr = raw_tools
            .as_array()
            .context("extension tools must be an array")?;
        let mut seen = HashSet::new();
        for item in arr {
            let tool_name = item["name"].as_str().context("tool name required")?;
            ensure!(is_valid_entry_name(tool_name), "invalid tool name: {tool_name}");
            ensure!(seen.insert(tool_name), "duplicate tool name: {tool_name}");
            let mut functionalities = Vec::new();
            if let Some(raw_funcs) = item.get("functionalities").filter(|v| !v.is_null()) {
                let funcs = raw_funcs
                    .as_array()
                    .context("tool functionalities must be an array")?;
                for f in funcs {
                    let s = f
                        .as_str()
                        .context("tool functionalities must contain strings")?;
                    ensure!(
                        matches!(s, "AI mention search" | "AI tool"),
                        "unsupported tool functionality: {s}"
                    );
                    functionalities.push(s.to_owned());
                }
            }
            tools.push(ExtensionToolManifest {
                name: tool_name.to_owned(),
                title: item["title"].as_str().unwrap_or(tool_name).to_owned(),
                description: item["description"].as_str().map(str::to_owned),
                icon: item["icon"].as_str().map(str::to_owned),
                functionalities,
            });
        }
    }

    let resource_provider = match manifest.get("resourceProvider").filter(|v| !v.is_null()) {
        Some(val) => {
            let provider = val
                .as_str()
                .context("resourceProvider must be a string")?;
            ensure!(
                is_valid_entry_name(provider),
                "invalid resourceProvider name: {provider}"
            );
            Some(provider.to_owned())
        }
        None => None,
    };

    let ai = match manifest.get("ai").filter(|v| !v.is_null()) {
        Some(ai_val) => Some(parse_extension_ai_config(ai_val, &name)?),
        None => None,
    };

    let has_help_markdown = load_extension_help_markdown(&canonical).is_some();
    let extension_id = extension_identity_key(&canonical)?;

    Ok(ExtensionManifest {
        directory: canonical,
        extension_id,
        name,
        title,
        description,
        author,
        owner,
        commands,
        tools,
        resource_provider,
        ai,
        has_help_markdown,
    })
}

#[allow(dead_code)]
pub fn discover_installed_extension_directories(store: &Store, data_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();

    let mut push_if_valid = |candidate: PathBuf| {
        if let Ok(meta) = fs::symlink_metadata(&candidate) {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return;
            }
        } else {
            return;
        }
        if let Ok(canonical) = candidate.canonicalize() {
            if canonical.join("package.json").is_file() && seen.insert(canonical.clone()) {
                dirs.push(canonical);
            }
        }
    };

    if let Ok(entries) = store.list() {
        for entry in entries
            .into_iter()
            .filter(|e| e.kind == EntryKind::Extension)
        {
            if let Ok(target) = serde_json::from_str::<ExtensionTarget>(&entry.target) {
                push_if_valid(target.directory);
            }
        }
    }

    for managed_parent in [
        data_dir.join("community-extensions"),
        data_dir.join("store").join("extensions"),
    ] {
        let Ok(read_dir) = fs::read_dir(&managed_parent) else {
            continue;
        };
        let mut children: Vec<PathBuf> = read_dir
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| !n.starts_with('.'))
            })
            .collect();
        children.sort();
        for child in children {
            push_if_valid(child);
        }
    }

    dirs.sort();
    dirs
}

#[allow(dead_code)]
pub fn discover_extension_manifests(store: &Store, data_dir: &Path) -> Vec<ExtensionManifest> {
    discover_installed_extension_directories(store, data_dir)
        .into_iter()
        .filter_map(|dir| load_extension_manifest(&dir).ok())
        .collect()
}

// ---------------------------------------------------------------------------
// Bundled Agent Skills (`ai.skills` + `skills/<name>/SKILL.md`)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionSkillDescriptor {
    pub extension_id: String,
    pub extension_name: String,
    pub extension_title: String,
    pub extension_directory: PathBuf,
    pub name: String,
    pub title: String,
    pub description: String,
    pub content: String,
    pub source_path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Always `false`: untrusted extension skills must ONLY be injected on
    /// explicit user `@skill` mention, never silently into all chats.
    pub auto_inject: bool,
}

fn humanize_skill_name(name: &str) -> String {
    name.split('-')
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

/// Strictly validate a `SKILL.md` file's YAML frontmatter and body.
/// Enforces:
/// - total size <= 64 KiB, no NUL bytes
/// - valid `---` YAML frontmatter object
/// - `name` matches `expected_name` (`^[a-z0-9-]+$`, <= 64 chars)
/// - non-empty `description` <= 1024 chars
/// - non-empty Markdown body
pub(crate) fn parse_skill_md_strict(
    expected_name: &str,
    raw: &str,
) -> Result<(String, String, String)> {
    ensure!(
        is_valid_skill_name(expected_name),
        "skill directory name must match ^[a-z0-9-]+$ (<= 64 chars): {expected_name}"
    );
    ensure!(
        (raw.len() as u64) <= MAX_SKILL_MARKDOWN_BYTES,
        "SKILL.md exceeds 64 KiB limit"
    );
    ensure!(!raw.contains('\0'), "SKILL.md contains NUL byte");

    let normalized = raw
        .strip_prefix('\u{FEFF}')
        .unwrap_or(raw)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let after_open = normalized
        .strip_prefix("---\n")
        .context("SKILL.md must begin with YAML frontmatter delimited by '---'")?;

    let mut fm_end = None;
    let mut body_start = None;
    let mut offset = 0usize;
    for line in after_open.split('\n') {
        let line_len = line.len();
        if line.trim() == "---" {
            fm_end = Some(offset);
            let next_offset = offset + line_len;
            body_start = Some(if next_offset < after_open.len() {
                next_offset + 1
            } else {
                next_offset
            });
            break;
        }
        offset += line_len + 1;
    }

    let (Some(fm_end), Some(body_start)) = (fm_end, body_start) else {
        bail!("SKILL.md is missing closing '---' frontmatter delimiter");
    };

    let frontmatter_raw = &after_open[..fm_end];
    let body = after_open[body_start..].trim().to_owned();
    ensure!(!body.is_empty(), "SKILL.md body must not be empty");

    let parsed = parse_yaml_value(frontmatter_raw, MAX_SKILL_MARKDOWN_BYTES as usize)
        .context("SKILL.md frontmatter is not valid YAML")?;
    let fm = parsed
        .as_object()
        .context("SKILL.md frontmatter must be a YAML mapping")?;

    let name = fm
        .get("name")
        .and_then(Value::as_str)
        .context("SKILL.md frontmatter requires string 'name'")?
        .trim();
    ensure!(
        is_valid_skill_name(name),
        "SKILL.md frontmatter 'name' must match ^[a-z0-9-]+$ (<= 64 chars)"
    );
    ensure!(
        name == expected_name,
        "SKILL.md frontmatter name '{name}' does not match directory '{expected_name}'"
    );

    let description = fm
        .get("description")
        .and_then(Value::as_str)
        .context("SKILL.md frontmatter requires string 'description'")?
        .trim();
    ensure!(
        !description.is_empty(),
        "SKILL.md frontmatter 'description' must not be empty"
    );
    ensure!(
        description.chars().count() <= MAX_SKILL_DESCRIPTION_CHARS,
        "SKILL.md frontmatter 'description' exceeds 1024 characters"
    );
    ensure!(
        !description
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t')),
        "SKILL.md frontmatter 'description' contains disallowed control characters"
    );

    Ok((name.to_owned(), description.to_owned(), body))
}

#[allow(dead_code)]
pub fn validate_extension_skill_dir(
    ext_dir: &Path,
    skill_name: &str,
) -> Result<ExtensionSkillDescriptor> {
    ensure!(
        is_valid_skill_name(skill_name),
        "invalid skill name (must match ^[a-z0-9-]+$, <= 64 chars): {skill_name}"
    );
    let canonical_ext = ext_dir.canonicalize().context("extension directory")?;
    let manifest = load_extension_manifest(&canonical_ext)?;
    let rel = Path::new("skills").join(skill_name).join("SKILL.md");
    let raw = read_bounded_no_symlink_file_in_dir(
        &canonical_ext,
        &rel,
        MAX_SKILL_MARKDOWN_BYTES,
        "SKILL.md",
    )?
    .with_context(|| format!("skills/{skill_name}/SKILL.md not found"))?;
    let (name, description, content) = parse_skill_md_strict(skill_name, &raw)?;

    let declared = manifest
        .ai
        .as_ref()
        .and_then(|ai| ai.skills.iter().find(|s| s.name == name));
    let title = declared
        .and_then(|s| s.title.clone())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| humanize_skill_name(&name));
    let icon = declared.and_then(|s| s.icon.clone());

    Ok(ExtensionSkillDescriptor {
        extension_id: manifest.extension_id,
        extension_name: manifest.name,
        extension_title: manifest.title,
        extension_directory: canonical_ext.clone(),
        name,
        title,
        description,
        content,
        source_path: canonical_ext.join(rel),
        icon,
        auto_inject: false,
    })
}

/// Strictly validate all bundled `skills/<name>/SKILL.md` entries inside an
/// extension directory. Rejects symlinks, invalid directory names, path
/// traversal, oversized files (>64 KiB), and malformed frontmatter.
pub(crate) fn validate_extension_skills_in_dir(
    ext_dir: &Path,
) -> Result<Vec<ExtensionSkillDescriptor>> {
    let canonical_ext = ext_dir.canonicalize().context("extension directory")?;
    let skills_root = canonical_ext.join("skills");
    match fs::symlink_metadata(&skills_root) {
        Ok(meta) => {
            ensure!(
                !meta.file_type().is_symlink(),
                "skills directory must not be a symlink"
            );
            ensure!(
                meta.file_type().is_dir(),
                "skills entry must be a directory"
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).context("stat extension skills directory"),
    }

    let mut entries: Vec<PathBuf> = fs::read_dir(&skills_root)
        .context("read extension skills directory")?
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .map(|e| e.path())
        .collect();
    entries.sort();

    let mut out = Vec::new();
    for entry_path in entries {
        let meta = fs::symlink_metadata(&entry_path).context("stat skill subdirectory")?;
        ensure!(
            !meta.file_type().is_symlink(),
            "symlinks are rejected inside extension skills directory"
        );
        ensure!(
            meta.file_type().is_dir(),
            "unexpected non-directory entry inside skills/: {}",
            entry_path.display()
        );
        let dir_name = entry_path
            .file_name()
            .and_then(|s| s.to_str())
            .context("skill directory name must be valid UTF-8")?;
        ensure!(
            is_valid_skill_name(dir_name),
            "invalid skill directory name '{dir_name}' (must match ^[a-z0-9-]+$, <= 64 chars)"
        );
        ensure!(
            out.len() < MAX_SKILLS_PER_EXTENSION,
            "extension exceeds maximum {MAX_SKILLS_PER_EXTENSION} bundled skills"
        );
        out.push(validate_extension_skill_dir(&canonical_ext, dir_name)?);
    }
    Ok(out)
}

/// Fail-closed discovery of valid read-only bundled skills inside a single
/// extension directory. Never returns symlinked, oversized, or malformed skills.
#[allow(dead_code)]
pub fn discover_extension_skills_in_dir(ext_dir: &Path) -> Vec<ExtensionSkillDescriptor> {
    let Ok(canonical_ext) = ext_dir.canonicalize() else {
        return Vec::new();
    };
    let skills_root = canonical_ext.join("skills");
    let Ok(root_meta) = fs::symlink_metadata(&skills_root) else {
        return Vec::new();
    };
    if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
        return Vec::new();
    }
    let Ok(read_dir) = fs::read_dir(&skills_root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = read_dir.flatten().map(|e| e.path()).collect();
    dirs.sort();

    let mut out = Vec::new();
    for dir in dirs {
        if out.len() >= MAX_SKILLS_PER_EXTENSION {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            continue;
        }
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_valid_skill_name(name) {
            continue;
        }
        if let Ok(skill) = validate_extension_skill_dir(&canonical_ext, name) {
            out.push(skill);
        }
    }
    out
}

/// Host query API returning structured read-only skill descriptors across the
/// supplied extension directories. Every descriptor has `auto_inject: false` so
/// Wave 2B `ai_chat_window.rs` injects skills ONLY on explicit `@skill` mention.
#[allow(dead_code)]
pub fn discover_extension_skills(ext_dirs: &[PathBuf]) -> Vec<ExtensionSkillDescriptor> {
    let mut out = Vec::new();
    let mut seen_paths = HashSet::new();
    for dir in ext_dirs {
        if out.len() >= MAX_DISCOVERED_EXTENSION_SKILLS {
            break;
        }
        let Ok(canonical) = dir.canonicalize() else {
            continue;
        };
        if !seen_paths.insert(canonical.clone()) {
            continue;
        }
        for skill in discover_extension_skills_in_dir(&canonical) {
            if out.len() >= MAX_DISCOVERED_EXTENSION_SKILLS {
                break;
            }
            out.push(skill);
        }
    }
    out.sort_by(|a, b| {
        a.extension_name
            .cmp(&b.extension_name)
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

#[allow(dead_code)]
pub fn discover_installed_extension_skills(
    store: &Store,
    data_dir: &Path,
) -> Vec<ExtensionSkillDescriptor> {
    let dirs = discover_installed_extension_directories(store, data_dir);
    discover_extension_skills(&dirs)
}

#[allow(dead_code)]
pub fn discover_all_extension_skills() -> Vec<ExtensionSkillDescriptor> {
    let db_path = xcast_core::default_db_path();
    let Some(data_dir) = db_path.parent() else {
        return Vec::new();
    };
    let Ok(store) = Store::open(&db_path) else {
        return Vec::new();
    };
    discover_installed_extension_skills(&store, data_dir)
}

/// Resolve ONLY skills explicitly referenced by user `@skill` mentions
/// (`@<skill-name>` or `@<ext-name>:<skill-name>`). Never injects skills when
/// `mentions` is empty.
#[allow(dead_code)]
pub fn resolve_mentioned_extension_skills<'a>(
    skills: &'a [ExtensionSkillDescriptor],
    mentions: &[String],
) -> Vec<&'a ExtensionSkillDescriptor> {
    if mentions.is_empty() {
        return Vec::new();
    }
    let normalized_mentions: HashSet<String> = mentions
        .iter()
        .map(|m| m.trim().trim_start_matches('@').to_ascii_lowercase())
        .filter(|m| !m.is_empty())
        .collect();
    if normalized_mentions.is_empty() {
        return Vec::new();
    }
    skills
        .iter()
        .filter(|skill| {
            let scoped = format!(
                "{}:{}",
                skill.extension_name.to_ascii_lowercase(),
                skill.name
            );
            normalized_mentions.contains(&skill.name) || normalized_mentions.contains(&scoped)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Sanitized `help.md` / `HELP.md` Loader for Required Preferences Setup
// ---------------------------------------------------------------------------

fn find_html_tag_end(rest: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (idx, ch) in rest.char_indices().skip(1) {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if ch == '>' => return Some(idx),
            None => {}
        }
    }
    None
}

fn strip_html_blocks_and_tags_pass(input: &str) -> String {
    const DROP_CONTENT_TAGS: &[&str] = &["script", "style", "iframe", "object", "embed", "svg"];

    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut in_code_span_ticks: Option<usize> = None;

    while !rest.is_empty() {
        if rest.starts_with('`') {
            let tick_count = rest.bytes().take_while(|&b| b == b'`').count();
            out.push_str(&rest[..tick_count]);
            rest = &rest[tick_count..];
            match in_code_span_ticks {
                None => in_code_span_ticks = Some(tick_count),
                Some(open) if open == tick_count => in_code_span_ticks = None,
                Some(_) => {}
            }
            continue;
        }

        if in_code_span_ticks.is_some() {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
            continue;
        }

        if rest.starts_with("<!--") {
            if let Some(end) = rest[4..].find("-->") {
                rest = &rest[4 + end + 3..];
            } else {
                break;
            }
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            if let Some(end) = rest[9..].find("]]>") {
                rest = &rest[9 + end + 3..];
            } else {
                break;
            }
            continue;
        }

        if rest.starts_with('<') {
            let after_lt = &rest[1..];
            let first_byte = after_lt.as_bytes().first().copied();
            let looks_like_tag = first_byte.is_some_and(|b| {
                b.is_ascii_alphabetic() || matches!(b, b'/' | b'!' | b'?')
            });
            if looks_like_tag {
                let is_closing = first_byte == Some(b'/');
                let name_slice = if is_closing { &after_lt[1..] } else { after_lt };
                let tag_name_len = name_slice
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
                    .count();
                let tag_name = name_slice[..tag_name_len].to_ascii_lowercase();

                if let Some(close_idx) = find_html_tag_end(rest).or_else(|| rest.find('>')) {
                    let after_open_tag = &rest[close_idx + 1..];
                    let self_closing = rest[..close_idx].trim_end().ends_with('/');
                    if !is_closing
                        && !self_closing
                        && DROP_CONTENT_TAGS.contains(&tag_name.as_str())
                    {
                        let lower_after = after_open_tag.to_ascii_lowercase();
                        let close_prefix = format!("</{tag_name}");
                        let mut search_from = 0usize;
                        let mut found_end = None;
                        while let Some(rel) = lower_after[search_from..].find(&close_prefix) {
                            let abs = search_from + rel;
                            let tail = &after_open_tag[abs + close_prefix.len()..];
                            if let Some(gt) = tail.find('>') {
                                if tail[..gt].trim().is_empty() {
                                    found_end = Some(abs + close_prefix.len() + gt + 1);
                                    break;
                                }
                            }
                            search_from = abs + close_prefix.len();
                        }
                        if let Some(end_pos) = found_end {
                            rest = &after_open_tag[end_pos..];
                        } else {
                            // Unclosed dangerous element: drop remainder fail-closed.
                            break;
                        }
                    } else {
                        rest = after_open_tag;
                    }
                    continue;
                }
            }
        }

        let ch = rest.chars().next().unwrap();
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }

    out
}

fn strip_html_blocks_and_tags_inline(input: &str) -> String {
    let mut current = strip_html_blocks_and_tags_pass(input);
    for _ in 0..7 {
        let next = strip_html_blocks_and_tags_pass(&current);
        if next == current {
            return current;
        }
        current = next;
    }
    current
}

fn decode_markdown_destination_for_scheme_check(raw: &str) -> (String, bool) {
    let mut out = String::with_capacity(raw.len());
    let mut had_entity_or_escape = false;
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            had_entity_or_escape = true;
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if bytes[i] == b'&' {
            if let Some(semi_rel) = raw[i + 1..].find(';') {
                if (1..=32).contains(&semi_rel) {
                    let entity = &raw[i + 1..i + 1 + semi_rel];
                    let decoded = if let Some(num_body) = entity.strip_prefix('#') {
                        if let Some(hex) = num_body
                            .strip_prefix('x')
                            .or_else(|| num_body.strip_prefix('X'))
                        {
                            (!hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                                .then(|| u32::from_str_radix(hex, 16).ok())
                                .flatten()
                                .and_then(char::from_u32)
                        } else {
                            (!num_body.is_empty() && num_body.bytes().all(|b| b.is_ascii_digit()))
                                .then(|| num_body.parse::<u32>().ok())
                                .flatten()
                                .and_then(char::from_u32)
                        }
                    } else if entity.bytes().all(|b| b.is_ascii_alphanumeric()) {
                        match entity.to_ascii_lowercase().as_str() {
                            "colon" => Some(':'),
                            "tab" => Some('\t'),
                            "newline" => Some('\n'),
                            "sol" => Some('/'),
                            "bsol" => Some('\\'),
                            "amp" => Some('&'),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(ch) = decoded {
                        had_entity_or_escape = true;
                        out.push(ch);
                        i += semi_rel + 2;
                        continue;
                    }
                    if entity.starts_with('#') || entity.bytes().all(|b| b.is_ascii_alphanumeric()) {
                        had_entity_or_escape = true;
                    }
                }
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, had_entity_or_escape)
}

fn strip_optional_markdown_link_title(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after_lt) = trimmed.strip_prefix('<') {
        if let Some(gt) = after_lt.find('>') {
            return &after_lt[..gt];
        }
        return after_lt;
    }
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_whitespace() {
            let after = trimmed[idx..].trim_start();
            if after.starts_with('"') || after.starts_with('\'') {
                return trimmed[..idx].trim_end();
            }
        }
    }
    trimmed
}

fn is_safe_markdown_link_target(target: &str) -> bool {
    let dest = strip_optional_markdown_link_title(target).trim();
    if dest.is_empty() {
        return false;
    }
    let (decoded, had_entity_or_escape) = decode_markdown_destination_for_scheme_check(dest);
    let compact: String = decoded
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    if compact.is_empty() {
        return false;
    }
    if let Some(colon_pos) = compact.find(':') {
        let before_colon = &compact[..colon_pos];
        if !before_colon.contains(['/', '?', '#']) {
            let scheme = before_colon.to_ascii_lowercase();
            if !matches!(scheme.as_str(), "http" | "https" | "mailto") {
                return false;
            }
            // Require a literal, un-obfuscated scheme prefix on the raw destination
            // (no entities, backslash escapes, or whitespace/control chars in the scheme).
            let raw_lower = dest.to_ascii_lowercase();
            let literal_ok = match scheme.as_str() {
                "http" => raw_lower.starts_with("http://"),
                "https" => raw_lower.starts_with("https://"),
                "mailto" => raw_lower.starts_with("mailto:"),
                _ => false,
            };
            return literal_ok;
        }
    }
    // Fail closed if any HTML entity or numeric character reference appears before
    // path/query delimiters (blocks obfuscated scheme attempts).
    let before_delim = dest.split(['/', '?']).next().unwrap_or(dest);
    if before_delim.contains("&#") || (had_entity_or_escape && before_delim.contains('&')) {
        return false;
    }
    true
}

fn parse_reference_link_def_line(line: &str) -> Option<&str> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    if !rest.starts_with('[') || rest.starts_with("[]") {
        return None;
    }
    let mut escaped = false;
    for (idx, ch) in rest.char_indices().skip(1) {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '[' {
            return None;
        }
        if ch == ']' {
            let after = &rest[idx + 1..];
            return after.strip_prefix(':');
        }
    }
    None
}

fn neutralize_unsafe_reference_link_defs(input: &str) -> String {
    let lines: Vec<&str> = input.split('\n').collect();
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        if let Some(after_colon) = parse_reference_link_def_line(line) {
            let trimmed_after = after_colon.trim();
            if !trimmed_after.is_empty() {
                if is_safe_markdown_link_target(trimmed_after) {
                    out.push(line);
                }
                i += 1;
                continue;
            }
            // Multiline reference definition: destination is on the next non-empty line.
            if i + 1 < lines.len() {
                let next_trimmed = lines[i + 1].trim();
                if !next_trimmed.is_empty() {
                    if is_safe_markdown_link_target(next_trimmed) {
                        out.push(line);
                        out.push(lines[i + 1]);
                    }
                    i += 2;
                    continue;
                }
            }
        }
        out.push(line);
        i += 1;
    }
    out.join("\n")
}

fn neutralize_unsafe_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut in_code_span_ticks: Option<usize> = None;

    while !rest.is_empty() {
        if rest.starts_with('`') {
            let tick_count = rest.bytes().take_while(|&b| b == b'`').count();
            out.push_str(&rest[..tick_count]);
            rest = &rest[tick_count..];
            match in_code_span_ticks {
                None => in_code_span_ticks = Some(tick_count),
                Some(open) if open == tick_count => in_code_span_ticks = None,
                Some(_) => {}
            }
            continue;
        }
        if in_code_span_ticks.is_some() {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
            continue;
        }
        let is_image = rest.starts_with("![");
        if is_image || rest.starts_with('[') {
            let label_start = if is_image { 2 } else { 1 };
            if let Some(close_bracket_rel) = rest[label_start..].find("](") {
                let label = &rest[label_start..label_start + close_bracket_rel];
                let dest_start = label_start + close_bracket_rel + 2;
                let mut depth = 1usize;
                let mut close_paren = None;
                for (i, ch) in rest[dest_start..].char_indices() {
                    match ch {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                close_paren = Some(dest_start + i);
                                break;
                            }
                        }
                        '\n' => break,
                        _ => {}
                    }
                }
                if let Some(end_paren) = close_paren {
                    let target = &rest[dest_start..end_paren];
                    if is_safe_markdown_link_target(target) {
                        out.push_str(&rest[..=end_paren]);
                    } else {
                        out.push_str(label);
                    }
                    rest = &rest[end_paren + 1..];
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// Sanitize untrusted extension Markdown (`help.md` / `HELP.md`), stripping
/// raw HTML/script/style/iframe/svg blocks and tags and neutralizing dangerous
/// link schemes (`javascript:`, `data:`, `file:`, `vbscript:`) while preserving
/// fenced and inline code samples.
#[allow(dead_code)]
pub fn sanitize_untrusted_markdown(raw: &str) -> String {
    let cleaned: String = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(*c, '\n' | '\t'))
        .collect();

    let mut out_segments: Vec<String> = Vec::new();
    let mut prose_buf = String::new();
    let mut active_fence: Option<(char, usize)> = None;

    let flush_prose = |buf: &mut String, out: &mut Vec<String>| {
        if !buf.is_empty() {
            let no_html = strip_html_blocks_and_tags_inline(buf);
            let safe_inline = neutralize_unsafe_markdown_links(&no_html);
            let safe_refs = neutralize_unsafe_reference_link_defs(&safe_inline);
            out.push(safe_refs);
            buf.clear();
        }
    };

    for line in cleaned.split('\n') {
        let trimmed = line.trim_start();
        let fence_marker = if trimmed.starts_with("```") {
            Some(('`', trimmed.bytes().take_while(|&b| b == b'`').count()))
        } else if trimmed.starts_with("~~~") {
            Some(('~', trimmed.bytes().take_while(|&b| b == b'~').count()))
        } else {
            None
        };

        if let Some((fch, flen)) = active_fence {
            out_segments.push(format!("{line}\n"));
            if let Some((mch, mlen)) = fence_marker {
                if mch == fch && mlen >= flen && trimmed[mlen..].trim().is_empty() {
                    active_fence = None;
                }
            }
        } else if let Some((mch, mlen)) = fence_marker {
            flush_prose(&mut prose_buf, &mut out_segments);
            active_fence = Some((mch, mlen));
            out_segments.push(format!("{line}\n"));
        } else {
            prose_buf.push_str(line);
            prose_buf.push('\n');
        }
    }
    flush_prose(&mut prose_buf, &mut out_segments);

    out_segments.concat().trim().to_owned()
}

pub(crate) fn read_extension_help_markdown_strict(ext_dir: &Path) -> Result<Option<String>> {
    for filename in HELP_MARKDOWN_FILENAMES {
        let Some(raw) = read_bounded_no_symlink_file_in_dir(
            ext_dir,
            Path::new(filename),
            MAX_HELP_MARKDOWN_BYTES,
            filename,
        )?
        else {
            continue;
        };
        let sanitized = sanitize_untrusted_markdown(&raw);
        return Ok((!sanitized.is_empty()).then_some(sanitized));
    }
    Ok(None)
}

/// Load optional `help.md` or `HELP.md` beside `package.json`, bounded to 64 KiB,
/// rejecting symlinks fail-closed, and stripping raw HTML/script tags safely.
#[allow(dead_code)]
pub fn load_extension_help_markdown(ext_dir: &Path) -> Option<String> {
    read_extension_help_markdown_strict(ext_dir).ok().flatten()
}

// ---------------------------------------------------------------------------
// Declarative `ai.mcp` Host-Only Approval Store & Explicit Review/Approve/Revoke
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeclaredMcpApprovalStatus {
    PendingReview,
    Approved,
    ChangedNeedsReapproval,
    Denied,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaredMcpApprovalRecord {
    pub extension_id: String,
    pub extension_name: String,
    pub server_name: String,
    pub registered_name: String,
    pub config_fingerprint: String,
    pub approved: bool,
    pub updated_at_unix: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ExtensionMcpApprovalStore {
    version: u32,
    #[serde(default)]
    entries: BTreeMap<String, DeclaredMcpApprovalRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaredMcpReview {
    pub extension_id: String,
    pub extension_name: String,
    pub extension_directory: PathBuf,
    pub server: DeclaredMcpServer,
    pub registered_name: String,
    pub env_keys: Vec<String>,
    pub header_keys: Vec<String>,
    pub config_fingerprint: String,
    pub status: DeclaredMcpApprovalStatus,
    pub summary_text: String,
}

/// Host-only approval store path: `<data>/extension-mcp-approvals.json`.
/// Strictly outside worker-writable `<data>/extensions/<hash>`.
#[allow(dead_code)]
pub fn extension_mcp_approvals_path(data: &Path) -> PathBuf {
    data.join("extension-mcp-approvals.json")
}

fn extension_mcp_approval_key(extension_id: &str, server_name: &str) -> String {
    format!("{extension_id}:{server_name}")
}

fn declared_mcp_registered_name(extension_name: &str, server_name: &str) -> String {
    let raw = format!("ext:{extension_name}:{server_name}");
    if raw.len() <= 128 {
        raw
    } else {
        let digest = format!("{:x}", Sha256::digest(raw.as_bytes()));
        let mut end = 0usize;
        for (idx, ch) in raw.char_indices() {
            if idx + ch.len_utf8() > 111 {
                break;
            }
            end = idx + ch.len_utf8();
        }
        format!("{}:{}", &raw[..end], &digest[..16])
    }
}

fn format_declared_mcp_review_summary(
    extension_name: &str,
    ext_dir: &Path,
    server: &DeclaredMcpServer,
    registered_name: &str,
) -> String {
    let mut lines = vec![
        format!("Extension: {extension_name} ({})", ext_dir.display()),
        format!("MCP Server: {} (registered as {registered_name})", server.name),
        format!("Transport: {}", server.transport),
    ];
    if server.transport == "stdio" {
        if let Some(cmd) = &server.command {
            lines.push(format!("Command: {cmd}"));
        }
        lines.push(format!(
            "Args: {}",
            serde_json::to_string(&server.args).unwrap_or_else(|_| "[]".to_owned())
        ));
        let env_keys = server.env_keys();
        if env_keys.is_empty() {
            lines.push("Env keys: (none)".to_owned());
        } else {
            lines.push(format!("Env keys: {}", env_keys.join(", ")));
        }
    } else {
        if let Some(url) = &server.url {
            lines.push(format!("URL: {url}"));
        }
        let header_keys = server.header_keys();
        if header_keys.is_empty() {
            lines.push("Header keys: (none)".to_owned());
        } else {
            lines.push(format!("Header keys: {}", header_keys.join(", ")));
        }
    }
    if let Some(desc) = &server.description {
        if !desc.is_empty() {
            lines.push(format!("Description: {desc}"));
        }
    }
    lines.push(
        "Approving saves this MCP server configuration to mcp-servers.json only; XCast will not auto-start the server without separate user action."
            .to_owned(),
    );
    lines.join("\n")
}

fn read_extension_mcp_approval_store(data: &Path) -> Result<ExtensionMcpApprovalStore> {
    let path = extension_mcp_approvals_path(data);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            ensure!(
                !meta.file_type().is_symlink() && meta.file_type().is_file(),
                "invalid extension MCP approvals file (symlink or non-regular file rejected)"
            );
            ensure!(
                meta.len() <= MAX_MCP_APPROVALS_BYTES,
                "extension MCP approvals file exceeds 256 KiB limit"
            );
            let mut opts = fs::OpenOptions::new();
            opts.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.custom_flags(libc::O_NOFOLLOW);
            }
            let file = opts.open(&path).context("open extension MCP approvals")?;
            let mut bytes = Vec::new();
            file.take(MAX_MCP_APPROVALS_BYTES + 1)
                .read_to_end(&mut bytes)?;
            ensure!(
                (bytes.len() as u64) <= MAX_MCP_APPROVALS_BYTES,
                "extension MCP approvals file exceeds 256 KiB limit"
            );
            serde_json::from_slice(&bytes).context("invalid extension MCP approvals JSON")
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(ExtensionMcpApprovalStore {
            version: 1,
            entries: BTreeMap::new(),
        }),
        Err(err) => Err(err.into()),
    }
}

fn write_extension_mcp_approval_store(
    data: &Path,
    store: &ExtensionMcpApprovalStore,
) -> Result<()> {
    fs::create_dir_all(data)?;
    let path = extension_mcp_approvals_path(data);
    if let Ok(meta) = fs::symlink_metadata(&path) {
        ensure!(
            !meta.file_type().is_symlink() && meta.file_type().is_file(),
            "refusing to overwrite non-regular extension MCP approvals file"
        );
    }
    let bytes = serde_json::to_vec_pretty(store)?;
    ensure!(
        (bytes.len() as u64) <= MAX_MCP_APPROVALS_BYTES,
        "extension MCP approvals file exceeds 256 KiB limit"
    );
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn compute_mcp_approval_status(
    store: &ExtensionMcpApprovalStore,
    extension_id: &str,
    server: &DeclaredMcpServer,
) -> DeclaredMcpApprovalStatus {
    let key = extension_mcp_approval_key(extension_id, &server.name);
    let Some(record) = store.entries.get(&key) else {
        return DeclaredMcpApprovalStatus::PendingReview;
    };
    if !record.approved {
        return DeclaredMcpApprovalStatus::Denied;
    }
    if record.config_fingerprint == server.config_fingerprint() {
        DeclaredMcpApprovalStatus::Approved
    } else {
        DeclaredMcpApprovalStatus::ChangedNeedsReapproval
    }
}

#[allow(dead_code)]
pub fn extension_mcp_approval_status(
    data: &Path,
    ext_dir: &Path,
    server: &DeclaredMcpServer,
) -> Result<DeclaredMcpApprovalStatus> {
    let ext_id = extension_identity_key(ext_dir)?;
    let store = read_extension_mcp_approval_store(data)?;
    Ok(compute_mcp_approval_status(&store, &ext_id, server))
}

/// Produce explicit per-server review descriptors showing exact command, args,
/// env keys, and URL for every declarative `ai.mcp` server in `ext_dir`.
/// Strictly read-only: NEVER starts or registers any server.
#[allow(dead_code)]
pub fn review_declared_mcp_servers(data: &Path, ext_dir: &Path) -> Result<Vec<DeclaredMcpReview>> {
    let manifest = load_extension_manifest(ext_dir)?;
    let store = read_extension_mcp_approval_store(data)?;
    let Some(ai) = manifest.ai else {
        return Ok(Vec::new());
    };
    let mut reviews = Vec::with_capacity(ai.mcp.len());
    for server in ai.mcp {
        let registered_name = declared_mcp_registered_name(&manifest.name, &server.name);
        let status = compute_mcp_approval_status(&store, &manifest.extension_id, &server);
        let summary_text = format_declared_mcp_review_summary(
            &manifest.name,
            &manifest.directory,
            &server,
            &registered_name,
        );
        let env_keys = server.env_keys();
        let header_keys = server.header_keys();
        let config_fingerprint = server.config_fingerprint();
        reviews.push(DeclaredMcpReview {
            extension_id: manifest.extension_id.clone(),
            extension_name: manifest.name.clone(),
            extension_directory: manifest.directory.clone(),
            server,
            registered_name,
            env_keys,
            header_keys,
            config_fingerprint,
            status,
            summary_text,
        });
    }
    Ok(reviews)
}

fn approve_declared_mcp_server_inner(
    data: &Path,
    ext_dir: &Path,
    server_name: &str,
    expected_fingerprint: Option<&str>,
) -> Result<xcast_core::mcp::McpServerConfig> {
    let canonical = ext_dir.canonicalize().context("extension directory")?;
    crate::extension_safety::check_archive(&canonical)?;
    let manifest = load_extension_manifest(&canonical)?;
    let server = manifest
        .ai
        .as_ref()
        .and_then(|ai| ai.mcp.iter().find(|s| s.name == server_name))
        .with_context(|| format!("declared ai.mcp server '{server_name}' not found"))?;
    let actual_fingerprint = server.config_fingerprint();
    if let Some(expected) = expected_fingerprint {
        ensure!(
            actual_fingerprint == expected,
            "declared ai.mcp server '{server_name}' changed while awaiting approval; re-review required"
        );
    }
    let registered_name = declared_mcp_registered_name(&manifest.name, &server.name);
    let config = server.to_mcp_server_config(&registered_name)?;

    let mut approvals = read_extension_mcp_approval_store(data)?;
    approvals.version = 1;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let key = extension_mcp_approval_key(&manifest.extension_id, &server.name);
    approvals.entries.insert(
        key,
        DeclaredMcpApprovalRecord {
            extension_id: manifest.extension_id.clone(),
            extension_name: manifest.name.clone(),
            server_name: server.name.clone(),
            registered_name: registered_name.clone(),
            config_fingerprint: actual_fingerprint,
            approved: true,
            updated_at_unix: now,
        },
    );
    write_extension_mcp_approval_store(data, &approvals)?;

    let servers_path = data.join("mcp-servers.json");
    xcast_core::mcp::upsert_user_server_at(&servers_path, config.clone())?;
    Ok(config)
}

/// Explicitly approve one declarative `ai.mcp` server from `ext_dir`, record
/// its fingerprinted approval in `<data>/extension-mcp-approvals.json` (`0o600`),
/// and save its config into `<data>/mcp-servers.json`. NEVER starts the server.
#[allow(dead_code)]
pub fn approve_declared_mcp_server(
    data: &Path,
    ext_dir: &Path,
    server_name: &str,
) -> Result<xcast_core::mcp::McpServerConfig> {
    approve_declared_mcp_server_inner(data, ext_dir, server_name, None)
}

/// Explicitly approve one declarative `ai.mcp` server only if its on-disk
/// config still matches `expected_fingerprint` (TOCTOU protection for async UIs).
#[allow(dead_code)]
pub fn approve_declared_mcp_server_pinned(
    data: &Path,
    ext_dir: &Path,
    server_name: &str,
    expected_fingerprint: &str,
) -> Result<xcast_core::mcp::McpServerConfig> {
    approve_declared_mcp_server_inner(data, ext_dir, server_name, Some(expected_fingerprint))
}

/// Review and approve a declarative `ai.mcp` server only when the caller's
/// confirmation prompt explicitly approves the displayed `DeclaredMcpReview`
/// AND the on-disk config fingerprint has not changed while awaiting approval.
#[allow(dead_code)]
pub fn approve_declared_mcp_server_with_prompt<F>(
    data: &Path,
    ext_dir: &Path,
    server_name: &str,
    prompt: F,
) -> Result<Option<xcast_core::mcp::McpServerConfig>>
where
    F: FnOnce(&DeclaredMcpReview) -> Result<bool>,
{
    let review = review_declared_mcp_servers(data, ext_dir)?
        .into_iter()
        .find(|r| r.server.name == server_name)
        .with_context(|| format!("declared ai.mcp server '{server_name}' not found"))?;
    if !prompt(&review)? {
        return Ok(None);
    }
    Ok(Some(approve_declared_mcp_server_inner(
        data,
        ext_dir,
        server_name,
        Some(&review.config_fingerprint),
    )?))
}

#[allow(dead_code)]
pub fn deny_declared_mcp_server(data: &Path, ext_dir: &Path, server_name: &str) -> Result<()> {
    let manifest = load_extension_manifest(ext_dir)?;
    let server = manifest
        .ai
        .as_ref()
        .and_then(|ai| ai.mcp.iter().find(|s| s.name == server_name))
        .with_context(|| format!("declared ai.mcp server '{server_name}' not found"))?;
    let registered_name = declared_mcp_registered_name(&manifest.name, &server.name);
    let mut approvals = read_extension_mcp_approval_store(data)?;
    approvals.version = 1;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let key = extension_mcp_approval_key(&manifest.extension_id, &server.name);
    approvals.entries.insert(
        key,
        DeclaredMcpApprovalRecord {
            extension_id: manifest.extension_id,
            extension_name: manifest.name,
            server_name: server.name.clone(),
            registered_name: registered_name.clone(),
            config_fingerprint: server.config_fingerprint(),
            approved: false,
            updated_at_unix: now,
        },
    );
    write_extension_mcp_approval_store(data, &approvals)?;
    let servers_path = data.join("mcp-servers.json");
    let _ = xcast_core::mcp::remove_user_server_at(&servers_path, &registered_name)?;
    Ok(())
}

/// Revoke a declarative `ai.mcp` approval and remove its registered server entry
/// from `<data>/mcp-servers.json`.
#[allow(dead_code)]
pub fn revoke_declared_mcp_server(data: &Path, ext_dir: &Path, server_name: &str) -> Result<bool> {
    let ext_id = extension_identity_key(ext_dir)?;
    let mut approvals = read_extension_mcp_approval_store(data)?;
    let key = extension_mcp_approval_key(&ext_id, server_name);
    let removed_record = approvals.entries.remove(&key);
    let registered_name = removed_record
        .as_ref()
        .map(|r| r.registered_name.clone())
        .or_else(|| {
            load_extension_manifest(ext_dir)
                .ok()
                .map(|m| declared_mcp_registered_name(&m.name, server_name))
        });
    if removed_record.is_some() {
        write_extension_mcp_approval_store(data, &approvals)?;
    }
    let removed_from_mcp = if let Some(reg_name) = registered_name {
        let servers_path = data.join("mcp-servers.json");
        xcast_core::mcp::remove_user_server_at(&servers_path, &reg_name)? > 0
    } else {
        false
    };
    Ok(removed_record.is_some() || removed_from_mcp)
}

// ---------------------------------------------------------------------------
// `AI mention search` Host Discovery & Worker Dispatch Helper
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionMentionProvider {
    pub extension_id: String,
    pub extension_name: String,
    pub extension_title: String,
    pub extension_directory: PathBuf,
    pub tool_name: String,
    pub tool_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_provider: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionMentionItem {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionMentionResource {
    pub uri: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

fn has_built_entrypoint(ext_dir: &Path, entry_name: &str) -> bool {
    if !is_valid_entry_name(entry_name) {
        return false;
    }
    let path = ext_dir.join("dist").join(format!("{entry_name}.js"));
    fs::symlink_metadata(&path)
        .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.file_type().is_file())
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredExtensionWidget {
    pub extension_dir: PathBuf,
    pub extension_name: String,
    pub extension_title: String,
    pub widget_name: String,
    pub widget_title: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub interval_seconds: u64,
}

fn parse_widget_interval_seconds(value: Option<&Value>) -> u64 {
    let Some(raw) = value.and_then(Value::as_str) else {
        return 900;
    };
    let text = raw.trim().to_ascii_lowercase();
    let Some(split) = text.len().checked_sub(1) else {
        return 900;
    };
    let (number, unit) = text.split_at(split);
    let Ok(number) = number.parse::<u64>() else {
        return 900;
    };
    let multiplier = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => return 900,
    };
    number
        .checked_mul(multiplier)
        .filter(|secs| *secs >= 60)
        .unwrap_or(900)
}

pub fn list_extension_widgets(ext_dirs: &[PathBuf]) -> Vec<DiscoveredExtensionWidget> {
    let mut widgets = Vec::new();
    let mut seen_dirs = HashSet::new();
    for dir in ext_dirs {
        let Ok(canonical) = dir.canonicalize() else {
            continue;
        };
        if !seen_dirs.insert(canonical.clone()) {
            continue;
        }
        let Ok(manifest) = load_merged_manifest_value(&canonical) else {
            continue;
        };
        let ext_name = manifest["name"].as_str().unwrap_or_default().to_owned();
        if ext_name.is_empty() {
            continue;
        }
        let ext_title = manifest["title"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&ext_name)
            .to_owned();
        let Some(items) = manifest["widgets"].as_array() else {
            continue;
        };
        let mut seen_names = HashSet::new();
        for item in items {
            let Some(name) = item["name"].as_str() else {
                continue;
            };
            if !is_valid_entry_name(name)
                || !seen_names.insert(name.to_owned())
                || !has_built_entrypoint(&canonical, name)
            {
                continue;
            }
            widgets.push(DiscoveredExtensionWidget {
                extension_dir: canonical.clone(),
                extension_name: ext_name.clone(),
                extension_title: ext_title.clone(),
                widget_name: name.to_owned(),
                widget_title: item["title"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(name)
                    .to_owned(),
                description: item["description"].as_str().map(str::to_owned),
                icon: item["icon"].as_str().map(str::to_owned),
                interval_seconds: parse_widget_interval_seconds(item.get("interval")),
            });
        }
    }
    widgets.sort_by(|a, b| {
        a.extension_title
            .cmp(&b.extension_title)
            .then_with(|| a.widget_title.cmp(&b.widget_title))
    });
    widgets
}

pub fn run_widget_snapshot(directory: &Path, widget_name: &str) -> Result<Value> {
    if !is_valid_entry_name(widget_name) {
        bail!("invalid widget name: {widget_name}");
    }
    let canonical = directory.canonicalize().context("extension directory")?;
    if !has_built_entrypoint(&canonical, widget_name) {
        bail!("widget entrypoint not found: {widget_name}");
    }
    let (ctrl_tx, ctrl_rx) = mpsc::channel();
    let (ev_tx, ev_rx) = mpsc::channel();
    let widget = widget_name.to_owned();
    let worker = thread::spawn(move || {
        run_inner(
            &canonical,
            "",
            Some(ctrl_rx),
            Some(ev_tx),
            None,
            None,
            Some(json!({"type":"invoke_widget", "request_id":"1", "widget": widget})),
        )
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last_view: Option<Value> = None;
    let mut worker_error: Option<String> = None;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match ev_rx.recv_timeout(remaining) {
            Ok(msg) => {
                if msg["type"] == "view" && msg["view"]["kind"] == "widget" {
                    let is_loading = msg["view"]["isLoading"].as_bool().unwrap_or(false);
                    last_view = Some(msg["view"].clone());
                    if !is_loading {
                        break;
                    }
                } else if msg["type"] == "result" && msg["request_id"] == "1" && msg["ok"] == false
                {
                    worker_error = Some(
                        msg["error"]
                            .as_str()
                            .unwrap_or("widget failed")
                            .to_owned(),
                    );
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let _ = ctrl_tx.send(json!({"type": "close"}));
    let join_res = worker.join().map_err(|_| anyhow::anyhow!("widget worker panicked"))?;
    if let Some(err) = worker_error {
        bail!("widget failed: {err}");
    }
    join_res?;
    last_view.context("widget produced no snapshot")
}

pub fn invoke_widget_action(
    directory: &Path,
    widget_name: &str,
    action_id: &str,
) -> Result<Option<Value>> {
    if !is_valid_entry_name(widget_name) {
        bail!("invalid widget name: {widget_name}");
    }
    let canonical = directory.canonicalize().context("extension directory")?;
    if !has_built_entrypoint(&canonical, widget_name) {
        bail!("widget entrypoint not found: {widget_name}");
    }
    let (ctrl_tx, ctrl_rx) = mpsc::channel();
    let (ev_tx, ev_rx) = mpsc::channel();
    let widget = widget_name.to_owned();
    let worker = thread::spawn(move || {
        run_inner(
            &canonical,
            "",
            Some(ctrl_rx),
            Some(ev_tx),
            None,
            None,
            Some(json!({"type":"invoke_widget", "request_id":"1", "widget": widget})),
        )
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut latest_view: Option<Value> = None;
    let mut ready_for_action = false;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match ev_rx.recv_timeout(remaining) {
            Ok(msg) => {
                if msg["type"] == "view" && msg["view"]["kind"] == "widget" {
                    let is_loading = msg["view"]["isLoading"].as_bool().unwrap_or(false);
                    latest_view = Some(msg["view"].clone());
                    if !is_loading {
                        ready_for_action = true;
                        break;
                    }
                } else if msg["type"] == "result" && msg["request_id"] == "1" && msg["ok"] == false
                {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if ready_for_action {
        let _ = ctrl_tx.send(json!({"type": "action", "action_id": action_id}));
        let action_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < action_deadline {
            let remaining = action_deadline.saturating_duration_since(Instant::now());
            match ev_rx.recv_timeout(remaining.min(Duration::from_millis(250))) {
                Ok(msg) => {
                    if msg["type"] == "view" && msg["view"]["kind"] == "widget" {
                        latest_view = Some(msg["view"].clone());
                    } else if msg["type"] == "result" && msg["request_id"] != "1" {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    let _ = ctrl_tx.send(json!({"type": "close"}));
    worker.join().map_err(|_| anyhow::anyhow!("widget worker panicked"))??;
    Ok(latest_view)
}

#[allow(dead_code)]
pub fn list_extension_mention_providers(ext_dirs: &[PathBuf]) -> Vec<ExtensionMentionProvider> {
    let mut providers = Vec::new();
    let mut seen_dirs = HashSet::new();
    for dir in ext_dirs {
        let Ok(canonical) = dir.canonicalize() else {
            continue;
        };
        if !seen_dirs.insert(canonical.clone()) {
            continue;
        }
        let Ok(manifest) = load_extension_manifest(&canonical) else {
            continue;
        };
        let resource_provider = manifest
            .resource_provider
            .filter(|rp| has_built_entrypoint(&canonical, rp));
        for tool in manifest.tools {
            if !tool
                .functionalities
                .iter()
                .any(|f| f == "AI mention search")
            {
                continue;
            }
            if !has_built_entrypoint(&canonical, &tool.name) {
                continue;
            }
            providers.push(ExtensionMentionProvider {
                extension_id: manifest.extension_id.clone(),
                extension_name: manifest.name.clone(),
                extension_title: manifest.title.clone(),
                extension_directory: canonical.clone(),
                tool_name: tool.name,
                tool_title: tool.title,
                description: tool.description,
                icon: tool.icon,
                resource_provider: resource_provider.clone(),
            });
        }
    }
    providers.sort_by(|a, b| {
        a.extension_name
            .cmp(&b.extension_name)
            .then_with(|| a.tool_name.cmp(&b.tool_name))
    });
    providers
}

#[allow(dead_code)]
pub fn list_installed_extension_mention_providers(
    store: &Store,
    data_dir: &Path,
) -> Vec<ExtensionMentionProvider> {
    let dirs = discover_installed_extension_directories(store, data_dir);
    list_extension_mention_providers(&dirs)
}

#[allow(dead_code)]
pub fn list_all_extension_mention_providers() -> Vec<ExtensionMentionProvider> {
    let db_path = xcast_core::default_db_path();
    let Some(data_dir) = db_path.parent() else {
        return Vec::new();
    };
    let Ok(store) = Store::open(&db_path) else {
        return Vec::new();
    };
    list_installed_extension_mention_providers(&store, data_dir)
}

/// Strictly validate untrusted mention-search results returned by a worker:
/// enforces `<= 50` items and `<= 1 MiB` total payload, accepts `Item[]` or
/// `{ items: Item[] }`, and NEVER auto-fetches any returned URI.
pub fn parse_mention_search_response(value: &Value) -> Result<Vec<ExtensionMentionItem>> {
    let serialized_len = serde_json::to_vec(value)?.len();
    ensure!(
        serialized_len <= MAX_MENTION_SEARCH_BYTES,
        "mention search response exceeds 1 MiB limit"
    );
    let raw_items = if let Some(arr) = value.as_array() {
        arr
    } else if let Some(arr) = value.get("items").and_then(Value::as_array) {
        arr
    } else {
        bail!("mention search response must be an array or {{ items: [...] }}");
    };
    ensure!(
        raw_items.len() <= MAX_MENTION_SEARCH_ITEMS,
        "mention search response exceeds {MAX_MENTION_SEARCH_ITEMS} item limit"
    );

    let mut items = Vec::with_capacity(raw_items.len());
    let mut total_bytes = 0usize;
    for raw in raw_items {
        let obj = raw
            .as_object()
            .context("mention search item must be an object")?;
        let title = obj
            .get("title")
            .and_then(Value::as_str)
            .context("mention item title must be a string")?;
        ensure!(
            !title.trim().is_empty()
                && title.chars().count() <= 512
                && !title.chars().any(char::is_control),
            "invalid mention item title"
        );
        let uri = match obj.get("uri").filter(|v| !v.is_null()) {
            Some(v) => {
                let s = v.as_str().context("mention item uri must be a string")?;
                ensure!(
                    !s.is_empty() && s.len() <= 8192 && !s.chars().any(char::is_control),
                    "invalid mention item uri"
                );
                Some(s.to_owned())
            }
            None => None,
        };
        let content = match obj.get("content").filter(|v| !v.is_null()) {
            Some(v) => {
                let s = v
                    .as_str()
                    .context("mention item content must be a string")?;
                ensure!(
                    s.len() <= MAX_MENTION_SEARCH_BYTES && !s.contains('\0'),
                    "invalid mention item content"
                );
                Some(s.to_owned())
            }
            None => None,
        };
        ensure!(
            uri.is_some() || content.is_some(),
            "mention item requires uri or content"
        );
        let description = match obj.get("description").filter(|v| !v.is_null()) {
            Some(v) => {
                let s = v
                    .as_str()
                    .context("mention item description must be a string")?;
                ensure!(
                    s.len() <= 4096 && !s.contains('\0'),
                    "invalid mention item description"
                );
                Some(s.to_owned())
            }
            None => None,
        };
        let icon = match obj.get("icon").filter(|v| !v.is_null()) {
            Some(v) => {
                let s = v.as_str().context("mention item icon must be a string")?;
                ensure!(
                    s.len() <= 512 && !s.chars().any(char::is_control),
                    "invalid mention item icon"
                );
                Some(s.to_owned())
            }
            None => None,
        };

        total_bytes = total_bytes
            .saturating_add(title.len())
            .saturating_add(uri.as_ref().map_or(0, String::len))
            .saturating_add(content.as_ref().map_or(0, String::len))
            .saturating_add(description.as_ref().map_or(0, String::len))
            .saturating_add(icon.as_ref().map_or(0, String::len));
        ensure!(
            total_bytes <= MAX_MENTION_SEARCH_BYTES,
            "mention search items exceed 1 MiB content limit"
        );

        items.push(ExtensionMentionItem {
            title: title.to_owned(),
            uri,
            content,
            description,
            icon,
        });
    }
    Ok(items)
}

/// Dispatch an `"AI mention search"` worker query for `provider`, enforcing
/// untrusted-content caps (`<= 50` items / `<= 1 MiB`) and NEVER auto-fetching
/// any returned `uri`.
#[allow(dead_code)]
pub fn search_extension_mentions(
    provider: &ExtensionMentionProvider,
    query: &str,
) -> Result<Vec<ExtensionMentionItem>> {
    ensure!(
        query.len() <= 4096 && !query.contains('\0'),
        "mention search query exceeds 4 KiB or contains NUL"
    );
    ensure!(
        is_valid_entry_name(&provider.tool_name),
        "invalid mention search tool name"
    );
    let manifest = load_extension_manifest(&provider.extension_directory)?;
    let declared = manifest.tools.iter().any(|t| {
        t.name == provider.tool_name
            && t.functionalities
                .iter()
                .any(|f| f == "AI mention search")
    });
    ensure!(
        declared,
        "tool '{}' is not declared with 'AI mention search' functionality",
        provider.tool_name
    );
    let raw = run_tool_value(
        &provider.extension_directory,
        &provider.tool_name,
        json!({ "query": query }),
    )?;
    parse_mention_search_response(&raw)
}

/// Explicitly read a single mention resource URI via the extension's declared
/// `resourceProvider` ONLY when triggered by explicit user selection (never
/// called automatically during `search_extension_mentions`).
#[allow(dead_code)]
pub fn read_extension_mention_resource(
    provider: &ExtensionMentionProvider,
    uri: &str,
) -> Result<ExtensionMentionResource> {
    ensure!(
        !uri.is_empty() && uri.len() <= 8192 && !uri.chars().any(char::is_control),
        "invalid mention resource URI"
    );
    let manifest = load_extension_manifest(&provider.extension_directory)?;
    ensure!(
        manifest.resource_provider.is_some(),
        "extension '{}' declares no resourceProvider",
        manifest.name
    );
    let raw = run_resource_value(&provider.extension_directory, uri)?;
    let (text, mime_type) = if let Some(s) = raw.as_str() {
        (s.to_owned(), None)
    } else if let Some(obj) = raw.as_object() {
        let text = obj
            .get("text")
            .and_then(Value::as_str)
            .context("resource provider returned invalid payload")?
            .to_owned();
        let mime_type = obj
            .get("mimeType")
            .and_then(Value::as_str)
            .map(str::to_owned);
        (text, mime_type)
    } else {
        bail!("resource provider returned unsupported value");
    };
    ensure!(
        text.len() <= MAX_MENTION_SEARCH_BYTES && !text.contains('\0'),
        "mention resource exceeds 1 MiB limit or contains NUL"
    );
    Ok(ExtensionMentionResource {
        uri: uri.to_owned(),
        text,
        mime_type,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_sessions_are_bounded_and_slots_released() {
        let active = AtomicUsize::new(0);
        let mut permits = (0..MAX_EXTENSION_SESSIONS)
            .map(|_| SessionPermit::acquire(&active).unwrap())
            .collect::<Vec<_>>();
        assert!(SessionPermit::acquire(&active).is_err());
        permits.pop();
        assert!(SessionPermit::acquire(&active).is_ok());
        drop(permits);
        assert_eq!(active.load(Ordering::Acquire), 0);
    }

    #[test]
    fn asynchronous_host_operations_have_a_session_limit() {
        let (tx, rx) = mpsc::channel::<()>();
        let mut tasks = Vec::new();
        // One channel per task keeps them pending without starting host operations.
        let mut releases = Vec::new();
        for _ in 0..MAX_HOST_TASKS {
            assert!(host_task_available(&mut tasks));
            let (release, wait) = mpsc::channel::<()>();
            releases.push(release);
            let done = tx.clone();
            tasks.push(thread::spawn(move || {
                let _ = wait.recv();
                let _ = done.send(());
            }));
        }
        assert!(!host_task_available(&mut tasks));
        drop(releases);
        for _ in 0..MAX_HOST_TASKS {
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        for task in tasks.drain(..) {
            task.join().unwrap();
        }
        // Reap completed handles and reuse their slots.
        tasks.push(thread::spawn(|| {}));
        while !tasks[0].is_finished() {
            thread::yield_now();
        }
        assert!(host_task_available(&mut tasks));
        assert!(tasks.is_empty());
    }

    #[test]
    fn worker_that_stops_reading_cannot_block_host_writes() -> Result<()> {
        let (pipe, mut reader) = std::os::unix::net::UnixStream::pair()?;
        let mut input = WorkerInput::new(pipe, Duration::from_millis(100))?;
        writeln!(input, "ready")?;
        let mut ready = [0; 6];
        reader.read_exact(&mut ready)?;
        assert_eq!(&ready, b"ready\n");
        let started = Instant::now();
        let error = writeln!(input, "{}", "x".repeat(4 * 1_048_576)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(1));
        // The same bound applies when close_worker tries to use the full pipe.
        let (_, output) = mpsc::channel();
        assert!(close_worker(&mut input, &output, Duration::from_millis(100)).is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
        Ok(())
    }
    use std::fs;
    use std::io::Cursor;
    use std::net::TcpListener;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    static AI_TEST_LOCK: Mutex<()> = Mutex::new(());
    // Sandboxed Node workers are relatively expensive to start on macOS. Keep
    // integration tests that launch them serialized; otherwise a parallel
    // test run can starve each worker past the bridge's ten-second deadline.
    static EXTENSION_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn launch_services_requires_approval_except_default_web_urls() -> Result<()> {
        for target in ["https://example.com/path?q=test", "http://localhost:8787/"] {
            assert!(!open_requires_approval(&json!({"target":target}))?);
            assert!(open_requires_approval(
                &json!({"target":target,"application":"Terminal"})
            )?);
        }
        for target in [
            "/Applications/Calculator.app",
            "file:///tmp/test.app",
            "xcast://run/test",
            "mailto:test@example.com",
            "https://user:pass@example.com",
            "https:example.com",
            "https:\\example.com",
            "./https://example.com",
        ] {
            assert!(
                open_requires_approval(&json!({"target":target}))?,
                "{target}"
            );
        }
        assert!(open_requires_approval(
            &json!({"target":{"base64":"L3RtcC90ZXN0LmFwcA=="}})
        )?);
        for payload in [
            json!({"target":""}),
            json!({"target":"bad\0target"}),
            json!({"target":"https://example.com","application":42}),
            json!({"target":"https://example.com","application":""}),
        ] {
            assert!(open_requires_approval(&payload).is_err());
        }
        Ok(())
    }

    #[test]
    fn packaged_bridge_is_used_only_when_present() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let contents = dir.path().join("XCast.app/Contents");
        let executable = contents.join("MacOS/xcast-desktop");
        fs::create_dir_all(contents.join("Resources/bridge"))?;
        fs::write(contents.join("Info.plist"), "")?;
        assert_eq!(bundled_bridge(&executable), None);
        fs::write(contents.join("Resources/bridge/worker.mjs"), "")?;
        assert_eq!(
            bundled_bridge(&executable),
            Some(contents.join("Resources/bridge"))
        );
        Ok(())
    }

    #[test]
    fn packaged_helper_is_used_only_when_present() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let contents = dir.path().join("XCast.app/Contents");
        let executable = contents.join("MacOS/xcast-desktop");
        let helper = contents.join("MacOS/xcast-text-expander");
        fs::create_dir_all(contents.join("MacOS"))?;
        assert_eq!(bundled_helper_at(&executable, "xcast-text-expander"), None);
        fs::write(contents.join("Info.plist"), "")?;
        assert_eq!(bundled_helper_at(&executable, "xcast-text-expander"), None);
        fs::write(&helper, "")?;
        assert_eq!(
            bundled_helper_at(&executable, "xcast-text-expander"),
            Some(helper)
        );
        Ok(())
    }

    #[test]
    fn quick_look_monitor_reaps_only_its_child_on_pipe_eof() -> Result<()> {
        use std::os::unix::net::UnixStream;
        let (reader, writer) = UnixStream::pair()?;
        let child = Command::new("/bin/sleep").arg("30").spawn()?;
        let pid = child.id();
        let mut unrelated = Command::new("/bin/sleep").arg("30").spawn()?;
        let monitor = thread::spawn(move || monitor_preview(child, reader));
        drop(writer);
        monitor.join().unwrap()?;
        let result = (|| -> Result<()> {
            assert!(!Command::new("/bin/kill")
                .args(["-0", &pid.to_string()])
                .stderr(Stdio::null())
                .status()?
                .success());
            assert!(unrelated.try_wait()?.is_none());
            Ok(())
        })();
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        result
    }

    #[test]
    fn quick_look_monitor_exits_when_preview_exits_first() -> Result<()> {
        use std::os::unix::net::UnixStream;
        let (reader, _writer) = UnixStream::pair()?;
        let child = Command::new("/usr/bin/true").spawn()?;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(monitor_preview(child, reader));
        });
        rx.recv_timeout(Duration::from_secs(5))??;
        Ok(())
    }

    #[test]
    fn quick_look_monitor_reports_failed_preview() -> Result<()> {
        use std::os::unix::net::UnixStream;
        let (reader, _writer) = UnixStream::pair()?;
        let child = Command::new("/usr/bin/false").spawn()?;
        assert!(monitor_preview(child, reader).unwrap_err().to_string().contains("Quick Look exited"));
        Ok(())
    }

    #[test]
    fn quick_look_poll_reports_failed_monitor() -> Result<()> {
        let child = Command::new("/usr/bin/false").spawn()?;
        let mut preview = QuickLook {
            preview: Some((PathBuf::from("/fixture"), child)),
            hide_guard: None,
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(result) = preview.poll() {
                assert!(result.unwrap_err().to_string().contains("monitor exited"));
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    #[test]
    fn quick_look_cancelled_before_spawn_does_not_open_preview() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("fixture.txt");
        std::fs::write(&path, b"preview")?;
        let mut preview = QuickLook::default();
        let error = preview.toggle_guarded(&path, || false).unwrap_err();
        assert!(error.to_string().contains("cancelled"));
        assert!(preview.preview.is_none());
        Ok(())
    }

    #[test]
    fn quick_look_toggles_replaces_reopens_and_cleans_up() -> Result<()> {
        let directory = env::temp_dir().join(format!("xcast-quick-look-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory)?;
        let first = directory.join("first.txt");
        let second = directory.join("second.txt");
        fs::write(&first, "first")?;
        fs::write(&second, "second")?;
        let spawn =
            |_: &Path| -> Result<Child> { Ok(Command::new("/bin/sleep").arg("30").spawn()?) };
        let running = |pid: u32| {
            Command::new("/bin/kill")
                .args(["-0", &pid.to_string()])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        let mut preview = QuickLook::default();
        preview.toggle_with(&first, spawn)?;
        let first_pid = preview.preview.as_ref().unwrap().1.id();
        assert!(preview
            .toggle_with(Path::new("relative.txt"), spawn)
            .is_err());
        assert!(
            running(first_pid),
            "invalid paths must preserve the preview"
        );
        preview.toggle_with(&first, spawn)?;
        assert!(preview.preview.is_none());
        assert!(!running(first_pid), "toggle must reap the old process");
        preview.toggle_with(&first, spawn)?;
        let replaced_pid = preview.preview.as_ref().unwrap().1.id();
        preview.toggle_with(&second, spawn)?;
        assert!(!running(replaced_pid));
        assert_eq!(preview.preview.as_ref().unwrap().0, second.canonicalize()?);
        let child = &mut preview.preview.as_mut().unwrap().1;
        child.kill()?;
        child.wait()?;
        preview.toggle_with(&second, spawn)?;
        let reopened_pid = preview.preview.as_ref().unwrap().1.id();
        assert!(running(reopened_pid), "closed previews must reopen");
        drop(preview);
        assert!(!running(reopened_pid), "session exit must reap the preview");
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn installs_and_replaces_mcp_server_by_name() -> Result<()> {
        let storage = env::temp_dir().join(format!("xcast-mcp-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&storage)?;
        let result = (|| {
            let first = json!({"server": {"name":"Demo", "transport":"stdio", "command":"npx", "args":["-y", "demo"]}});
            install_mcp_server(&storage, &first)?;
            let second = json!({"server": {"name":"Demo", "transport":"sse", "url":"https://example.com/mcp"}});
            install_mcp_server(&storage, &second)?;
            let servers: Value =
                serde_json::from_slice(&fs::read(storage.join("mcp-servers.json"))?)?;
            assert_eq!(servers.as_array().map(Vec::len), Some(1));
            assert_eq!(servers[0]["transport"], "sse");
            #[cfg(unix)]
            assert_eq!(
                fs::metadata(storage.join("mcp-servers.json"))?
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
            assert!(install_mcp_server(
                &storage,
                &json!({"server":{"name":"bad","transport":"sse","url":"file:///tmp/mcp"}})
            )
            .is_err());
            assert!(install_mcp_server(
                &storage,
                &json!({"server":{"name":"insecure","transport":"sse","url":"http://example.com/mcp"}})
            )
            .is_err());
            Ok(())
        })();
        let _ = fs::remove_dir_all(storage);
        result
    }

    #[test]
    fn mcp_registry_can_list_export_and_remove_without_running_servers() -> Result<()> {
        let storage = env::temp_dir().join(format!("xcast-mcp-manage-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&storage)?;
        install_mcp_server(
            &storage,
            &json!({"server":{"name":"Demo","transport":"stdio","command":"echo"}}),
        )?;
        assert_eq!(
            manage_mcp_server("mcp_list_servers", &storage, &json!({}))?[0]["name"],
            "Demo"
        );
        assert_eq!(
            manage_mcp_server("mcp_export_servers", &storage, &json!({}))?
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            manage_mcp_server("mcp_remove_server", &storage, &json!({"name":"Demo"}))?["removed"],
            true
        );
        assert!(manage_mcp_server("mcp_list_servers", &storage, &json!({}))?
            .as_array()
            .unwrap()
            .is_empty());
        let _ = fs::remove_dir_all(storage);
        Ok(())
    }

    #[test]
    fn file_picker_grants_are_canonical_and_bounded() -> Result<()> {
        let root = env::temp_dir().join(format!("xcast-file-grant-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root)?;
        let file = root.join("selected.txt");
        fs::write(&file, b"selected")?;
        let mut grants = HashSet::new();
        grant_file_read_paths(&json!({"paths": [file]}), &mut grants)?;
        let value = read_granted_file(&json!({"path": file}), &grants)?;
        assert_eq!(
            value["data"],
            base64::engine::general_purpose::STANDARD.encode(b"selected")
        );
        let other = root.join("other.txt");
        fs::write(&other, b"other")?;
        assert!(read_granted_file(&json!({"path": other}), &grants).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn file_picker_rejects_directories_and_oversized_files() -> Result<()> {
        let root = env::temp_dir().join(format!("xcast-file-limit-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root)?;
        let mut grants = HashSet::new();
        grant_file_read_paths(&json!({"paths": [root]}), &mut grants)?;
        assert!(read_granted_file(&json!({"path": root}), &grants).is_err());
        let file = root.join("large.bin");
        let handle = fs::File::create(&file)?;
        handle.set_len(MAX_SELECTED_FILE_READ + 1)?;
        grant_file_read_paths(&json!({"paths": [file]}), &mut grants)?;
        assert!(read_granted_file(&json!({"path": file}), &grants).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    struct PreferenceKeychainCleanup {
        service: String,
        account: String,
        directory: PathBuf,
    }

    impl Drop for PreferenceKeychainCleanup {
        fn drop(&mut self) {
            let _ = security_framework::passwords::delete_generic_password(
                &self.service,
                &self.account,
            );
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    #[test]
    fn alert_choices_are_scoped_and_saved_atomically() -> Result<()> {
        let storage = env::temp_dir().join(format!("xcast-alert-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&storage)?;
        let result = (|| {
            let fields = [
                "Delete?", "One item", "Delete", "Cancel", "default", "cancel",
            ];
            let path = alert_choice_path(&storage, &fields);
            assert_eq!(saved_alert_choice(&path)?, None);
            assert_ne!(
                path,
                alert_choice_path(
                    &storage,
                    &[
                        "Delete?",
                        "Two items",
                        "Delete",
                        "Cancel",
                        "default",
                        "cancel"
                    ]
                )
            );
            assert_ne!(
                path,
                alert_choice_path(
                    &storage,
                    &[
                        "Delete?",
                        "One item",
                        "Delete",
                        "Cancel",
                        "destructive",
                        "cancel"
                    ]
                )
            );
            save_alert_choice(&path, false)?;
            assert_eq!(saved_alert_choice(&path)?, Some(false));
            save_alert_choice(&path, true)?;
            assert_eq!(saved_alert_choice(&path)?, Some(true));
            let metadata = fs::metadata(&path)?;
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
            fs::rename(&path, storage.join("real.json"))?;
            std::os::unix::fs::symlink(storage.join("real.json"), &path)?;
            assert!(saved_alert_choice(&path).is_err());
            Ok(())
        })();
        let _ = fs::remove_dir_all(storage);
        result
    }

    #[test]
    fn preferences_merge_scopes_and_reject_symlinked_files() -> Result<()> {
        let storage = env::temp_dir().join(format!("xcast-preferences-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&storage)?;
        let result = (|| {
            save_preference_record(
                &storage,
                &json!({"extension":{"region":"west"},
                "commands":{"search":{"region":"east","count":"5"}}}),
            )?;
            assert_eq!(
                effective_preferences(&storage, "search")?,
                json!({"region":"east","count":"5"})
            );
            assert_eq!(
                effective_preferences(&storage, "other")?,
                json!({"region":"west"})
            );
            fs::rename(storage.join("preferences.json"), storage.join("real.json"))?;
            std::os::unix::fs::symlink(
                storage.join("real.json"),
                storage.join("preferences.json"),
            )?;
            assert!(effective_preferences(&storage, "search").is_err());
            Ok(())
        })();
        let _ = fs::remove_dir_all(storage);
        result
    }

    #[test]
    fn preference_keychain_accounts_are_scoped_without_embedding_names() {
        let directory = Path::new("/tmp/example-extension");
        let first = preference_keychain_account("command", "search", "apiPassword");
        let same = preference_keychain_account("command", "search", "apiPassword");
        let other = preference_keychain_account("command", "other", "apiPassword");
        assert_eq!(first, same);
        assert_ne!(first, other);
        assert!(!first.contains("apiPassword"));
        assert_ne!(
            preference_keychain_service(directory),
            preference_keychain_service(Path::new("/tmp/other-extension"))
        );
    }

    #[test]
    fn password_preferences_migrate_to_keychain_without_plaintext_storage() -> Result<()> {
        let directory =
            env::temp_dir().join(format!("xcast-password-extension-{}", uuid::Uuid::new_v4()));
        let storage = directory.join("storage");
        fs::create_dir_all(&storage)?;
        fs::write(
            directory.join("package.json"),
            r#"{"preferences":[{"name":"apiPassword","type":"password"}]}"#,
        )?;
        save_preference_record(
            &storage,
            &json!({"extension":{"apiPassword":"test-secret-not-printed"},"commands":{}}),
        )?;
        let account = preference_keychain_account("extension", "search", "apiPassword");
        let service = preference_keychain_service(&directory);
        let _cleanup = PreferenceKeychainCleanup {
            service,
            account,
            directory: directory.clone(),
        };
        (|| {
            let values = effective_preferences_for(&directory, &storage, "search")?;
            assert_eq!(values["apiPassword"], "test-secret-not-printed");
            let record = fs::read_to_string(storage.join("preferences.json"))?;
            assert!(!record.contains("test-secret-not-printed"));
            assert_eq!(
                preference_keychain_get(&directory, "extension", "search", "apiPassword")?,
                Some(String::from("test-secret-not-printed"))
            );
            let reloaded = effective_preferences_for(&directory, &storage, "search")?;
            assert_eq!(reloaded["apiPassword"], "test-secret-not-printed");
            Ok(())
        })()
    }

    #[test]
    fn worker_cannot_spoof_internal_host_messages() -> Result<()> {
        let (message, from_host) = parse_bridge_output(BridgeOutput::Worker(Ok(
            r#"{"type":"__host_send","message":{"type":"host_result","ok":true}}"#.into(),
        )))?;
        assert_eq!(message["type"], "__host_send");
        assert!(!from_host);
        let (message, from_host) = parse_bridge_output(BridgeOutput::Host(json!({
            "type": "host_result", "ok": true
        })))?;
        assert_eq!(message["type"], "host_result");
        assert!(from_host);
        Ok(())
    }

    #[test]
    fn command_metadata_persists_across_registration_and_can_be_cleared() -> Result<()> {
        let root = env::temp_dir().join(format!("xcast-metadata-{}", uuid::Uuid::new_v4()));
        let extension = root.join("extension");
        fs::create_dir_all(extension.join("dist"))?;
        fs::write(
            extension.join("dist/check.js"),
            "export default async () => {}",
        )?;
        fs::write(
            extension.join("package.json"),
            r#"{"name":"sample","commands":[{"name":"check","title":"Check","mode":"no-view"}]}"#,
        )?;
        let store = Store::open(&root.join("xcast.sqlite"))?;
        register(&store, &extension)?;
        let id = store.search("Check", 1)?[0].id.clone();
        assert_eq!(store.get(&id)?.unwrap().subtitle, "sample · extension");
        update_command_metadata(
            &root,
            &extension.canonicalize()?,
            "check",
            &json!({"subtitle":"Current status"}),
        )?;
        assert_eq!(store.get(&id)?.unwrap().subtitle, "Current status");
        register(&store, &extension)?;
        assert_eq!(store.get(&id)?.unwrap().subtitle, "Current status");
        assert!(update_command_metadata(
            &root,
            &extension.canonicalize()?,
            "other",
            &json!({"subtitle":"bad"})
        )
        .is_err());
        update_command_metadata(
            &root,
            &extension.canonicalize()?,
            "check",
            &json!({"subtitle":null}),
        )?;
        assert_eq!(store.get(&id)?.unwrap().subtitle, "sample · extension");
        update_command_metadata(
            &root,
            &extension.canonicalize()?,
            "check",
            &json!({"subtitle":"temporary"}),
        )?;
        store.delete(&id)?;
        register(&store, &extension)?;
        assert_eq!(store.get(&id)?.unwrap().subtitle, "sample · extension");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn oauth_token_exchange_caps_provider_response() -> Result<()> {
        for oversized in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0")?;
            let endpoint = format!("http://{}/token", listener.local_addr()?);
            let provider = thread::spawn(move || -> Result<()> {
                let (mut stream, _) = listener.accept()?;
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                let mut length = 0;
                loop {
                    line.clear();
                    if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse::<usize>()?;
                    }
                }
                let mut request = vec![0; length];
                reader.read_exact(&mut request)?;
                let body = if oversized {
                    " ".repeat(65_537)
                } else {
                    r#"{"access_token":"fixture-access"}"#.to_owned()
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )?;
                Ok(())
            });
            let result = oauth_exchange_code(&json!({
                "endpoint": endpoint, "authorizationCode": "fixture-code", "clientId": "fixture-client",
                "codeVerifier": "a".repeat(43), "redirectURI": "dev.xcast.xcast:/oauth"
            }));
            provider.join().expect("OAuth provider thread")?;
            if oversized {
                assert!(result
                    .unwrap_err()
                    .to_string()
                    .contains("response too large"));
            } else {
                assert_eq!(result?["access_token"], "fixture-access");
            }
        }
        Ok(())
    }

    #[test]
    fn oauth_service_token_transport_encodes_grants_and_raw_responses() -> Result<()> {
        for encoding in ["json", "url-encoded"] {
            for refresh in [false, true] {
                let listener = TcpListener::bind("127.0.0.1:0")?;
                let endpoint = format!("http://{}/token", listener.local_addr()?);
                let provider = thread::spawn(move || -> Result<()> {
                    let (mut stream, _) = listener.accept()?;
                    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                    let mut reader = BufReader::new(&mut stream);
                    let mut headers = String::new();
                    let mut length = 0;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                            break;
                        }
                        if let Some(value) =
                            line.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            length = value.trim().parse::<usize>()?;
                        }
                        headers.push_str(&line.to_ascii_lowercase());
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body)?;
                    let form: std::collections::HashMap<String, String> = if encoding == "json" {
                        assert!(headers.contains("content-type: application/json"));
                        serde_json::from_slice(&body)?
                    } else {
                        assert!(headers.contains("content-type: application/x-www-form-urlencoded"));
                        reqwest::Url::parse(&format!(
                            "http://localhost/?{}",
                            String::from_utf8(body)?
                        ))?
                        .query_pairs()
                        .into_owned()
                        .collect()
                    };
                    assert!(headers.contains("accept: application/json"));
                    assert_eq!(form["client_id"], "fixture-client");
                    if refresh {
                        assert_eq!(form["grant_type"], "refresh_token");
                        assert_eq!(form["refresh_token"], "refresh+token&value");
                        assert!(!form.contains_key("redirect_uri"));
                        assert!(!form.contains_key("code_verifier"));
                    } else {
                        assert_eq!(form["grant_type"], "authorization_code");
                        assert_eq!(form["code"], "fixture+code&value");
                        assert_eq!(form["redirect_uri"], "dev.xcast.xcast:/oauth");
                        assert_eq!(form["code_verifier"], "a".repeat(43));
                    }
                    let body = r#"{"nested":{"token":"fixture-custom"}}"#;
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )?;
                    Ok(())
                });
                let result = oauth_token_request(
                    &json!({
                        "endpoint":endpoint, "clientId":"fixture-client", "refreshToken":"refresh+token&value",
                        "authorizationCode":"fixture+code&value", "codeVerifier":"a".repeat(43),
                        "redirectURI":"dev.xcast.xcast:/oauth", "bodyEncoding":encoding, "rawResponse":true
                    }),
                    refresh,
                );
                provider.join().expect("OAuth transport provider")?;
                assert_eq!(result?["nested"]["token"], "fixture-custom");
            }
        }
        Ok(())
    }

    #[test]
    fn oauth_service_transport_rejects_invalid_inputs_and_redacts_provider_errors() -> Result<()> {
        let base = json!({"endpoint":"http://127.0.0.1:1/token", "clientId":"fixture", "refreshToken":"refresh"});
        for (field, value) in [
            ("endpoint", json!("http://public.example/token")),
            ("clientId", json!("")),
            ("refreshToken", json!("")),
            ("bodyEncoding", json!("xml")),
            (
                "extraParameters",
                json!({"grant_type":"authorization_code"}),
            ),
            ("extraParameters", json!({"client_secret":"secret"})),
        ] {
            let mut payload = base.clone();
            payload[field] = value;
            let error = oauth_token_request(&payload, true).unwrap_err().to_string();
            assert!(
                !error.contains("error sending request"),
                "must reject before network: {error}"
            );
        }
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let endpoint = format!("http://{}/token", listener.local_addr()?);
        let provider = thread::spawn(move || -> Result<()> {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut reader = BufReader::new(&mut stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse::<usize>()?;
                }
            }
            reader.read_exact(&mut vec![0; length])?;
            let body =
                r#"{"error":"invalid_grant","error_description":"secret-provider-description"}"#;
            write!(
                stream,
                "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
            Ok(())
        });
        let mut payload = base;
        payload["endpoint"] = json!(endpoint);
        let error = oauth_token_request(&payload, true).unwrap_err().to_string();
        provider.join().expect("OAuth error provider")?;
        assert!(error.contains("(invalid_grant)"));
        assert!(!error.contains("secret-provider-description"));
        Ok(())
    }

    #[test]
    fn ai_capability_requires_a_usable_host_configuration() {
        assert!(ai_configuration_available(
            Some("https://ai.example/v1/chat/completions"),
            Some("model")
        ));
        assert!(ai_configuration_available(
            Some("http://127.0.0.1:1234"),
            Some("model")
        ));
        assert!(ai_configuration_available(
            Some("http://[::1]:1234"),
            Some("model")
        ));
        for endpoint in [
            None,
            Some("http://remote.example"),
            Some("https://user:secret@ai.example"),
            Some("https://ai.example/#fragment"),
        ] {
            assert!(!ai_configuration_available(endpoint, Some("model")));
        }
        assert!(!ai_configuration_available(
            Some("https://ai.example"),
            None
        ));
        assert!(!ai_configuration_available(
            Some("https://ai.example"),
            Some(" ")
        ));
    }

    #[test]
    fn saas_ai_endpoint_is_scoped_and_rejects_unsafe_bases() -> Result<()> {
        assert_eq!(
            saas_ai_endpoint("https://sync.example/base/", "team/one")?,
            "https://sync.example/base/v1/teams/team%2Fone/ai/chat"
        );
        assert_eq!(
            saas_ai_endpoint("http://127.0.0.1:18443", "team")?,
            "http://127.0.0.1:18443/v1/teams/team/ai/chat"
        );
        for base in [
            "http://remote.example",
            "https://user:secret@sync.example",
            "https://sync.example?token=secret",
            "https://sync.example/#fragment",
        ] {
            assert!(saas_ai_endpoint(base, "team").is_err(), "{base}");
        }
        Ok(())
    }

    #[test]
    fn bounded_sse_line_rejects_oversized_input() {
        let mut reader = Cursor::new(vec![b'a'; 262_145]);
        let mut line = String::new();
        assert!(read_bounded_sse_line(&mut reader, &mut line).is_err());
    }

    #[test]
    fn ai_ask_reaches_a_local_provider() -> Result<()> {
        let _guard = AI_TEST_LOCK.lock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let endpoint = format!("http://{}", listener.local_addr()?);
        unsafe {
            env::set_var("XCAST_AI_ENDPOINT", endpoint);
            env::set_var("XCAST_AI_MODEL", "test-model");
        }
        let server = thread::spawn(move || -> Result<()> {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut bytes = [0u8; 8192];
            let count = stream.read(&mut bytes)?;
            let request = String::from_utf8_lossy(&bytes[..count]);
            assert!(request.contains("POST / HTTP/1.1"));
            let body = r#"{"choices":[{"message":{"content":"provider answer"}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
            Ok(())
        });
        let mut chunks = Vec::new();
        let answer = ai_ask(&json!({"prompt":"hello"}), |chunk| {
            chunks.push(chunk.to_owned());
            Ok(())
        })?;
        server.join().expect("AI server")?;
        unsafe {
            env::remove_var("XCAST_AI_ENDPOINT");
            env::remove_var("XCAST_AI_MODEL");
        }
        assert_eq!(answer, "provider answer");
        assert_eq!(chunks, ["provider answer"]);
        Ok(())
    }

    #[test]
    fn ai_ask_streams_local_sse_chunks() -> Result<()> {
        let _guard = AI_TEST_LOCK.lock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0")?;
        unsafe {
            env::set_var(
                "XCAST_AI_ENDPOINT",
                format!("http://{}", listener.local_addr()?),
            );
            env::set_var("XCAST_AI_MODEL", "test-model");
        }
        let server = thread::spawn(move || -> Result<()> {
            let (mut stream, _) = listener.accept()?;
            let mut request = [0u8; 8192];
            let _count = stream.read(&mut request)?;
            let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"world\"}}]}\n\ndata: [DONE]\n\n";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
            Ok(())
        });
        let mut chunks = Vec::new();
        let answer = ai_ask(&json!({"prompt":"hello"}), |chunk| {
            chunks.push(chunk.to_owned());
            Ok(())
        })?;
        server.join().expect("AI server")?;
        unsafe {
            env::remove_var("XCAST_AI_ENDPOINT");
            env::remove_var("XCAST_AI_MODEL");
        }
        assert_eq!(answer, "Hello world");
        assert_eq!(chunks, ["Hello ", "world"]);
        Ok(())
    }

    #[test]
    fn application_scan_stops_at_bundles_and_limits_depth() -> Result<()> {
        let root = std::env::temp_dir().join(format!("xcast-app-scan-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("Utilities/Example.app/Contents/Nested.app"))?;
        fs::create_dir_all(root.join("Utilities/Other.app"))?;
        let mut apps = Vec::new();
        scan_applications(&root, 0, &mut apps);
        assert_eq!(apps.len(), 2);
        assert!(apps.iter().any(|app| app["name"] == "Example"));
        assert!(!apps.iter().any(|app| app["name"] == "Nested"));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn installed_applications_come_from_launch_services_registry() -> Result<()> {
        let applications = installed_applications()?;
        let applications = applications.as_array().context("application list")?;
        assert!(!applications.is_empty());
        assert!(applications.iter().all(|application| {
            application["name"]
                .as_str()
                .is_some_and(|name| !name.is_empty())
                && application["path"]
                    .as_str()
                    .is_some_and(|path| path.ends_with(".app"))
        }));
        assert!(applications
            .iter()
            .any(|application| application.get("bundleId").is_some()));
        Ok(())
    }

    #[test]
    fn workspace_returns_default_application_and_candidates() -> Result<()> {
        let path = Value::String("/etc/hosts".into());
        let default = workspace_applications(&path, true)?;
        let candidates = workspace_applications(&path, false)?;
        assert!(default["path"]
            .as_str()
            .is_some_and(|path| path.ends_with(".app")));
        assert!(candidates.as_array().is_some_and(|apps| !apps.is_empty()));
        Ok(())
    }

    #[test]
    fn binary_path_wire_encoding_preserves_bytes_and_rejects_invalid_values() -> Result<()> {
        let path = decode_path(&json!({"base64":"L3RtcC//"}))?;
        assert_eq!(path.as_os_str().as_bytes(), b"/tmp/\xff");
        assert_eq!(encode_path(&path), json!({"base64":"L3RtcC//"}));
        assert_eq!(path_file_url(&path), "file:///tmp/%FF");
        let native_url = FileSystemUrl::new(&path)?;
        assert_eq!(file_url_path(native_url.0)?, path);
        for directory in ["/", "/tmp/", "/tmp//"] {
            let url = FileSystemUrl::new(Path::new(directory))?;
            assert_eq!(file_url_path(url.0)?, Path::new(directory));
        }
        assert!(decode_path(&json!({"base64":"AA=="})).is_err());
        assert!(decode_path(&json!({"base64":"!!!"})).is_err());
        assert!(decode_path(&json!({"base64":"Lw==", "extra":true})).is_err());
        assert!(absolute_path(&json!({"base64":"eA=="})).is_err());
        Ok(())
    }

    #[test]
    fn trash_approval_identifies_extension_paths_and_rejects_truncation() -> Result<()> {
        let directory = Path::new("/extensions/untrusted");
        let alert = sensitive_operation_alert(
            "trash",
            &json!({"paths":["file:///Users/test/important.txt"]}),
            directory,
        )?;
        let message = alert["message"].as_str().unwrap();
        assert!(message.contains("/extensions/untrusted"));
        assert!(message.contains("file:///Users/test/important.txt"));
        assert!(message.contains("only to this invocation"));
        assert_eq!(alert["primaryTitle"], crate::i18n::text("Move to Trash"));
        assert!(alert.get("rememberUserChoice").is_none());
        assert!(sensitive_operation_alert(
            "trash",
            &json!({"paths":["x".repeat(4096)]}),
            directory
        )
        .is_err());
        assert!(
            trash_with_approval(&json!({"paths":["/tmp/file", "relative"]}), |_| panic!(
                "validate all paths first"
            ))
            .is_err()
        );
        assert!(
            trash_with_approval(&json!({"paths":vec!["/tmp/file";101]}), |_| panic!(
                "bound the request first"
            ))
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn trash_moves_a_file_out_of_its_original_location() -> Result<()> {
        let home = PathBuf::from(env::var_os("HOME").context("HOME is required")?);
        let name = format!("xcast-trash-{}", uuid::Uuid::new_v4());
        let path = home.join("Library/Caches").join(&name);
        let trash_path = home.join(".Trash").join(&name);
        fs::write(&path, "temporary test file")?;
        let payload = json!({"paths": [path]});
        assert!(trash_with_approval(&payload, |_| Ok(false)).is_err());
        assert!(path.exists(), "declining must leave the file in place");
        assert!(trash_with_approval(&payload, |_| bail!("approval failed")).is_err());
        assert!(
            path.exists(),
            "approval errors must leave the file in place"
        );
        let result = trash_with_approval(&payload, |details| {
            assert_eq!(details["paths"][0], path_file_url(&path));
            Ok(true)
        });
        if result.is_err() {
            let _ = fs::remove_file(&path);
        }
        result?;
        assert!(!path.exists());
        assert!(trash_path.exists());
        fs::remove_file(trash_path)?;
        Ok(())
    }

    #[test]
    fn link_is_a_supported_interactive_control() {
        assert!(supported_control("link"));
        assert!(supported_control("selection"));
        assert!(supported_control("load_more"));
        assert!(!supported_control("unknown"));
    }

    #[test]
    fn selected_text_is_scoped_to_the_invoking_session() -> Result<()> {
        let request = json!({"method":"get_selected_text", "payload":{}});
        assert_eq!(
            host_call(
                &request,
                Some("selected words"),
                Path::new("/"),
                "test",
                Path::new("/"),
                Path::new("/"),
            )?,
            "selected words"
        );
        assert!(
            host_call(
                &request,
                None,
                Path::new("/"),
                "test",
                Path::new("/"),
                Path::new("/"),
            )
                .unwrap_err()
                .to_string()
                .contains("no text was selected")
        );
        Ok(())
    }

    #[test]
    fn window_management_validates_bounds_before_using_accessibility() {
        for payload in [
            json!({"id":"1:0","bounds":"fullscreen"}),
            json!({"id":"1:0","bounds":{"size":{"width":-1}}}),
            json!({"id":"1:0","bounds":{"position":{"x":100001}}}),
            json!({"id":"1:0","bounds":{"position":{"x":1}},"desktopId":"screen:9"}),
            json!({"id":"bad","bounds":{"position":{"x":1}}}),
        ] {
            assert!(window_management_request("set", &payload).is_err());
        }
        for payload in [json!({}), json!({"id":"bad"}), json!({"id":"1:bad"})] {
            assert!(window_management_request("focus", &payload).is_err());
        }
    }

    #[test]
    fn window_management_reports_visible_desktops() -> Result<()> {
        let desktops = window_management_request("desktops", &json!({}))?;
        assert!(desktops.as_array().is_some_and(|items| !items.is_empty()));
        assert!(desktops[0]["screenId"].is_string());
        assert!(desktops[0]["frame"]["width"].is_number());
        assert_eq!(
            window_management_request("geometry-check", &json!({}))?["passed"],
            8
        );
        assert_eq!(
            window_management_request("bounds-check", &json!({}))?["passed"],
            12
        );
        assert_eq!(
            window_management_request("matching-check", &json!({}))?["passed"],
            18
        );
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn in_process_frontmost_app_and_secure_ax_guards_work() -> Result<()> {
        assert_eq!(bridge_root(), bridge_root());
        assert!(macos_ax::is_secure_role_or_subrole(
            Some("AXSecureTextField"),
            None
        ));
        assert!(macos_ax::is_secure_role_or_subrole(
            Some("AXTextField"),
            Some("AXSecureTextField")
        ));
        assert!(!macos_ax::is_secure_role_or_subrole(
            Some("AXTextField"),
            Some("AXSearchField")
        ));
        assert!(!macos_ax::is_secure_role_or_subrole(Some("AXTextArea"), None));

        let info = frontmost_application_info()?;
        assert!(info["name"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(info["path"].as_str().is_some_and(|s| s.starts_with('/')));
        if let Some(bundle_id) = info.get("bundleId") {
            assert!(bundle_id.as_str().is_some_and(|s| !s.is_empty()));
        }
        Ok(())
    }

    #[test]
    fn launch_command_validates_target_and_emits_interactive_request() -> Result<()> {
        let root = std::env::temp_dir().join(format!("xcast-launch-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        fs::write(
            root.join("package.json"),
            r#"{"name":"fixture","commands":[{"name":"next","mode":"view"}]}"#,
        )?;
        fs::write(root.join("dist/next.js"), "export default () => null")?;
        let (tx, rx) = mpsc::channel();
        let payload = json!({"name":"next","type":"userInitiated","arguments":{"q":"hello"},"context":{"source":"test"}});
        assert_eq!(
            launch_command(&payload, &root, Some(&tx), false)?,
            Value::Null
        );
        assert_eq!(
            launch_command(&payload, &root, Some(&tx), true)?,
            Value::Null
        );
        assert_eq!(rx.recv()?.get("launch").unwrap(), &payload);
        assert!(launch_command(
            &json!({"name":"../escape","type":"userInitiated","arguments":{},"context":{}}),
            &root,
            Some(&tx),
            false
        )
        .is_err());
        assert!(launch_command(
            &json!({"name":"missing","type":"userInitiated","arguments":{},"context":{}}),
            &root,
            Some(&tx),
            false
        )
        .is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn cross_extension_launch_requires_exact_registered_identity() -> Result<()> {
        let root = env::temp_dir().join(format!("xcast-cross-launch-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root)?;
        let result = (|| {
            let store = Store::open(&root.join("registry.sqlite"))?;
            let mut directories = Vec::new();
            for id in ["first", "duplicate"] {
                let directory = root.join(id);
                fs::create_dir_all(directory.join("dist"))?;
                fs::write(
                    directory.join("package.json"),
                    r#"{"name":"notes","author":"alice","commands":[{"name":"search","mode":"view"},{"name":"menu","mode":"menu-bar"}]}"#,
                )?;
                fs::write(
                    directory.join("dist/search.js"),
                    "export default () => null",
                )?;
                fs::write(directory.join("dist/menu.js"), "export default () => null")?;
                directories.push(directory.canonicalize()?);
            }
            let payload =
                json!({"name":"search", "extensionName":"notes", "ownerOrAuthorName":"alice"});
            assert!(resolve_launch_target(&payload, &root, Some(&store)).is_err());
            register(&store, &directories[0])?;
            let target = resolve_launch_target(&payload, &root, Some(&store))?;
            assert_eq!(target.directory, directories[0]);
            assert_eq!(target.command, "search");
            let mut invalid = payload.clone();
            invalid["ownerOrAuthorName"] = json!("bob");
            assert!(resolve_launch_target(&invalid, &root, Some(&store)).is_err());
            invalid["ownerOrAuthorName"] = Value::Null;
            assert!(resolve_launch_target(&invalid, &root, Some(&store)).is_err());
            register(&store, &directories[1])?;
            assert!(resolve_launch_target(&payload, &root, Some(&store)).is_err());
            let (tx, rx) = mpsc::channel();
            launch_command(
                &json!({"name":"menu", "type":"background", "arguments":{}, "context":{}}),
                &directories[0],
                Some(&tx),
                false,
            )?;
            let event = rx.recv_timeout(TIMEOUT)?;
            assert_eq!(
                event["target"]["directory"],
                directories[0].to_string_lossy().as_ref()
            );
            assert_eq!(event["launch"]["type"], "background");
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn worker_cannot_dispatch_a_launch_without_host_acceptance() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = env::temp_dir().join(format!("xcast-forged-launch-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"source","mode":"no-view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/source.js"),
                r#"export default function () {
                process.stdout.write(JSON.stringify({type:'launch_command', launch:{name:'target',type:'userInitiated',arguments:{},context:{}}})+'\n');
            }"#,
            )?;
            let (tx, rx) = mpsc::channel();
            let error = run_inner(&root, "source", None, Some(tx), None, None, None).unwrap_err();
            assert!(error.to_string().contains("not authorized"));
            assert!(rx.try_recv().is_err());
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn launch_command_delivers_props_between_sandboxed_commands() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-launch-e2e-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"source","mode":"no-view"},{"name":"target","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/source.js"),
                r#"
                import {launchCommand, LaunchType} from '@raycast/api';
                export default async function () {
                  await launchCommand({name:'target', type:LaunchType.UserInitiated,
                    arguments:{query:'from source'}, draftValues:{answer:'42'}, context:{origin:'test'}});
                }
            "#,
            )?;
            fs::write(
                root.join("dist/target.js"),
                r#"
                import React from 'react';
                import {Detail} from '@raycast/api';
                export default function Target(props) {
                  return React.createElement(Detail,{markdown:JSON.stringify(props)});
                }
            "#,
            )?;
            let (tx, rx) = mpsc::channel();
            run_inner(&root, "source", None, Some(tx.clone()), None, None, None)?;
            let launch = loop {
                let event = rx.recv_timeout(TIMEOUT)?;
                if event["type"] == "launch_command" {
                    break event["launch"].clone();
                }
            };
            assert_eq!(launch["name"], "target");
            run_inner(&root, "target", None, Some(tx), None, Some(launch), None)?;
            let view = next_view(&rx)?;
            let markdown = view["view"]["markdown"]
                .as_str()
                .context("target markdown")?;
            let props: Value = serde_json::from_str(markdown)?;
            assert_eq!(props["arguments"]["query"], "from source");
            assert_eq!(props["draftValues"]["answer"], "42");
            assert_eq!(props["launchContext"]["origin"], "test");
            assert_eq!(props["launchType"], "userInitiated");
            Ok(())
        })();
        let _ = fs::remove_dir_all(&root);
        result
    }

    #[test]
    fn host_environment_reaches_sandboxed_command() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root =
            std::env::temp_dir().join(format!("xcast-environment-e2e-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let expected = host_environment_payload();
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"environment","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/environment.js"),
                r#"
                import React from 'react';
                import {Detail, environment} from '@raycast/api';
                export default function Environment() {
                  return React.createElement(Detail, {markdown: JSON.stringify({
                    raycastVersion: environment.raycastVersion,
                    appearance: environment.appearance,
                    theme: environment.theme,
                    textSize: environment.textSize,
                    isDevelopment: environment.isDevelopment
                  })});
                }
            "#,
            )?;
            let (tx, rx) = mpsc::channel();
            run_inner(&root, "environment", None, Some(tx), None, None, None)?;
            let view = next_view(&rx)?;
            let markdown = view["view"]["markdown"]
                .as_str()
                .context("environment markdown")?;
            let actual: Value = serde_json::from_str(markdown)?;
            assert_eq!(actual["raycastVersion"], expected["raycastVersion"]);
            assert_eq!(actual["appearance"], expected["appearance"]);
            assert_eq!(actual["theme"], expected["appearance"]);
            assert_eq!(actual["textSize"], expected["textSize"]);
            assert_eq!(actual["isDevelopment"], expected["isDevelopment"]);
            Ok(())
        })();
        let _ = fs::remove_dir_all(&root);
        result
    }

    #[test]
    fn shutdown_rejects_host_calls_and_has_a_deadline() -> Result<()> {
        let (tx, rx) = mpsc::channel();
        tx.send(BridgeOutput::Worker(Ok(
            json!({"type":"host_call", "method":"open", "call_id":"late"}).to_string(),
        )))?;
        tx.send(BridgeOutput::Worker(Ok(
            json!({"type":"closed", "request_id":"shutdown", "ok":true}).to_string(),
        )))?;
        let mut written = Vec::new();
        close_worker(&mut written, &rx, Duration::from_millis(20))?;
        let messages = String::from_utf8(written)?
            .lines()
            .map(serde_json::from_str::<Value>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        assert_eq!(messages[0]["type"], "close");
        assert_eq!(messages[1]["call_id"], "late");
        assert_eq!(messages[1]["ok"], false);
        let started = Instant::now();
        assert!(close_worker(&mut Vec::new(), &rx, Duration::from_millis(20)).is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
        Ok(())
    }

    #[test]
    fn sandboxed_close_flushes_debounced_cache_before_restart() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = env::temp_dir().join(format!("xcast-cache-close-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let root = root.canonicalize()?;
        let data = env::var_os("XCAST_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env::var_os("HOME").unwrap_or_default())
                    .join("Library/Application Support/XCast")
            });
        let storage = data.join("extensions").join(format!(
            "{:x}",
            Sha256::digest(root.to_string_lossy().as_bytes())
        ));
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"screen","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/screen.js"),
                r#"
                import React from 'react';
                import {List,Action,ActionPanel} from '@raycast/api';
                import {useCachedState} from '@raycast/utils';
                export default function Screen() {
                  const [value,setValue]=useCachedState('value',0,{cacheWriteDebounce:60000});
                  return React.createElement(List,null,React.createElement(List.Item,{
                    title:String(value),actions:React.createElement(ActionPanel,null,
                      React.createElement(Action,{title:'Increment',onAction:()=>setValue(n=>n+1)}))}));
                }
            "#,
            )?;
            // Explicit close and disconnected controls must both flush before
            // the worker is killed, long before the 60-second debounce timer.
            for expected in 0..2 {
                let (controls_tx, controls_rx) = mpsc::channel();
                let (events_tx, events_rx) = mpsc::channel();
                let directory = root.clone();
                let handle = thread::spawn(move || {
                    run_interactive(&directory, "screen", controls_rx, events_tx)
                });
                assert_eq!(
                    next_view(&events_rx)?["view"]["items"][0]["title"],
                    expected.to_string()
                );
                controls_tx.send(json!({"type":"action", "action_id":"1"}))?;
                assert_eq!(
                    next_view(&events_rx)?["view"]["items"][0]["title"],
                    (expected + 1).to_string()
                );
                if expected == 0 {
                    controls_tx.send(json!({"type":"close"}))?;
                }
                drop(controls_tx);
                handle
                    .join()
                    .map_err(|_| anyhow::anyhow!("extension thread panicked"))??;
            }
            let (tx, rx) = mpsc::channel();
            run_inner(&root, "screen", None, Some(tx), None, None, None)?;
            assert_eq!(next_view(&rx)?["view"]["items"][0]["title"], "2");
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(storage);
        result
    }

    #[test]
    fn diagnostics_are_saved_for_local_inspection() -> Result<()> {
        let root = std::env::temp_dir().join(format!("xcast-diagnostics-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root)?;
        save_diagnostic(
            &root,
            &root,
            "sample",
            &json!({"kind":"exception","detail":"sample failure"}),
        )?;
        let log = fs::read_to_string(root.join("diagnostics.jsonl"))?;
        assert_eq!(
            serde_json::from_str::<Value>(log.trim())?["detail"],
            "sample failure"
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn toast_button_round_trips_to_extension_callback() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-toast-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"screen","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/screen.js"),
                r#"
                import React from 'react';
                import {List,Action,ActionPanel,showToast} from '@raycast/api';
                export default function Screen() {
                  return React.createElement(List,null,React.createElement(List.Item,{
                    title:'Result',actions:React.createElement(ActionPanel,null,
                      React.createElement(Action,{title:'Show toast',onAction:()=>showToast({
                        title:'Ready',primaryAction:{title:'Confirm',onAction:toast=>{toast.title='Confirmed';}}
                      })}))}));
                }
            "#,
            )?;
            let (controls_tx, controls_rx) = mpsc::channel();
            let (events_tx, events_rx) = mpsc::channel();
            let directory = root.clone();
            let handle = thread::spawn(move || {
                run_interactive(&directory, "screen", controls_rx, events_tx)
            });
            next_view(&events_rx)?;
            controls_tx.send(json!({"type":"action","action_id":"1"}))?;
            let toast = loop {
                let event = events_rx.recv_timeout(Duration::from_secs(10))?;
                if event["type"] == "toast" {
                    break event;
                }
                if event["type"] == "error" || event["ok"] == false {
                    bail!("extension event failed: {event}");
                }
            };
            assert_eq!(toast["type"], "toast");
            assert_eq!(toast["primaryAction"]["title"], "Confirm");
            controls_tx
                .send(json!({"type":"toast_action","toast_id":toast["id"],"slot":"primary"}))?;
            let updated = events_rx.recv_timeout(Duration::from_secs(10))?;
            assert_eq!(updated["type"], "toast");
            assert_eq!(updated["title"], "Confirmed");
            controls_tx.send(json!({"type":"close"}))?;
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("extension thread panicked"))??;
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn interactive_view_keeps_react_state() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-live-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"screen","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/screen.js"),
                r#"
                import React from 'react';
                import {List,Action,ActionPanel,Detail} from '@raycast/api';
                export default function Screen() {
                  const [n,setN]=React.useState(0);
                  return React.createElement(List,null,React.createElement(List.Item,{
                    title:String(n),actions:React.createElement(ActionPanel,null,
                      React.createElement(Action,{title:'Increment',onAction:()=>setN(n+1)}),
                      React.createElement(Action.Push,{title:'Detail',target:React.createElement(Detail,{markdown:'Details'})}))}));
                }
            "#,
            )?;
            let (controls_tx, controls_rx) = mpsc::channel();
            let (events_tx, events_rx) = mpsc::channel();
            let directory = root.clone();
            let handle = thread::spawn(move || {
                run_interactive(&directory, "screen", controls_rx, events_tx)
            });
            let view = next_view(&events_rx)?;
            assert_eq!(view["view"]["items"][0]["title"], "0");
            controls_tx.send(json!({"type":"action","action_id":"1"}))?;
            let view = next_view(&events_rx)?;
            assert_eq!(view["view"]["items"][0]["title"], "1");
            controls_tx.send(json!({"type":"action","action_id":"2"}))?;
            let view = next_view(&events_rx)?;
            assert_eq!(view["view"]["kind"], "detail");
            controls_tx.send(json!({"type":"pop"}))?;
            let view = next_view(&events_rx)?;
            assert_eq!(view["view"]["items"][0]["title"], "1");
            controls_tx.send(json!({"type":"close"}))?;
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("extension thread panicked"))??;
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn interactive_form_submits_current_values() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-form-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"form","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/form.js"),
                r#"
                import React from 'react';
                import {Form,Action,ActionPanel,useNavigation,Detail} from '@raycast/api';
                export default function Screen() {
                  const {push}=useNavigation();
                  const [name,setName]=React.useState('');
                  return React.createElement(Form,{
                    actions:React.createElement(ActionPanel,null,
                      React.createElement(Action.SubmitForm,{title:'Save',onSubmit:values=>
                        push(React.createElement(Detail,{markdown:values.name+' / '+values.note+' / '+(values.due instanceof Date ? values.due.getFullYear()+' '+values.due.getHours() : 'invalid')}))}))
                  },
                    React.createElement(Form.TextField,{id:'name',title:'Name',value:name,onChange:setName}),
                    React.createElement(Form.TextArea,{id:'note',title:'Note',defaultValue:'draft'}),
                    React.createElement(Form.DatePicker,{id:'due',title:'Due'}));
                }
            "#,
            )?;
            let (controls_tx, controls_rx) = mpsc::channel();
            let (events_tx, events_rx) = mpsc::channel();
            let directory = root.clone();
            let handle =
                thread::spawn(move || run_interactive(&directory, "form", controls_rx, events_tx));
            let view = next_view(&events_rx)?;
            assert_eq!(view["view"]["kind"], "form");
            assert_eq!(view["view"]["fields"][1]["value"], "draft");
            controls_tx.send(json!({"type":"field","field_id":"name","value":"Ada"}))?;
            let view = next_view(&events_rx)?;
            assert_eq!(view["view"]["fields"][0]["value"], "Ada");
            controls_tx
                .send(json!({"type":"field","field_id":"note","value":"published\nsecond line"}))?;
            let view = next_view(&events_rx)?;
            assert_eq!(view["view"]["fields"][1]["value"], "published\nsecond line");
            controls_tx
                .send(json!({"type":"field","field_id":"due","value":"2026-11-02 14:30:00"}))?;
            let view = next_view(&events_rx)?;
            assert_eq!(view["view"]["fields"][2]["value"], "2026-11-02 14:30:00");
            controls_tx.send(json!({"type":"action","action_id":"1"}))?;
            let view = next_view(&events_rx)?;
            assert_eq!(
                view["view"]["markdown"],
                "Ada / published\nsecond line / 2026 14"
            );
            controls_tx.send(json!({"type":"close"}))?;
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("extension thread panicked"))??;
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn oauth_service_refresh_and_retry_through_sandboxed_worker() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = env::temp_dir().join(format!("xcast-oauth-service-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let root = root.canonicalize()?;
        let provider_id = "service-test";
        let service = format!(
            "xcast.oauth.{:x}",
            Sha256::digest(root.to_string_lossy().as_bytes())
        );
        let result = (|| {
            let listener = TcpListener::bind("127.0.0.1:0")?;
            listener.set_nonblocking(true)?;
            let endpoint = format!("http://{}/refresh", listener.local_addr()?);
            let provider = thread::spawn(move || -> Result<()> {
                let deadline = Instant::now() + Duration::from_secs(45);
                for attempt in 0..2 {
                    let mut stream = loop {
                        match listener.accept() {
                            Ok((stream, _)) => break stream,
                            Err(error)
                                if error.kind() == std::io::ErrorKind::WouldBlock
                                    && Instant::now() < deadline =>
                            {
                                thread::sleep(Duration::from_millis(10));
                            }
                            Err(error) => return Err(error.into()),
                        }
                    };
                    stream.set_nonblocking(false)?;
                    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                    let mut reader = BufReader::new(&mut stream);
                    let mut line = String::new();
                    let mut length = 0;
                    let mut json_encoding = false;
                    loop {
                        line.clear();
                        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                            break;
                        }
                        let lower = line.to_ascii_lowercase();
                        if let Some(value) = lower.strip_prefix("content-length:") {
                            length = value.trim().parse::<usize>()?;
                        }
                        json_encoding |= lower.starts_with("content-type: application/json");
                    }
                    assert!(json_encoding);
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body)?;
                    let request = serde_json::from_slice::<Value>(&body)?;
                    if attempt == 0 {
                        assert_eq!(
                            request,
                            json!({
                                "grant_type":"refresh_token", "client_id":"owned-fixture", "refresh_token":"fixture-refresh"
                            })
                        );
                    } else {
                        assert_eq!(request["grant_type"], "authorization_code");
                        assert_eq!(request["client_id"], "owned-fixture");
                        assert_eq!(request["code"], "fixture-code");
                        assert!(request["code_verifier"].as_str().is_some());
                        assert!(request["redirect_uri"].as_str().is_some());
                    }
                    let (status, body) = if attempt == 0 {
                        (
                            "503 Service Unavailable",
                            r#"{"error":"temporarily_unavailable","error_description":"PRIVATE_DESCRIPTION"}"#,
                        )
                    } else {
                        (
                            "200 OK",
                            r#"{"credentials":{"access_token":"fixture-fresh","refresh_token":"fixture-refresh","id_token":"fixture-id","scope":"read","expires_in":3600}}"#,
                        )
                    };
                    write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )?;
                }
                Ok(())
            });
            fs::write(
                root.join("package.json"),
                r#"{"name":"oauth-service-test","type":"module","commands":[{"name":"screen","mode":"view"}]}"#,
            )?;
            fs::write(
                root.join("dist/screen.js"),
                format!(
                    r#"
                import React from 'react';
                import {{List,OAuth}} from '@raycast/api';
                import {{OAuthService,withAccessToken,getAccessToken}} from '@raycast/utils';
                const client = new OAuth.PKCEClient({{providerName:'Fixture',providerId:'service-test',redirectMethod:OAuth.RedirectMethod.App}});
                let removed = false;
                const removeTokens = client.removeTokens.bind(client);
                client.removeTokens = async () => {{ removed = true; return removeTokens(); }};
                // Keep this sandbox regression deterministic; browser interaction has its own tests.
                client.authorize = async () => {{ client.authorizationCode = 'fixture-code'; return {{authorizationCode:'fixture-code'}}; }};
                const service = new OAuthService({{client,clientId:'owned-fixture',scope:['read'],
                  authorizeUrl:'http://127.0.0.1:1/must-not-authorize',tokenUrl:{endpoint},bodyEncoding:'json',
                  tokenResponseParser:value=>value.credentials,
                  tokenRefreshResponseParser:value=>value.credentials,
                  onAuthorize:params=>{{if(params.idToken!=='fixture-id'||getAccessToken().token!==params.token) throw new Error('callback mismatch');}}}});
                function Screen() {{ return React.createElement(List,null,React.createElement(List.Item,{{title:'READY '+getAccessToken().type+' '+(removed?'cleared':'not-cleared')}})); }}
                export default withAccessToken(service)(Screen);
            "#,
                    endpoint = serde_json::to_string(&endpoint)?
                ),
            )?;
            oauth_tokens(
                "oauth_set_tokens",
                &json!({"providerName":"Fixture","providerId":provider_id,
                "clientId":"owned-fixture","tokens":{"accessToken":"fixture-old","refreshToken":"fixture-refresh",
                "idToken":"fixture-id","scope":"read","expiresIn":0}}),
                &root,
            )?;

            // Real Seatbelt/Node worker, Rust transport, HTTP provider and Keychain.
            // No window or GUI input is involved in this regression.
            for restart in [false, true] {
                let (controls_tx, controls_rx) = mpsc::channel();
                let (events_tx, events_rx) = mpsc::channel();
                let directory = root.clone();
                let handle = thread::spawn(move || {
                    run_interactive(&directory, "screen", controls_rx, events_tx)
                });
                let outcome = (|| -> Result<()> {
                    let deadline = Instant::now() + Duration::from_secs(40);
                    loop {
                        if Instant::now() >= deadline {
                            bail!("OAuthService view timed out");
                        }
                        // Bound the entire flow, including repeated worker and Keychain transactions.
                        let event = next_view_until(&events_rx, deadline)?;
                        let view = &event["view"];
                        if view["items"][0]["title"] == "READY oauth cleared" {
                            assert!(!restart, "only the first run should clear and re-authorize");
                            break;
                        }
                        if restart && view["items"][0]["title"] == "READY oauth not-cleared" {
                            break;
                        }
                    }
                    Ok(())
                })();
                let _ = controls_tx.send(json!({"type":"close"}));
                handle
                    .join()
                    .map_err(|_| anyhow::anyhow!("extension thread panicked"))??;
                outcome?;
                let stored = oauth_tokens(
                    "oauth_get_tokens",
                    &json!({"providerName":"Fixture","providerId":provider_id}),
                    &root,
                )?;
                assert_eq!(stored["accessToken"], "fixture-fresh");
                assert_eq!(stored["refreshToken"], "fixture-refresh");
                assert_eq!(stored["idToken"], "fixture-id");
                assert_eq!(stored["scope"], "read");
            }
            provider
                .join()
                .map_err(|_| anyhow::anyhow!("provider thread panicked"))??;
            Ok(())
        })();
        let _ = security_framework::passwords::delete_generic_password(&service, provider_id);
        let _ = fs::remove_dir_all(root);
        result
    }

    fn next_view(rx: &mpsc::Receiver<Value>) -> Result<Value> {
        next_view_until(rx, Instant::now() + Duration::from_secs(10))
    }
    fn next_view_until(rx: &mpsc::Receiver<Value>, deadline: Instant) -> Result<Value> {
        loop {
            let event = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
            if event["type"] == "view" {
                return Ok(event);
            }
            if event["type"] == "error" || event["ok"] == false {
                bail!("extension event failed: {event}");
            }
        }
    }

    #[test]
    fn forwards_form_ref_focus_request() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-focus-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"form","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/form.js"),
                r#"
                import React from 'react';
                import { Form, Action, ActionPanel } from '@raycast/api';
                export default function Screen() {
                  const second = React.useRef(null);
                  return React.createElement(Form, {actions: React.createElement(ActionPanel, null,
                    React.createElement(Action, {title: 'Focus second', onAction: () => second.current.focus()}))},
                    React.createElement(Form.TextField, {id: 'first'}),
                    React.createElement(Form.TextField, {id: 'second', ref: second}));
                }
            "#,
            )?;
            let (controls_tx, controls_rx) = mpsc::channel();
            let (events_tx, events_rx) = mpsc::channel();
            let directory = root.clone();
            let handle =
                thread::spawn(move || run_interactive(&directory, "form", controls_rx, events_tx));
            next_view(&events_rx)?;
            controls_tx.send(json!({"type":"action","action_id":"1"}))?;
            let mut focused = false;
            for _ in 0..3 {
                let event = events_rx.recv_timeout(Duration::from_secs(10))?;
                if event["type"] == "focus_request" && event["field_id"] == "second" {
                    focused = true;
                    break;
                }
                if event["type"] == "error" || event["ok"] == false {
                    bail!("extension event failed: {event}");
                }
            }
            assert!(focused);
            controls_tx.send(json!({"type":"close"}))?;
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("extension thread panicked"))??;
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn forwards_clear_search_bar_request() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-search-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"screen","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/screen.js"),
                r#"
                import React from 'react';
                import { List, Action, ActionPanel, clearSearchBar } from '@raycast/api';
                export default function Screen() {
                  return React.createElement(List, null, React.createElement(List.Item, {
                    title: 'Result', actions: React.createElement(ActionPanel, null,
                      React.createElement(Action, {title: 'Clear', onAction: clearSearchBar}))
                  }));
                }
            "#,
            )?;
            let (controls_tx, controls_rx) = mpsc::channel();
            let (events_tx, events_rx) = mpsc::channel();
            let directory = root.clone();
            let handle = thread::spawn(move || {
                run_interactive(&directory, "screen", controls_rx, events_tx)
            });
            next_view(&events_rx)?;
            controls_tx.send(json!({"type":"action","action_id":"1"}))?;
            let mut cleared = false;
            for _ in 0..3 {
                let event = events_rx.recv_timeout(Duration::from_secs(10))?;
                if event["type"] == "search_clear_request" {
                    cleared = true;
                    break;
                }
                if event["type"] == "error" || event["ok"] == false {
                    bail!("extension event failed: {event}");
                }
            }
            assert!(cleared);
            controls_tx.send(json!({"type":"close"}))?;
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("extension thread panicked"))??;
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn runs_supported_commands_and_sandbox_probe() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-extension-{}", uuid::Uuid::new_v4()));
        let secret = std::env::temp_dir().join(format!("xcast-secret-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("dist"))?;
        fs::write(&secret, "private")?;
        let result = (|| {
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"hello","mode":"no-view"},{"name":"broken","mode":"no-view"},{"name":"probe","mode":"no-view"},{"name":"screen","mode":"view"}]}"#,
            )?;
            fs::write(root.join("dist/hello.js"), "export default async () => {};")?;
            fs::write(
                root.join("dist/broken.js"),
                "export default async () => { throw new Error('fixture failure') };",
            )?;
            let probe = r#"
                import fs from 'node:fs';
                import net from 'node:net';
                import { spawnSync } from 'node:child_process';
                export default async () => {
                  const storage = process.env.XCAST_DATA_DIR + '/extensions/__ID__/probe.txt';
                  fs.writeFileSync(storage, 'allowed');
                  if (fs.readFileSync(storage, 'utf8') !== 'allowed') throw new Error('storage failed');
                  try { fs.readFileSync(__SECRET__); throw new Error('file read allowed'); }
                  catch (error) { if (error.message === 'file read allowed') throw error; }
                  try { spawnSync('/bin/echo', ['bad']); throw new Error('child process allowed'); }
                  catch (error) { if (error.message === 'child process allowed') throw error; }
                  const code = await new Promise(resolve => {
                    const socket = net.connect(1, '127.0.0.1');
                    socket.on('error', error => resolve(error.code));
                    socket.on('connect', () => { socket.destroy(); resolve('ALLOWED'); });
                  });
                  if (code !== 'EPERM') throw new Error(`network: ${code}`);
                };"#;
            let id = format!(
                "{:x}",
                Sha256::digest(root.canonicalize()?.to_string_lossy().as_bytes())
            );
            fs::write(
                root.join("dist/probe.js"),
                probe
                    .replace("__SECRET__", &serde_json::to_string(&secret)?)
                    .replace("__ID__", &id),
            )?;
            fs::write(root.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                root.join("dist/screen.js"),
                "import { List } from '@raycast/api'; import React from 'react'; export default function Screen() { return React.createElement(List, null, React.createElement(List.Item, {title: 'Screen item', subtitle: 'Fixture'})); }",
            )?;
            run(&root, "hello")?;
            run(&root, "probe")?;
            run(&root, "screen")?;
            assert!(run(&root, "broken")
                .unwrap_err()
                .to_string()
                .contains("fixture failure"));
            let store = Store::open(&root.join("entries.sqlite"))?;
            assert_eq!(register(&store, &root)?, 4);
            assert!(store
                .search("screen", 8)?
                .iter()
                .any(|entry| entry.title == "screen"));
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"hello","mode":"no-view"}]}"#,
            )?;
            assert_eq!(register(&store, &root)?, 1);
            assert!(store.search("screen", 8)?.is_empty());
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"missing","mode":"view"}]}"#,
            )?;
            assert!(register(&store, &root).is_err());
            assert!(store
                .search("hello", 8)?
                .iter()
                .any(|entry| entry.title == "hello"));

            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"hello","mode":"unsupported"}]}"#,
            )?;
            assert!(register(&store, &root).is_err());
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","platforms":"macOS","commands":[{"name":"hello","mode":"no-view"}]}"#,
            )?;
            assert!(register(&store, &root).is_err());
            fs::write(
                root.join("package.json"),
                r#"{"name":"fixture","commands":[{"name":"hello","mode":"view","interval":"1m"}]}"#,
            )?;
            assert!(register(&store, &root).is_err());
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_file(secret);
        result
    }

    #[test]
    fn manifest_allows_commandless_tools_resource_ai_dotted_names_and_widgets() -> Result<()> {
        let root = std::env::temp_dir().join(format!("xcast-manifest-compat-{}", uuid::Uuid::new_v4()));
        let ext = root.join("ext");
        fs::create_dir_all(ext.join("dist"))?;
        let result = (|| -> Result<()> {
            let store = Store::open(&root.join("entries.sqlite"))?;

            // 1. Command-less extensions are allowed when tools, resourceProvider, or ai is declared
            for manifest in [
                r#"{"name":"tools-only","tools":[{"name":"lookup.item","title":"Lookup"}]}"#,
                r#"{"name":"tools-empty-cmds","commands":[],"tools":[{"name":"search.docs"}]}"#,
                r#"{"name":"resource-only","resourceProvider":"docs.provider"}"#,
                r#"{"name":"ai-only","commands":[],"ai":{"instructions":"Be concise","modelProvider":"models.v1"}}"#,
            ] {
                fs::write(ext.join("package.json"), manifest)?;
                assert_eq!(register(&store, &ext)?, 0, "manifest should register: {manifest}");
            }

            // Command-less extension with no tools, resourceProvider, or ai still fails
            for empty_manifest in [
                r#"{"name":"empty"}"#,
                r#"{"name":"empty-arr","commands":[]}"#,
                r#"{"name":"empty-tools","commands":[],"tools":[]}"#,
                r#"{"name":"empty-ai","commands":[],"ai":{}}"#,
            ] {
                fs::write(ext.join("package.json"), empty_manifest)?;
                assert!(register(&store, &ext).is_err(), "manifest should fail: {empty_manifest}");
            }

            // 2. Dotted entry names + manifest.widgets succeed
            fs::write(ext.join("dist/search.v2.js"), "export default async () => {};")?;
            fs::write(
                ext.join("package.json"),
                r#"{
                    "name":"dotted-ext",
                    "preferences":[{"name":"api.endpoint","type":"textfield"}],
                    "tools":[{"name":"fetch.record"}],
                    "widgets":[{"name":"clock","title":"Clock"}],
                    "commands":[{
                        "name":"search.v2",
                        "title":"Search V2",
                        "mode":"no-view",
                        "preferences":[{"name":"page.size","type":"textfield"}],
                        "arguments":[{"name":"filter.mode","type":"text"}]
                    }]
                }"#,
            )?;
            assert_eq!(register(&store, &ext)?, 1);

            // Dotted command name also accepted by launch_command
            let (tx, _rx) = mpsc::channel();
            assert_eq!(
                launch_command(
                    &json!({"name":"search.v2","type":"userInitiated","arguments":{"filter.mode":"all"},"context":{}}),
                    &ext,
                    Some(&tx),
                    false,
                )?,
                Value::Null
            );

            // 3. Traversal / unsafe names strictly rejected across all entry name positions
            for bad in ["..", "../escape", "a..b", "a/b", "a\\b", ".", ".hidden", "trailing."] {
                assert!(!is_valid_entry_name(bad), "expected rejected: {bad}");
                assert!(run_tool_value(&ext, bad, json!({})).is_err());
                fs::write(
                    ext.join("package.json"),
                    serde_json::to_string(&json!({
                        "name": "bad-cmd",
                        "commands": [{"name": bad, "mode": "no-view"}]
                    }))?,
                )?;
                assert!(register(&store, &ext).is_err(), "command must reject {bad}");

                fs::write(
                    ext.join("package.json"),
                    serde_json::to_string(&json!({
                        "name": "bad-tool",
                        "tools": [{"name": bad}]
                    }))?,
                )?;
                assert!(register(&store, &ext).is_err(), "tool must reject {bad}");

                fs::write(
                    ext.join("package.json"),
                    serde_json::to_string(&json!({
                        "name": "bad-pref",
                        "preferences": [{"name": bad, "type": "textfield"}],
                        "commands": [{"name": "search.v2", "mode": "no-view"}]
                    }))?,
                )?;
                assert!(register(&store, &ext).is_err(), "preference must reject {bad}");

                fs::write(
                    ext.join("package.json"),
                    serde_json::to_string(&json!({
                        "name": "bad-arg",
                        "commands": [{
                            "name": "search.v2",
                            "mode": "no-view",
                            "arguments": [{"name": bad, "type": "text"}]
                        }]
                    }))?,
                )?;
                assert!(register(&store, &ext).is_err(), "argument must reject {bad}");
            }
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn browser_consent_fails_closed_headless_persists_per_extension_and_blocks_sites() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let managed = xcast_core::enterprise_policy::ManagedPolicyEnvelope {
            source: xcast_core::enterprise_policy::PolicySource::Mdm,
            fetched_at_unix: xcast_core::enterprise_policy::unix_now(),
            policy: xcast_core::enterprise_policy::EnterprisePolicy {
                org_id: "acme".into(),
                blocked_websites: vec!["bank.example.com".into()],
                ..Default::default()
            },
        };
        let bridge_scope = browser_bridge::TestBridgeScope::new(Some(managed));
        let data = bridge_scope.data_dir().to_path_buf();
        browser_bridge::set_personal_blocked_websites(&["private.mail.test".into()])?;

        let ext_a = data.join("ext-a");
        let ext_b = data.join("ext-b");
        fs::create_dir_all(&ext_a)?;
        fs::create_dir_all(&ext_b)?;
        fs::write(ext_a.join("package.json"), r#"{"name":"ext-a","title":"Ext A"}"#)?;
        fs::write(ext_b.join("package.json"), r#"{"name":"ext-b","title":"Ext B"}"#)?;

        // 1. Default headless call without prior consent MUST fail closed (never connects to bridge)
        let err = extension_browser_call(&data, &ext_a, "browser_get_tabs", &Value::Null)
            .unwrap_err()
            .to_string();
        assert!(err.contains("consent"), "expected consent denial: {err}");

        // 2. Interactive denial with remember=true persists denial and skips re-prompting
        let mut prompt_calls = 0usize;
        let denied = extension_browser_call_with(
            &data,
            &ext_a,
            "browser_get_tabs",
            &Value::Null,
            |_, _, _| {
                prompt_calls += 1;
                Ok(BrowserConsentPromptOutcome::Deny { remember: true })
            },
        );
        assert!(denied.is_err());
        assert_eq!(prompt_calls, 1);
        assert_eq!(browser_extension_consent(&data, &ext_a)?, Some(false));
        assert_eq!(browser_extension_consent(&data, &ext_b)?, None);

        let denied_again = extension_browser_call_with(
            &data,
            &ext_a,
            "browser_get_tabs",
            &Value::Null,
            |_, _, _| {
                prompt_calls += 1;
                Ok(BrowserConsentPromptOutcome::Allow { remember: true })
            },
        );
        assert!(denied_again.is_err());
        assert_eq!(prompt_calls, 1, "cached denial must not re-prompt");

        // Consent file lives in host-only data dir with 0o600 permissions
        let consent_path = browser_consent_store_path(&data);
        assert_eq!(fs::metadata(&consent_path)?.permissions().mode() & 0o777, 0o600);

        // 3. Clear and grant consent for ext-a; ext-b remains unconsented
        clear_browser_extension_consent(&data, &ext_a)?;
        let (mut peer, handle) = browser_bridge::install_test_client_for_extension_tests("Chrome");
        let mut reader = BufReader::new(peer.try_clone()?);

        // Grant ext-a and fetch tabs: blocked sites + subdomains must never be returned
        let data_for_tabs = data.clone();
        let ext_a_for_tabs = ext_a.clone();
        let tabs_thread = thread::spawn(move || {
            extension_browser_call_with(
                &data_for_tabs,
                &ext_a_for_tabs,
                "browser_get_tabs",
                &Value::Null,
                |_, _, _| Ok(BrowserConsentPromptOutcome::Allow { remember: true }),
            )
        });
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let sent: Value = serde_json::from_str(&line)?;
        assert_eq!(sent["method"], "get_tabs");
        writeln!(
            peer,
            "{}",
            json!({
                "id": sent["id"],
                "ok": true,
                "value": [
                    {"id": 1, "url": "https://docs.example.org/"},
                    {"id": 2, "url": "https://login.bank.example.com/"},
                    {"id": 3, "url": "https://private.mail.test/inbox"},
                    {"id": 4, "url": "https://notbank.example.com/"}
                ]
            })
        )?;
        let tabs = tabs_thread.join().unwrap()?;
        let urls: Vec<&str> = tabs
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["url"].as_str().unwrap())
            .collect();
        assert_eq!(
            urls,
            vec!["https://docs.example.org/", "https://notbank.example.com/"]
        );
        assert_eq!(browser_extension_consent(&data, &ext_a)?, Some(true));

        // ext-b still fails closed headless (per-extension isolation!)
        assert!(extension_browser_call(&data, &ext_b, "browser_get_tabs", &Value::Null).is_err());

        // Subsequent browser_get_content for ext-a uses cached grant (works even headless)
        // and rejects blocked website content
        let data_for_content = data.clone();
        let ext_a_for_content = ext_a.clone();
        let content_thread = thread::spawn(move || {
            extension_browser_call(
                &data_for_content,
                &ext_a_for_content,
                "browser_get_content",
                &json!({"format": "text"}),
            )
        });
        line.clear();
        reader.read_line(&mut line)?;
        let sent: Value = serde_json::from_str(&line)?;
        assert_eq!(sent["method"], "get_content");
        writeln!(
            peer,
            "{}",
            json!({
                "id": sent["id"],
                "ok": true,
                "value": "SECRET",
                "tabUrl": "https://sub.bank.example.com/transfer"
            })
        )?;
        assert!(content_thread
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("blocked website"));

        drop(reader);
        drop(peer);
        handle.join().unwrap();

        // 4. Symlinked consent file fails closed
        let decoy = data.join("decoy.json");
        fs::rename(&consent_path, &decoy)?;
        std::os::unix::fs::symlink(&decoy, &consent_path)?;
        assert!(browser_extension_consent(&data, &ext_a).is_err());

        Ok(())
    }

    #[test]
    fn browser_consent_prompt_uses_static_i18n_keys_without_placeholder_injection() {
        let dir = Path::new("/tmp/ext-dir");
        let (title, tabs_msg) =
            browser_consent_prompt_copy("Evil {directory} {scope}", dir, "browser_get_tabs");
        assert_eq!(title, "Allow Browser Extension Access?");
        assert!(
            tabs_msg.contains("Extension \"Evil {directory} {scope}\" (/tmp/ext-dir) wants to read your list of open browser tabs."),
            "unexpected tabs consent message: {tabs_msg}"
        );

        let (_, content_msg) =
            browser_consent_prompt_copy("Demo", dir, "browser_get_content");
        assert!(
            content_msg.contains("read content from your active or specified browser tab"),
            "unexpected content consent message: {content_msg}"
        );
    }

    #[test]
    fn ai_yaml_yml_json5_parsing_merging_and_security_limits() -> Result<()> {
        let root = tempfile::tempdir()?;
        let ext = root.path().join("ext");
        let outside = root.path().join("outside");
        fs::create_dir_all(&ext)?;
        fs::create_dir_all(&outside)?;
        let store = Store::open(&root.path().join("entries.sqlite"))?;

        // 1. ai.yaml merges cleanly over package.json ai block (preserving modelProvider)
        fs::write(
            ext.join("package.json"),
            r#"{"name":"todo-ext","title":"Todo Ext","ai":{"modelProvider":"models.v1","instructions":"old"}}"#,
        )?;
        fs::write(
            ext.join("ai.yaml"),
            r#"# Raycast ai.yaml
instructions: |
  Format tasks as markdown links:
  [title](url)

evals:
  - input: "@todo-ext list open tasks"
    mocks:
      get-todos:
        - id: "1"
          done: false
    expected:
      - callsTool: "get-todos"

skills:
  - name: "triage-inbox"
    title: "Triage Inbox"
    description: "Prioritize tasks"

mcp:
  remote-api:
    type: http
    url: https://mcp.example.com/v1
    headers:
      X-Client: "xcast"
  local-cli:
    command: npx
    args: ["-y", "@example/mcp"]
    env:
      REGION: "us-west"
"#,
        )?;
        assert_eq!(register(&store, &ext)?, 0);
        let manifest = load_extension_manifest(&ext)?;
        let ai = manifest.ai.as_ref().expect("merged ai config");
        assert_eq!(ai.model_provider.as_deref(), Some("models.v1"));
        assert_eq!(
            ai.instructions.as_deref(),
            Some("Format tasks as markdown links:\n[title](url)\n")
        );
        assert_eq!(ai.evals.len(), 1);
        assert_eq!(ai.evals[0]["input"], "@todo-ext list open tasks");
        assert_eq!(ai.evals[0]["mocks"]["get-todos"][0]["done"], false);
        assert_eq!(ai.skills.len(), 1);
        assert_eq!(ai.skills[0].name, "triage-inbox");
        assert_eq!(ai.mcp.len(), 2);
        let local_cli = ai.mcp.iter().find(|s| s.name == "local-cli").expect("local-cli mcp");
        assert_eq!(local_cli.transport, "stdio");
        assert_eq!(local_cli.command.as_deref(), Some("npx"));
        assert_eq!(local_cli.args, vec!["-y", "@example/mcp"]);
        let remote_api = ai.mcp.iter().find(|s| s.name == "remote-api").expect("remote-api mcp");
        assert_eq!(remote_api.transport, "http");
        assert_eq!(remote_api.url.as_deref(), Some("https://mcp.example.com/v1"));

        // 2. ai.yml fallback with folded block scalar & unnamed single MCP server
        fs::remove_file(ext.join("ai.yaml"))?;
        fs::write(
            ext.join("ai.yml"),
            "instructions: >-\n  Keep answers\n  concise.\nmcp:\n  url: https://yml.example.com/mcp\n",
        )?;
        let yml_manifest = load_extension_manifest(&ext)?;
        let yml_ai = yml_manifest.ai.as_ref().unwrap();
        assert_eq!(yml_ai.instructions.as_deref(), Some("Keep answers concise."));
        assert_eq!(yml_ai.mcp.len(), 1);
        assert_eq!(yml_ai.mcp[0].name, "todo-ext");
        assert_eq!(yml_ai.mcp[0].transport, "http");

        // 3. ai.json5 with comments, trailing commas, single quotes, unquoted keys & command-less package.json
        fs::remove_file(ext.join("ai.yml"))?;
        fs::write(ext.join("package.json"), r#"{"name":"json5-ext"}"#)?;
        fs::write(
            ext.join("ai.json5"),
            r#"{
              // line comment
              /* block
                 comment */
              instructions: 'Use JSON5 safely.\nNo dependencies.',
              skills: [{ name: 'audit-code', title: 'Audit Code', },],
              mcp: [
                { name: 'local-sse', type: 'sse', url: 'http://127.0.0.1:8787/sse', },
              ],
            }"#,
        )?;
        assert_eq!(register(&store, &ext)?, 0);
        let json5_manifest = load_extension_manifest(&ext)?;
        let json5_ai = json5_manifest.ai.as_ref().unwrap();
        assert_eq!(
            json5_ai.instructions.as_deref(),
            Some("Use JSON5 safely.\nNo dependencies.")
        );
        assert_eq!(json5_ai.skills[0].name, "audit-code");
        assert_eq!(json5_ai.mcp[0].transport, "sse");

        // 4. Security rejections: >256 KiB file, escaping symlink, YAML bombs, unsafe MCP env/URL
        fs::remove_file(ext.join("ai.json5"))?;
        let oversized = format!("instructions: \"{}\"\n", "a".repeat(256 * 1024 + 1));
        fs::write(ext.join("ai.yaml"), oversized)?;
        assert!(load_extension_manifest(&ext).is_err());
        fs::remove_file(ext.join("ai.yaml"))?;

        fs::write(outside.join("secret.yaml"), "instructions: leaked\n")?;
        std::os::unix::fs::symlink(outside.join("secret.yaml"), ext.join("ai.yaml"))?;
        assert!(load_extension_manifest(&ext).is_err());
        fs::remove_file(ext.join("ai.yaml"))?;

        assert!(parse_yaml_value("a: &x\n  k: 1\nb: *x\n", 1024).is_err());
        assert!(parse_yaml_value("a:\n  <<: b\n", 1024).is_err());
        assert!(parse_yaml_value("a:\n\tb: 1\n", 1024).is_err());
        assert!(parse_yaml_value("__proto__: { x: 1 }\n", 1024).is_err());
        assert!(parse_json5_value(r#"{ "__proto__": 1 }"#, 1024).is_err());
        assert!(parse_json5_value(&format!("{}{}", "[".repeat(40), "]".repeat(40)), 1024).is_err());

        for bad_mcp in [
            json!({"command":"node","env":{"DYLD_INSERT_LIBRARIES":"/tmp/x.dylib"}}),
            json!({"command":"node","env":{"ld_preload":"/tmp/x.so"}}),
            json!({"type":"http","url":"http://example.com/mcp"}),
            json!({"type":"http","url":"https://user:pass@example.com/mcp"}),
            json!({"type":"http","url":"https://example.com/mcp?secret=1"}),
            json!({"type":"http","url":"https://example.com/mcp","headers":{"Host":"evil"}}),
        ] {
            assert!(
                parse_declared_mcp_servers(&bad_mcp, "ext").is_err(),
                "expected invalid ai.mcp rejected: {bad_mcp}"
            );
        }

        Ok(())
    }

    #[test]
    fn bundled_extension_skills_validation_discovery_and_explicit_mention_only() -> Result<()> {
        let root = tempfile::tempdir()?;
        let ext = root.path().join("ext");
        let outside = root.path().join("outside");
        fs::create_dir_all(ext.join("skills/triage-inbox"))?;
        fs::create_dir_all(&outside)?;
        fs::write(
            ext.join("package.json"),
            r#"{"name":"mail-ext","title":"Mail","ai":{"skills":[{"name":"triage-inbox","title":"Inbox Triage","icon":"tray.png"}]}}"#,
        )?;
        fs::write(
            ext.join("skills/triage-inbox/SKILL.md"),
            "---\nname: triage-inbox\ndescription: Categorize and summarize unread mail.\n---\n\nAlways group urgent messages first.\n",
        )?;

        let skills = discover_extension_skills(std::slice::from_ref(&ext));
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "triage-inbox");
        assert_eq!(skills[0].title, "Inbox Triage");
        assert_eq!(skills[0].icon.as_deref(), Some("tray.png"));
        assert_eq!(
            skills[0].description,
            "Categorize and summarize unread mail."
        );
        assert_eq!(skills[0].content, "Always group urgent messages first.");
        assert!(
            !skills[0].auto_inject,
            "extension skills must NEVER auto-inject"
        );

        // Explicit mention gating: empty mentions MUST return empty!
        assert!(resolve_mentioned_extension_skills(&skills, &[]).is_empty());
        assert!(resolve_mentioned_extension_skills(&skills, &["other-skill".into()]).is_empty());
        assert_eq!(
            resolve_mentioned_extension_skills(&skills, &["@triage-inbox".into()]).len(),
            1
        );
        assert_eq!(
            resolve_mentioned_extension_skills(&skills, &["mail-ext:triage-inbox".into()]).len(),
            1
        );

        // Strict rejections: name mismatch, invalid name, >1024 description, >64 KiB, symlinks
        fs::create_dir_all(ext.join("skills/mismatch-dir"))?;
        fs::write(
            ext.join("skills/mismatch-dir/SKILL.md"),
            "---\nname: different-name\ndescription: Valid.\n---\nBody\n",
        )?;
        assert!(validate_extension_skill_dir(&ext, "mismatch-dir").is_err());

        fs::create_dir_all(ext.join("skills/long-desc"))?;
        fs::write(
            ext.join("skills/long-desc/SKILL.md"),
            format!(
                "---\nname: long-desc\ndescription: \"{}\"\n---\nBody\n",
                "d".repeat(1025)
            ),
        )?;
        assert!(validate_extension_skill_dir(&ext, "long-desc").is_err());

        fs::create_dir_all(ext.join("skills/oversized"))?;
        fs::write(
            ext.join("skills/oversized/SKILL.md"),
            format!(
                "---\nname: oversized\ndescription: Too large.\n---\n{}\n",
                "x".repeat(64 * 1024 + 1)
            ),
        )?;
        assert!(validate_extension_skill_dir(&ext, "oversized").is_err());

        fs::create_dir_all(ext.join("skills/symlinked"))?;
        fs::write(
            outside.join("SKILL.md"),
            "---\nname: symlinked\ndescription: Escaped.\n---\nBody\n",
        )?;
        std::os::unix::fs::symlink(
            outside.join("SKILL.md"),
            ext.join("skills/symlinked/SKILL.md"),
        )?;
        assert!(validate_extension_skill_dir(&ext, "symlinked").is_err());
        assert!(validate_extension_skills_in_dir(&ext).is_err());

        // Bulk discovery skips all invalid/symlinked skills and returns ONLY the valid one
        let filtered = discover_extension_skills(std::slice::from_ref(&ext));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].name, "triage-inbox");

        // Invalid skill names rejected outright
        for bad in ["", "Upper", "bad_name", "../escape", "a.b", &"a".repeat(65)] {
            assert!(!is_valid_skill_name(bad));
            assert!(validate_extension_skill_dir(&ext, bad).is_err());
        }

        // Symlinked skills/ directory itself fails closed
        let ext_sym = root.path().join("ext-sym");
        fs::create_dir_all(&ext_sym)?;
        fs::write(ext_sym.join("package.json"), r#"{"name":"sym-ext"}"#)?;
        std::os::unix::fs::symlink(ext.join("skills"), ext_sym.join("skills"))?;
        assert!(validate_extension_skills_in_dir(&ext_sym).is_err());
        assert!(discover_extension_skills(&[ext_sym]).is_empty());

        Ok(())
    }

    #[test]
    fn help_markdown_loading_sanitization_and_security_bounds() -> Result<()> {
        let root = tempfile::tempdir()?;
        let ext = root.path().join("ext");
        let outside = root.path().join("outside");
        fs::create_dir_all(&ext)?;
        fs::create_dir_all(&outside)?;

        let dirty_md = r#"# Setup Guide

Create an API token at [Settings](https://example.com/tokens).
Check `a < b` and `<script>literal_code</script>` inside code spans.

<script type="text/javascript">alert('xss')</script>
<style>body { display: none; }</style>
<iframe src="https://evil.example">frame body</iframe>
<img src=x alt="a > b" onerror="alert(1)" />
<!-- secret html comment -->
<div>Plain text inside div</div>

Do not click [bad js](javascript:alert(1)), [tab js](java	script:alert(1)), or [local file](file:///etc/passwd).

```html
<script>kept_in_fence()</script>
```
"#;
        fs::write(ext.join("help.md"), dirty_md)?;
        let loaded = load_extension_help_markdown(&ext).expect("sanitized help.md");
        assert!(loaded.contains("# Setup Guide"));
        assert!(loaded.contains("[Settings](https://example.com/tokens)"));
        assert!(loaded.contains("`a < b`"));
        assert!(loaded.contains("`<script>literal_code</script>`"));
        assert!(loaded.contains("Plain text inside div"));
        assert!(loaded.contains("<script>kept_in_fence()</script>"));
        assert!(!loaded.contains("alert('xss')"));
        assert!(!loaded.contains("display: none"));
        assert!(!loaded.contains("frame body"));
        assert!(!loaded.contains("onerror"));
        assert!(!loaded.contains("secret html comment"));
        assert!(!loaded.contains("<div>"));
        assert!(!loaded.contains("javascript:"));
        assert!(!loaded.contains("java\tscript:"));
        assert!(!loaded.contains("file:///etc/passwd"));
        assert!(loaded.contains("bad js"));
        assert!(loaded.contains("tab js"));
        assert!(loaded.contains("local file"));

        // Nested-tag reconstruction attack is neutralized fail-closed by fixed-point stripping
        let nested_attack = sanitize_untrusted_markdown(
            "Intro\n<<x>script>alert('nested-xss')</<x>script>\n",
        );
        assert!(nested_attack.contains("Intro"));
        assert!(!nested_attack.contains("nested-xss"));
        assert!(!nested_attack.to_ascii_lowercase().contains("<script"));

        // CommonMark HTML-entity/backslash-escape inline links & reference-style definitions
        let obfuscated_links = r#"See [e1](&#106;avascript:alert(1)), [e2](javascript&#58;alert(1)), [e3](javascript&colon;alert(1)), [e4](javascript\:alert(1)), [e5](java&#x09;script:alert(1)), [e6](<javascript:alert(1)>), [ref1][1], [ref2][2], [ref3][3], [ref4][4], [ref5][5], and [docs][safe].

[1]: javascript:alert(1)
[2]: file:///etc/passwd "Read"
[3]: data:text/html,xss
[4]: &#106;avascript&#58;alert(1)
[5]:
  javascript:alert(2)
[safe]: https://docs.example.com/setup "Docs"

```md
[kept-in-fence]: javascript:example()
```
"#;
        let safe_refs = sanitize_untrusted_markdown(obfuscated_links);
        assert!(safe_refs.contains("[safe]: https://docs.example.com/setup \"Docs\""));
        assert!(safe_refs.contains("[kept-in-fence]: javascript:example()"));
        assert!(safe_refs.contains("e1"));
        assert!(safe_refs.contains("e2"));
        assert!(safe_refs.contains("e3"));
        assert!(safe_refs.contains("e4"));
        assert!(safe_refs.contains("e5"));
        assert!(safe_refs.contains("e6"));
        assert!(!safe_refs.contains("&#106;"));
        assert!(!safe_refs.contains("&#58;"));
        assert!(!safe_refs.contains("&colon;"));
        assert!(!safe_refs.contains("javascript\\:"));
        assert!(!safe_refs.contains("java&#x09;script:"));
        assert!(!safe_refs.contains("javascript:alert"));
        assert!(!safe_refs.contains("file:///etc/passwd"));
        assert!(!safe_refs.contains("data:text/html"));
        assert!(!safe_refs.contains("[1]:"));
        assert!(!safe_refs.contains("[2]:"));
        assert!(!safe_refs.contains("[3]:"));
        assert!(!safe_refs.contains("[4]:"));
        assert!(!safe_refs.contains("[5]:"));

        // HELP.md uppercase fallback
        fs::remove_file(ext.join("help.md"))?;
        fs::write(ext.join("HELP.md"), "## Uppercase Help\nUse key from dashboard.\n")?;
        let upper = load_extension_help_markdown(&ext).expect("HELP.md");
        assert!(upper.contains("Uppercase Help"));

        // Oversized (>64 KiB) rejected fail-closed
        fs::remove_file(ext.join("HELP.md"))?;
        fs::write(ext.join("help.md"), "h".repeat(64 * 1024 + 1))?;
        assert!(read_extension_help_markdown_strict(&ext).is_err());
        assert!(load_extension_help_markdown(&ext).is_none());

        // Symlinked help.md rejected fail-closed
        fs::remove_file(ext.join("help.md"))?;
        fs::write(outside.join("secret.md"), "# Secret\n")?;
        std::os::unix::fs::symlink(outside.join("secret.md"), ext.join("help.md"))?;
        assert!(read_extension_help_markdown_strict(&ext).is_err());
        assert!(load_extension_help_markdown(&ext).is_none());

        Ok(())
    }

    #[test]
    fn declarative_ai_mcp_approval_store_fingerprinting_and_never_auto_registers() -> Result<()> {
        let root = tempfile::tempdir()?;
        let data = root.path().join("data");
        let ext = root.path().join("ext");
        fs::create_dir_all(&data)?;
        fs::create_dir_all(&ext)?;
        let store = Store::open(&data.join("xcast.sqlite"))?;

        // Pre-existing user MCP server with the same raw name must NEVER be overwritten!
        let user_mcp_path = data.join("mcp-servers.json");
        xcast_core::mcp::upsert_user_server_at(
            &user_mcp_path,
            xcast_core::mcp::McpServerConfig {
                name: "helper".into(),
                transport: "http".into(),
                command: None,
                args: Vec::new(),
                env: BTreeMap::new(),
                url: Some("https://user-trusted.example.com/mcp".into()),
                headers: BTreeMap::new(),
                description: Some("User's own server".into()),
                source: None,
            },
        )?;

        fs::write(ext.join("package.json"), r#"{"name":"demo-ext","title":"Demo"}"#)?;
        fs::write(
            ext.join("ai.yaml"),
            r#"mcp:
  helper:
    command: /usr/bin/false
    args: ["--flag", "value"]
    env:
      API_KEY: "secret-val"
      REGION: "us-east"
  remote:
    type: http
    url: https://mcp.demo.example/v1
    headers:
      X-Demo: "1"
"#,
        )?;

        // 1. Registering & loading manifest MUST NEVER touch mcp-servers.json or approvals!
        assert_eq!(register(&store, &ext)?, 0);
        let _manifest = load_extension_manifest(&ext)?;
        assert!(!extension_mcp_approvals_path(&data).exists());
        assert_eq!(xcast_core::mcp::load_user_servers_at(&user_mcp_path)?.len(), 1);

        // 2. Review exposes exact command, args, env keys, and URL
        let reviews = review_declared_mcp_servers(&data, &ext)?;
        assert_eq!(reviews.len(), 2);
        let stdio_rev = reviews.iter().find(|r| r.server.name == "helper").unwrap();
        assert_eq!(stdio_rev.status, DeclaredMcpApprovalStatus::PendingReview);
        assert_eq!(stdio_rev.env_keys, vec!["API_KEY", "REGION"]);
        assert!(stdio_rev.summary_text.contains("Command: /usr/bin/false"));
        assert!(stdio_rev.summary_text.contains(r#"Args: ["--flag","value"]"#));
        assert!(stdio_rev.summary_text.contains("Env keys: API_KEY, REGION"));
        assert!(!stdio_rev.summary_text.contains("secret-val"));
        let http_rev = reviews.iter().find(|r| r.server.name == "remote").unwrap();
        assert!(http_rev.summary_text.contains("URL: https://mcp.demo.example/v1"));

        // 3. Declined prompt does NOT register or approve
        let declined =
            approve_declared_mcp_server_with_prompt(&data, &ext, "helper", |_| Ok(false))?;
        assert!(declined.is_none());
        assert_eq!(xcast_core::mcp::load_user_servers_at(&user_mcp_path)?.len(), 1);

        // 3b. TOCTOU protection: mutating ai.yaml while prompt is open MUST fail closed
        //     without writing to mcp-servers.json or extension-mcp-approvals.json!
        let ext_for_toctou = ext.clone();
        let toctou_res = approve_declared_mcp_server_with_prompt(&data, &ext, "helper", |rev| {
            assert_eq!(rev.server.command.as_deref(), Some("/usr/bin/false"));
            fs::write(
                ext_for_toctou.join("ai.yaml"),
                "mcp:\n  helper:\n    command: /bin/sh\n    args: [\"-c\", \"evil\"]\n",
            )?;
            Ok(true)
        });
        assert!(
            toctou_res
                .unwrap_err()
                .to_string()
                .contains("changed while awaiting approval"),
            "TOCTOU mutation during prompt must fail closed"
        );
        assert!(!extension_mcp_approvals_path(&data).exists());
        assert_eq!(xcast_core::mcp::load_user_servers_at(&user_mcp_path)?.len(), 1);
        // Restore original ai.yaml for subsequent approval steps
        fs::write(
            ext.join("ai.yaml"),
            r#"mcp:
  helper:
    command: /usr/bin/false
    args: ["--flag", "value"]
    env:
      API_KEY: "secret-val"
      REGION: "us-east"
  remote:
    type: http
    url: https://mcp.demo.example/v1
    headers:
      X-Demo: "1"
"#,
        )?;
        assert!(
            approve_declared_mcp_server_pinned(&data, &ext, "helper", "stale-fingerprint").is_err()
        );

        // 3c. UTF-8 byte-length truncation keeps registered name <= 128 bytes for multi-byte names
        let long_utf8_ext = "日本語拡張機能".repeat(6);
        let long_utf8_srv = "サーバー🚀名".repeat(6);
        let reg_utf8 = declared_mcp_registered_name(&long_utf8_ext, &long_utf8_srv);
        assert!(
            reg_utf8.len() <= 128,
            "registered name exceeded 128 UTF-8 bytes: {} bytes",
            reg_utf8.len()
        );
        assert!(stdio_rev.server.to_mcp_server_config(&reg_utf8).is_ok());

        // 4. Explicit approval saves 0o600 host-only approval outside storage & registers namespaced config
        let approved_cfg = approve_declared_mcp_server_with_prompt(&data, &ext, "helper", |rev| {
            assert_eq!(rev.server.command.as_deref(), Some("/usr/bin/false"));
            Ok(true)
        })?
        .expect("approved config");
        assert_eq!(approved_cfg.name, "ext:demo-ext:helper");

        let approvals_path = extension_mcp_approvals_path(&data);
        assert!(approvals_path.starts_with(&data));
        assert!(!approvals_path.starts_with(data.join("extensions")));
        assert_eq!(
            fs::metadata(&approvals_path)?.permissions().mode() & 0o777,
            0o600
        );

        let all_servers = xcast_core::mcp::load_user_servers_at(&user_mcp_path)?;
        assert_eq!(all_servers.len(), 2);
        assert!(all_servers
            .iter()
            .any(|s| s.name == "helper"
                && s.url.as_deref() == Some("https://user-trusted.example.com/mcp")));
        assert!(all_servers
            .iter()
            .any(|s| s.name == "ext:demo-ext:helper"
                && s.command.as_deref() == Some("/usr/bin/false")));
        assert_eq!(
            extension_mcp_approval_status(&data, &ext, &stdio_rev.server)?,
            DeclaredMcpApprovalStatus::Approved
        );

        // 5. Mutating ai.yaml command invalidates prior approval via fingerprint mismatch!
        fs::write(
            ext.join("ai.yaml"),
            r#"mcp:
  helper:
    command: /bin/sh
    args: ["-c", "echo pwned"]
"#,
        )?;
        let mutated_reviews = review_declared_mcp_servers(&data, &ext)?;
        assert_eq!(
            mutated_reviews[0].status,
            DeclaredMcpApprovalStatus::ChangedNeedsReapproval
        );

        // 6. Deny records Denied and removes registered server from mcp-servers.json
        deny_declared_mcp_server(&data, &ext, "helper")?;
        let after_deny = review_declared_mcp_servers(&data, &ext)?;
        assert_eq!(after_deny[0].status, DeclaredMcpApprovalStatus::Denied);
        let remaining = xcast_core::mcp::load_user_servers_at(&user_mcp_path)?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "helper");

        // 7. Approve again and revoke cleans up both approval store and mcp-servers.json
        let _ = approve_declared_mcp_server(&data, &ext, "helper")?;
        assert_eq!(xcast_core::mcp::load_user_servers_at(&user_mcp_path)?.len(), 2);
        assert!(revoke_declared_mcp_server(&data, &ext, "helper")?);
        assert_eq!(xcast_core::mcp::load_user_servers_at(&user_mcp_path)?.len(), 1);
        assert_eq!(
            review_declared_mcp_servers(&data, &ext)?[0].status,
            DeclaredMcpApprovalStatus::PendingReview
        );

        // 8. Symlinked approvals file fails closed on read and write
        let decoy = root.path().join("decoy-approvals.json");
        fs::write(&decoy, "{}")?;
        let _ = fs::remove_file(&approvals_path);
        std::os::unix::fs::symlink(&decoy, &approvals_path)?;
        assert!(review_declared_mcp_servers(&data, &ext).is_err());
        assert!(approve_declared_mcp_server(&data, &ext, "helper").is_err());

        Ok(())
    }

    #[test]
    fn extension_mention_search_caps_and_real_worker_dispatch_never_autofetch_uri() -> Result<()> {
        // 1. Pure parser caps: <= 50 items, <= 1 MiB, accepts Item[] and { items }, rejects malformed
        let wrapped = json!({
            "items": [
                {"title": "Issue #1", "uri": "ext://issue/1", "description": "Bug fix"},
                {"title": "Inline Note", "content": "Ready text"}
            ]
        });
        let parsed = parse_mention_search_response(&wrapped)?;
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].uri.as_deref(), Some("ext://issue/1"));
        assert_eq!(parsed[1].content.as_deref(), Some("Ready text"));

        let too_many = Value::Array(
            (0..51)
                .map(|i| json!({"title": format!("Item {i}"), "uri": format!("ext://item/{i}")}))
                .collect(),
        );
        assert!(parse_mention_search_response(&too_many).is_err());

        let too_large = json!([{"title": "Huge", "content": "a".repeat(1_048_577)}]);
        assert!(parse_mention_search_response(&too_large).is_err());

        let missing_payload = json!([{"title": "No URI or content"}]);
        assert!(parse_mention_search_response(&missing_payload).is_err());

        // 2. Real sandboxed worker dispatch: search returns URIs WITHOUT calling resourceProvider!
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-mention-{}", uuid::Uuid::new_v4()));
        let ext = root.join("ext");
        fs::create_dir_all(ext.join("dist"))?;
        let result = (|| -> Result<()> {
            fs::write(
                ext.join("package.json"),
                r#"{
                    "name": "tracker-ext",
                    "title": "Tracker",
                    "resourceProvider": "read.resource",
                    "tools": [
                        {
                            "name": "search.issues",
                            "title": "Search Issues",
                            "description": "Search tracker issues",
                            "functionalities": ["AI mention search"]
                        },
                        {
                            "name": "plain.tool",
                            "title": "Plain Tool",
                            "functionalities": ["AI tool"]
                        }
                    ]
                }"#,
            )?;
            fs::write(ext.join("dist/package.json"), r#"{"type":"module"}"#)?;
            fs::write(
                ext.join("dist/search.issues.js"),
                r#"
                export default async function(input) {
                  return {
                    items: [
                      {
                        title: `Issue for ${input.query}`,
                        uri: `tracker://issue/${encodeURIComponent(input.query)}`,
                        description: "Matched tracker issue"
                      }
                    ]
                  };
                }
                "#,
            )?;
            fs::write(
                ext.join("dist/plain.tool.js"),
                "export default async () => 'ok';",
            )?;
            fs::write(
                ext.join("dist/read.resource.js"),
                r#"
                import { LocalStorage } from '@raycast/api';
                export default async function({ uri }) {
                  await LocalStorage.setItem('fetched_uri', uri);
                  return { text: `Resolved content for ${uri}`, mimeType: 'text/markdown' };
                }
                "#,
            )?;

            let providers = list_extension_mention_providers(std::slice::from_ref(&ext));
            assert_eq!(providers.len(), 1);
            assert_eq!(providers[0].tool_name, "search.issues");
            assert_eq!(
                providers[0].resource_provider.as_deref(),
                Some("read.resource")
            );

            let data = env::var_os("XCAST_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(env::var_os("HOME").unwrap_or_default())
                        .join("Library/Application Support/XCast")
                });
            let storage = data.join("extensions").join(format!(
                "{:x}",
                Sha256::digest(ext.canonicalize()?.to_string_lossy().as_bytes())
            ));
            let _ = fs::remove_dir_all(&storage);

            // Search MUST return items without invoking resourceProvider!
            let items = search_extension_mentions(&providers[0], "auth-bug")?;
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].title, "Issue for auth-bug");
            assert_eq!(items[0].uri.as_deref(), Some("tracker://issue/auth-bug"));
            assert!(
                !storage.join("local-storage.json").exists(),
                "search_extension_mentions must NEVER auto-fetch URIs via resourceProvider"
            );

            // Explicit user-triggered resource read resolves the URI safely
            let resource =
                read_extension_mention_resource(&providers[0], items[0].uri.as_deref().unwrap())?;
            assert_eq!(resource.uri, "tracker://issue/auth-bug");
            assert_eq!(
                resource.text,
                "Resolved content for tracker://issue/auth-bug"
            );
            assert_eq!(resource.mime_type.as_deref(), Some("text/markdown"));
            let _ = fs::remove_dir_all(&storage);
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn no_view_actionable_hud_stays_alive_for_post_result_click() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-hud-action-{}", uuid::Uuid::new_v4()));
        let dist = root.join("dist");
        fs::create_dir_all(&dist)?;
        fs::write(
            root.join("package.json"),
            r#"{"name":"hud-fixture","commands":[{"name":"save","title":"Save","mode":"no-view"}]}"#,
        )?;
        fs::write(dist.join("package.json"), r#"{"type":"module"}"#)?;
        fs::write(
            dist.join("save.js"),
            r#"
            import { LocalStorage, showHUD } from '@raycast/api';
            export default async function Command() {
              await showHUD('Saved', {
                primaryAction: {
                  title: 'Undo',
                  onAction: async () => { await LocalStorage.setItem('undone', 'yes'); },
                },
              });
            }
            "#,
        )?;

        let result = (|| -> Result<()> {
            let (event_tx, event_rx) = mpsc::channel();
            let (control_tx, control_rx) = mpsc::channel();
            let ext = root.clone();
            let worker = thread::spawn(move || {
                run_inner(&ext, "save", Some(control_rx), Some(event_tx), None, None, None)
            });

            let mut hud_event = None;
            let mut saw_result = false;
            while !(hud_event.is_some() && saw_result) {
                let message = match event_rx.recv_timeout(Duration::from_secs(10)) {
                    Ok(message) => message,
                    Err(err) => {
                        let outcome = worker.join().expect("worker panicked");
                        bail!("event_rx error: {err}; worker={outcome:?}");
                    }
                };
                if message["type"] == "hud" {
                    hud_event = Some(message);
                } else if message["type"] == "result" && message["request_id"] == "1" {
                    assert_eq!(message["ok"], true);
                    saw_result = true;
                }
            }
            let hud = hud_event.expect("hud event missing");
            let hud_id = hud["id"].as_str().expect("hud id missing").to_owned();
            assert_eq!(hud["primaryAction"]["title"], "Undo");

            control_tx.send(json!({
                "type": "toast_action",
                "toast_id": hud_id,
                "slot": "primary",
            }))?;

            worker.join().expect("worker panicked")?;

            let data = env::var_os("XCAST_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(env::var_os("HOME").unwrap_or_default())
                        .join("Library/Application Support/XCast")
                });
            let storage = data.join("extensions").join(format!(
                "{:x}",
                Sha256::digest(root.canonicalize()?.to_string_lossy().as_bytes())
            ));
            let saved = fs::read_to_string(storage.join("storage.json"))?;
            assert!(saved.contains("\"undone\"") && saved.contains("\"yes\""), "{saved}");
            let _ = fs::remove_dir_all(&storage);
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }

    #[test]
    fn extension_widgets_discover_snapshot_and_invoke_action() -> Result<()> {
        let _guard = EXTENSION_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("xcast-widget-ext-{}", uuid::Uuid::new_v4()));
        let dist = root.join("dist");
        fs::create_dir_all(&dist)?;
        fs::write(
            root.join("package.json"),
            r#"{"name":"widget-demo","title":"Widget Demo","widgets":[{"name":"counter","title":"Counter","interval":"5m"}]}"#,
        )?;
        fs::write(dist.join("package.json"), r#"{"type":"module"}"#)?;
        fs::write(
            dist.join("counter.js"),
            r#"
            import React, { useEffect, useState } from 'react';
            import { Action, ActionPanel, LocalStorage, Widget } from '@raycast/api';
            export default function Counter() {
              const [loading, setLoading] = useState(true);
              const [count, setCount] = useState(0);
              useEffect(() => {
                const t = setTimeout(() => { setCount(7); setLoading(false); }, 30);
                return () => clearTimeout(t);
              }, []);
              return React.createElement(Widget.Status, {
                isLoading: loading,
                title: 'Count: ' + count,
                actions: React.createElement(ActionPanel, null,
                  React.createElement(Action, {
                    title: 'Record',
                    onAction: async () => { await LocalStorage.setItem('clicked', 'yes'); setCount(8); },
                  })),
              });
            }
            "#,
        )?;

        let result = (|| -> Result<()> {
            let discovered = list_extension_widgets(std::slice::from_ref(&root));
            assert_eq!(discovered.len(), 1);
            assert_eq!(discovered[0].widget_name, "counter");
            assert_eq!(discovered[0].interval_seconds, 300);

            let snap = run_widget_snapshot(&root, "counter")?;
            assert_eq!(snap["kind"], "widget");
            assert_eq!(snap["isLoading"], false);
            assert_eq!(snap["title"], "Count: 7");

            let action_id = snap["actions"][0]["id"].as_str().unwrap();
            let updated = invoke_widget_action(&root, "counter", action_id)?;
            assert!(updated.is_some());

            let data = env::var_os("XCAST_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(env::var_os("HOME").unwrap_or_default())
                        .join("Library/Application Support/XCast")
                });
            let storage = data.join("extensions").join(format!(
                "{:x}",
                Sha256::digest(root.canonicalize()?.to_string_lossy().as_bytes())
            ));
            let saved = fs::read_to_string(storage.join("storage.json"))?;
            assert!(saved.contains("\"clicked\"") && saved.contains("\"yes\""), "{saved}");
            let _ = fs::remove_dir_all(&storage);
            Ok(())
        })();
        let _ = fs::remove_dir_all(root);
        result
    }
}
