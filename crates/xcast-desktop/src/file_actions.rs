//! Serialized preview ownership keeps filesystem and child-process waits off the UI thread.
use std::{
    fs::{self, OpenOptions},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::UNIX_EPOCH,
};

use crate::extension::QuickLook;

const MAX_DUPLICATE_COLLISIONS: usize = 1000;
const MAX_DUPLICATE_DEPTH: usize = 32;
const MAX_DUPLICATE_ITEMS: usize = 10_000;

#[derive(Clone, Copy)]
pub enum FileAction {
    Open,
    Reveal,
    OpenInTerminal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    pub name: String,
    pub path: String,
    pub parent: String,
    pub kind: String,
    pub symlink_target: Option<String>,
    pub size_bytes: u64,
    pub human_size: String,
    pub modified_utc: Option<String>,
    pub permissions: String,
}

fn command(program: &Path, action: FileAction, path: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    match action {
        FileAction::Open => {
            command.arg(path);
        }
        FileAction::Reveal => {
            command.arg("-R").arg(path);
        }
        FileAction::OpenInTerminal => {
            command.arg("-a").arg("Terminal").arg(path);
        }
    }
    command
}

pub fn terminal_directory(path: &Path) -> Result<PathBuf, String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.is_dir() {
        Ok(path.to_path_buf())
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "Parent directory unavailable".to_owned())
    }
}

fn checked_command(mut command: std::process::Command) -> Result<(), String> {
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() { return Ok(()); }
    let message = String::from_utf8_lossy(&output.stderr);
    let message = message.trim();
    if message.is_empty() { Err(format!("command exited with {}", output.status)) }
    else { Err(message.to_owned()) }
}

pub fn perform(action: FileAction, path: &Path) -> Result<(), String> {
    let target = match action {
        FileAction::OpenInTerminal => terminal_directory(path)?,
        FileAction::Open | FileAction::Reveal => path.to_path_buf(),
    };
    checked_command(command(Path::new("/usr/bin/open"), action, &target))
}

fn split_duplicate_name(file_name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir {
        return (file_name, "");
    }
    match file_name.rfind('.') {
        Some(dot) if dot > 0 => (&file_name[..dot], &file_name[dot..]),
        _ => (file_name, ""),
    }
}

fn duplicate_destination(path: &Path, is_dir: bool) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Parent directory unavailable".to_owned())?;
    let file_name = path
        .file_name()
        .ok_or_else(|| "File name unavailable".to_owned())?
        .to_string_lossy();
    let (stem, ext) = split_duplicate_name(&file_name, is_dir);
    for attempt in 1..=MAX_DUPLICATE_COLLISIONS {
        let name = if attempt == 1 {
            format!("{stem} copy{ext}")
        } else {
            format!("{stem} copy {attempt}{ext}")
        };
        let candidate = parent.join(name);
        if matches!(fs::symlink_metadata(&candidate), Err(error) if error.kind() == ErrorKind::NotFound)
        {
            return Ok(candidate);
        }
    }
    Err("Too many copies already exist in the target folder".to_owned())
}

fn copy_regular_file(source: &Path, dest: &Path, permissions: fs::Permissions) -> io::Result<()> {
    let mut reader = fs::File::open(source)?;
    let mut writer = OpenOptions::new().write(true).create_new(true).open(dest)?;
    let copy_result = (|| -> io::Result<()> {
        io::copy(&mut reader, &mut writer)?;
        writer.set_permissions(permissions)?;
        Ok(())
    })();
    if let Err(error) = copy_result {
        drop(writer);
        let _ = fs::remove_file(dest);
        return Err(error);
    }
    Ok(())
}

