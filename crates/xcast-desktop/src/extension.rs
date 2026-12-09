use crate::{browser_bridge, session};
use anyhow::{bail, Context, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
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
}

impl QuickLook {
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
                Some(if status.success() { Ok(()) } else { Err(anyhow::anyhow!("Quick Look monitor exited with {status}")) })
            }
            Err(error) => Some(Err(error.into())),
        }
    }

    pub(crate) fn close(&mut self) -> Result<()> {
        if let Some((_, mut child)) = self.preview.take() {
            if child.try_wait()?.is_none() {
                if let Some(stdin) = child.stdin.take() {
                    drop(stdin);
                } else {
                    child.kill().context("close Quick Look")?;
                }
            }
            child.wait().context("reap Quick Look")?;
        }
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
    let manifest: Value = serde_json::from_slice(&fs::read(directory.join("package.json"))?)?;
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
        Some(Value::Object(ai_obj)) => {
            if let Some(provider) = ai_obj.get("modelProvider") {
                if !provider.is_null() {
                    let provider = provider
                        .as_str()
                        .context("ai.modelProvider must be a string")?;
                    if !is_valid_entry_name(provider) {
                        bail!("invalid ai.modelProvider name: {provider}");
                    }
                }
            }
            !ai_obj.is_empty()
        }
        Some(_) => bail!("manifest ai must be an object"),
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
    if let Some(bridge) = env::current_exe()
        .ok()
        .and_then(|path| bundled_bridge(&path))
    {
        return bridge;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/bridge")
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
                Ok(0) => break,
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
                match safety_wait.recv_timeout(Duration::from_secs(1)) {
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
        let mut response_bytes = 0usize;
        let mut request_count = 1usize;
        let mut started = false;
        let mut action_deadline = None;
        let mut deferred_controls = std::collections::VecDeque::new();
        let mut approved_launches = Vec::new();
        let mut safety_check = Instant::now();
        let mut selected_file_paths = HashSet::new();
        loop {
            if _store_lock.is_some() && safety_check.elapsed() >= Duration::from_secs(1) {
                crate::extension_safety::check_archive(&directory)?;
                safety_check = Instant::now();
            }
            oauth_reservations.prune();
            if controls.is_some()
                && ((!started && Instant::now() >= deadline)
                    || action_deadline.is_some_and(|until| Instant::now() >= until))
            {
                bail!("extension timed out");
            }
            if let Some(controls) = controls.as_ref() {
                match controls.try_recv() {
                    Ok(control) => {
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
                    }
                    Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                if action_deadline.is_none() {
                    if let Some(mut control) = deferred_controls.pop_front() {
                        request_count += 1;
                        control["request_id"] = json!(request_count.to_string());
                        writeln!(stdin, "{control}")?;
                        action_deadline = Some(Instant::now() + TIMEOUT);
                    }
                }
            }
            let (message, from_host) = if controls.is_some() || _store_lock.is_some() {
                if controls.is_none() && Instant::now() >= deadline { bail!("extension timed out"); }
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(output) => parse_bridge_output(output)?,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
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
                        // menu-bar sessions alive for controls/effects.
                        if controls.is_none() || mode == Some("no-view") {
                            return Ok(());
                        }
                        continue;
                    }
                    bail!(
                        "extension failed: {}",
                        message["error"].as_str().unwrap_or("unknown error")
                    );
                }
                Some("result") if controls.is_some() => {
                    action_deadline = None;
                    if message["ok"] != true {
                        if let Some(events) = &events {
                            let _ = events.send(message);
                        }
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

pub fn capture_selected_text_for_pid(target_pid: Option<u32>) -> Option<String> {
    match crate::native_apple::capture_selected_text(target_pid, false, None) {
        Ok(cap) => {
            if cap.method == "blocked-secure" {
                return None;
            }
            (!cap.text.is_empty()).then_some(cap.text)
        }
        Err(_) => capture_selected_text_osascript(),
    }
}

pub fn capture_selected_text() -> Option<String> {
    capture_selected_text_for_pid(None)
}

fn capture_selected_text_osascript() -> Option<String> {
    // Read the foreground application's Accessibility selection before XCast takes focus.
    // An empty selection, an inaccessible control, or denied Accessibility permission
    // all leave getSelectedText unavailable to the extension.
    let script = "on run argv\ntell application \"System Events\"\nset appProcess to first application process whose frontmost is true\nif (unix id of appProcess) is (item 1 of argv as integer) then error \"XCast is frontmost\"\nset uiElement to value of attribute \"AXFocusedUIElement\" of appProcess\nreturn value of attribute \"AXSelectedText\" of uiElement\nend tell\nend run";
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .arg(std::process::id().to_string())
        .output()
        .ok()?;
    if !output.status.success() || output.stdout.len() > 1_048_576 {
        return None;
    }
    let mut value = String::from_utf8(output.stdout).ok()?;
    if value.ends_with('\n') {
        value.pop();
    }
    (!value.is_empty()).then_some(value)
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
    let output = Command::new("/usr/bin/osascript")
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
        .output();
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

fn prompt_browser_extension_consent(
    ext_name: &str,
    directory: &Path,
    operation: &str,
) -> Result<BrowserConsentPromptOutcome> {
    if is_headless_session() {
        return Ok(BrowserConsentPromptOutcome::Headless);
    }
    let scope_desc = if operation == "browser_get_tabs" {
        crate::i18n::text("read your list of open browser tabs")
    } else {
        crate::i18n::text("read content from your active or specified browser tab")
    };
    let title = crate::i18n::text("Allow Browser Extension Access?");
    let message = crate::i18n::text(&format!(
        "Extension \"{ext_name}\" ({}) wants to {scope_desc}.\nBlocked websites remain protected and are never shared.\nCheck \"Do not show this message again\" to remember this decision for this extension.",
        directory.display()
    ));
    let output = Command::new("/usr/bin/osascript")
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
        .output();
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
        Some("get_frontmost_application") => {
            // NSWorkspace exposes the active application without requiring
            // Accessibility permission. System Events is still required for
            // Finder selection below, but it is unnecessarily restrictive for
            // this read-only application query.
            let script = r#"ObjC.import('AppKit');
function run() {
  var app = $.NSWorkspace.sharedWorkspace.frontmostApplication;
  if (!app) throw Error('no frontmost application');
  var path = ObjC.unwrap(app.bundleURL.path);
  var name = ObjC.unwrap(app.localizedName) || path.split('/').pop().replace(/\\.app$/, '');
  var bundle = $.NSBundle.bundleWithPath(path);
  var result = {name: name, path: path};
  if (bundle && bundle.bundleIdentifier) result.bundleId = ObjC.unwrap(bundle.bundleIdentifier);
  return JSON.stringify(result);
}"#;
            let output = Command::new("/usr/bin/osascript")
                .arg("-l")
                .arg("JavaScript")
                .arg(script)
                .output()?;
            if !output.status.success() {
                bail!(
                    "frontmost application lookup failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
            serde_json::from_slice(&output.stdout).context("invalid frontmost application result")
        }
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
}

fn parse_bridge_output(output: BridgeOutput) -> Result<(Value, bool)> {
    match output {
        BridgeOutput::Worker(Ok(line)) => Ok((
            serde_json::from_str(&line).context("invalid extension bridge response")?,
            false,
        )),
        BridgeOutput::Worker(Err(error)) => Err(error).context("read extension bridge"),
        BridgeOutput::Host(value) => Ok((value, true)),
    }
}

fn receive(rx: &mpsc::Receiver<BridgeOutput>, deadline: Instant) -> Result<(Value, bool)> {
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
    parse_bridge_output(output)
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
        let mut preview = QuickLook { preview: Some((PathBuf::from("/fixture"), child)) };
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
        assert_eq!(window_management_request("geometry-check", &json!({}))?["passed"], 6);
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
}
