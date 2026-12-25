#[cfg(any(target_os = "linux", test))]
use std::collections::BTreeMap;
use std::collections::HashMap;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use xcast_core::{Entry, EntryKind};

#[derive(Default)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
    pub icons: HashMap<String, String>,
}

pub fn scan_applications(language: &str) -> Catalog {
    #[cfg(target_os = "linux")]
    {
        linux_catalog(
            &linux_roots(),
            language,
            &std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        )
    }
    #[cfg(target_os = "windows")]
    {
        let _ = language;
        windows_catalog()
    }
    #[cfg(target_os = "macos")]
    {
        let _ = language;
        let mut roots = vec![
            (PathBuf::from("/Applications"), true, false),
            (PathBuf::from("/System/Applications"), true, false),
            (PathBuf::from("/System/Library/CoreServices/Applications"), true, false),
            // Non-recursive and Info.plist-filtered so internal agents/helpers stay out of search.
            (PathBuf::from("/System/Library/CoreServices"), false, true),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            roots.push((PathBuf::from(home).join("Applications"), true, false));
        }
        scan_macos_roots(&roots)
    }
}

#[cfg(any(target_os = "macos", test))]
fn scan_macos_roots(roots: &[(PathBuf, bool, bool)]) -> Catalog {
    let mut catalog = Catalog::default();
    for (root, recursive, filter_core_services) in roots {
        collect_files_with_limit(
            root,
            root,
            0,
            (!recursive).then_some(0),
            &mut catalog,
            &mut |path, _, output| {
                if path.extension().is_some_and(|v| v == "app") {
                    if *filter_core_services
                        && !xcast_core::is_launchable_macos_core_service_bundle(path)
                    {
                        return true;
                    }
                    output.entries.push(app(
                        format!("mac:{}", path.display()),
                        path.file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        path.to_string_lossy().into_owned(),
                    ));
                    true
                } else {
                    false
                }
            },
        );
    }
    catalog
}

fn app(id: String, title: String, target: String) -> Entry {
    Entry {
        id,
        kind: EntryKind::Application,
        title,
        subtitle: target.clone(),
        target,
    }
}

#[cfg(any(target_os = "linux", target_os = "windows", test))]
fn collect_files(
    root: &Path,
    dir: &Path,
    depth: usize,
    output: &mut Catalog,
    visit: &mut impl FnMut(&Path, &Path, &mut Catalog) -> bool,
) {
    collect_files_with_limit(root, dir, depth, None, output, visit);
}

fn collect_files_with_limit(
    root: &Path,
    dir: &Path,
    depth: usize,
    max_depth: Option<usize>,
    output: &mut Catalog,
    visit: &mut impl FnMut(&Path, &Path, &mut Catalog) -> bool,
) {
    if depth > 16 || output.entries.len() >= 20_000 {
        output
            .warnings
            .push(format!("Application scan limit: {}", dir.display()));
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            output.warnings.push(format!("{}: {error}", dir.display()));
            return;
        }
    };
    // Stable traversal makes precedence and duplicate selection repeatable.
    let mut entries: Vec<_> = entries
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => {
                output.warnings.push(error.to_string());
                None
            }
        })
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if output.entries.len() >= 20_000 {
            output
                .warnings
                .push("Application scan limit reached".into());
            break;
        }
        let path = entry.path();
        if visit(&path, root, output) {
            continue;
        }
        if max_depth.is_none_or(|limit| depth < limit)
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            collect_files_with_limit(root, &path, depth + 1, max_depth, output, visit);
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_roots() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    let mut roots = vec![data.join("applications")];
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    roots.extend(
        std::env::split_paths(&dirs)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("applications")),
    );
    roots
}

#[cfg(any(target_os = "linux", test))]
fn linux_catalog(roots: &[PathBuf], language: &str, desktop: &str) -> Catalog {
    let mut output = Catalog::default();
    let mut seen = HashSet::new();
    for root in roots {
        collect_files(root, root, 0, &mut output, &mut |path, root, output| {
            if path.extension().is_none_or(|v| v != "desktop") {
                return false;
            }
            let id = path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "-");
            if !seen.insert(id.clone()) {
                return true;
            }
            match read_desktop(path) {
                Ok(text) => {
                    if let Some(info) = desktop_entry_info(&text, language, desktop) {
                        let id = format!("linux:{id}");
                        if let Some(icon) = info.icon {
                            output.icons.insert(id.clone(), icon);
                        }
                        output.entries.push(app(
                            id,
                            info.name,
                            path.to_string_lossy().into_owned(),
                        ));
                    }
                }
                Err(error) => output.warnings.push(format!("{}: {error}", path.display())),
            }
            true
        });
    }
    output
}

