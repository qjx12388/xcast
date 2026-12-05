use anyhow::{bail, Context, Result};
use cocoa::base::{id, nil, BOOL, NO};
use objc::{class, msg_send, sel, sel_impl};
use std::{
    ffi::CStr,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Hide,
    Quit,
    ForceQuit,
    HideOthers,
}

#[derive(Clone)]
pub struct Instance {
    pid: i32,
    path: PathBuf,
    launch: u64,
}

impl Instance {
    pub fn pid(&self) -> i32 {
        self.pid
    }
}

#[derive(Clone)]
pub struct RunningApp {
    pub instance: Instance,
    pub bundle_id: String,
    pub name: String,
    pub hidden: bool,
    pub regular: bool,
}

#[cfg(test)]
impl RunningApp {
    pub(crate) fn for_test(pid: i32, bundle_id: &str, name: &str, hidden: bool, regular: bool) -> Self {
        Self {
            instance: Instance {
                pid,
                path: PathBuf::from(format!("/Applications/{name}.app")),
                launch: 1,
            },
            bundle_id: bundle_id.to_owned(),
            name: name.to_owned(),
            hidden,
            regular,
        }
    }
}

unsafe fn nsstring_to_string(value: id) -> String {
    if value == nil {
        return String::new();
    }
    let raw: *const std::os::raw::c_char = msg_send![value, UTF8String];
    if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    }
}

// AppKit objects remain on the UI thread; only owned metadata and PIDs leave it.
pub fn running_apps() -> Vec<RunningApp> {
    let mut result = Vec::new();
    unsafe {
        let pool: id = msg_send![class!(NSAutoreleasePool), new];
        let workspace: id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let apps: id = msg_send![workspace, runningApplications];
        let count: usize = msg_send![apps, count];
        for index in 0..count {
            let app: id = msg_send![apps, objectAtIndex:index];
            let terminated: BOOL = msg_send![app, isTerminated];
            if terminated != NO {
                continue;
            }
            let url: id = msg_send![app, bundleURL];
            if url == nil {
                continue;
            }
            let path: id = msg_send![url, path];
            if path == nil {
                continue;
            }
            let raw: *const std::os::raw::c_char = msg_send![path, fileSystemRepresentation];
            if raw.is_null() {
                continue;
            }
            use std::os::unix::ffi::OsStrExt;
            let path =
                Path::new(std::ffi::OsStr::from_bytes(CStr::from_ptr(raw).to_bytes())).to_owned();
            let pid: i32 = msg_send![app, processIdentifier];
            let date: id = msg_send![app, launchDate];
            if date == nil {
                continue;
            }
            let launch: f64 = msg_send![date, timeIntervalSinceReferenceDate];
            let bundle_id = nsstring_to_string(msg_send![app, bundleIdentifier]);
            let name = nsstring_to_string(msg_send![app, localizedName]);
            let hidden_flag: BOOL = msg_send![app, isHidden];
            let policy: isize = msg_send![app, activationPolicy];
            result.push(RunningApp {
                instance: Instance {
                    pid,
                    path,
                    launch: launch.to_bits(),
                },
                bundle_id,
                name,
                hidden: hidden_flag != NO,
                regular: policy == 0,
            });
        }
        let _: () = msg_send![pool, drain];
    }
    result
}

pub fn snapshot() -> Vec<Instance> {
    running_apps().into_iter().map(|app| app.instance).collect()
}

pub fn frontmost_bundle_id() -> Option<String> {
    unsafe {
        let pool: id = msg_send![class!(NSAutoreleasePool), new];
        let workspace: id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let front: id = msg_send![workspace, frontmostApplication];
        let bundle = if front != nil {
            let value = nsstring_to_string(msg_send![front, bundleIdentifier]);
            (!value.is_empty()).then_some(value)
        } else {
            None
        };
        let _: () = msg_send![pool, drain];
        bundle
    }
}

pub fn matching(target: &str, instances: Vec<Instance>) -> Result<Vec<Instance>> {
    let target = PathBuf::from(target)
        .canonicalize()
        .context("Application is unavailable")?;
    Ok(instances
        .into_iter()
        .filter(|instance| matches_bundle(&target, &instance.path))
        .collect())
}

fn matches_bundle(target: &Path, candidate: &Path) -> bool {
    candidate.canonicalize().is_ok_and(|path| path == target)
}

fn other_instances_to_hide(
    live: &[Instance],
    keep: &[Instance],
    self_pid: i32,
) -> Vec<Instance> {
    live.iter()
        .filter(|instance| {
            instance.pid != self_pid && !keep.iter().any(|kept| kept.pid == instance.pid)
        })
        .cloned()
        .collect()
}

pub fn bundle_identifier(bundle_path: &Path) -> Result<String> {
    let plist = bundle_path
        .join("Contents/Info.plist")
        .canonicalize()
        .with_context(|| format!("Bundle identifier unavailable for {}", bundle_path.display()))?;
    if !plist.is_file() {
        bail!("Bundle identifier unavailable for {}", bundle_path.display());
    }
    let output = std::process::Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
        .arg(&plist)
        .output()?;
    if !output.status.success() {
        bail!("Bundle identifier unavailable for {}", bundle_path.display());
    }
    let identifier = String::from_utf8(output.stdout)
        .with_context(|| format!("Bundle identifier unavailable for {}", bundle_path.display()))?;
    let identifier = identifier.trim();
    if identifier.is_empty() {
        bail!("Bundle identifier unavailable for {}", bundle_path.display());
    }
    Ok(identifier.to_owned())
}

