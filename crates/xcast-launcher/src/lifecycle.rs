//! Launcher lifecycle preferences and per-user login autostart entries.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_SETTINGS_BYTES: u64 = 4096;
#[allow(dead_code)] // Used by macOS set_autostart and cross-platform tests.
pub const MACOS_LAUNCH_AGENT_LABEL: &str = "cc.corrin.xcast.launcher";
#[allow(dead_code)] // Used by Linux set_autostart and cross-platform tests.
const LINUX_DESKTOP_FILENAME: &str = "cc.corrin.xcast.desktop";

fn default_close_to_background() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleSettings {
    #[serde(default = "default_close_to_background")]
    pub close_to_background: bool,
    #[serde(default)]
    pub autostart: bool,
}

impl Default for LifecycleSettings {
    fn default() -> Self {
        Self {
            close_to_background: true,
            autostart: false,
        }
    }
}

pub fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("lifecycle.json")
}

pub fn load(data_dir: &Path) -> Result<LifecycleSettings> {
    let path = settings_path(data_dir);
    let file = match fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LifecycleSettings::default())
        }
        Err(error) => return Err(error).context("Read lifecycle settings"),
    };
    let mut bytes = Vec::new();
    file.take(MAX_SETTINGS_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_SETTINGS_BYTES as usize,
        "Lifecycle settings exceed 4 KiB"
    );
    serde_json::from_slice(&bytes).context("Invalid lifecycle settings")
}

pub fn save(data_dir: &Path, settings: &LifecycleSettings) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(settings)?;
    bytes.push(b'\n');
    atomic_write(data_dir, "lifecycle.json", &bytes, 0o600)?;
    Ok(())
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn atomic_write(dir: &Path, filename: &str, bytes: &[u8], unix_mode: u32) -> Result<PathBuf> {
    fs::create_dir_all(dir).with_context(|| format!("Create {}", dir.display()))?;
    let target = dir.join(filename);
    let temporary = dir.join(format!(".{filename}.{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(unix_mode);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result?;
    Ok(target)
}

fn validate_executable_utf8(executable: &Path) -> Result<&str> {
    let text = executable
        .to_str()
        .context("Autostart executable path must be valid UTF-8")?;
    ensure!(
        !text.is_empty() && !text.chars().any(char::is_control),
        "Autostart executable path contains control characters"
    );
    Ok(text)
}

fn validate_posix_executable(executable: &Path) -> Result<&str> {
    let text = validate_executable_utf8(executable)?;
    ensure!(
        text.starts_with('/'),
        "Autostart executable path must be absolute"
    );
    Ok(text)
}

fn validate_label(label: &str) -> Result<()> {
    ensure!(
        !label.is_empty()
            && label.len() <= 128
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')),
        "Invalid LaunchAgent label"
    );
    Ok(())
}

/// Formats an XDG autostart `.desktop` entry using the same Desktop Entry + `env`
/// escaping rules as `packaging/linux/install.sh`.
pub fn format_linux_autostart_desktop(executable: &Path) -> Result<String> {
    let text = validate_posix_executable(executable)?;
    let mut quoted = String::with_capacity(text.len() + 8);
    quoted.push('"');
    for ch in text.chars() {
        match ch {
            '\\' | '"' | '`' | '$' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    let escaped = quoted.replace('\\', "\\\\");
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=XCast\n\
         Comment=Local-first desktop launcher\n\
         Exec=/usr/bin/env {escaped}\n\
         Icon=cc.corrin.xcast\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    ))
}

pub fn write_linux_autostart_in(dir: &Path, executable: &Path) -> Result<PathBuf> {
    let desktop = format_linux_autostart_desktop(executable)?;
    atomic_write(dir, LINUX_DESKTOP_FILENAME, desktop.as_bytes(), 0o644)
}

pub fn remove_linux_autostart_in(dir: &Path) -> Result<()> {
    remove_if_present(&dir.join(LINUX_DESKTOP_FILENAME))
}

fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

pub fn format_macos_launch_agent(label: &str, executable: &Path) -> Result<String> {
    validate_label(label)?;
    let text = validate_posix_executable(executable)?;
    let escaped_label = escape_xml(label);
    let escaped_exe = escape_xml(text);
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{escaped_label}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{escaped_exe}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         \t<key>KeepAlive</key>\n\
         \t<false/>\n\
         </dict>\n\
         </plist>\n"
    ))
}

pub fn write_macos_launch_agent_in(dir: &Path, label: &str, executable: &Path) -> Result<PathBuf> {
    let plist = format_macos_launch_agent(label, executable)?;
    atomic_write(dir, &format!("{label}.plist"), plist.as_bytes(), 0o644)
}

pub fn remove_macos_launch_agent_in(dir: &Path, label: &str) -> Result<()> {
    validate_label(label)?;
    remove_if_present(&dir.join(format!("{label}.plist")))
}

fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("Remove {}", path.display())),
    }
}

#[cfg(target_os = "linux")]
fn linux_autostart_dir() -> Result<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".config"))
        })
        .context("HOME or XDG_CONFIG_HOME is required for autostart")?;
    Ok(config.join("autostart"))
}

