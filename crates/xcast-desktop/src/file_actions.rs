//! Serialized preview ownership keeps filesystem and child-process waits off the UI thread.
use anyhow::{bail, Context as _};
use std::{
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Read as _},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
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
const MAX_ZIPINFO_STDOUT_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 50_000;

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

fn absolutize_path(path: &Path) -> anyhow::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn normal_file_name(path: &Path) -> anyhow::Result<String> {
    let raw = path
        .file_name()
        .context("Item name unavailable")?
        .to_string_lossy()
        .into_owned();
    if raw.is_empty() || raw == "." || raw == ".." || raw.contains('/') || raw.contains('\0') {
        bail!("Invalid file name: {raw}");
    }
    let mut components = Path::new(&raw).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(raw),
        _ => bail!("Invalid file name component: {raw}"),
    }
}

fn unique_sibling_path(parent: &Path, stem: &str, suffix: &str) -> anyhow::Result<PathBuf> {
    let safe_stem = if stem.is_empty() { "Archive" } else { stem };
    for attempt in 1..=MAX_DUPLICATE_COLLISIONS {
        let name = if attempt == 1 {
            format!("{safe_stem}{suffix}")
        } else {
            format!("{safe_stem} {attempt}{suffix}")
        };
        let candidate = parent.join(&name);
        if matches!(fs::symlink_metadata(&candidate), Err(error) if error.kind() == ErrorKind::NotFound)
        {
            return Ok(candidate);
        }
    }
    bail!("Too many colliding items already exist in {}", parent.display())
}

fn unique_dest_path(dest_dir: &Path, file_name: &str, is_dir: bool) -> anyhow::Result<PathBuf> {
    let (stem, ext) = split_duplicate_name(file_name, is_dir);
    let candidate = unique_sibling_path(dest_dir, stem, ext)?;
    anyhow::ensure!(
        candidate.parent() == Some(dest_dir),
        "Destination path escapes target folder"
    );
    Ok(candidate)
}

fn stage_dir_recursive(
    source: &Path,
    dest: &Path,
    depth: usize,
    items: &mut usize,
) -> anyhow::Result<()> {
    if depth > MAX_DUPLICATE_DEPTH {
        bail!("Folder nesting exceeds compression limit (32 levels)");
    }
    let meta = fs::symlink_metadata(source)?;
    fs::create_dir(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        *items += 1;
        if *items > MAX_DUPLICATE_ITEMS {
            bail!("Selection exceeds compression limit (10,000 items)");
        }
        let child_source = entry.path();
        let child_dest = dest.join(entry.file_name());
        let child_meta = fs::symlink_metadata(&child_source)?;
        let child_type = child_meta.file_type();
        if child_type.is_symlink() {
            let link_target = fs::read_link(&child_source)?;
            std::os::unix::fs::symlink(link_target, &child_dest)?;
        } else if child_type.is_dir() {
            stage_dir_recursive(&child_source, &child_dest, depth + 1, items)?;
        } else if child_type.is_file() {
            if fs::hard_link(&child_source, &child_dest).is_err() {
                copy_regular_file(&child_source, &child_dest, child_meta.permissions())?;
            }
        } else {
            bail!("Cannot compress special file: {}", child_source.display());
        }
    }
    let _ = fs::set_permissions(dest, meta.permissions());
    Ok(())
}

fn run_bounded_output(mut cmd: Command, max_stdout: u64) -> anyhow::Result<Vec<u8>> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout_reader = child.stdout.take().context("child stdout unavailable")?;
    let mut stderr_reader = child.stderr.take().context("child stderr unavailable")?;
    let mut stdout = Vec::new();
    stdout_reader
        .by_ref()
        .take(max_stdout + 1)
        .read_to_end(&mut stdout)?;
    let mut stderr = Vec::new();
    stderr_reader
        .by_ref()
        .take(64 * 1024)
        .read_to_end(&mut stderr)?;
    let status = child.wait()?;
    if stdout.len() as u64 > max_stdout {
        bail!("archive inspection output exceeded safety limit");
    }
    if !status.success() {
        let msg = String::from_utf8_lossy(&stderr).trim().to_owned();
        if msg.is_empty() {
            bail!("command exited with {status}");
        }
        bail!("{msg}");
    }
    Ok(stdout)
}

