//! macOS Apple Shortcuts discovery and execution via `/usr/bin/shortcuts` (no shell interpolation).

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

const MAX_SHORTCUTS_LIST_BYTES: usize = 512 * 1024;
const MAX_SHORTCUTS_COUNT: usize = 500;
const MAX_SHORTCUT_INPUT_BYTES: usize = 1024 * 1024;
const MAX_SHORTCUT_OUTPUT_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutEntry {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutRunResult {
    pub name: String,
    pub output: String,
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn validate_shortcut_name(name: &str) -> Result<&str> {
    let trimmed = name.trim();
    ensure!(!trimmed.is_empty(), "Shortcut name is required");
    ensure!(
        trimmed.chars().count() <= 256 && !trimmed.chars().any(char::is_control),
        "Shortcut name must be 1..=256 printable characters"
    );
    ensure!(
        !trimmed.starts_with('-'),
        "Shortcut name cannot start with '-'"
    );
    Ok(trimmed)
}

pub fn parse_shortcuts_list(stdout: &str) -> Vec<ShortcutEntry> {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for line in stdout.lines() {
        let name = line.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            continue;
        }
        if seen.insert(name.to_owned()) {
            entries.push(ShortcutEntry {
                name: name.to_owned(),
            });
            if entries.len() >= MAX_SHORTCUTS_COUNT {
                break;
            }
        }
    }
    entries
}

pub fn list_shortcuts() -> Result<Vec<ShortcutEntry>> {
    let output = Command::new("/usr/bin/shortcuts")
        .arg("list")
        .stdin(Stdio::null())
        .output()
        .context("Failed to execute /usr/bin/shortcuts")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("Failed to list macOS Shortcuts ({})", output.status);
        }
        bail!("Failed to list macOS Shortcuts: {msg}");
    }
    let slice = if output.stdout.len() > MAX_SHORTCUTS_LIST_BYTES {
        &output.stdout[..MAX_SHORTCUTS_LIST_BYTES]
    } else {
        &output.stdout
    };
    Ok(parse_shortcuts_list(&String::from_utf8_lossy(slice)))
}

fn create_private_temp_file(prefix: &str, contents: Option<&[u8]>) -> Result<(PathBuf, TempFileGuard)> {
    let path = std::env::temp_dir().join(format!("{prefix}-{}.txt", uuid::Uuid::new_v4()));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&path)
        .context("Failed to create temporary shortcut I/O file")?;
    if let Some(bytes) = contents {
        file.write_all(bytes)?;
    }
    drop(file);
    Ok((path.clone(), TempFileGuard(path)))
}

/// Runs an Apple Shortcut by exact name without shell interpolation.
/// Optional text input is supplied via a private `0o600` temp file (`-i`) that is
/// automatically removed when execution completes.
pub fn run_shortcut(name: &str, input: Option<&str>) -> Result<ShortcutRunResult> {
    let exact_name = validate_shortcut_name(name)?;
    let mut cmd = Command::new("/usr/bin/shortcuts");
    cmd.arg("run").arg(exact_name);

    let _input_guard = if let Some(text) = input.filter(|s| !s.is_empty()) {
        ensure!(
            text.len() <= MAX_SHORTCUT_INPUT_BYTES,
            "Shortcut input exceeds 1 MiB limit"
        );
        let (in_path, guard) = create_private_temp_file("xcast-shortcut-in", Some(text.as_bytes()))?;
        cmd.arg("-i").arg(&in_path);
        Some(guard)
    } else {
        None
    };

    let output = cmd
        .stdin(Stdio::null())
        .output()
        .context("Failed to run macOS Shortcut")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("Shortcut '{exact_name}' failed ({})", output.status);
        }
        bail!("Shortcut '{exact_name}' failed: {msg}");
    }
    let out_slice = if output.stdout.len() > MAX_SHORTCUT_OUTPUT_BYTES {
        &output.stdout[..MAX_SHORTCUT_OUTPUT_BYTES]
    } else {
        &output.stdout
    };
    Ok(ShortcutRunResult {
        name: exact_name.to_owned(),
        output: String::from_utf8_lossy(out_slice).trim().to_owned(),
    })
}

pub fn open_shortcuts_app() -> Result<()> {
    let output = Command::new("/usr/bin/open")
        .args(["-a", "Shortcuts"])
        .output()
        .context("Failed to launch Shortcuts.app")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("Failed to open Shortcuts app ({})", output.status);
        }
        bail!("Failed to open Shortcuts app: {msg}");
    }
    Ok(())
}

#[allow(dead_code)]
pub fn open_shortcut_in_app(name: &str) -> Result<()> {
    let exact_name = validate_shortcut_name(name)?;
    let output = Command::new("/usr/bin/shortcuts")
        .args(["view", exact_name])
        .stdin(Stdio::null())
        .output()
        .context("Failed to open Shortcut in Shortcuts.app")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("Failed to open Shortcut '{exact_name}' ({})", output.status);
        }
        bail!("Failed to open Shortcut '{exact_name}': {msg}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shortcuts_list_bounded_and_deduplicated() {
        let raw = "\n Morning Routine \nQuick Note\nMorning Routine\n\t\nToggle Do Not Disturb\n";
        let list = parse_shortcuts_list(raw);
        assert_eq!(
            list,
            vec![
                ShortcutEntry {
                    name: "Morning Routine".into(),
                },
                ShortcutEntry {
                    name: "Quick Note".into(),
                },
                ShortcutEntry {
                    name: "Toggle Do Not Disturb".into(),
                },
            ]
        );

        let huge = (0..650)
            .map(|i| format!("Shortcut {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(parse_shortcuts_list(&huge).len(), MAX_SHORTCUTS_COUNT);
    }

    #[test]
    fn validates_shortcut_names_and_rejects_flag_or_control_injection() {
        assert_eq!(validate_shortcut_name("  Daily Standup ").unwrap(), "Daily Standup");
        assert!(validate_shortcut_name("").is_err());
        assert!(validate_shortcut_name("   ").is_err());
        assert!(validate_shortcut_name("-i /etc/passwd").is_err());
        assert!(validate_shortcut_name("bad\nname").is_err());
        assert!(validate_shortcut_name(&"x".repeat(257)).is_err());
    }

    #[test]
    fn private_temp_input_file_cleans_up_on_drop() -> Result<()> {
        let captured_path;
        {
            let (path, _guard) = create_private_temp_file("xcast-shortcut-test", Some(b"hello"))?;
            captured_path = path.clone();
            assert!(path.exists());
            assert_eq!(fs::read_to_string(&path)?, "hello");
        }
        assert!(!captured_path.exists());
        Ok(())
    }
}