#[cfg(any(target_os = "linux", test))]
fn read_desktop(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(256 * 1024 + 1)
        .read_to_string(&mut text)?;
    if text.len() > 256 * 1024 {
        return Err(std::io::Error::other("Desktop entry exceeds 256 KiB"));
    }
    Ok(text)
}

#[cfg(any(target_os = "linux", test))]
struct DesktopEntryInfo {
    name: String,
    icon: Option<String>,
}

#[cfg(any(target_os = "linux", test))]
fn desktop_entry_info(text: &str, language: &str, desktop: &str) -> Option<DesktopEntryInfo> {
    let mut in_entry = false;
    let mut values = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|s| !s.starts_with('#')) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry {
            if let Some((key, value)) = line.split_once('=') {
                values.insert(key.trim(), value.trim());
            }
        }
    }
    if values.get("Type") != Some(&"Application")
        || ["Hidden", "NoDisplay"]
            .iter()
            .any(|k| values.get(k) == Some(&"true"))
    {
        return None;
    }
    if !values.contains_key("Exec") && values.get("DBusActivatable") != Some(&"true") {
        return None;
    }
    let matches_desktop = |value: &&str| {
        value
            .split(';')
            .any(|name| !name.is_empty() && desktop.split(':').any(|active| active == name))
    };
    if values
        .get("OnlyShowIn")
        .is_some_and(|v| !matches_desktop(v))
        || values.get("NotShowIn").is_some_and(matches_desktop)
    {
        return None;
    }
    if values
        .get("TryExec")
        .is_some_and(|command| !executable_exists(command))
    {
        return None;
    }
    let locale = language
        .split('.')
        .next()
        .unwrap_or(language)
        .replace('-', "_");
    let short = locale.split('_').next().unwrap_or(&locale);
    let name = values
        .get(format!("Name[{locale}]").as_str())
        .or_else(|| values.get(format!("Name[{short}]").as_str()))
        .or_else(|| values.get("Name"))?;
    let name = name
        .replace("\\s", " ")
        .replace("\\n", " ")
        .replace("\\t", " ")
        .replace("\\r", " ")
        .replace("\\\\", "\\");
    if name.trim().is_empty() {
        return None;
    }
    let icon = values
        .get("Icon")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    Some(DesktopEntryInfo { name, icon })
}

#[cfg(any(target_os = "linux", test))]
fn executable_exists(command: &str) -> bool {
    let executable = |p: &Path| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            p.is_file()
        }
    };
    if command.contains('/') {
        return Path::new(command).is_absolute() && executable(Path::new(command));
    }
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| executable(&dir.join(command)))
    })
}

#[cfg(target_os = "windows")]
pub(crate) fn run_windows_powershell(script: &str, input: Option<&Path>) -> anyhow::Result<Vec<u8>> {
    let vars: Vec<(&str, &std::ffi::OsStr)> = input
        .into_iter()
        .map(|path| ("XCAST_POWERSHELL_INPUT", path.as_os_str()))
        .collect();
    run_windows_powershell_env(script, &vars)
}

#[cfg(target_os = "windows")]
pub(crate) fn run_windows_powershell_env(
    script: &str,
    vars: &[(&str, &std::ffi::OsStr)],
) -> anyhow::Result<Vec<u8>> {
    use std::{
        io::Read,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::Duration,
    };
    let mut command = Command::new("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    for (key, value) in vars {
        command.env(key, value);
    }
    let mut child = command
        .creation_flags(0x08000000)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout
            .by_ref()
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = tx.send(result);
    });
    let stderr = child.stderr.take().unwrap();
    let (stderr_tx, stderr_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr
            .take(64 * 1024)
            .read_to_end(&mut bytes);
        let _ = stderr_tx.send(bytes);
    });
    let received = rx.recv_timeout(Duration::from_secs(8));
    if received.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        let detail = stderr_rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
        anyhow::bail!(
            "Windows PowerShell process timed out: {}",
            String::from_utf8_lossy(&detail).trim()
        );
    }
    let bytes = match received? {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error.into());
        }
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.into());
            }
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Windows PowerShell process did not exit");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if !status.success() {
        let detail = stderr_rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
        anyhow::bail!(
            "Windows PowerShell process failed: {}",
            String::from_utf8_lossy(&detail).trim()
        );
    }
    anyhow::ensure!(bytes.len() <= 4 * 1024 * 1024, "Windows PowerShell output exceeded 4 MiB");
    Ok(bytes)
}

