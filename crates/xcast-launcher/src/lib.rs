//! Platform catalog and safe local actions, independent of the GUI/event loop.
mod catalog;
mod hash;
pub mod icons;
pub mod instance;
pub mod lifecycle;
pub mod platform_ops;
pub mod tray;
pub mod window_tiling;
use anyhow::{bail, ensure, Context, Result};
pub use catalog::{scan_applications, Catalog};
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "windows"))]
use std::process::Command;
use xcast_core::{Entry, EntryKind};

pub fn validate_local_entry(entry: &Entry) -> Result<()> {
    ensure!(!entry.title.trim().is_empty(), "Title is required");
    ensure!(entry.title.len() <= 1024, "Title is too long");
    ensure!(entry.target.len() <= 1024 * 1024, "Content exceeds 1 MiB");
    match entry.kind {
        EntryKind::Quicklink => {
            let probe = xcast_core::quicklink_template_probe(&entry.target)?;
            validate_quicklink_target(&probe)?;
        }
        EntryKind::Note | EntryKind::Snippet => {}
        _ => bail!("Unsupported local entry kind"),
    }
    Ok(())
}

pub fn expand_quicklink_local_path(target: &str) -> Result<Option<PathBuf>> {
    ensure!(target.len() <= 1024 * 1024, "Content exceeds 1 MiB");
    ensure!(
        !target.chars().any(char::is_control),
        "Quicklink path cannot contain control characters"
    );
    if target == "~" || target.starts_with("~/") || target.starts_with("~\\") {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .context("Could not resolve home directory for Quicklink path")?;
        let rest = target.strip_prefix("~/")
            .or_else(|| target.strip_prefix("~\\"))
            .unwrap_or("");
        return Ok(Some(if rest.is_empty() { home } else { home.join(rest) }));
    }
    let bytes = target.as_bytes();
    let windows_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    if target.starts_with('/') || windows_drive {
        ensure!(
            !target.starts_with('-'),
            "Quicklink target cannot start with '-'"
        );
        return Ok(Some(PathBuf::from(target)));
    }
    Ok(None)
}

fn validate_quicklink_url(target: &str) -> Result<()> {
    ensure!(target.len() <= 1024 * 1024, "Content exceeds 1 MiB");
    ensure!(
        target
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty() && !rest.starts_with('/')),
        "URL requires an authority"
    );
    let url = url::Url::parse(target).context("Invalid URL")?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && !target.chars().any(|c| c.is_whitespace() || c.is_control()),
        "Quicklinks require an http:// or https:// URL without whitespace"
    );
    Ok(())
}

fn validate_quicklink_target(target: &str) -> Result<()> {
    if expand_quicklink_local_path(target)?.is_some() {
        return Ok(());
    }
    validate_quicklink_url(target)
}

pub fn validate_open_with(app: &str) -> Result<String> {
    let trimmed = app.trim();
    ensure!(
        !trimmed.is_empty()
            && trimmed.len() <= 512
            && !trimmed.starts_with('-')
            && !trimmed.chars().any(char::is_control),
        "invalid Quicklink Open With application: {app}"
    );
    Ok(trimmed.to_owned())
}

