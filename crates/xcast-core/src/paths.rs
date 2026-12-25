use std::{ffi::OsString, io::Read, path::{Path, PathBuf}};

const MAX_INFO_PLIST_BYTES: u64 = 512 * 1024;

pub fn default_db_path() -> PathBuf {
    data_directory(std::env::consts::OS, |key| std::env::var_os(key)).join("xcast.sqlite")
}

fn data_directory(os: &str, env: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    let value = |key| env(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(path) = value("XCAST_DATA_DIR") {
        return path;
    }
    if os == "windows" {
        return value("LOCALAPPDATA")
            .or_else(|| value("APPDATA"))
            .unwrap_or_else(|| {
                value("USERPROFILE")
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("AppData/Local")
            })
            .join("XCast");
    }
    let home = value("HOME").unwrap_or_else(|| PathBuf::from("."));
    if os == "macos" {
        return home.join("Library/Application Support/XCast");
    }
    value("XDG_DATA_HOME")
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"))
        .join("xcast")
}

/// Returns true only for top-level macOS `/System/Library/CoreServices/*.app` bundles
/// that behave like user-launchable GUI apps (not UI agents, background helpers, or iconless services).
pub fn is_launchable_macos_core_service_bundle(bundle_path: &Path) -> bool {
    let plist_path = bundle_path.join("Contents/Info.plist");
    let Ok(file) = std::fs::File::open(&plist_path) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file
        .take(MAX_INFO_PLIST_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_INFO_PLIST_BYTES
    {
        return false;
    }
    if bytes.starts_with(b"bplist") {
        #[cfg(target_os = "macos")]
        {
            let Ok(output) = std::process::Command::new("/usr/bin/plutil")
                .args(["-convert", "xml1", "-o", "-", "--"])
                .arg(&plist_path)
                .output()
            else {
                return false;
            };
            if !output.status.success() || output.stdout.len() as u64 > MAX_INFO_PLIST_BYTES * 4 {
                return false;
            }
            let Ok(xml) = std::str::from_utf8(&output.stdout) else {
                return false;
            };
            return is_launchable_macos_core_service_plist_xml(xml);
        }
        #[cfg(not(target_os = "macos"))]
        {
            return false;
        }
    }
    let Ok(xml) = std::str::from_utf8(&bytes) else {
        return false;
    };
    is_launchable_macos_core_service_plist_xml(xml)
}

fn plist_string_is_truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes"
    )
}