#[cfg(target_os = "windows")]
fn windows_catalog() -> Catalog {
    let mut output = Catalog::default();
    // Get-StartApps includes packaged/UWP apps as well as registered Win32 applications.
    let scan = (|| -> anyhow::Result<Vec<Entry>> {
        let bytes = run_windows_powershell(
            "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[System.Text.UTF8Encoding]::new(); ConvertTo-Json -InputObject @(Get-StartApps | Select-Object Name,AppID) -Compress",
            None,
        )?;
        parse_windows_apps(&bytes)
    })();
    match scan {
        Ok(entries) => output.entries = entries,
        Err(error) => output.warnings.push(error.to_string()),
    }
    let mut titles: HashSet<_> = output
        .entries
        .iter()
        .map(|entry| entry.title.to_lowercase())
        .collect();
    for key in ["APPDATA", "PROGRAMDATA"] {
        if let Some(base) = std::env::var_os(key) {
            let root = PathBuf::from(base).join("Microsoft/Windows/Start Menu/Programs");
            collect_files(&root, &root, 0, &mut output, &mut |path, _, output| {
                if !path.extension().is_some_and(|v| {
                    v.eq_ignore_ascii_case("lnk") || v.eq_ignore_ascii_case("appref-ms")
                }) {
                    return false;
                }
                let name = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                if titles.insert(name.to_lowercase()) {
                    output.entries.push(app(
                        format!("windows:{}", path.display()),
                        name,
                        path.to_string_lossy().into_owned(),
                    ));
                }
                true
            });
        }
    }
    output.icons = windows_icon_sources(&output.entries);
    output
}

#[cfg(any(target_os = "windows", test))]
fn windows_icon_sources(entries: &[Entry]) -> HashMap<String, String> {
    entries
        .iter()
        .map(|entry| (entry.id.clone(), entry.target.clone()))
        .collect()
}

