//! Portable Raycast/XCast Script Commands parser, registry, and bounded runner.
//!
//! shortcut: `run_portable_script` provides cross-platform process isolation
//! via environment sanitization, isolated per-script storage, argument
//! validation, a 1 MiB combined output cap, and cancellation/timeout kill without
//! OS-specific Seatbelt; macOS `xcast-desktop` continues using `/usr/bin/sandbox-exec`.

use crate::{Argument, Entry, EntryKind, Store};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

const MAX_SCRIPT_BYTES: u64 = 1_048_576;
const MAX_OUTPUT_BYTES: usize = 1_048_576;
pub const DEFAULT_SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputMode {
    Full,
    Compact,
    Inline,
    Silent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptOption {
    pub title: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptArgumentKind {
    Text,
    Password,
    Dropdown(Vec<ScriptOption>),
}

#[derive(Clone, Debug)]
pub struct PortableScript {
    pub entry: Entry,
    pub fields: Vec<Argument>,
    pub argument_kinds: Vec<ScriptArgumentKind>,
    pub needs_confirmation: bool,
    pub refresh_interval: Option<Duration>,
    encoded: Vec<bool>,
    pub mode: OutputMode,
    pub cwd: PathBuf,
    pub network: bool,
    pub writes: Vec<PathBuf>,
    pub platform: Option<String>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn script_identity(path: &Path) -> String {
    format!("script:{}", sha256_hex(path.as_os_str().as_encoded_bytes()))
}

fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            out.push(*byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

fn parse_refresh_interval(value: &str) -> Result<Duration> {
    let split = value
        .find(|c: char| !c.is_ascii_digit())
        .context("Invalid refreshTime")?;
    let number: u64 = value[..split].parse().context("Invalid refreshTime")?;
    let multiplier = match &value[split..] {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => bail!("Invalid refreshTime unit"),
    };
    let seconds = number
        .checked_mul(multiplier)
        .context("refreshTime too large")?;
    if !(10..=2_592_000).contains(&seconds) {
        bail!("refreshTime must be between 10 seconds and 30 days");
    }
    Ok(Duration::from_secs(seconds))
}

fn is_runnable_file(path: &Path, metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = path;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "ps1" | "bat" | "cmd" | "exe" | "py" | "js" | "mjs" | "sh"
        )
    }
}

fn current_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

fn strip_header_comment(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix('#') {
        return Some(rest.trim());
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Some(rest.trim());
    }
    if let Some(rest) = trimmed.strip_prefix("::") {
        return Some(rest.trim());
    }
    if trimmed.len() >= 4 && trimmed[..4].eq_ignore_ascii_case("rem ") {
        return Some(trimmed[4..].trim());
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Parse a standalone Raycast/XCast Script Command header inside `root`.
pub fn parse_script(path: &Path, root: &Path) -> Result<Option<PortableScript>> {
    let path = path.canonicalize()?;
    if !path.starts_with(root) || !path.is_file() {
        bail!("Script escapes its registered folder");
    }
    let metadata = path.metadata()?;
    if metadata.len() > MAX_SCRIPT_BYTES {
        bail!("Script exceeds 1 MiB");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?
        .take(MAX_SCRIPT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_SCRIPT_BYTES as usize {
        bail!("Script exceeds 1 MiB");
    }
    let text = std::str::from_utf8(&bytes).context("Script must be UTF-8")?;
    let first_line = text.lines().next().unwrap_or("");
    let has_script_lead = text.starts_with("#!")
        || strip_header_comment(first_line).is_some();
    if !has_script_lead {
        return Ok(None);
    }

    let mut headers: HashMap<String, &str> = HashMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(comment_body) = strip_header_comment(line) else {
            break;
        };
        if !comment_body.starts_with("@raycast.") && !comment_body.starts_with("@xcast.") {
            continue;
        }
        let (key, value) = comment_body
            .split_once(char::is_whitespace)
            .context("Metadata requires a value")?;
        let key = match key.strip_prefix("@xcast.") {
            Some(
                name @ ("schemaVersion"
                | "title"
                | "mode"
                | "platform"
                | "needsConfirmation"
                | "refreshTime"
                | "argument1"
                | "argument2"
                | "argument3"
                | "packageName"
                | "currentDirectoryPath"),
            ) => format!("@raycast.{name}"),
            _ => key.to_owned(),
        };
        if headers.insert(key.clone(), value.trim()).is_some() {
            bail!("Duplicate metadata: {key}");
        }
    }

    if !headers.contains_key("@raycast.schemaVersion") && !headers.contains_key("@raycast.title") {
        return Ok(None);
    }
    if !is_runnable_file(&path, &metadata) {
        bail!("Script must be executable or use a supported script extension");
    }
    if headers.get("@raycast.schemaVersion") != Some(&"1") {
        bail!("schemaVersion must be 1");
    }
    let title = headers
        .get("@raycast.title")
        .filter(|s| !s.is_empty() && s.len() <= 1024)
        .context("Script title required")?;
    let mode = match headers.get("@raycast.mode").copied() {
        Some("fullOutput") => OutputMode::Full,
        Some("compact") => OutputMode::Compact,
        Some("inline") => OutputMode::Inline,
        Some("silent") => OutputMode::Silent,
        _ => bail!("Unsupported or missing script mode"),
    };
    let platform = headers
        .get("@raycast.platform")
        .map(|s| (*s).to_ascii_lowercase());
    if let Some(ref plat) = platform {
        let host = current_platform();
        if plat != "all" && plat != host {
            bail!("Script platform '{plat}' does not match host '{host}'");
        }
    }
    let needs_confirmation = match headers.get("@raycast.needsConfirmation").copied() {
        None | Some("false") => false,
        Some("true") => true,
        _ => bail!("needsConfirmation must be true or false"),
    };
    let refresh_interval = headers
        .get("@raycast.refreshTime")
        .map(|value| parse_refresh_interval(value))
        .transpose()?;
    if refresh_interval.is_some() && mode != OutputMode::Inline {
        bail!("refreshTime is only valid for inline scripts");
    }

    let mut fields = Vec::new();
    let mut argument_kinds = Vec::new();
    let mut encoded = Vec::new();
    for index in 1..=3 {
        if let Some(value) = headers.get(format!("@raycast.argument{index}").as_str()) {
            if fields.len() != index - 1 {
                bail!("Script arguments must be consecutive");
            }
            let value: Value = serde_json::from_str(value).context("Invalid argument JSON")?;
            for key in ["optional", "percentEncoded", "secure"] {
                if value.get(key).is_some_and(|v| !v.is_boolean()) {
                    bail!("{key} must be boolean");
                }
            }
            let placeholder = value["placeholder"]
                .as_str()
                .context("Argument placeholder required")?;
            if placeholder.is_empty() || placeholder.len() > 1024 {
                bail!("Invalid argument placeholder");
            }
            let kind = match value["type"].as_str() {
                Some("text") if value["secure"] == true => ScriptArgumentKind::Password,
                Some("text") => ScriptArgumentKind::Text,
                Some("password") => ScriptArgumentKind::Password,
                Some("dropdown") if value["secure"] != true => {
                    let items = value["data"].as_array().context("Dropdown data required")?;
                    if items.is_empty() || items.len() > 100 {
                        bail!("Dropdown requires 1 to 100 options");
                    }
                    let mut seen = HashSet::new();
                    let mut options = Vec::new();
                    for item in items {
                        let title = item["title"]
                            .as_str()
                            .context("Dropdown option title required")?;
                        let option = item["value"]
                            .as_str()
                            .context("Dropdown option value required")?;
                        if title.is_empty()
                            || title.len() > 1024
                            || option.is_empty()
                            || option.len() > 16384
                            || option.contains('\0')
                            || !seen.insert(option)
                        {
                            bail!("Invalid or duplicate dropdown option");
                        }
                        options.push(ScriptOption {
                            title: title.into(),
                            value: option.into(),
                        });
                    }
                    ScriptArgumentKind::Dropdown(options)
                }
                _ => bail!("Unsupported script argument type"),
            };
            fields.push(Argument {
                name: format!("Argument {index}"),
                placeholder: placeholder.into(),
                default: (value["optional"] == true).then(String::new),
                options: Vec::new(),
            });
            encoded.push(value["percentEncoded"] == true);
            argument_kinds.push(kind);
        }
    }

    for key in headers.keys() {
        if key.starts_with("@raycast.argument")
            && ![
                "@raycast.argument1",
                "@raycast.argument2",
                "@raycast.argument3",
            ]
            .contains(&key.as_str())
        {
            bail!("Only argument1 through argument3 are supported");
        }
        if key.starts_with("@xcast.")
            && !["@xcast.network", "@xcast.writePaths"].contains(&key.as_str())
        {
            bail!("Unknown XCast permission directive: {key}");
        }
    }

    let network = match headers.get("@xcast.network").copied() {
        None | Some("false") => false,
        Some("true") => true,
        _ => bail!("@xcast.network must be true or false"),
    };
    let paths: Vec<String> = headers
        .get("@xcast.writePaths")
        .map(|s| serde_json::from_str(s))
        .transpose()?
        .unwrap_or_default();
    if paths.len() > 16 {
        bail!("At most 16 additional write paths");
    }
    let writes = paths
        .into_iter()
        .map(|s| {
            let p = PathBuf::from(s);
            if !p.is_absolute() || !p.is_dir() {
                bail!("Write paths must be existing absolute directories");
            }
            p.canonicalize().context("Resolve write path")
        })
        .collect::<Result<Vec<_>>>()?;

    let cwd = if let Some(dir) = headers.get("@raycast.currentDirectoryPath") {
        let dir = if *dir == "~" {
            home_dir().context("Home directory unavailable")?
        } else if let Some(rest) = dir.strip_prefix("~/") {
            home_dir().context("Home directory unavailable")?.join(rest)
        } else {
            PathBuf::from(dir)
        };
        let dir = if dir.is_absolute() {
            dir
        } else {
            path.parent().context("Script has no parent directory")?.join(dir)
        };
        if !dir.is_dir() {
            bail!("Working directory does not exist");
        }
        dir.canonicalize()?
    } else {
        path.parent()
            .context("Script has no parent directory")?
            .to_path_buf()
    };

    Ok(Some(PortableScript {
        entry: Entry {
            id: script_identity(&path),
            kind: EntryKind::ScriptCommand,
            title: (*title).into(),
            subtitle: format!(
                "Script Command · {} · network {}",
                headers
                    .get("@raycast.packageName")
                    .copied()
                    .unwrap_or("Local"),
                if network { "allowed" } else { "denied" }
            ),
            target: path.to_str().context("Script path must be UTF-8")?.into(),
        },
        fields,
        argument_kinds,
        needs_confirmation,
        refresh_interval,
        encoded,
        mode,
        cwd,
        network,
        writes,
        platform,
    }))
}

/// Scan and register a folder of script commands inside `store`.
pub fn register_folder(store: &Store, folder: &Path) -> Result<usize> {
    let folders = store.script_folders()?;
    let root = match folder.canonicalize() {
        Ok(root) => root,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if let Some(folder) = folder
                .to_str()
                .filter(|folder| folders.iter().any(|f| f == folder))
            {
                store.replace_script_commands(folder, &[])?;
                return Ok(0);
            }
            return Err(error).context("Resolve script folder");
        }
        Err(error) => return Err(error).context("Resolve script folder"),
    };
    if !root.is_dir() {
        if folders.iter().any(|f| Path::new(f) == root) {
            store.replace_script_commands(
                root.to_str().context("Folder path must be UTF-8")?,
                &[],
            )?;
        }
        bail!("Script folder must be a directory");
    }
    for other in folders {
        let other = Path::new(&other);
        if other != root && (other.starts_with(&root) || root.starts_with(other)) {
            bail!("Registered script folders cannot overlap");
        }
    }

    let mut pending = vec![(root.clone(), 0usize)];
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    let mut count = 0usize;
    while let Some((dir, depth)) = pending.pop() {
        if !seen.insert(dir.clone()) {
            continue;
        }
        for item in std::fs::read_dir(dir)? {
            count += 1;
            if count > 4096 {
                bail!("Script folder exceeds 4096 files/directories");
            }
            let path = item?.path();
            let resolved = match path.canonicalize() {
                Ok(p) => p,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error).context("Resolve script entry"),
            };
            if !resolved.starts_with(&root) {
                continue;
            }
            if resolved.is_dir() {
                if depth < 8 {
                    pending.push((resolved, depth + 1));
                }
                continue;
            }
            let metadata = match resolved.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            if !is_runnable_file(&resolved, &metadata) {
                continue;
            }
            if let Ok(Some(script)) = parse_script(&path, &root) {
                if !entries.iter().any(|e: &Entry| e.id == script.entry.id) {
                    entries.push(script.entry);
                }
            }
        }
    }

    store.replace_script_commands(
        root.to_str().context("Folder path must be UTF-8")?,
        &entries,
    )?;
    Ok(entries.len())
}

pub fn rescan_all_folders(store: &Store) -> Result<usize> {
    let mut total = 0;
    for folder in store.script_folders()? {
        total += register_folder(store, Path::new(&folder))?;
    }
    Ok(total)
}

pub fn remove_folder(store: &Store, folder: &str) -> Result<()> {
    store.remove_script_folder(folder)
}

pub fn load_script(store: &Store, entry: &Entry) -> Result<PortableScript> {
    let root = store
        .script_folder(&entry.id)?
        .context("Script folder is not registered")?;
    let root = Path::new(&root).canonicalize()?;
    let script = parse_script(Path::new(&entry.target), &root)?.context("Script metadata missing")?;
    if script.entry.id != entry.id {
        bail!("Script identity changed; rescan its folder");
    }
    Ok(script)
}

impl PortableScript {
    pub fn automatic_refresh_interval(&self) -> Option<Duration> {
        if self.mode == OutputMode::Inline && self.fields.is_empty() && !self.needs_confirmation {
            self.refresh_interval
        } else {
            None
        }
    }

    pub fn resolve_arguments(&self, values: &[String]) -> Result<Vec<String>> {
        if values.len() != self.fields.len() {
            bail!("Script argument count mismatch");
        }
        self.fields
            .iter()
            .zip(&self.encoded)
            .zip(&self.argument_kinds)
            .zip(values)
            .map(|(((field, encoded), kind), value)| {
                let resolved = field.resolved_value(value)?;
                if resolved.len() > 16384 || resolved.contains('\0') {
                    bail!("Script argument exceeds limit or contains NUL");
                }
                if let ScriptArgumentKind::Dropdown(options) = kind {
                    if !resolved.is_empty() && !options.iter().any(|o| o.value == resolved) {
                        bail!("Invalid dropdown selection");
                    }
                }
                Ok(if *encoded {
                    percent_encode_component(resolved)
                } else {
                    resolved.to_owned()
                })
            })
            .collect()
    }
}

fn spawn_bounded_reader<R: Read + Send + 'static>(
    mut stream: R,
    limit: usize,
    tx: mpsc::Sender<Vec<u8>>,
) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut total = 0usize;
        let mut out = Vec::new();
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    total += n;
                    if total > limit {
                        out.extend_from_slice(&buf[..n.saturating_sub(total - limit)]);
                        break;
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = tx.send(out);
    });
}