pub fn launch_application(entry: &Entry) -> Result<()> {
    ensure!(entry.kind == EntryKind::Application, "Not an application");
    #[cfg(target_os = "linux")]
    {
        let path = Path::new(&entry.target);
        ensure!(
            path.is_absolute()
                && path.extension().is_some_and(|v| v == "desktop")
                && path.is_file(),
            "Application shortcut is missing"
        );
        // GIO implements Desktop Entry Exec field codes; never feed that field to a shell.
        let status = Command::new("gio")
            .arg("launch")
            .arg(path)
            .status()
            .context("Launch application with gio")?;
        ensure!(status.success(), "GIO could not launch this application");
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(app_id) = entry.target.strip_prefix("shell:AppsFolder\\") {
            ensure!(
                !app_id.is_empty() && !app_id.chars().any(char::is_control),
                "Invalid Windows application ID"
            );
            return shell_open(&entry.target);
        }
        let path = Path::new(&entry.target);
        ensure!(
            path.is_absolute()
                && path.is_file()
                && path.extension().is_some_and(
                    |v| v.eq_ignore_ascii_case("lnk") || v.eq_ignore_ascii_case("appref-ms")
                ),
            "Application shortcut is missing"
        );
        shell_open(&entry.target)
    }
    #[cfg(target_os = "macos")]
    {
        ensure!(Path::new(&entry.target).is_dir(), "Application is missing");
        let status = Command::new("/usr/bin/open")
            .args(["-a", &entry.target])
            .status()?;
        ensure!(status.success(), "Application could not be opened");
        Ok(())
    }
}

pub fn open_quicklink(entry: &Entry) -> Result<()> {
    open_quicklink_with(entry, None)
}

pub fn open_quicklink_with(entry: &Entry, open_with: Option<&str>) -> Result<()> {
    ensure!(entry.kind == EntryKind::Quicklink, "Not a quicklink");
    ensure!(!entry.title.trim().is_empty(), "Title is required");
    ensure!(entry.title.len() <= 1024, "Title is too long");
    let app = open_with
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(validate_open_with)
        .transpose()?;
    let resolved = if let Some(path) = expand_quicklink_local_path(&entry.target)? {
        ensure!(path.exists(), "Quicklink target path does not exist");
        path.to_string_lossy().into_owned()
    } else {
        validate_quicklink_url(&entry.target)?;
        entry.target.clone()
    };
    #[cfg(target_os = "windows")]
    {
        if let Some(app) = app {
            let status = std::process::Command::new(&app)
                .arg(&resolved)
                .status()
                .with_context(|| format!("Open Quicklink with {app}"))?;
            ensure!(status.success(), "Application {app} could not open the target");
            return Ok(());
        }
        shell_open(&resolved)
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("/usr/bin/open");
        if let Some(ref app) = app {
            cmd.args(["-a", app]);
        }
        let status = cmd.arg(&resolved).status().context("Open Quicklink")?;
        ensure!(status.success(), "The target could not be opened");
        Ok(())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let status = if let Some(ref app) = app {
            let app_path = Path::new(app);
            if app_path.is_absolute() && app_path.extension().is_some_and(|e| e == "desktop") {
                Command::new("gio")
                    .arg("launch")
                    .arg(app_path)
                    .arg(&resolved)
                    .status()
                    .with_context(|| format!("Open Quicklink with {app}"))?
            } else {
                Command::new(app)
                    .arg(&resolved)
                    .status()
                    .with_context(|| format!("Open Quicklink with {app}"))?
            }
        } else {
            Command::new("xdg-open")
                .arg(&resolved)
                .status()
                .context("Open Quicklink")?
        };
        ensure!(status.success(), "The target could not be opened");
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn shell_open(target: &str) -> Result<()> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    ensure!(!target.contains('\0'), "Invalid shell target");
    let target: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    // Shell handlers may need COM on the background launch thread.
    let initialized = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    ensure!(
        initialized >= 0,
        "Cannot initialize Windows shell ({initialized})"
    );
    // ShellExecute preserves the shortcut's working directory/arguments without cmd.exe interpolation.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    unsafe {
        CoUninitialize();
    }
    ensure!(
        result as isize > 32,
        "Windows could not open the selected target ({})",
        result as isize
    );
    Ok(())
}