#[cfg(any(target_os = "windows", test))]
fn parse_windows_apps(bytes: &[u8]) -> anyhow::Result<Vec<Entry>> {
    #[derive(serde::Deserialize)]
    struct WindowsApp {
        #[serde(rename = "Name")]
        name: String,
        #[serde(rename = "AppID")]
        id: String,
    }
    let apps: Vec<WindowsApp> = serde_json::from_slice(bytes)?;
    let mut seen = HashSet::new();
    Ok(apps
        .into_iter()
        .filter(|app| {
            !app.name.trim().is_empty()
                && !app.id.is_empty()
                && !app.id.chars().any(char::is_control)
                && seen.insert(app.id.clone())
        })
        .map(|a| {
            app(
                format!("windows:{}", a.id),
                a.name,
                format!("shell:AppsFolder\\{}", a.id),
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_entry_preserves_icon_source() {
        let text = "[Desktop Entry]\nType=Application\nName=Fixture\nIcon=fixture-icon\nExec=fixture\n";
        let parsed = desktop_entry_info(text, "en", "GNOME").unwrap();
        assert_eq!(parsed.name, "Fixture");
        assert_eq!(parsed.icon.as_deref(), Some("fixture-icon"));
    }

    #[test]
    fn linux_localization_visibility_and_precedence() {
        let root = tempfile::tempdir().unwrap();
        let user = root.path().join("user");
        let system = root.path().join("system");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(system.join("nested")).unwrap();
        let desktop = "[Desktop Entry]\nType=Application\nName=Editor\nName[zh_CN]=编辑器\nName[ja]=エディタ\nExec=editor %U\n";
        std::fs::write(user.join("editor.desktop"), desktop).unwrap();
        std::fs::write(
            system.join("editor.desktop"),
            desktop.replace("Editor", "Duplicate"),
        )
        .unwrap();
        std::fs::write(
            user.join("removed.desktop"),
            "[Desktop Entry]\nHidden=true\n",
        )
        .unwrap();
        std::fs::write(system.join("removed.desktop"), desktop).unwrap();
        std::fs::write(
            system.join("nested/other.desktop"),
            desktop.replace("Editor", "Other"),
        )
        .unwrap();
        let catalog = linux_catalog(&[user, system], "zh-CN", "GNOME");
        assert!(catalog.warnings.is_empty());
        assert_eq!(catalog.entries.len(), 2);
        assert_eq!(catalog.entries[0].title, "编辑器");
        assert_eq!(catalog.entries[1].id, "linux:nested-other.desktop");
        assert_eq!(desktop_entry_info(desktop, "ja-JP", "GNOME").unwrap().name, "エディタ");
        for extra in [
            "NoDisplay=true",
            "Hidden=true",
            "OnlyShowIn=KDE;",
            "NotShowIn=GNOME;",
            "TryExec=/xcast/missing/program",
        ] {
            assert!(
                desktop_entry_info(&format!("{desktop}{extra}\n"), "en", "GNOME").is_none(),
                "{extra}"
            );
        }
        assert!(
            desktop_entry_info(&format!("{desktop}OnlyShowIn=GNOME;"), "en", "GNOME:Unity").is_some()
        );
    }
    #[test]
    fn windows_app_ids_are_structured_not_shell_code() {
        let entries = parse_windows_apps(br#"[{"Name":"Editor & Notes","AppID":"Pkg!App"},{"Name":"Duplicate","AppID":"Pkg!App"},{"Name":"Bad","AppID":"bad\napp"}]"#).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].target, "shell:AppsFolder\\Pkg!App");
        let icons = windows_icon_sources(&entries);
        assert_eq!(icons.get(&entries[0].id), Some(&entries[0].target));
        assert!(parse_windows_apps(b"broken").is_err());
        assert!(parse_windows_apps(b"[]").unwrap().is_empty());
        assert_eq!(
            parse_windows_apps(br#"[{"Name":"Editor","AppID":"app"}]"#)
                .unwrap()
                .len(),
            1
        );
    }
    #[cfg(unix)]
    #[test]
    fn scan_does_not_follow_directory_symlink_loops() {
        let root = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(root.path(), root.path().join("loop")).unwrap();
        let catalog = linux_catalog(&[root.path().to_path_buf()], "en", "GNOME");
        assert!(catalog.entries.is_empty());
        assert!(catalog.warnings.is_empty());
    }
    #[test]
    fn macos_non_recursive_core_services_skips_nested_helpers_without_warnings() {
        let temp = tempfile::tempdir().unwrap();
        let core_services = temp.path().join("CoreServices");
        let apps = core_services.join("Applications");
        let write_plist = |app_dir: PathBuf, body: &str| {
            let contents = app_dir.join("Contents");
            std::fs::create_dir_all(&contents).unwrap();
            std::fs::write(
                contents.join("Info.plist"),
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>{body}</dict></plist>"#
                ),
            )
            .unwrap();
        };
        write_plist(
            core_services.join("Finder.app"),
            "<key>CFBundleExecutable</key><string>Finder</string><key>CFBundleIconFile</key><string>Finder</string>",
        );
        write_plist(
            core_services.join("ControlCenter.app"),
            "<key>CFBundleExecutable</key><string>ControlCenter</string><key>CFBundleIconName</key><string>AppIcon</string><key>LSUIElement</key><true/>",
        );
        write_plist(
            core_services.join("rcd.app"),
            "<key>CFBundleExecutable</key><string>rcd</string>",
        );
        std::fs::create_dir_all(core_services.join("Subdir/Helper.app")).unwrap();
        std::fs::create_dir_all(core_services.join("Foo.bundle/Contents/Support/Agent.app"))
            .unwrap();
        std::fs::create_dir_all(apps.join("Utility.app")).unwrap();

        let catalog = scan_macos_roots(&[(apps, true, false), (core_services, false, true)]);
        let titles: Vec<_> = catalog.entries.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["Utility", "Finder"]);
        assert!(catalog.warnings.is_empty());
    }
}