fn build_portable_command(
    script: &PortableScript,
    args: &[String],
    storage: &Path,
) -> Command {
    let target = Path::new(&script.entry.target);
    let mut cmd = if cfg!(target_os = "windows") {
        let ext = target
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        match ext.as_deref() {
            Some("ps1") => {
                let mut c = Command::new("powershell.exe");
                c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(target)
                    .args(args);
                c
            }
            Some("bat" | "cmd") => {
                let mut c = Command::new("cmd.exe");
                c.arg("/C").arg(target).args(args);
                c
            }
            _ => {
                let mut c = Command::new(target);
                c.args(args);
                c
            }
        }
    } else {
        let mut c = Command::new(target);
        c.args(args);
        c
    };

    cmd.current_dir(&script.cwd)
        .env_clear()
        .env("XCAST_SCRIPT_STORAGE", storage)
        .env("LANG", "en_US.UTF-8")
        .env("TERM", "dumb");

    #[cfg(unix)]
    {
        cmd.env(
            "PATH",
            "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin",
        )
        .env("HOME", storage)
        .env("TMPDIR", storage)
        .env("LC_ALL", "en_US.UTF-8");
    }
    #[cfg(windows)]
    {
        if let Ok(sysroot) = std::env::var("SYSTEMROOT") {
            cmd.env("SYSTEMROOT", &sysroot);
        }
        if let Ok(comspec) = std::env::var("COMSPEC") {
            cmd.env("COMSPEC", &comspec);
        }
        if let Ok(path) = std::env::var("PATH") {
            cmd.env("PATH", path);
        }
        cmd.env("USERPROFILE", storage)
            .env("TEMP", storage)
            .env("TMP", storage);
    }

    cmd
}