fn copy_dir_recursive(
    source: &Path,
    dest: &Path,
    depth: usize,
    items: &mut usize,
) -> Result<(), String> {
    if depth > MAX_DUPLICATE_DEPTH {
        return Err("Folder nesting exceeds duplicate limit (32 levels)".to_owned());
    }
    let meta = fs::symlink_metadata(source).map_err(|error| error.to_string())?;
    fs::create_dir(dest).map_err(|error| error.to_string())?;
    for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        *items += 1;
        if *items > MAX_DUPLICATE_ITEMS {
            return Err("Folder exceeds duplicate limit (10,000 items)".to_owned());
        }
        let child_source = entry.path();
        let child_dest = dest.join(entry.file_name());
        let child_meta = fs::symlink_metadata(&child_source).map_err(|error| error.to_string())?;
        let child_type = child_meta.file_type();
        if child_type.is_symlink() {
            let link_target = fs::read_link(&child_source).map_err(|error| error.to_string())?;
            std::os::unix::fs::symlink(link_target, &child_dest)
                .map_err(|error| error.to_string())?;
        } else if child_type.is_dir() {
            copy_dir_recursive(&child_source, &child_dest, depth + 1, items)?;
        } else if child_type.is_file() {
            copy_regular_file(&child_source, &child_dest, child_meta.permissions())
                .map_err(|error| error.to_string())?;
        } else {
            return Err(format!(
                "Cannot duplicate special file: {}",
                child_source.display()
            ));
        }
    }
    let _ = fs::set_permissions(dest, meta.permissions());
    Ok(())
}

pub fn duplicate(path: &Path) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    let file_type = meta.file_type();
    let dest = duplicate_destination(path, file_type.is_dir())?;
    if file_type.is_symlink() {
        let target = fs::read_link(path).map_err(|error| error.to_string())?;
        std::os::unix::fs::symlink(target, &dest).map_err(|error| error.to_string())?;
        return Ok(dest);
    }
    if file_type.is_file() {
        copy_regular_file(path, &dest, meta.permissions()).map_err(|error| error.to_string())?;
        return Ok(dest);
    }
    if file_type.is_dir() {
        let mut items = 0usize;
        if let Err(error) = copy_dir_recursive(path, &dest, 0, &mut items) {
            let _ = fs::remove_dir_all(&dest);
            return Err(error);
        }
        return Ok(dest);
    }
    Err("Cannot duplicate special file type".to_owned())
}

pub fn trash(path: &Path) -> Result<(), String> {
    fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    crate::extension::trash_item(path).map_err(|error| format!("{error:#}"))
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {} ({bytes} B)", UNITS[unit])
}

#[cfg(unix)]
fn format_permissions(mode: u32) -> String {
    let bits = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    let symbolic: String = bits
        .iter()
        .map(|(mask, ch)| if mode & mask != 0 { *ch } else { '-' })
        .collect();
    format!("{symbolic} ({:04o})", mode & 0o7777)
}

#[cfg(not(unix))]
fn format_permissions(_mode: u32) -> String {
    "unavailable".to_owned()
}

pub fn format_unix_utc(secs: i64) -> String {
    // Howard Hinnant civil-from-days algorithm in proleptic Gregorian UTC.
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02} UTC")
}

pub fn inspect(path: &Path) -> Result<FileInfo, String> {
    let meta = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    let file_type = meta.file_type();
    let kind = if file_type.is_symlink() {
        "Symlink"
    } else if file_type.is_dir() {
        "Folder"
    } else if file_type.is_file() {
        "File"
    } else {
        "Other"
    }
    .to_owned();
    let symlink_target = if file_type.is_symlink() {
        fs::read_link(path)
            .ok()
            .map(|target| target.to_string_lossy().into_owned())
    } else {
        None
    };
    let size_bytes = meta.len();
    let modified_utc = meta.modified().ok().map(|modified| {
        let secs = match modified.duration_since(UNIX_EPOCH) {
            Ok(duration) => duration.as_secs() as i64,
            Err(error) => -(error.duration().as_secs() as i64),
        };
        format_unix_utc(secs)
    });
    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        format_permissions(meta.permissions().mode())
    };
    #[cfg(not(unix))]
    let permissions = format_permissions(0);
    Ok(FileInfo {
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string()),
        path: path.display().to_string(),
        parent: path
            .parent()
            .map(|parent| parent.display().to_string())
            .unwrap_or_default(),
        kind,
        symlink_target,
        size_bytes,
        human_size: format_size(size_bytes),
        modified_utc,
        permissions,
    })
}

