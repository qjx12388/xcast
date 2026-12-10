use anyhow::{bail, Context as _, Result};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenshotEntry {
    pub path: PathBuf,
    pub name: String,
    pub size_bytes: u64,
    pub modified_at: SystemTime,
}

fn is_screenshot_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "heic"))
}

pub fn capture_directories() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(output) = Command::new("/usr/bin/defaults")
        .args(["read", "com.apple.screencapture", "location"])
        .output()
    {
        if output.status.success() {
            let raw = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !raw.is_empty() {
                let p = PathBuf::from(&raw);
                if p.is_dir() {
                    dirs.push(p);
                }
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for sub in ["Desktop", "Pictures/Screenshots", "Pictures"] {
            let p = home.join(sub);
            if p.is_dir() && !dirs.contains(&p) {
                dirs.push(p);
            }
        }
    }
    dirs
}

pub fn scan_screenshot_dirs(dirs: &[PathBuf], limit: usize) -> Vec<ScreenshotEntry> {
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_screenshot_extension(&path) {
                continue;
            }
            if !seen.insert(path.clone()) {
                continue;
            }
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified_at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Screenshot")
                .to_owned();
            items.push(ScreenshotEntry {
                path,
                name,
                size_bytes: meta.len(),
                modified_at,
            });
        }
    }
    items.sort_by(|a, b| b.modified_at.cmp(&a.modified_at).then_with(|| a.name.cmp(&b.name)));
    items.truncate(limit.clamp(1, 200));
    items
}

pub fn list_screenshots(limit: usize) -> Vec<ScreenshotEntry> {
    let dirs = capture_directories();
    scan_screenshot_dirs(&dirs, limit)
}

struct TempPngGuard(PathBuf);

impl Drop for TempPngGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn ocr_temp_png_bytes(png_bytes: &[u8]) -> Result<crate::native_apple::OcrResult> {
    if png_bytes.is_empty() || png_bytes.len() > 20 * 1024 * 1024 {
        bail!("Clipboard PNG missing or exceeds 20 MiB limit");
    }
    let temp = std::env::temp_dir().join(format!("xcast-ocr-{}.png", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp).context("Failed to create temporary OCR file")?;
    file.write_all(png_bytes)?;
    drop(file);
    let _guard = TempPngGuard(temp.clone());
    crate::native_apple::ocr_image(&temp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_screenshot_dirs_filters_extensions_and_sorts_newest_first() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let old_png = dir.path().join("old.png");
        let new_jpg = dir.path().join("new.jpeg");
        let ignore_txt = dir.path().join("notes.txt");
        fs::write(&old_png, b"old")?;
        std::thread::sleep(std::time::Duration::from_millis(15));
        fs::write(&new_jpg, b"new")?;
        fs::write(&ignore_txt, b"ignore")?;

        let found = scan_screenshot_dirs(&[dir.path().to_path_buf()], 50);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "new.jpeg");
        assert_eq!(found[1].name, "old.png");
        Ok(())
    }

    #[test]
    fn temp_guard_deletes_file_on_drop() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("temp-ocr.png");
        fs::write(&path, b"png")?;
        {
            let _g = TempPngGuard(path.clone());
            assert!(path.exists());
        }
        assert!(!path.exists());
        Ok(())
    }
}