/// Run a script cross-platform with bounded output (1 MiB), clean environment,
/// isolated storage, cancellation checks, and hard timeout kill.
pub fn run_portable_script(
    script: &PortableScript,
    values: &[String],
    cancel: Arc<AtomicU64>,
    expected: u64,
    confirmed: bool,
    timeout: Duration,
) -> Result<String> {
    let storage_root = crate::default_db_path().with_file_name("script-storage");
    run_portable_script_with_storage(
        script,
        values,
        cancel,
        expected,
        confirmed,
        timeout,
        &storage_root,
    )
}

/// Same as `run_portable_script`, with explicit storage root (ideal for isolated tests).
pub fn run_portable_script_with_storage(
    script: &PortableScript,
    values: &[String],
    cancel: Arc<AtomicU64>,
    expected: u64,
    confirmed: bool,
    timeout: Duration,
    storage_root: &Path,
) -> Result<String> {
    if script.needs_confirmation && !confirmed {
        bail!("Script requires confirmation");
    }
    let resolved_args = script.resolve_arguments(values)?;
    let storage = storage_root.join(&script.entry.id[7..]);
    std::fs::create_dir_all(&storage)?;
    let storage = storage.canonicalize()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&storage, std::fs::Permissions::from_mode(0o700))?;
    }

    let mut command = build_portable_command(script, &resolved_args, &storage);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to spawn script")?;
    let stdout = child.stdout.take().context("Script stdout missing")?;
    let stderr = child.stderr.take().context("Script stderr missing")?;
    let (out_tx, out_rx) = mpsc::channel();
    let (err_tx, err_rx) = mpsc::channel();
    spawn_bounded_reader(stdout, MAX_OUTPUT_BYTES + 1, out_tx);
    spawn_bounded_reader(stderr, MAX_OUTPUT_BYTES + 1, err_tx);

    let deadline = Instant::now() + timeout;
    let status = loop {
        if cancel.load(Ordering::Relaxed) != expected {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Script cancelled");
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Script timed out");
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(15));
    };

    let output = out_rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    let errors = err_rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    if output.len() + errors.len() > MAX_OUTPUT_BYTES {
        bail!("Script output exceeds 1 MiB");
    }
    if !status.success() {
        let msg = if errors.is_empty() { &output } else { &errors };
        bail!(
            "Script failed ({status}): {}",
            String::from_utf8_lossy(msg).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output).trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn write_executable(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn parses_headers_comments_arguments_and_platform() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let script_path = write_executable(
            &root,
            "lookup.sh",
            r#"#!/bin/sh
# @raycast.schemaVersion 1
# @raycast.title Lookup Crate
# @raycast.mode inline
# @raycast.refreshTime 30s
# @raycast.platform all
# @raycast.packageName Rust
# @raycast.argument1 {"type":"text","placeholder":"query","percentEncoded":true}
# @raycast.argument2 {"type":"dropdown","placeholder":"kind","data":[{"title":"Bin","value":"bin"}]}
# @raycast.argument3 {"type":"password","placeholder":"token","optional":true}
echo "$1"
"#,
        );
        let parsed = parse_script(&script_path, &root).unwrap().unwrap();
        assert_eq!(parsed.entry.title, "Lookup Crate");
        assert_eq!(parsed.mode, OutputMode::Inline);
        assert_eq!(parsed.refresh_interval, Some(Duration::from_secs(30)));
        assert_eq!(parsed.platform.as_deref(), Some("all"));
        assert_eq!(parsed.fields.len(), 3);
        let args = parsed
            .resolve_arguments(&["rust async".into(), "bin".into(), "".into()])
            .unwrap();
        assert_eq!(args, vec!["rust%20async", "bin", ""]);

        // Reject non-consecutive arguments and wrong platform
        let bad_args = write_executable(
            &root,
            "bad.sh",
            "#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Bad\n# @raycast.mode compact\n# @raycast.argument2 {\"type\":\"text\",\"placeholder\":\"two\"}\n",
        );
        assert!(parse_script(&bad_args, &root).is_err());

        let wrong_os = if cfg!(target_os = "macos") {
            "windows"
        } else {
            "macos"
        };
        let other = write_executable(
            &root,
            "other.sh",
            &format!("#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Other\n# @raycast.mode silent\n# @raycast.platform {wrong_os}\n"),
        );
        assert!(parse_script(&other, &root).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn register_run_confirmation_timeout_and_output_cap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("scripts");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let store = Store::open(&dir.path().join("store.db")).unwrap();

        write_executable(
            &root,
            "echo_arg.sh",
            "#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Echo Arg\n# @raycast.mode fullOutput\n# @raycast.needsConfirmation true\n# @raycast.argument1 {\"type\":\"text\",\"placeholder\":\"q\",\"percentEncoded\":true}\necho \"arg=$1\"\n",
        );
        write_executable(
            &root,
            "slow.sh",
            "#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Slow\n# @raycast.mode silent\nsleep 5\n",
        );
        write_executable(
            &root,
            "noisy.sh",
            "#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Noisy\n# @raycast.mode fullOutput\nhead -c 1200000 /dev/zero | tr '\\0' 'x'\n",
        );

        assert_eq!(register_folder(&store, &root).unwrap(), 3);
        let entries = store.list().unwrap();
        let echo_entry = entries.iter().find(|e| e.title == "Echo Arg").unwrap();
        let echo_script = load_script(&store, echo_entry).unwrap();

        let storage = dir.path().join("storage");
        let gen = Arc::new(AtomicU64::new(1));
        assert!(run_portable_script_with_storage(
            &echo_script,
            &["hi there".into()],
            gen.clone(),
            1,
            false,
            Duration::from_secs(10),
            &storage,
        )
        .is_err());

        let out = run_portable_script_with_storage(
            &echo_script,
            &["hi there".into()],
            gen.clone(),
            1,
            true,
            Duration::from_secs(10),
            &storage,
        )
        .unwrap();
        assert_eq!(out, "arg=hi%20there");

        let slow_entry = entries.iter().find(|e| e.title == "Slow").unwrap();
        let slow_script = load_script(&store, slow_entry).unwrap();
        let err = run_portable_script_with_storage(
            &slow_script,
            &[],
            gen.clone(),
            1,
            true,
            Duration::from_millis(120),
            &storage,
        )
        .unwrap_err();
        assert!(err.to_string().contains("timed out"));

        let noisy_entry = entries.iter().find(|e| e.title == "Noisy").unwrap();
        let noisy_script = load_script(&store, noisy_entry).unwrap();
        let err = run_portable_script_with_storage(
            &noisy_script,
            &[],
            gen,
            1,
            true,
            Duration::from_secs(10),
            &storage,
        )
        .unwrap_err();
        assert!(err.to_string().contains("1 MiB"));

        remove_folder(&store, root.to_str().unwrap()).unwrap();
        assert!(store.script_folders().unwrap().is_empty());
        assert!(store
            .list()
            .unwrap()
            .iter()
            .all(|e| e.kind != EntryKind::ScriptCommand));
    }
}