// Recheck PID and original URL before acting, to avoid acting on a reused PID.
pub fn perform(instances: Vec<Instance>, action: Action) -> Result<()> {
    let live = snapshot();
    let targets = if action == Action::HideOthers {
        other_instances_to_hide(&live, &instances, std::process::id() as i32)
    } else {
        instances
    };
    let mut attempted = 0;
    let mut failed = 0;
    unsafe {
        let pool: id = msg_send![class!(NSAutoreleasePool), new];
        for instance in targets {
            if !live.iter().any(|item| {
                item.pid == instance.pid
                    && item.path == instance.path
                    && item.launch == instance.launch
            }) {
                continue;
            }
            let app: id = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier:instance.pid];
            if app == nil {
                continue;
            }
            let date: id = msg_send![app, launchDate];
            if date == nil {
                continue;
            }
            let launch: f64 = msg_send![date, timeIntervalSinceReferenceDate];
            if launch.to_bits() != instance.launch {
                continue;
            }
            let terminated: BOOL = msg_send![app, isTerminated];
            if terminated != NO {
                continue;
            }
            if matches!(action, Action::Hide | Action::HideOthers) {
                let hidden: BOOL = msg_send![app, isHidden];
                let policy: isize = msg_send![app, activationPolicy];
                if hidden != NO || policy != 0 {
                    continue;
                }
            }
            attempted += 1;
            let accepted: BOOL = match action {
                Action::Hide | Action::HideOthers => msg_send![app, hide],
                Action::Quit => msg_send![app, terminate],
                Action::ForceQuit => msg_send![app, forceTerminate],
            };
            if accepted == NO {
                failed += 1;
            }
        }
        let _: () = msg_send![pool, drain];
    }
    if attempted == 0 {
        if action == Action::HideOthers {
            bail!("No other visible applications to hide");
        }
        bail!("Application is no longer available for this action");
    }
    if failed > 0 {
        bail!("{failed} of {attempted} application instances could not accept the action");
    }
    Ok(())
}

pub fn quit_all_targets(apps: &[RunningApp], self_pid: i32) -> Vec<Instance> {
    apps.iter()
        .filter(|app| {
            app.regular
                && app.instance.pid != self_pid
                && app.bundle_id != "com.apple.finder"
                && app.bundle_id != "com.apple.dock"
                && !app.bundle_id.eq_ignore_ascii_case("cc.corrin.xcast.desktop")
        })
        .map(|app| app.instance.clone())
        .collect()
}

pub fn quit_all_regular_apps() -> Result<usize> {
    let apps = running_apps();
    let targets = quit_all_targets(&apps, std::process::id() as i32);
    let count = targets.len();
    if count == 0 {
        return Ok(0);
    }
    perform(targets, Action::Quit)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundle_matching_resolves_aliases_without_confusing_same_named_apps() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let one = dir.path().join("京都 one/App.app");
        let other = dir.path().join("other/App.app");
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let alias = dir.path().join("Renamed.app");
        symlink(&one, &alias).unwrap();
        let canonical = one.canonicalize().unwrap();
        assert!(matches_bundle(&canonical, &alias));
        assert!(!matches_bundle(&canonical, &other));
        assert!(!matches_bundle(
            &canonical,
            &dir.path().join("missing/App.app")
        ));
    }

    #[test]
    fn bundle_identifier_reads_xml_info_plist_and_rejects_missing() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("京都 App.app");
        let contents = app.join("Contents");
        std::fs::create_dir_all(&contents).unwrap();
        std::fs::write(
            contents.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>cc.corrin.test.app</string></dict></plist>"#,
        )
        .unwrap();
        assert_eq!(bundle_identifier(&app).unwrap(), "cc.corrin.test.app");

        let no_key = dir.path().join("NoKey.app");
        std::fs::create_dir_all(no_key.join("Contents")).unwrap();
        std::fs::write(
            no_key.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict></dict></plist>"#,
        )
        .unwrap();
        assert!(bundle_identifier(&no_key).is_err());
        assert!(bundle_identifier(&dir.path().join("Missing.app")).is_err());
    }

    #[test]
    fn other_instances_to_hide_excludes_target_and_self() {
        let mk = |pid: i32, name: &str| Instance {
            pid,
            path: PathBuf::from(format!("/Applications/{name}.app")),
            launch: pid as u64,
        };
        let target = mk(101, "Target");
        let self_app = mk(202, "XCast");
        let other = mk(303, "Notes");
        let filtered = other_instances_to_hide(
            &[target.clone(), self_app, other.clone()],
            &[target],
            202,
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].pid, 303);
    }

    #[test]
    fn quit_all_targets_skips_xcast_finder_dock_and_background_apps() {
        let apps = vec![
            RunningApp::for_test(10, "com.apple.finder", "Finder", false, true),
            RunningApp::for_test(11, "com.apple.dock", "Dock", false, true),
            RunningApp::for_test(12, "cc.corrin.xcast.desktop", "XCast", false, true),
            RunningApp::for_test(13, "com.example.other", "Other", false, true),
            RunningApp::for_test(14, "com.example.agent", "Agent", false, false),
            RunningApp::for_test(15, "com.apple.Safari", "Safari", false, true),
        ];
        let targets = quit_all_targets(&apps, 13);
        let pids: Vec<i32> = targets.into_iter().map(|i| i.pid()).collect();
        assert_eq!(pids, vec![15]);
    }
}