fn is_launchable_macos_core_service_plist_xml(xml: &str) -> bool {
    let mut dict_depth: usize = 0;
    let mut array_depth: usize = 0;
    let mut pending_key: Option<String> = None;
    let mut has_executable = false;
    let mut has_icon = false;
    let mut rest = xml;

    while let Some(lt) = rest.find('<') {
        rest = &rest[lt..];
        if rest.starts_with("<!--") {
            let Some(end) = rest[4..].find("-->") else {
                return false;
            };
            rest = &rest[4 + end + 3..];
            continue;
        }
        if rest.starts_with("<?") {
            let Some(end) = rest[2..].find("?>") else {
                return false;
            };
            rest = &rest[2 + end + 2..];
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let Some(end) = rest[9..].find("]]>") else {
                return false;
            };
            rest = &rest[9 + end + 3..];
            continue;
        }
        if rest.starts_with("<!") {
            let Some(gt) = rest.find('>') else {
                return false;
            };
            rest = &rest[gt + 1..];
            continue;
        }
        let Some(gt) = rest.find('>') else {
            return false;
        };
        let raw_tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        let tag = raw_tag.trim();
        if tag.is_empty() {
            continue;
        }
        let is_close = tag.starts_with('/');
        let is_self_close = !is_close && tag.ends_with('/');
        let name = tag
            .trim_start_matches('/')
            .trim_end_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("");
        let top_level = dict_depth == 1 && array_depth == 0;

        match (name, is_close, is_self_close) {
            ("dict", false, false) => {
                if top_level {
                    pending_key = None;
                }
                dict_depth += 1;
            }
            ("dict", true, _) => {
                dict_depth = dict_depth.saturating_sub(1);
                if dict_depth == 1 && array_depth == 0 {
                    pending_key = None;
                }
            }
            ("dict", false, true) => {
                if top_level {
                    pending_key = None;
                }
            }
            ("array", false, false) => {
                if top_level {
                    pending_key = None;
                }
                array_depth += 1;
            }
            ("array", true, _) => {
                array_depth = array_depth.saturating_sub(1);
                if dict_depth == 1 && array_depth == 0 {
                    pending_key = None;
                }
            }
            ("array", false, true) => {
                if top_level {
                    pending_key = None;
                }
            }
            ("key", false, false) => {
                let Some(end) = rest.find("</key>") else {
                    return false;
                };
                let key_text = &rest[..end];
                rest = &rest[end + "</key>".len()..];
                if top_level {
                    pending_key = Some(key_text.trim().to_owned());
                }
            }
            ("true", false, true) => {
                if top_level
                    && matches!(
                        pending_key.take().as_deref(),
                        Some("LSUIElement" | "LSBackgroundOnly")
                    )
                {
                    return false;
                }
            }
            ("true", false, false) => {
                let Some(end) = rest.find("</true>") else {
                    return false;
                };
                rest = &rest[end + "</true>".len()..];
                if top_level
                    && matches!(
                        pending_key.take().as_deref(),
                        Some("LSUIElement" | "LSBackgroundOnly")
                    )
                {
                    return false;
                }
            }
            ("false", false, true) => {
                if top_level {
                    pending_key = None;
                }
            }
            ("false", false, false) => {
                let Some(end) = rest.find("</false>") else {
                    return false;
                };
                rest = &rest[end + "</false>".len()..];
                if top_level {
                    pending_key = None;
                }
            }
            ("string", false, true) => {
                if top_level {
                    pending_key = None;
                }
            }
            ("string", false, false) => {
                let Some(end) = rest.find("</string>") else {
                    return false;
                };
                let text = &rest[..end];
                rest = &rest[end + "</string>".len()..];
                if top_level {
                    match pending_key.take().as_deref() {
                        Some("LSUIElement" | "LSBackgroundOnly") if plist_string_is_truthy(text) => {
                            return false;
                        }
                        Some("CFBundleExecutable") if !text.trim().is_empty() => {
                            has_executable = true;
                        }
                        Some("CFBundleIconFile" | "CFBundleIconName") if !text.trim().is_empty() => {
                            has_icon = true;
                        }
                        _ => {}
                    }
                }
            }
            ("integer", false, true) => {
                if top_level {
                    pending_key = None;
                }
            }
            ("integer", false, false) => {
                let Some(end) = rest.find("</integer>") else {
                    return false;
                };
                let text = &rest[..end];
                rest = &rest[end + "</integer>".len()..];
                if top_level
                    && matches!(
                        pending_key.take().as_deref(),
                        Some("LSUIElement" | "LSBackgroundOnly")
                    )
                    && text.trim().parse::<i64>().is_ok_and(|n| n != 0)
                {
                    return false;
                }
            }
            ("data" | "date" | "real", false, true) => {
                if top_level {
                    pending_key = None;
                }
            }
            ("data" | "date" | "real", false, false) => {
                let close_tag = format!("</{name}>");
                let Some(end) = rest.find(&close_tag) else {
                    return false;
                };
                rest = &rest[end + close_tag.len()..];
                if top_level {
                    pending_key = None;
                }
            }
            _ => {}
        }
    }

    has_executable && has_icon
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_directories_and_explicit_override() {
        let absolute = std::env::current_dir().unwrap();
        let vars = [
            ("HOME", "/home/test"),
            ("LOCALAPPDATA", "C:/Users/test/AppData/Local"),
            ("XDG_DATA_HOME", absolute.to_str().unwrap()),
        ];
        let env = |key: &str| {
            vars.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(v))
        };
        assert_eq!(
            data_directory("macos", env),
            PathBuf::from("/home/test/Library/Application Support/XCast")
        );
        assert_eq!(
            data_directory("windows", env),
            PathBuf::from("C:/Users/test/AppData/Local/XCast")
        );
        assert_eq!(
            data_directory("linux", env),
            std::env::current_dir().unwrap().join("xcast")
        );
        assert_eq!(
            data_directory("linux", |k| match k {
                "HOME" => Some("/home/test".into()),
                "XDG_DATA_HOME" => Some("relative".into()),
                _ => None,
            }),
            PathBuf::from("/home/test/.local/share/xcast")
        );
        for os in ["macos", "windows", "linux"] {
            assert_eq!(
                data_directory(os, |k| (k == "XCAST_DATA_DIR").then(|| "custom".into())),
                PathBuf::from("custom")
            );
        }
    }

    #[test]
    fn core_service_plist_filter_keeps_gui_apps_and_rejects_agents() {
        let finder = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <!-- Nested keys and self-closing dicts must not spoof top-level flags -->
  <key>BSServiceDomains</key><dict><key>Empty</key><dict/><key>LSUIElement</key><true/></dict>
  <key>CFBundleExecutable</key><string>Finder</string>
  <key>CFBundleIconFile</key><string>Finder</string>
  <key>LSUIElement</key><false/>
</dict></plist>"#;
        assert!(is_launchable_macos_core_service_plist_xml(finder));

        for agent_flag in [
            "<key>LSUIElement</key><true/>",
            "<key>LSUIElement</key><string>1</string>",
            "<key>LSUIElement</key><string>YES</string>",
            "<key>LSUIElement</key><string>true</string>",
            "<key>LSUIElement</key><integer>1</integer>",
            "<key>LSBackgroundOnly</key><true/>",
            "<key>LSBackgroundOnly</key><string>yes</string>",
            "<key>LSBackgroundOnly</key><integer>1</integer>",
        ] {
            let xml = format!(
                r#"<plist version="1.0"><dict>
                <key>CFBundleExecutable</key><string>Agent</string>
                <key>CFBundleIconName</key><string>AppIcon</string>
                {agent_flag}
                </dict></plist>"#
            );
            assert!(
                !is_launchable_macos_core_service_plist_xml(&xml),
                "expected reject for {agent_flag}"
            );
        }

        // Nested icon must not satisfy missing top-level icon; missing executable rejected.
        let nested_icon_only = r#"<plist version="1.0"><dict>
            <key>CFBundleExecutable</key><string>Svc</string>
            <key>Items</key><array><dict><key>CFBundleIconName</key><string>Fake</string></dict></array>
        </dict></plist>"#;
        assert!(!is_launchable_macos_core_service_plist_xml(nested_icon_only));

        let no_exec = r#"<plist version="1.0"><dict>
            <key>CFBundleIconFile</key><string>AppIcon</string>
            <key>CFBundleExecutable</key><string/>
        </dict></plist>"#;
        assert!(!is_launchable_macos_core_service_plist_xml(no_exec));

        let missing = tempfile::tempdir().unwrap();
        assert!(!is_launchable_macos_core_service_bundle(missing.path()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn real_macos_core_services_bundles_classify_expectedly() {
        let finder = Path::new("/System/Library/CoreServices/Finder.app");
        if finder.is_dir() {
            assert!(is_launchable_macos_core_service_bundle(finder));
        }
        for name in [
            "ControlCenter.app",
            "WindowManager.app",
            "loginwindow.app",
            "ClockAngel.app",
            "Siri.app",
            "liquiddetectiond.app",
        ] {
            let path = Path::new("/System/Library/CoreServices").join(name);
            if path.is_dir() {
                assert!(
                    !is_launchable_macos_core_service_bundle(&path),
                    "expected {name} to be filtered out"
                );
            }
        }
    }
}
