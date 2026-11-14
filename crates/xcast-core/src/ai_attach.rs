use anyhow::{ensure, Context, Result};
use crate::ai::Document;
use std::path::{Path, PathBuf};

const EXTENSIONS: &[&str] = &["txt", "md", "csv", "json", "log", "rs", "js", "ts", "py"];

pub fn documents(paths: &[PathBuf]) -> Result<Vec<Document>> {
    ensure!(paths.len() <= 8, "Choose at most 8 text attachments");
    let mut total = 0usize;
    let mut documents = Vec::new();
    for path in paths {
        let document = read_granted_file(path)?;
        total += document.text.len();
        ensure!(total <= 1024 * 1024, "Attachments exceed 1 MiB total");
        documents.push(document);
    }
    crate::ai::validate_documents(&documents)?;
    Ok(documents)
}

pub fn read_granted_file(path: &Path) -> Result<Document> {
    let extension = path.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
    ensure!(EXTENSIONS.contains(&extension.as_str()), "Choose UTF-8 text, Markdown, CSV, JSON, logs or source files");
    let bytes = read_verified(path)?;
    ensure!(!bytes.contains(&0), "Binary attachments are unsupported");
    let text = String::from_utf8(bytes).context("Attachment must be UTF-8 text")?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().chars().filter(|character| !character.is_control()).take(180).collect();
    Ok(Document { name, text })
}

#[cfg(unix)]
fn read_verified(path: &Path) -> Result<Vec<u8>> {
    use std::{io::Read, os::unix::fs::{MetadataExt, OpenOptionsExt}};
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    let before = file.metadata()?;
    ensure!(before.is_file(), "Attachment must be a regular file");
    ensure!(before.len() <= 256 * 1024, "Attachment exceeds 256 KiB");
    let mut bytes = Vec::new();
    (&file).take(256 * 1024 + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    ensure!(before.dev() == after.dev() && before.ino() == after.ino(), "Attachment changed while reading");
    ensure!(bytes.len() <= 256 * 1024, "Attachment exceeds 256 KiB");
    Ok(bytes)
}

#[cfg(windows)]
fn read_verified(path: &Path) -> Result<Vec<u8>> {
    use std::{io::Read, os::windows::{ffi::OsStrExt, io::FromRawHandle}};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, GENERIC_READ, GetLastError};
    let wide = path.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    let raw = unsafe { CreateFileW(wide.as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut()) };
    ensure!(raw != INVALID_HANDLE_VALUE, "Cannot open attachment ({})", unsafe { GetLastError() });
    let mut file = unsafe { std::fs::File::from_raw_handle(raw) };
    let mut before = BY_HANDLE_FILE_INFORMATION::default();
    let result = unsafe { GetFileInformationByHandle(raw, &mut before) };
    ensure!(result != 0, "Cannot verify attachment identity");
    ensure!(before.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0, "Attachment cannot be a reparse point");
    ensure!(before.dwFileAttributes & 0x10 == 0, "Attachment must be a regular file");
    let mut bytes = Vec::new();
    (&file).take(256 * 1024 + 1).read_to_end(&mut bytes)?;
    let mut after = BY_HANDLE_FILE_INFORMATION::default();
    let result = unsafe { GetFileInformationByHandle(raw, &mut after) };
    ensure!(result != 0, "Cannot recheck attachment identity");
    ensure!(before.dwVolumeSerialNumber == after.dwVolumeSerialNumber && before.nFileIndexHigh == after.nFileIndexHigh && before.nFileIndexLow == after.nFileIndexLow, "Attachment changed while reading");
    ensure!(bytes.len() <= 256 * 1024, "Attachment exceeds 256 KiB");
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_are_text_limited_and_identity_checked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        std::fs::write(&path, "explicit text").unwrap();
        assert_eq!(documents(&[path.clone()]).unwrap()[0].text, "explicit text");
        let binary = dir.path().join("secret.bin");
        std::fs::write(&binary, b"binary").unwrap();
        assert!(documents(&[binary]).is_err());
        let nul = dir.path().join("nul.txt");
        std::fs::write(&nul, b"a\0b").unwrap();
        assert!(documents(&[nul]).is_err());
        let large = dir.path().join("large.txt");
        std::fs::write(&large, vec![b'x'; 256 * 1024 + 1]).unwrap();
        assert!(documents(&[large]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_not_a_picker_grant() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.txt");
        std::fs::write(&target, "private").unwrap();
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(target, &link).unwrap();
        assert!(documents(&[link]).is_err());
    }
}
