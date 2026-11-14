use anyhow::{bail, Context, Result};
use cocoa::base::{id, nil, BOOL, NO};
use objc::{class, msg_send, sel, sel_impl};
use std::{
    ffi::CStr,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub enum Action {
    Hide,
    Quit,
}

#[derive(Clone)]
pub struct Instance {
    pid: i32,
    path: PathBuf,
    launch: u64,
}

// AppKit objects remain on the UI thread; only owned paths and PIDs leave it.
pub fn snapshot() -> Vec<Instance> {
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
            result.push(Instance {
                pid,
                path,
                launch: launch.to_bits(),
            });
        }
        let _: () = msg_send![pool, drain];
    }
    result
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

// Recheck PID and original URL before acting, to avoid acting on a reused PID.
pub fn perform(instances: Vec<Instance>, action: Action) -> Result<()> {
    let live = snapshot();
    let mut attempted = 0;
    let mut failed = 0;
    unsafe {
        let pool: id = msg_send![class!(NSAutoreleasePool), new];
        for instance in instances {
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
            if matches!(action, Action::Hide) {
                let hidden: BOOL = msg_send![app, isHidden];
                let policy: isize = msg_send![app, activationPolicy];
                if hidden != NO || policy != 0 {
                    continue;
                }
            }
            attempted += 1;
            let accepted: BOOL = match action {
                Action::Hide => msg_send![app, hide],
                Action::Quit => msg_send![app, terminate],
            };
            if accepted == NO {
                failed += 1;
            }
        }
        let _: () = msg_send![pool, drain];
    }
    if attempted == 0 {
        bail!("Application is no longer available for this action");
    }
    if failed > 0 {
        bail!("{failed} of {attempted} application instances could not accept the action");
    }
    Ok(())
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
}