#[cfg(target_os = "macos")]
fn macos_launch_agents_dir() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("HOME is required for autostart")?;
    Ok(PathBuf::from(home).join("Library").join("LaunchAgents"))
}

#[cfg(target_os = "windows")]
fn windows_startup_shortcut() -> Result<PathBuf> {
    let appdata = std::env::var_os("APPDATA").context("APPDATA is required for autostart")?;
    Ok(PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup")
        .join("XCast.lnk"))
}

pub fn set_autostart(enabled: bool, executable: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let dir = linux_autostart_dir()?;
        if enabled {
            write_linux_autostart_in(&dir, executable)?;
        } else {
            remove_linux_autostart_in(&dir)?;
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let dir = macos_launch_agents_dir()?;
        if enabled {
            write_macos_launch_agent_in(&dir, MACOS_LAUNCH_AGENT_LABEL, executable)?;
        } else {
            remove_macos_launch_agent_in(&dir, MACOS_LAUNCH_AGENT_LABEL)?;
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let shortcut = windows_startup_shortcut()?;
        if enabled {
            ensure!(
                executable.is_absolute(),
                "Autostart executable path must be absolute"
            );
            validate_executable_utf8(executable)?;
            if let Some(parent) = shortcut.parent() {
                fs::create_dir_all(parent).with_context(|| format!("Create {}", parent.display()))?;
            }
            let script = "$ErrorActionPreference = 'Stop'; \
                $Shell = New-Object -ComObject WScript.Shell; \
                $Shortcut = $Shell.CreateShortcut($env:XCAST_AUTOSTART_LNK); \
                $Shortcut.TargetPath = $env:XCAST_AUTOSTART_EXE; \
                $Working = Split-Path -Parent $env:XCAST_AUTOSTART_EXE; \
                if ($Working) { $Shortcut.WorkingDirectory = $Working }; \
                $Shortcut.IconLocation = \"$($env:XCAST_AUTOSTART_EXE),0\"; \
                $Shortcut.Save()";
            crate::catalog::run_windows_powershell_env(
                script,
                &[
                    ("XCAST_AUTOSTART_EXE", executable.as_os_str()),
                    ("XCAST_AUTOSTART_LNK", shortcut.as_os_str()),
                ],
            )?;
        } else {
            remove_if_present(&shortcut)?;
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (enabled, executable);
        anyhow::bail!("Start at login is not supported on this platform")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_round_trip_reject_unknown_or_oversized_settings() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()).unwrap(), LifecycleSettings::default());
        assert!(load(dir.path()).unwrap().close_to_background);
        assert!(!load(dir.path()).unwrap().autostart);

        let updated = LifecycleSettings {
            close_to_background: false,
            autostart: true,
        };
        save(dir.path(), &updated).unwrap();
        assert_eq!(load(dir.path()).unwrap(), updated);

        fs::write(settings_path(dir.path()), br#"{"unknown":true}"#).unwrap();
        assert!(load(dir.path()).is_err());

        fs::write(settings_path(dir.path()), vec![b' '; 4097]).unwrap();
        assert!(load(dir.path()).is_err());
    }

    #[test]
    fn linux_autostart_escapes_special_characters_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let special = Path::new(r#"/opt/x cast/$money/%u/\lit/"quote"/xcast-launcher"#);
        let written = write_linux_autostart_in(dir.path(), special).unwrap();
        let text = fs::read_to_string(&written).unwrap();
        assert!(text.contains(
            r#"Exec=/usr/bin/env "/opt/x cast/\\$money/%%u/\\\\lit/\\"quote\\"/xcast-launcher""#
        ));
        assert!(text.contains("X-GNOME-Autostart-enabled=true\n"));
        assert!(write_linux_autostart_in(dir.path(), Path::new("relative/xcast")).is_err());
        assert!(write_linux_autostart_in(dir.path(), Path::new("/tmp/bad\npath")).is_err());

        remove_linux_autostart_in(dir.path()).unwrap();
        assert!(!written.exists());
        remove_linux_autostart_in(dir.path()).unwrap();
    }

    #[test]
    fn macos_launch_agent_escapes_xml_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let exe = Path::new("/Applications/XCast & Tools/<test>'\"/xcast-launcher");
        let written = write_macos_launch_agent_in(dir.path(), MACOS_LAUNCH_AGENT_LABEL, exe).unwrap();
        let text = fs::read_to_string(&written).unwrap();
        assert!(text.contains("<string>cc.corrin.xcast.launcher</string>"));
        assert!(text.contains(
            "<string>/Applications/XCast &amp; Tools/&lt;test&gt;&apos;&quot;/xcast-launcher</string>"
        ));
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(write_macos_launch_agent_in(dir.path(), "../bad", Path::new("/tmp/x")).is_err());
        assert!(write_macos_launch_agent_in(dir.path(), MACOS_LAUNCH_AGENT_LABEL, Path::new("rel")).is_err());

        remove_macos_launch_agent_in(dir.path(), MACOS_LAUNCH_AGENT_LABEL).unwrap();
        assert!(!written.exists());
        remove_macos_launch_agent_in(dir.path(), MACOS_LAUNCH_AGENT_LABEL).unwrap();
    }
}