pub fn open_ai_configuration() -> Result<PathBuf> {
    let path = xcast_core::ai::init()?;
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(not(target_os = "windows"))]
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("/usr/bin/open")
    } else {
        std::process::Command::new("xdg-open")
    };
    #[cfg(target_os = "macos")]
    command.arg("-t");
    command.arg(&path).spawn().context("Open AI configuration")?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quicklink_templates_and_final_targets_have_separate_validation() {
        let mut entry = Entry { id: "q".into(), kind: EntryKind::Quicklink, title: "Search".into(), subtitle: String::new(), target: r#"https://example.test/?q={argument name="Query" default="tea & 🍵"}"#.into() };
        assert!(validate_local_entry(&entry).is_ok());
        let mut choices = entry.clone();
        choices.target = r#"https://example.test/?q={argument options="雪 &%, tea"}"#.into();
        assert!(validate_local_entry(&choices).is_ok());
        choices.target = r#"https://example.test/?q={argument options="tea,,coffee"}"#.into();
        assert!(validate_local_entry(&choices).is_err());
        choices.target = r#"https://example.test/?q={snippet name="Saved Search"}&date={date format="yyyy MM"}"#.into();
        assert!(validate_local_entry(&choices).is_ok());
        choices.target = r#"{snippet name="Saved URL" | raw}"#.into();
        assert!(validate_local_entry(&choices).is_err());
        assert!(validate_quicklink_url(&entry.target).is_err());
        let rendered = xcast_core::render_quicklink_arguments(&entry.target, &[String::new()]).unwrap();
        assert_eq!(rendered, "https://example.test/?q=tea%20%26%20%F0%9F%8D%B5");
        assert!(validate_quicklink_url(&rendered).is_ok());
        for invalid in [r#"https://example.test/{argument name="x""#, "https://example.test/a b", r#"javascript:{argument name="x"}"#] {
            entry.target = invalid.into();
            assert!(validate_local_entry(&entry).is_err(), "{invalid}");
        }
        assert!(validate_quicklink_url("file:///tmp/test").is_err());
        assert!(validate_quicklink_url(&format!("https://example.test/{}", "x".repeat(1024 * 1024))).is_err());
    }
    #[test]
    fn local_forms_reject_executable_urls_and_invalid_content() {
        let mut entry = Entry {
            id: "test".into(),
            kind: EntryKind::Quicklink,
            title: "Link".into(),
            subtitle: String::new(),
            target: "https://example.test/a?q=one&b=two".into(),
        };
        assert!(validate_local_entry(&entry).is_ok());
        for target in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https:///",
            "https://?bad",
            "https://#bad",
            "https://example.test/\0",
            "https://example.test/\ncmd",
        ] {
            entry.target = target.into();
            assert!(validate_local_entry(&entry).is_err(), "{target}");
        }
        entry.kind = EntryKind::Note;
        entry.target = "private note".into();
        assert!(validate_local_entry(&entry).is_ok());
        entry.title = " ".into();
        assert!(validate_local_entry(&entry).is_err());
    }

    #[test]
    fn quicklink_supports_local_paths_tilde_expansion_and_open_with_validation() {
        let tilde_entry = Entry {
            id: "link:docs".into(),
            kind: EntryKind::Quicklink,
            title: "Documents".into(),
            subtitle: String::new(),
            target: "~/Documents".into(),
        };
        assert!(validate_local_entry(&tilde_entry).is_ok());
        assert!(expand_quicklink_local_path("~/My Docs/notes.md").unwrap().is_some());
        assert!(expand_quicklink_local_path("/tmp/xcast local").unwrap().is_some());
        assert!(expand_quicklink_local_path("C:\\Users\\xcast").unwrap().is_some());
        assert!(expand_quicklink_local_path("file:///tmp/bad").unwrap().is_none());
        let templated = Entry {
            target: r#"~/Projects/{argument name="repo"}"#.into(),
            ..tilde_entry
        };
        assert!(validate_local_entry(&templated).is_ok());

        assert_eq!(validate_open_with(" Safari ").unwrap(), "Safari");
        assert!(validate_open_with("-a").is_err());
        assert!(validate_open_with("bad\0app").is_err());
        assert!(validate_open_with("").is_err());
    }
}