fn code_fence_for(parts: &[&str]) -> String {
    let max_run = parts
        .iter()
        .flat_map(|text| text.split(|ch| ch != '`').map(str::len))
        .max()
        .unwrap_or(0);
    "`".repeat(max_run.max(2) + 1)
}

pub fn format_info_markdown(info: &FileInfo) -> String {
    let t = crate::i18n::text;
    let mut lines = vec![
        format!("{}: {}", t("Kind"), t(&info.kind)),
        format!("{}: {}", t("Size"), info.human_size),
        format!(
            "{}: {}",
            t("Modified"),
            info.modified_utc.as_deref().unwrap_or("—")
        ),
        format!("{}: {}", t("Permissions"), info.permissions),
        format!("{}: {}", t("Location"), info.parent),
        format!("{}: {}", t("Path"), info.path),
    ];
    if let Some(target) = &info.symlink_target {
        lines.push(format!("{}: {target}", t("Symlink Target")));
    }
    let body = lines.join("\n");
    let fence = code_fence_for(&[&info.name, &body]);
    format!("{fence}text\n{}\n{body}\n{fence}", info.name)
}

pub fn inspect_preview(path: &Path) -> Result<(FileInfo, Option<String>), String> {
    let info = inspect(path)?;
    let preview = if info.kind == "File" && info.size_bytes > 0 && info.size_bytes <= 256 * 1024 {
        read_utf8_preview(path)
    } else {
        None
    };
    Ok((info, preview))
}

fn read_utf8_preview(path: &Path) -> Option<String> {
    use std::io::Read as _;
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::OpenOptionsExt as _;
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .ok()?
    };
    #[cfg(not(unix))]
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(4096).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    (!text.contains('\0')).then_some(text)
}

enum Request {
    Toggle(PathBuf, u64, mpsc::Sender<Result<(), String>>),
    Close,
}

pub struct Preview {
    tx: mpsc::SyncSender<Request>,
    generation: Arc<Mutex<u64>>,
    active: Arc<AtomicBool>,
}

impl Preview {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let generation = Arc::new(Mutex::new(0));
        let active = Arc::new(AtomicBool::new(false));
        let guard = generation.clone();
        let active_flag = active.clone();
        std::thread::spawn(move || run(rx, guard, active_flag, QuickLook::default()));
        Self { tx, generation, active }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    pub fn toggle(&self, path: PathBuf) -> Result<mpsc::Receiver<Result<(), String>>, String> {
        let mut generation = self.generation.lock().unwrap();
        let expected = generation.wrapping_add(1);
        let (tx, rx) = mpsc::channel();
        self.tx.try_send(Request::Toggle(path, expected, tx)).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => "Quick Look is busy; try again".to_owned(),
            mpsc::TrySendError::Disconnected(_) => "Quick Look worker unavailable".to_owned(),
        })?;
        *generation = expected;
        self.active.store(true, Ordering::Relaxed);
        Ok(rx)
    }

    pub fn close(&self) {
        let mut generation = self.generation.lock().unwrap();
        *generation = generation.wrapping_add(1);
        self.active.store(false, Ordering::Relaxed);
        let _ = self.tx.try_send(Request::Close);
    }
}

trait Backend {
    fn toggle(&mut self, path: &std::path::Path, active: &dyn Fn() -> bool) -> Result<(), String>;
    fn close(&mut self);
    fn poll(&mut self) -> Option<Result<(), String>> { Some(Ok(())) }
}

