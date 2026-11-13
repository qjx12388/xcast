use std::{ffi::OsString, path::PathBuf};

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
}
