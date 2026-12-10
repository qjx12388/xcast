//! Local Script Commands. Seatbelt is the sole execution boundary (no Node layer).
use anyhow::{bail, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    os::unix::{fs::PermissionsExt, io::AsRawFd, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use xcast_core::{Argument, Entry, EntryKind, Store};

const MAX_SCRIPT: u64 = 1_048_576;
const MAX_OUTPUT: usize = 1_048_576;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutputMode {
    Full,
    Compact,
    Inline,
    Silent,
}

#[derive(Clone, Debug)]
pub struct Script {
    pub entry: Entry,
    pub fields: Vec<Argument>,
    pub argument_kinds: Vec<ScriptArgumentKind>,
    pub needs_confirmation: bool,
    pub refresh_interval: Option<Duration>,
    encoded: Vec<bool>,
    pub mode: OutputMode,
    cwd: PathBuf,
    network: bool,
    writes: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptOption {
    pub title: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptArgumentKind {
    Text,
    Password,
    Dropdown(Vec<ScriptOption>),
}

fn refresh_interval(value: &str) -> Result<Duration> {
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

fn identity(path: &Path) -> String {
    format!(
        "script:{:x}",
        Sha256::digest(path.as_os_str().as_encoded_bytes())
    )
}

fn parse(path: &Path, root: &Path) -> Result<Option<Script>> {
    let path = path.canonicalize()?;
    if !path.starts_with(root) || !path.is_file() {
        bail!("Script escapes its registered folder");
    }
    let metadata = path.metadata()?;
    if metadata.len() > MAX_SCRIPT {
        bail!("Script exceeds 1 MiB");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?
        .take(MAX_SCRIPT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_SCRIPT as usize {
        bail!("Script exceeds 1 MiB");
    }
    let text = std::str::from_utf8(&bytes).context("Script must be UTF-8")?;
    if !text.starts_with("#!") {
        return Ok(None);
    }
    let mut headers = HashMap::new();
    for line in text
        .lines()
        .take_while(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
    {
        let Some(line) = line.trim_start().strip_prefix('#') else {
            continue;
        };
        let line = line.trim();
        if !line.starts_with("@raycast.") && !line.starts_with("@xcast.") {
            continue;
        }
        let (key, value) = line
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
    if metadata.permissions().mode() & 0o111 == 0 {
        bail!("Script must be executable");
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
    if headers
        .get("@raycast.platform")
        .is_some_and(|p| *p != "macos" && *p != "all")
    {
        bail!("Only macos or all scripts are supported");
    }
    let needs_confirmation = match headers.get("@raycast.needsConfirmation").copied() {
        None | Some("false") => false,
        Some("true") => true,
        _ => bail!("needsConfirmation must be true or false"),
    };
    let refresh_interval = headers
        .get("@raycast.refreshTime")
        .map(|value| refresh_interval(value))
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
            let path = PathBuf::from(s);
            if !path.is_absolute() || !path.is_dir() {
                bail!("Write paths must be existing absolute directories");
            }
            path.canonicalize().context("Resolve write path")
        })
        .collect::<Result<Vec<_>>>()?;
    let cwd = if let Some(dir) = headers.get("@raycast.currentDirectoryPath") {
        let dir = if *dir == "~" {
            PathBuf::from(std::env::var_os("HOME").context("HOME unavailable")?)
        } else if let Some(rest) = dir.strip_prefix("~/") {
            PathBuf::from(std::env::var_os("HOME").context("HOME unavailable")?).join(rest)
        } else {
            PathBuf::from(dir)
        };
        let dir = if dir.is_absolute() {
            dir
        } else {
            path.parent().unwrap().join(dir)
        };
        if !dir.is_dir() {
            bail!("Working directory does not exist");
        }
        dir.canonicalize()?
    } else {
        path.parent().unwrap().into()
    };
    Ok(Some(Script {
        entry: Entry {
            id: identity(&path),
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
    }))
}

pub fn register(store: &Store, folder: &Path) -> Result<usize> {
    let folders = store.script_folders()?;
    let root = match folder.canonicalize() {
        Ok(root) => root,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // Keep the registration so a temporarily unavailable folder can return,
            // but never keep launchable entries for scripts that disappeared.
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
    let mut pending = vec![(root.clone(), 0)];
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    let mut count = 0;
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
                Ok(path) => path,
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
            if path.metadata()?.permissions().mode() & 0o111 == 0 {
                continue;
            }
            match parse(&path, &root) {
                Ok(Some(script)) if !entries.iter().any(|e: &Entry| e.id == script.entry.id) => {
                    entries.push(script.entry)
                }
                Ok(_) => {}
                Err(error) => eprintln!("Skipped {}: {error}", path.display()),
            }
        }
    }
    store.replace_script_commands(
        root.to_str().context("Folder path must be UTF-8")?,
        &entries,
    )?;
    Ok(entries.len())
}

pub fn load(store: &Store, entry: &Entry) -> Result<Script> {
    let root = store
        .script_folder(&entry.id)?
        .context("Script folder is not registered")?;
    let root = Path::new(&root).canonicalize()?;
    let script = parse(Path::new(&entry.target), &root)?.context("Script metadata missing")?;
    if script.entry.id != entry.id {
        bail!("Script identity changed; rescan its folder");
    }
    Ok(script)
}

fn quote(path: &Path) -> String {
    format!(
        "\"{}\"",
        path.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    )
}

fn profile(script: &Script, storage: &Path) -> String {
    let mut profile = format!(
        "(version 1)(deny default)(allow process*)(allow file-read*)(allow sysctl-read)(allow file-write* (subpath {}))",
        quote(storage)
    );
    for path in &script.writes {
        profile.push_str(&format!("(allow file-write* (subpath {}))", quote(path)));
    }
    if script.network {
        profile.push_str(
            "(allow network*)(allow mach-lookup (global-name \"com.apple.mDNSResponder\"))",
        );
    }
    profile
}

impl Script {
    pub fn automatic_refresh_interval(&self) -> Option<Duration> {
        if self.mode == OutputMode::Inline && self.fields.is_empty() && !self.needs_confirmation {
            self.refresh_interval
        } else {
            None
        }
    }

    fn arguments(&self, values: &[String]) -> Result<Vec<String>> {
        if values.len() != self.fields.len() {
            bail!("Script argument count mismatch");
        }
        self.fields
            .iter()
            .zip(&self.encoded)
            .zip(&self.argument_kinds)
            .zip(values)
            .map(|(((field, encoded), kind), value)| {
                let value = field.resolved_value(value)?;
                if value.len() > 16384 || value.contains('\0') {
                    bail!("Script argument exceeds limit or contains NUL");
                }
                if let ScriptArgumentKind::Dropdown(options) = kind {
                    if !value.is_empty() && !options.iter().any(|option| option.value == value) {
                        bail!("Invalid dropdown selection");
                    }
                }
                const COMPONENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
                    .remove(b'-')
                    .remove(b'.')
                    .remove(b'_')
                    .remove(b'~');
                Ok(if *encoded {
                    percent_encoding::utf8_percent_encode(value, COMPONENT).to_string()
                } else {
                    value.into()
                })
            })
            .collect()
    }
}

pub fn argument_form(script: &Script) -> Value {
    let fields: Vec<Value> = script.fields.iter().zip(&script.argument_kinds).enumerate().map(|(index, (field, kind))| {
        let (kind, options, initial) = match kind {
            ScriptArgumentKind::Text => ("textfield", Vec::new(), ""),
            ScriptArgumentKind::Password => ("password", Vec::new(), ""),
            ScriptArgumentKind::Dropdown(options) => ("dropdown", options.iter().map(|option| serde_json::json!({"title": option.title, "value": option.value})).collect(), options.first().map(|option| option.value.as_str()).unwrap_or("")),
        };
        serde_json::json!({"id": index.to_string(), "kind":kind, "title":field.name, "placeholder":field.placeholder, "value":initial, "options":options})
    }).collect();
    serde_json::json!({"kind":"form", "xcastScriptEntry":script.entry, "fields":fields, "actions":[{"id":"run-script", "title":"Run Script"}]})
}

pub fn run(
    script: Script,
    values: Vec<String>,
    generation: Arc<AtomicU64>,
    expected: u64,
    confirmed: bool,
) -> Result<String> {
    if script.needs_confirmation && !confirmed {
        bail!("Script requires confirmation");
    }
    let storage = xcast_core::default_db_path()
        .with_file_name("script-storage")
        .join(&script.entry.id[7..]);
    std::fs::create_dir_all(&storage)?;
    let storage = storage.canonicalize()?;
    std::fs::set_permissions(&storage, std::fs::Permissions::from_mode(0o700))?;
    capture(
        command(&script, &values, &storage)?,
        generation,
        expected,
        TIMEOUT,
    )
}

fn command(script: &Script, values: &[String], storage: &Path) -> Result<Command> {
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command
        .arg("-p")
        .arg(profile(script, storage))
        .arg("--")
        .arg(&script.entry.target)
        .args(script.arguments(values)?)
        .current_dir(&script.cwd)
        .env_clear()
        .env(
            "PATH",
            "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin",
        )
        .env("HOME", storage)
        .env("TMPDIR", storage)
        .env("XCAST_SCRIPT_STORAGE", storage)
        .env("LANG", "en_US.UTF-8")
        .env("LC_ALL", "en_US.UTF-8")
        .env("TERM", "dumb");
    Ok(command)
}

fn capture(
    mut command: Command,
    generation: Arc<AtomicU64>,
    expected: u64,
    timeout: Duration,
) -> Result<String> {
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout = child.stdout.take().context("Script stdout")?;
    let mut stderr = child.stderr.take().context("Script stderr")?;
    let result = (|| {
        // Nonblocking reads bound worker lifetime even if a detached child keeps a pipe open.
        for fd in [stdout.as_raw_fd(), stderr.as_raw_fd()] {
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        let deadline = Instant::now() + timeout;
        let mut output = Vec::new();
        let mut errors = Vec::new();
        let mut eof = [false; 2];
        loop {
            if generation.load(Ordering::Relaxed) != expected {
                bail!("Script cancelled");
            }
            if Instant::now() >= deadline {
                bail!("Script timed out");
            }
            let mut bytes = [0; 8192];
            let mut progress = false;
            for (index, stream) in [&mut stdout as &mut dyn Read, &mut stderr]
                .into_iter()
                .enumerate()
            {
                if eof[index] {
                    continue;
                }
                match stream.read(&mut bytes) {
                    Ok(0) => eof[index] = true,
                    Ok(n) => {
                        if output.len() + errors.len() + n > MAX_OUTPUT {
                            bail!("Script output exceeds 1 MiB");
                        }
                        if index == 0 {
                            output.extend_from_slice(&bytes[..n]);
                        } else {
                            errors.extend_from_slice(&bytes[..n]);
                        }
                        progress = true;
                    }
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if let Some(status) = child.try_wait()? {
                if eof.iter().all(|e| *e) {
                    if !status.success() {
                        bail!(
                            "Script failed ({status}): {}",
                            String::from_utf8_lossy(if errors.is_empty() {
                                &output
                            } else {
                                &errors
                            })
                            .lines()
                            .last()
                            .unwrap_or("No output")
                            .chars()
                            .take(1000)
                            .collect::<String>()
                        );
                    }
                    return Ok(String::from_utf8_lossy(&output).into_owned());
                }
            }
            if !progress {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    })();
    // Ordinary descendants inherit this group. A script that deliberately creates a
    // new session can outlive cancellation, but remains inside its inherited Seatbelt.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("xcast-script-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }
        fn script(&self, name: &str, metadata: &str, body: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Fixture\n# @raycast.mode fullOutput\n{metadata}\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            path
        }
        fn run(&self, path: &Path, args: &[String], timeout: Duration) -> Result<String> {
            let script = parse(path, &self.0)?.unwrap();
            let storage = self.0.join("storage");
            std::fs::create_dir_all(&storage)?;
            capture(
                command(&script, args, &storage)?,
                Arc::new(AtomicU64::new(1)),
                1,
                timeout,
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn metadata_and_arguments_validate_and_encode_without_interpolation() {
        let f = Fixture::new();
        let path = f.script("args.sh", "# @raycast.argument1 {\"type\":\"text\",\"placeholder\":\"Literal\"}\n# @raycast.argument2 {\"type\":\"text\",\"placeholder\":\"URL\",\"optional\":true,\"percentEncoded\":true}", "printf '%s\\n%s' \"$1\" \"$2\"");
        let value = format!("京都 $(touch {}/injected) ; & `id`", f.0.display());
        let output = f
            .run(&path, &[value.clone(), "a &/🍵".into()], TIMEOUT)
            .unwrap();
        assert_eq!(output, format!("{value}\na%20%26%2F%F0%9F%8D%B5"));
        assert!(!f.0.join("injected").exists());
        let script = parse(&path, &f.0).unwrap().unwrap();
        assert!(script.arguments(&["".into(), "".into()]).is_err());
        assert_eq!(
            script.arguments(&["x".into(), "".into()]).unwrap(),
            ["x", ""]
        );
        assert!(script.arguments(&["x\0".into(), "".into()]).is_err());
    }

    #[test]
    fn malformed_or_unsupported_security_metadata_is_rejected() {
        let f = Fixture::new();
        for metadata in [
            "# @xcast.network yes",
            "# @xcast.writePaths [\"relative\"]",
            "# @xcast.unknown true",
            "# @raycast.needsConfirmation maybe",
            "# @raycast.argument4 {}",
            "# @raycast.argument1 {\"type\":\"dropdown\",\"placeholder\":\"Choice\",\"data\":[]}",
            "# @raycast.argument2 {\"type\":\"text\",\"placeholder\":\"Gap\"}",
            "# @raycast.title Duplicate",
            "# @raycast.platform windows",
        ] {
            let path = f.script("invalid.sh", metadata, "echo never");
            assert!(parse(&path, &f.0).is_err(), "{metadata}");
        }
    }

    #[test]
    fn confirmation_password_dropdown_and_refresh_are_validated() {
        let f = Fixture::new();
        let path = f.script("choices.sh", "# @raycast.needsConfirmation true\n# @raycast.argument1 {\"type\":\"password\",\"placeholder\":\"Secret\"}\n# @raycast.argument2 {\"type\":\"dropdown\",\"placeholder\":\"Choice\",\"data\":[{\"title\":\"One\",\"value\":\"one\"}]}", "echo never");
        let script = parse(&path, &f.0).unwrap().unwrap();
        assert_eq!(script.argument_kinds[0], ScriptArgumentKind::Password);
        let form = argument_form(&script);
        assert_eq!(form["fields"][0]["kind"], "password");
        assert_eq!(form["fields"][1]["kind"], "dropdown");
        assert_eq!(form["fields"][1]["value"], "one");
        assert_eq!(form["fields"][1]["options"][0]["title"], "One");
        assert!(script
            .arguments(&["secret".into(), "other".into()])
            .is_err());
        assert_eq!(
            script.arguments(&["secret".into(), "one".into()]).unwrap(),
            ["secret", "one"]
        );
        assert!(run(
            script,
            vec!["secret".into(), "one".into()],
            Arc::new(AtomicU64::new(1)),
            1,
            false
        )
        .unwrap_err()
        .to_string()
        .contains("confirmation"));

        let path = f.0.join("inline.sh");
        std::fs::write(&path, "#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Inline\n# @raycast.mode inline\n# @raycast.refreshTime 5m\necho hi\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut script = parse(&path, &f.0).unwrap().unwrap();
        assert_eq!(
            script.automatic_refresh_interval(),
            Some(Duration::from_secs(300))
        );
        script.needs_confirmation = true;
        assert_eq!(script.automatic_refresh_interval(), None);
        assert!(refresh_interval("5s").is_err());
        assert!(refresh_interval("99999999999999999999999d").is_err());
    }

    #[test]
    fn native_metadata_aliases_do_not_bypass_permission_validation() {
        let f = Fixture::new();
        let path = f.0.join("native.sh");
        std::fs::write(&path, "#!/bin/sh\n# @xcast.schemaVersion 1\n# @xcast.title Native\n# @xcast.mode compact\n# @xcast.argument1 {\"type\":\"text\",\"secure\":true,\"placeholder\":\"Secret\"}\necho ok\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let script = parse(&path, &f.0).unwrap().unwrap();
        assert_eq!(script.entry.title, "Native");
        assert_eq!(script.argument_kinds, [ScriptArgumentKind::Password]);
        std::fs::write(&path, "#!/bin/sh\n# @xcast.schemaVersion 1\n# @xcast.title Native\n# @xcast.mode compact\n# @xcast.unknown true\n").unwrap();
        assert!(parse(&path, &f.0).is_err());
    }

    #[test]
    fn registration_prunes_is_local_and_rejects_symlink_escape() {
        let f = Fixture::new();
        let outside = Fixture::new();
        let external = outside.script("external.sh", "", "echo outside");
        std::os::unix::fs::symlink(&external, f.0.join("escape.sh")).unwrap();
        assert!(parse(&f.0.join("escape.sh"), &f.0).is_err());
        let path = f.script("local.sh", "", "echo ok");
        std::os::unix::fs::symlink(f.0.join("missing"), f.0.join("broken.sh")).unwrap();
        let store = Store::open(&f.0.join("store.sqlite")).unwrap();
        assert_eq!(register(&store, &f.0).unwrap(), 1);
        let entry = store.list().unwrap().pop().unwrap();
        assert_eq!(entry.kind, EntryKind::ScriptCommand);
        assert_eq!(entry.id, identity(&path));
        assert!(store.pending(EntryKind::ScriptCommand).unwrap().is_empty());
        assert!(load(&store, &entry).is_ok());
        std::fs::remove_file(path).unwrap();
        assert_eq!(register(&store, &f.0).unwrap(), 0);
        assert!(store.list().unwrap().is_empty());
        assert!(load(&store, &entry).is_err());
    }

    #[test]
    fn rescan_prunes_missing_registered_folder_and_recovers_when_it_returns() {
        let f = Fixture::new();
        let root = f.0.join("scripts");
        std::fs::create_dir(&root).unwrap();
        let script = f.script("local.sh", "", "echo ok");
        std::fs::rename(&script, root.join("local.sh")).unwrap();
        let store = Store::open(&f.0.join("store.sqlite")).unwrap();
        assert_eq!(register(&store, &root).unwrap(), 1);
        std::fs::rename(&root, &script).unwrap();
        assert_eq!(register(&store, &root).unwrap(), 0);
        assert!(store.list().unwrap().is_empty());
        assert_eq!(store.script_folders().unwrap().len(), 1);
        std::fs::rename(&script, &root).unwrap();
        assert_eq!(register(&store, &root).unwrap(), 1);
        assert!(register(&store, &f.0.join("never-registered")).is_err());
    }

    #[test]
    fn seatbelt_allows_storage_and_explicit_writes_but_denies_default_writes() {
        let f = Fixture::new();
        let path = f.script("write.sh", "", "printf storage > \"$XCAST_SCRIPT_STORAGE/ok\"; if printf escaped > denied 2>/dev/null; then exit 9; fi; cat \"$XCAST_SCRIPT_STORAGE/ok\"");
        assert_eq!(f.run(&path, &[], TIMEOUT).unwrap(), "storage");
        assert!(!f.0.join("denied").exists());
        let allowed = f.0.join("allowed");
        std::fs::create_dir(&allowed).unwrap();
        let path = f.script(
            "opt-in.sh",
            &format!("# @xcast.writePaths {}", serde_json::json!([allowed])),
            "printf explicit > allowed/ok; cat allowed/ok",
        );
        assert_eq!(f.run(&path, &[], TIMEOUT).unwrap(), "explicit");
        assert_eq!(
            std::fs::read_to_string(allowed.join("ok")).unwrap(),
            "explicit"
        );
    }

    #[test]
    fn seatbelt_network_is_denied_unless_explicitly_allowed() {
        let f = Fixture::new();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let body = format!("exec /usr/bin/curl --noproxy '*' -fsS --max-time 1 http://{address}/");
        let denied = f.script("denied.sh", "", &body);
        assert!(f.run(&denied, &[], TIMEOUT).is_err());
        assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
        let server = std::thread::spawn(move || {
            let until = Instant::now() + TIMEOUT + Duration::from_secs(2);
            while Instant::now() < until {
                if let Ok((mut stream, _)) = listener.accept() {
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(1)))
                        .unwrap();
                    let _ = stream.read(&mut [0; 2048]);
                    stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                        )
                        .unwrap();
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("Opt-in script did not reach loopback server");
        });
        let allowed = f.script("allowed.sh", "# @xcast.network true", &body);
        assert_eq!(f.run(&allowed, &[], TIMEOUT).unwrap(), "OK");
        server.join().unwrap();
    }

    #[test]
    fn execution_caps_timeout_cancellation_exit_status_and_stderr() {
        let f = Fixture::new();
        let path = f.script("flood.sh", "", "exec /usr/bin/yes");
        assert!(f
            .run(&path, &[], TIMEOUT)
            .unwrap_err()
            .to_string()
            .contains("1 MiB"));
        let path = f.script("slow.sh", "", "exec 1>&-; exec 2>&-; exec /bin/sleep 5");
        let start = Instant::now();
        assert!(f
            .run(&path, &[], Duration::from_millis(150))
            .unwrap_err()
            .to_string()
            .contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(2));
        let path = f.script("failed.sh", "", "echo failure >&2; exit 7");
        assert!(f
            .run(&path, &[], TIMEOUT)
            .unwrap_err()
            .to_string()
            .contains("failure"));
        let path = f.script("streams.sh", "", "echo debug >&2; printf result");
        assert_eq!(f.run(&path, &[], TIMEOUT).unwrap(), "result");
        let start = Instant::now();
        assert!(capture(
            Command::new("/bin/sleep"),
            Arc::new(AtomicU64::new(2)),
            1,
            TIMEOUT
        )
        .unwrap_err()
        .to_string()
        .contains("cancelled"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