fn validate_zip_entry_name(entry: &str) -> anyhow::Result<()> {
    if entry.is_empty() || entry.contains('\0') {
        bail!("Refusing archive with empty or NUL entry path");
    }
    if entry.starts_with('/') || entry.starts_with('\\') {
        bail!("Refusing archive with absolute entry path: {entry}");
    }
    if entry.len() >= 2 && entry.as_bytes()[1] == b':' {
        bail!("Refusing archive with drive-prefixed entry path: {entry}");
    }
    if entry.split(['/', '\\']).any(|part| part == "..") {
        bail!("Refusing archive with parent-directory traversal entry: {entry}");
    }
    for component in Path::new(entry).components() {
        if matches!(
            component,
            Component::RootDir | Component::ParentDir | Component::Prefix(_)
        ) {
            bail!("Refusing archive with unsafe entry path: {entry}");
        }
    }
    Ok(())
}

fn is_zipinfo_symlink_line(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.len() > 11
        && bytes[0] == b'l'
        && bytes[10] == b' '
        && bytes[1..10]
            .iter()
            .all(|b| matches!(b, b'-' | b'r' | b'w' | b'x' | b's' | b'S' | b't' | b'T'))
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn compress_zip(paths: &[PathBuf]) -> anyhow::Result<PathBuf> {
    if paths.is_empty() {
        bail!("Select at least one item to compress");
    }
    if paths.len() > MAX_DUPLICATE_ITEMS {
        bail!("Selection exceeds compression limit (10,000 items)");
    }

    let mut resolved = Vec::with_capacity(paths.len());
    for raw in paths {
        let abs = absolutize_path(raw)?;
        let meta = fs::symlink_metadata(&abs)
            .with_context(|| format!("Item does not exist: {}", abs.display()))?;
        let ft = meta.file_type();
        if !ft.is_file() && !ft.is_dir() && !ft.is_symlink() {
            bail!("Cannot compress special file: {}", abs.display());
        }
        resolved.push((abs, meta));
    }

    let (first_path, first_meta) = &resolved[0];
    let parent = first_path
        .parent()
        .context("Parent directory unavailable")?;
    let base_stem = if resolved.len() == 1 {
        let name = normal_file_name(first_path)?;
        let (stem, _) = split_duplicate_name(&name, first_meta.file_type().is_dir());
        stem.to_owned()
    } else {
        "Archive".to_owned()
    };

    let tmp_zip = parent.join(format!(".xcast-zip-{}.zip", uuid::Uuid::new_v4()));
    let ditto_result = if resolved.len() == 1 {
        let mut cmd = Command::new("/usr/bin/ditto");
        cmd.args(["-c", "-k", "--sequesterRsrc"]);
        if first_meta.file_type().is_dir() {
            cmd.arg("--keepParent");
        }
        cmd.arg(first_path).arg(&tmp_zip);
        run_bounded_output(cmd, 64 * 1024).map(|_| ())
    } else {
        let stage_dir = parent.join(format!(".xcast-stage-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&stage_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(&stage_dir, fs::Permissions::from_mode(0o700));
        }
        let stage_res = (|| -> anyhow::Result<()> {
            let mut items = 0usize;
            for (src, meta) in &resolved {
                items += 1;
                if items > MAX_DUPLICATE_ITEMS {
                    bail!("Selection exceeds compression limit (10,000 items)");
                }
                let name = normal_file_name(src)?;
                let ft = meta.file_type();
                let staged = unique_dest_path(&stage_dir, &name, ft.is_dir())?;
                if ft.is_symlink() {
                    let link_target = fs::read_link(src)?;
                    std::os::unix::fs::symlink(link_target, &staged)?;
                } else if ft.is_dir() {
                    stage_dir_recursive(src, &staged, 0, &mut items)?;
                } else if ft.is_file() && fs::hard_link(src, &staged).is_err() {
                    copy_regular_file(src, &staged, meta.permissions())?;
                }
            }
            let mut cmd = Command::new("/usr/bin/ditto");
            cmd.args(["-c", "-k", "--sequesterRsrc"])
                .arg(&stage_dir)
                .arg(&tmp_zip);
            run_bounded_output(cmd, 64 * 1024).map(|_| ())
        })();
        let _ = fs::remove_dir_all(&stage_dir);
        stage_res
    };

    if let Err(err) = ditto_result {
        let _ = fs::remove_file(&tmp_zip);
        return Err(err);
    }

    for attempt in 1..=MAX_DUPLICATE_COLLISIONS {
        let name = if attempt == 1 {
            format!("{base_stem}.zip")
        } else {
            format!("{base_stem} {attempt}.zip")
        };
        let dest = parent.join(&name);
        match fs::hard_link(&tmp_zip, &dest) {
            Ok(()) => {
                let _ = fs::remove_file(&tmp_zip);
                return Ok(dest);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => {
                if matches!(fs::symlink_metadata(&dest), Err(error) if error.kind() == ErrorKind::NotFound)
                {
                    fs::rename(&tmp_zip, &dest)?;
                    return Ok(dest);
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp_zip);
    bail!("Too many archive copies already exist in {}", parent.display())
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn extract_zip(archive: &Path) -> anyhow::Result<PathBuf> {
    let archive = absolutize_path(archive)?;
    let meta = fs::symlink_metadata(&archive)
        .with_context(|| format!("Archive does not exist: {}", archive.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!("Archive must be a regular file");
    }

    // Pre-flight 1: inspect every path in the archive via zipinfo -1 and block zip-slip.
    let mut list_cmd = Command::new("/usr/bin/zipinfo");
    list_cmd.arg("-1").arg(&archive);
    let listing = run_bounded_output(list_cmd, MAX_ZIPINFO_STDOUT_BYTES)
        .context("Failed to inspect ZIP archive")?;
    let listing_str =
        String::from_utf8(listing).context("ZIP archive contains non-UTF-8 entry names")?;
    let mut entry_count = 0usize;
    for raw_line in listing_str.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            continue;
        }
        entry_count += 1;
        if entry_count > MAX_ZIP_ENTRIES {
            bail!("ZIP archive exceeds entry safety limit ({MAX_ZIP_ENTRIES})");
        }
        validate_zip_entry_name(line)?;
    }

    // Pre-flight 2: inspect short listing to reject symlink entries before extraction.
    let mut perm_cmd = Command::new("/usr/bin/zipinfo");
    perm_cmd.arg("-s").arg(&archive);
    let perm_out = run_bounded_output(perm_cmd, MAX_ZIPINFO_STDOUT_BYTES)
        .context("Failed to inspect ZIP archive metadata")?;
    let perm_str = String::from_utf8_lossy(&perm_out);
    if perm_str.lines().any(is_zipinfo_symlink_line) {
        bail!("Refusing to extract ZIP archive containing symbolic link entries");
    }

    let parent = archive.parent().context("Parent directory unavailable")?;
    let file_name = normal_file_name(&archive)?;
    let stem = file_name
        .strip_suffix(".zip")
        .or_else(|| file_name.strip_suffix(".ZIP"))
        .filter(|s| !s.is_empty())
        .unwrap_or("Extracted");

    let mut dest_dir = None;
    for attempt in 1..=MAX_DUPLICATE_COLLISIONS {
        let name = if attempt == 1 {
            stem.to_owned()
        } else {
            format!("{stem} {attempt}")
        };
        let candidate = parent.join(name);
        match fs::create_dir(&candidate) {
            Ok(()) => {
                dest_dir = Some(candidate);
                break;
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    let dest_dir = dest_dir
        .with_context(|| format!("Too many extraction folders exist in {}", parent.display()))?;

    let mut extract_cmd = Command::new("/usr/bin/ditto");
    extract_cmd
        .args(["-x", "-k"])
        .arg(&archive)
        .arg(&dest_dir);
    if let Err(err) = run_bounded_output(extract_cmd, 64 * 1024) {
        let _ = fs::remove_dir_all(&dest_dir);
        return Err(err.context("Failed to extract ZIP archive"));
    }
    Ok(dest_dir)
}

fn validate_canonical_dest_dir(dest_dir: &Path) -> anyhow::Result<PathBuf> {
    let dest_meta = fs::symlink_metadata(dest_dir)
        .with_context(|| format!("Destination folder does not exist: {}", dest_dir.display()))?;
    if dest_meta.file_type().is_symlink() || !dest_meta.file_type().is_dir() {
        bail!("Destination must be an existing folder (not a symbolic link)");
    }
    let canonical = fs::canonicalize(dest_dir).context("Resolve destination folder")?;
    anyhow::ensure!(canonical.is_dir(), "Destination is not a folder");
    Ok(canonical)
}

fn copy_one_item(src: &Path, meta: &fs::Metadata, target: &Path) -> anyhow::Result<()> {
    let ft = meta.file_type();
    if ft.is_symlink() {
        let link_target = fs::read_link(src)?;
        std::os::unix::fs::symlink(link_target, target)?;
        return Ok(());
    }
    if ft.is_file() {
        copy_regular_file(src, target, meta.permissions())?;
        return Ok(());
    }
    if ft.is_dir() {
        let mut items = 0usize;
        if let Err(err) = copy_dir_recursive(src, target, 0, &mut items) {
            let _ = fs::remove_dir_all(target);
            bail!("{err}");
        }
        return Ok(());
    }
    bail!("Cannot copy special file: {}", src.display())
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn copy_items(paths: &[PathBuf], dest_dir: &Path) -> anyhow::Result<usize> {
    if paths.is_empty() {
        bail!("Select at least one item to copy");
    }
    if paths.len() > MAX_DUPLICATE_ITEMS {
        bail!("Selection exceeds copy limit (10,000 items)");
    }
    let canonical_dest = validate_canonical_dest_dir(dest_dir)?;
    let mut copied = 0usize;
    for raw in paths {
        let src = absolutize_path(raw)?;
        let meta = fs::symlink_metadata(&src)
            .with_context(|| format!("Item does not exist: {}", src.display()))?;
        let ft = meta.file_type();
        if ft.is_dir() {
            let canonical_src = fs::canonicalize(&src)?;
            if canonical_dest == canonical_src || canonical_dest.starts_with(&canonical_src) {
                bail!("Cannot copy a folder into itself or a subfolder: {}", src.display());
            }
        }
        let file_name = normal_file_name(&src)?;
        let target = unique_dest_path(&canonical_dest, &file_name, ft.is_dir())?;
        copy_one_item(&src, &meta, &target)?;
        copied += 1;
    }
    Ok(copied)
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn move_items(paths: &[PathBuf], dest_dir: &Path) -> anyhow::Result<usize> {
    if paths.is_empty() {
        bail!("Select at least one item to move");
    }
    if paths.len() > MAX_DUPLICATE_ITEMS {
        bail!("Selection exceeds move limit (10,000 items)");
    }
    let canonical_dest = validate_canonical_dest_dir(dest_dir)?;
    let mut moved = 0usize;
    for raw in paths {
        let src = absolutize_path(raw)?;
        let meta = fs::symlink_metadata(&src)
            .with_context(|| format!("Item does not exist: {}", src.display()))?;
        let ft = meta.file_type();
        if !ft.is_file() && !ft.is_dir() && !ft.is_symlink() {
            bail!("Cannot move special file: {}", src.display());
        }
        if ft.is_dir() {
            let canonical_src = fs::canonicalize(&src)?;
            if canonical_dest == canonical_src || canonical_dest.starts_with(&canonical_src) {
                bail!("Cannot move a folder into itself or a subfolder: {}", src.display());
            }
        }
        if src
            .parent()
            .and_then(|parent| fs::canonicalize(parent).ok())
            .as_deref()
            == Some(canonical_dest.as_path())
        {
            continue;
        }
        let file_name = normal_file_name(&src)?;
        let target = unique_dest_path(&canonical_dest, &file_name, ft.is_dir())?;
        match fs::rename(&src, &target) {
            Ok(()) => {}
            Err(error) if error.raw_os_error() == Some(libc::EXDEV) => {
                copy_one_item(&src, &meta, &target)?;
                if ft.is_dir() {
                    fs::remove_dir_all(&src)?;
                } else {
                    fs::remove_file(&src)?;
                }
            }
            Err(error) => return Err(error.into()),
        }
        moved += 1;
    }
    Ok(moved)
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

    fn write_raw_stored_zip(path: &Path, entries: &[(&str, &[u8], u32)]) {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, external_attr) in entries {
            let offset = out.len() as u32;
            let mut crc = flate2::Crc::new();
            crc.update(data);
            let checksum = crc.sum();
            let name_bytes = name.as_bytes();
            let name_len = name_bytes.len() as u16;
            let data_len = data.len() as u32;

            // Local file header
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&0u16.to_le_bytes()); // stored method
            out.extend_from_slice(&0u16.to_le_bytes()); // mod time
            out.extend_from_slice(&0u16.to_le_bytes()); // mod date
            out.extend_from_slice(&checksum.to_le_bytes());
            out.extend_from_slice(&data_len.to_le_bytes());
            out.extend_from_slice(&data_len.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra len
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(data);

            // Central directory header
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&((3u16 << 8) | 20u16).to_le_bytes()); // Unix version made by
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&checksum.to_le_bytes());
            central.extend_from_slice(&data_len.to_le_bytes());
            central.extend_from_slice(&data_len.to_le_bytes());
            central.extend_from_slice(&name_len.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&external_attr.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }

        let central_offset = out.len() as u32;
        let central_size = central.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&central);

        // End of central directory record
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&central_size.to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());

        fs::write(path, out).unwrap();
    }

    #[test]
    fn extract_zip_rejects_zip_slip_absolute_paths_and_symlinks() {
        for bad in [
            "../evil.txt",
            "nested/../../evil.txt",
            "/etc/passwd",
            "\\windows\\system32\\cmd.exe",
            "C:evil.txt",
            "bad\0name.txt",
            "",
        ] {
            assert!(
                validate_zip_entry_name(bad).is_err(),
                "expected zip entry to be rejected: {bad:?}"
            );
        }
        assert!(validate_zip_entry_name("safe/dir/file.txt").is_ok());

        let dir = tempfile::tempdir().unwrap();
        let reg_mode = (0o100644u32) << 16;
        let sym_mode = (0o120777u32) << 16;

        let traversal_zip = dir.path().join("traversal.zip");
        write_raw_stored_zip(&traversal_zip, &[("../escaped.txt", b"pwn", reg_mode)]);
        assert!(extract_zip(&traversal_zip).is_err());
        assert!(!dir.path().join("traversal").exists());

        let absolute_zip = dir.path().join("absolute.zip");
        write_raw_stored_zip(&absolute_zip, &[("/tmp/xcast-never-write.txt", b"pwn", reg_mode)]);
        assert!(extract_zip(&absolute_zip).is_err());
        assert!(!dir.path().join("absolute").exists());

        let symlink_zip = dir.path().join("symlink.zip");
        write_raw_stored_zip(
            &symlink_zip,
            &[("escape", b"/etc/passwd", sym_mode), ("ok.txt", b"hi", reg_mode)],
        );
        assert!(extract_zip(&symlink_zip).is_err());
        assert!(!dir.path().join("symlink").exists());
    }

    #[test]
    fn compress_zip_and_extract_zip_round_trip_single_folder_and_multi() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("report.txt");
        fs::write(&file, b"hello zip world").unwrap();

        // Single file compression with collision-safe sibling archive naming.
        let zip1 = compress_zip(std::slice::from_ref(&file)).unwrap();
        assert_eq!(zip1, dir.path().join("report.zip"));
        let zip2 = compress_zip(std::slice::from_ref(&file)).unwrap();
        assert_eq!(zip2, dir.path().join("report 2.zip"));

        // Extract twice into collision-safe sibling directories.
        let ex1 = extract_zip(&zip1).unwrap();
        assert_eq!(ex1, dir.path().join("report"));
        assert_eq!(fs::read(ex1.join("report.txt")).unwrap(), b"hello zip world");
        let ex2 = extract_zip(&zip1).unwrap();
        assert_eq!(ex2, dir.path().join("report 2"));
        assert_eq!(fs::read(ex2.join("report.txt")).unwrap(), b"hello zip world");

        // Single folder compression preserves directory structure.
        let folder = dir.path().join("docs");
        fs::create_dir_all(folder.join("sub")).unwrap();
        fs::write(folder.join("sub/notes.md"), b"# Notes").unwrap();
        let folder_zip = compress_zip(std::slice::from_ref(&folder)).unwrap();
        assert_eq!(folder_zip, dir.path().join("docs.zip"));
        let folder_ex = extract_zip(&folder_zip).unwrap();
        assert_eq!(folder_ex, dir.path().join("docs 2"));
        assert_eq!(
            fs::read(folder_ex.join("docs/sub/notes.md")).unwrap(),
            b"# Notes"
        );

        // Multi-item compression stages into Archive.zip and extracts all items.
        let multi_zip = compress_zip(&[file.clone(), folder.clone()]).unwrap();
        assert_eq!(multi_zip, dir.path().join("Archive.zip"));
        let multi_ex = extract_zip(&multi_zip).unwrap();
        assert_eq!(multi_ex, dir.path().join("Archive"));
        assert_eq!(
            fs::read(multi_ex.join("report.txt")).unwrap(),
            b"hello zip world"
        );
        assert_eq!(
            fs::read(multi_ex.join("docs/sub/notes.md")).unwrap(),
            b"# Notes"
        );
    }

    #[test]
    fn move_items_and_copy_items_handle_collisions_symlinks_and_containment() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("src");
        let dest_dir = dir.path().join("dest");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dest_dir).unwrap();

        let file_a = src_dir.join("alpha.txt");
        fs::write(&file_a, b"alpha-v1").unwrap();
        let nested_dir = src_dir.join("bundle");
        fs::create_dir_all(nested_dir.join("inner")).unwrap();
        fs::write(nested_dir.join("inner/data.bin"), b"payload").unwrap();

        // Pre-populate a colliding file and a dangling symlink in dest_dir.
        fs::write(dest_dir.join("alpha.txt"), b"existing").unwrap();
        let outside_never = dir.path().join("never-touch.txt");
        std::os::unix::fs::symlink(&outside_never, dest_dir.join("alpha 2.txt")).unwrap();

        // Copy skips both the existing file and the dangling symlink without dereferencing it.
        let copied = copy_items(&[file_a.clone(), nested_dir.clone()], &dest_dir).unwrap();
        assert_eq!(copied, 2);
        assert_eq!(fs::read(dest_dir.join("alpha.txt")).unwrap(), b"existing");
        assert!(!outside_never.exists());
        assert_eq!(fs::read(dest_dir.join("alpha 3.txt")).unwrap(), b"alpha-v1");
        assert_eq!(
            fs::read(dest_dir.join("bundle/inner/data.bin")).unwrap(),
            b"payload"
        );
        assert!(file_a.exists());
        assert!(nested_dir.exists());

        // Reject symlinked dest_dir and copying/moving folder into itself or subfolder.
        let symlink_dest = dir.path().join("dest-link");
        std::os::unix::fs::symlink(&dest_dir, &symlink_dest).unwrap();
        assert!(copy_items(std::slice::from_ref(&file_a), &symlink_dest).is_err());
        assert!(move_items(std::slice::from_ref(&file_a), &symlink_dest).is_err());
        assert!(copy_items(std::slice::from_ref(&nested_dir), &nested_dir).is_err());
        assert!(move_items(std::slice::from_ref(&nested_dir), &nested_dir.join("inner")).is_err());

        // Move files and folders into dest_dir with collision safety; moving already-there item is a no-op.
        let moved = move_items(&[file_a.clone(), nested_dir.clone()], &dest_dir).unwrap();
        assert_eq!(moved, 2);
        assert!(!file_a.exists());
        assert!(!nested_dir.exists());
        assert_eq!(fs::read(dest_dir.join("alpha 4.txt")).unwrap(), b"alpha-v1");
        assert_eq!(
            fs::read(dest_dir.join("bundle 2/inner/data.bin")).unwrap(),
            b"payload"
        );
        assert_eq!(
            move_items(&[dest_dir.join("alpha 4.txt")], &dest_dir).unwrap(),
            0
        );
        assert!(dest_dir.join("alpha 4.txt").exists());
    }
}