impl Backend for QuickLook {
    fn toggle(&mut self, path: &std::path::Path, active: &dyn Fn() -> bool) -> Result<(), String> {
        QuickLook::toggle_guarded(self, path, active).map_err(|error| format!("{error:#}"))
    }
    fn close(&mut self) { let _ = QuickLook::close(self); }
    fn poll(&mut self) -> Option<Result<(), String>> {
        QuickLook::poll(self).map(|result| result.map_err(|error| format!("{error:#}")))
    }
}

fn run(rx: mpsc::Receiver<Request>, guard: Arc<Mutex<u64>>, active_flag: Arc<AtomicBool>, mut preview: impl Backend) {
    let mut current: Option<(u64, mpsc::Sender<Result<(), String>>)> = None;
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(Request::Close) => {
                current = None;
                active_flag.store(false, Ordering::Relaxed);
                preview.close();
            }
            Ok(Request::Toggle(path, expected, reply)) => {
                current = None;
                if *guard.lock().unwrap() != expected {
                    active_flag.store(false, Ordering::Relaxed);
                    preview.close();
                    continue;
                }
                let result = preview.toggle(&path, &|| *guard.lock().unwrap() == expected);
                if *guard.lock().unwrap() != expected {
                    active_flag.store(false, Ordering::Relaxed);
                    preview.close();
                } else if result.is_ok() {
                    let _ = reply.send(Ok(()));
                    current = Some((expected, reply));
                } else {
                    active_flag.store(false, Ordering::Relaxed);
                    let _ = reply.send(result);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if let Some((expected, reply)) = current.as_ref() {
            if *guard.lock().unwrap() != *expected {
                current = None;
                active_flag.store(false, Ordering::Relaxed);
                preview.close();
            } else if let Some(result) = preview.poll() {
                if let Err(error) = result { let _ = reply.send(Err(error)); }
                current = None;
                active_flag.store(false, Ordering::Relaxed);
            }
        }
    }
    active_flag.store(false, Ordering::Relaxed);
}

impl Drop for Preview {
    fn drop(&mut self) { self.close(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn file_commands_preserve_paths_and_report_nonzero_exit() {
        let path = std::path::Path::new("/tmp/a file");
        let open = command(std::path::Path::new("/usr/bin/open"), FileAction::Open, path);
        assert_eq!(open.get_args().collect::<Vec<_>>(), vec![path.as_os_str()]);
        let reveal = command(std::path::Path::new("/usr/bin/open"), FileAction::Reveal, path);
        assert_eq!(reveal.get_args().collect::<Vec<_>>(), vec![std::ffi::OsStr::new("-R"), path.as_os_str()]);
        let terminal = command(std::path::Path::new("/usr/bin/open"), FileAction::OpenInTerminal, path);
        assert_eq!(
            terminal.get_args().collect::<Vec<_>>(),
            vec![
                std::ffi::OsStr::new("-a"),
                std::ffi::OsStr::new("Terminal"),
                path.as_os_str()
            ]
        );
        let mut failure = std::process::Command::new("/bin/sh");
        failure.args(["-c", "printf 'access denied' >&2; exit 1"]);
        assert_eq!(checked_command(failure).unwrap_err(), "access denied");
    }

    #[test]
    fn duplicate_handles_files_dotfiles_collisions_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("京都 note.txt");
        fs::write(&file, b"hello").unwrap();
        let first = duplicate(&file).unwrap();
        assert_eq!(first, dir.path().join("京都 note copy.txt"));
        assert_eq!(fs::read(&first).unwrap(), b"hello");

        let second = duplicate(&file).unwrap();
        assert_eq!(second, dir.path().join("京都 note copy 2.txt"));

        let env = dir.path().join(".env");
        fs::write(&env, b"A=1").unwrap();
        assert_eq!(duplicate(&env).unwrap(), dir.path().join(".env copy"));

        let env_local = dir.path().join(".env.local");
        fs::write(&env_local, b"B=2").unwrap();
        assert_eq!(
            duplicate(&env_local).unwrap(),
            dir.path().join(".env copy.local")
        );

        let folder = dir.path().join("project.1");
        fs::create_dir_all(folder.join("sub")).unwrap();
        fs::write(folder.join("sub/data"), b"ok").unwrap();
        std::os::unix::fs::symlink(folder.join("sub/data"), folder.join("link")).unwrap();
        let copied_folder = duplicate(&folder).unwrap();
        assert_eq!(copied_folder, dir.path().join("project.1 copy"));
        assert_eq!(fs::read(copied_folder.join("sub/data")).unwrap(), b"ok");
        assert!(fs::symlink_metadata(copied_folder.join("link"))
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[test]
    fn inspect_formats_file_folder_and_broken_symlink_metadata() {
        assert_eq!(format_unix_utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(format_unix_utc(1_700_000_000), "2023-11-14 22:13:20 UTC");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sample```name.txt");
        fs::write(&file, b"12345").unwrap();
        let info = inspect(&file).unwrap();
        assert_eq!(info.kind, "File");
        assert_eq!(info.size_bytes, 5);
        assert_eq!(info.human_size, "5 B");
        let markdown = format_info_markdown(&info);
        assert!(markdown.starts_with("````text\n"));
        assert!(markdown.contains("5 B"));

        let dir_info = inspect(dir.path()).unwrap();
        assert_eq!(dir_info.kind, "Folder");

        let broken = dir.path().join("broken-link");
        std::os::unix::fs::symlink(dir.path().join("missing-target"), &broken).unwrap();
        let broken_info = inspect(&broken).unwrap();
        assert_eq!(broken_info.kind, "Symlink");
        assert!(broken_info
            .symlink_target
            .as_deref()
            .unwrap()
            .ends_with("missing-target"));
    }

    #[test]
    fn terminal_target_and_trash_validate_paths() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("item.txt");
        fs::write(&file, b"x").unwrap();
        assert_eq!(terminal_directory(&file).unwrap(), dir.path());
        assert_eq!(terminal_directory(dir.path()).unwrap(), dir.path());
        let missing = dir.path().join("does-not-exist");
        assert!(terminal_directory(&missing).is_err());
        assert!(trash(&missing).is_err());
    }

    #[test]
    fn reports_folder_and_missing_file_errors_without_blocking_caller() {
        let directory = tempfile::tempdir().unwrap();
        let preview = Preview::new();
        let result = preview.toggle(directory.path().to_owned()).unwrap();
        assert!(result.recv_timeout(Duration::from_secs(3)).unwrap().unwrap_err().contains("existing files only"));
        let result = preview.toggle(directory.path().join("missing")).unwrap();
        assert!(result.recv_timeout(Duration::from_secs(3)).unwrap().is_err());
        preview.close();
    }
    #[test]
    fn reports_monitor_failure_after_request_is_accepted() {
        struct Failing;
        impl Backend for Failing {
            fn toggle(&mut self, _: &std::path::Path, _: &dyn Fn() -> bool) -> Result<(), String> { Ok(()) }
            fn close(&mut self) {}
            fn poll(&mut self) -> Option<Result<(), String>> { Some(Err("monitor failed".into())) }
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let generation = Arc::new(Mutex::new(0));
        let active = Arc::new(AtomicBool::new(false));
        let worker_generation = generation.clone();
        let worker_active = active.clone();
        let worker = std::thread::spawn(move || run(rx, worker_generation, worker_active, Failing));
        let preview = Preview { tx, generation, active };
        let reply = preview.toggle(PathBuf::from("/fixture")).unwrap();
        assert!(preview.is_active());
        assert!(reply.recv_timeout(Duration::from_secs(3)).unwrap().is_ok());
        assert_eq!(reply.recv_timeout(Duration::from_secs(3)).unwrap().unwrap_err(), "monitor failed");
        assert!(!preview.is_active());
        drop(preview);
        worker.join().unwrap();
    }

    #[test]
    fn rejected_request_does_not_cancel_accepted_queued_request() {
        struct Blocking { started: mpsc::Sender<PathBuf>, release: mpsc::Receiver<()> }
        impl Backend for Blocking {
            fn toggle(&mut self, path: &std::path::Path, active: &dyn Fn() -> bool) -> Result<(), String> {
                self.started.send(path.to_owned()).unwrap();
                if path == std::path::Path::new("/first") { self.release.recv().unwrap(); }
                if active() { Ok(()) } else { Err("cancelled".into()) }
            }
            fn close(&mut self) {}
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (started, started_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let generation = Arc::new(Mutex::new(0));
        let active = Arc::new(AtomicBool::new(false));
        let worker_generation = generation.clone();
        let worker_active = active.clone();
        let worker = std::thread::spawn(move || run(rx, worker_generation, worker_active, Blocking { started, release: release_rx }));
        let preview = Preview { tx, generation, active };
        let first = preview.toggle(PathBuf::from("/first")).unwrap();
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), PathBuf::from("/first"));
        let queued = preview.toggle(PathBuf::from("/queued")).unwrap();
        let accepted_generation = *preview.generation.lock().unwrap();
        assert!(preview.toggle(PathBuf::from("/overflow")).unwrap_err().contains("busy"));
        assert_eq!(*preview.generation.lock().unwrap(), accepted_generation);
        release.send(()).unwrap();
        assert!(first.recv_timeout(Duration::from_secs(3)).is_err());
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), PathBuf::from("/queued"));
        assert!(queued.recv_timeout(Duration::from_secs(3)).unwrap().is_ok());
        drop(preview);
        worker.join().unwrap();
    }

    #[test]
    fn invalidation_closes_a_preview_even_if_its_open_was_in_flight() {
        struct Blocking { started: mpsc::Sender<()>, release: mpsc::Receiver<()>, closed: mpsc::Sender<()> }
        impl Backend for Blocking {
            fn toggle(&mut self, _: &std::path::Path, active: &dyn Fn() -> bool) -> Result<(), String> {
                self.started.send(()).unwrap();
                self.release.recv().unwrap();
                assert!(!active(), "cancelled work must not spawn");
                Ok(())
            }
            fn close(&mut self) { let _ = self.closed.send(()); }
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (started, started_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let (closed, closed_rx) = mpsc::channel();
        let generation = Arc::new(Mutex::new(0));
        let active = Arc::new(AtomicBool::new(false));
        let worker_generation = generation.clone();
        let worker_active = active.clone();
        let worker = std::thread::spawn(move || run(rx, worker_generation, worker_active, Blocking { started, release: release_rx, closed }));
        let preview = Preview { tx, generation, active };
        let reply = preview.toggle(PathBuf::from("/fixture")).unwrap();
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let pending = preview.toggle(PathBuf::from("/pending")).unwrap();
        assert!(preview.toggle(PathBuf::from("/overflow")).unwrap_err().contains("busy"));
        preview.close();
        release.send(()).unwrap();
        closed_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(reply.recv_timeout(Duration::from_secs(3)).is_err());
        assert!(pending.recv_timeout(Duration::from_secs(3)).is_err());
        drop(preview);
        worker.join().unwrap();
    }

    #[test]
    fn inspect_preview_reads_utf8_and_skips_binary_and_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let txt = dir.path().join("hello.txt");
        fs::write(&txt, "line 1\nline 2").unwrap();
        let (info, preview) = inspect_preview(&txt).unwrap();
        assert_eq!(info.kind, "File");
        assert_eq!(preview.as_deref(), Some("line 1\nline 2"));

        let bin = dir.path().join("bin.dat");
        fs::write(&bin, b"\x00\xff\xfe\x80").unwrap();
        let (_, bin_preview) = inspect_preview(&bin).unwrap();
        assert!(bin_preview.is_none());

        let link = dir.path().join("alias.txt");
        symlink(&txt, &link).unwrap();
        let (link_info, link_preview) = inspect_preview(&link).unwrap();
        assert_eq!(link_info.kind, "Symlink");
        assert!(link_preview.is_none());
    }
}
