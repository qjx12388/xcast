use anyhow::{ensure, Context, Result};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MAX_ICON_BYTES: u64 = 2 * 1024 * 1024;

pub fn validate_icon_file(path: &Path) -> Result<PathBuf> {
    let canonical = path.canonicalize().context("Resolve icon file")?;
    let metadata = canonical.metadata().context("Read icon metadata")?;
    ensure!(metadata.is_file(), "Icon is not a regular file");
    ensure!(metadata.len() <= MAX_ICON_BYTES, "Icon exceeds 2 MiB");
    let extension = canonical
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .context("Icon extension is missing")?;
    ensure!(matches!(extension.as_str(), "png" | "svg" | "ico"), "Unsupported icon format");
    let mut bytes = Vec::new();
    std::fs::File::open(&canonical)?
        .take(4096)
        .read_to_end(&mut bytes)?;
    let valid = match extension.as_str() {
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "ico" => bytes.starts_with(b"\x00\x00\x01\x00"),
        "svg" => String::from_utf8_lossy(&bytes).contains("<svg"),
        _ => false,
    };
    ensure!(valid, "Icon signature does not match its format");
    Ok(canonical)
}

pub fn cache_icon_file(source: &Path, cache_dir: &Path) -> Result<PathBuf> {
    let source = validate_icon_file(source)?;
    let metadata = source.metadata()?;
    let modified = metadata
        .modified()
        .unwrap_or(UNIX_EPOCH)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut key = source.to_string_lossy().as_bytes().to_vec();
    key.extend_from_slice(&metadata.len().to_le_bytes());
    key.extend_from_slice(&modified.to_le_bytes());
    let key = crate::hash::fnv1a64(&key);
    let extension = source.extension().and_then(|value| value.to_str()).unwrap();
    std::fs::create_dir_all(cache_dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(cache_dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    let target = cache_dir.join(format!("{key:016x}.{extension}"));
    if target.symlink_metadata().is_ok() {
        if target.symlink_metadata()?.file_type().is_symlink() {
            std::fs::remove_file(&target)?;
        } else if validate_icon_file(&target).is_ok() {
            return Ok(target);
        } else {
            std::fs::remove_file(&target)?;
        }
    }
    let temporary = cache_dir.join(format!(".{key:016x}-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    #[cfg(unix)]
    std::fs::set_permissions(&temporary, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    let result = (|| -> Result<()> {
        file.write_all(&std::fs::read(&source)?)?;
        file.sync_all()?;
        std::fs::rename(&temporary, &target)?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        if validate_icon_file(&target).is_ok() {
            return Ok(target);
        }
        return Err(error);
    }
    validate_icon_file(&target)?;
    Ok(target)
}

pub fn resolve_linux_icon(roots: &[PathBuf], source: &str) -> Option<PathBuf> {
    if source.starts_with('/') {
        return validate_icon_file(Path::new(source)).ok();
    }
    if source.is_empty()
        || !source
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-'))
    {
        return None;
    }
    for root in roots {
        if root.file_name().is_some_and(|name| name == "pixmaps") {
            for extension in ["png", "svg", "ico"] {
                if let Ok(path) = validate_icon_file(&root.join(format!("{source}.{extension}"))) {
                    return Some(path);
                }
            }
            continue;
        }
        let mut bitmaps = Vec::new();
        let mut scalable = None;
        let sizes = std::fs::read_dir(root).ok().into_iter().flatten().flatten();
        for size in sizes {
            let directory = size.path();
            let name = size.file_name().to_string_lossy().into_owned();
            for extension in ["png", "svg", "ico"] {
                let path = directory.join("apps").join(format!("{source}.{extension}"));
                let Ok(path) = validate_icon_file(&path) else { continue };
                if name == "scalable" && extension == "svg" {
                    scalable = Some(path);
                    continue;
                }
                let Some((pixels, _)) = name.split_once('x').map(|(pixels, _)| (pixels.parse::<u32>(), pixels)) else { continue };
                let Ok(pixels) = pixels else { continue };
                bitmaps.push((pixels, path));
            }
        }
        bitmaps.sort_by(|(left_size, left), (right_size, right)| {
            left_size
                .abs_diff(64)
                .cmp(&right_size.abs_diff(64))
                .then_with(|| right_size.cmp(left_size))
                .then_with(|| left.cmp(right))
        });
        if let Some((pixels, path)) = bitmaps.first() {
            if *pixels >= 64 {
                return Some(path.clone());
            }
        }
        if scalable.is_some() {
            return scalable;
        }
        if let Some((_, path)) = bitmaps.into_iter().next() {
            return Some(path);
        }
    }
    None
}

pub fn parse_windows_icon_location(value: &str) -> (String, i32) {
    let value = value.trim();
    if let Some((path, index)) = value.rsplit_once(',') {
        if let Ok(index) = index.trim().parse::<i32>() {
            return (path.trim().into(), index);
        }
    }
    (value.into(), 0)
}

pub fn select_uwp_logo(base: &Path, candidates: &[PathBuf]) -> Option<PathBuf> {
    if base.to_string_lossy().starts_with("ms-resource:") {
        return None;
    }
    let stem = base.file_stem()?.to_str()?;
    let parent = base.parent()?;
    let mut matches = candidates.iter().filter_map(|candidate| {
        if candidate.parent() != Some(parent) {
            return None;
        }
        let name = candidate.file_name()?.to_str()?;
        if !name.to_ascii_lowercase().ends_with(".png") {
            return None;
        }
        let suffix = name.get(stem.len()..)?;
        let (pixels, target_size) = if let Some(scale) = suffix.strip_prefix(".scale-") {
            let scale = scale.strip_suffix(".png")?.parse::<u32>().ok()?;
            (44 * scale / 100, false)
        } else if let Some(size) = suffix.strip_prefix(".targetsize-") {
            (size.strip_suffix(".png")?.parse::<u32>().ok()?, true)
        } else if suffix.eq_ignore_ascii_case(".png") {
            (44, false)
        } else {
            return None;
        };
        Some((pixels.abs_diff(64), !target_size, candidate.clone()))
    }).collect::<Vec<_>>();
    matches.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)).then_with(|| left.2.cmp(&right.2)));
    matches.into_iter().next().map(|(_, _, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfixture";
    const ICO: &[u8] = b"\x00\x00\x01\x00fixture";
    const SVG: &[u8] = b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";

    #[test]
    fn validates_supported_signatures_and_rejects_bad_sources() {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in [("icon.png", PNG), ("icon.ico", ICO), ("icon.svg", SVG)] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert!(validate_icon_file(&path).is_ok());
        }
        let xpm = dir.path().join("icon.xpm");
        std::fs::write(&xpm, b"/* XPM */").unwrap();
        assert!(validate_icon_file(&xpm).is_err());
        let wrong = dir.path().join("wrong.png");
        std::fs::write(&wrong, b"not a png").unwrap();
        assert!(validate_icon_file(&wrong).is_err());
        let large = dir.path().join("large.png");
        std::fs::write(&large, vec![0; 2 * 1024 * 1024 + 1]).unwrap();
        assert!(validate_icon_file(&large).is_err());
    }

    #[test]
    fn resolves_absolute_pixmaps_and_nearest_hicolor_icons() {
        let dir = tempfile::tempdir().unwrap();
        let absolute = dir.path().join("absolute.png");
        std::fs::write(&absolute, PNG).unwrap();
        assert_eq!(resolve_linux_icon(&[], absolute.to_str().unwrap()), Some(absolute.canonicalize().unwrap()));

        let hicolor = dir.path().join("hicolor");
        for size in ["32x32", "64x64"] {
            let path = hicolor.join(size).join("apps");
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("fixture.png"), PNG).unwrap();
        }
        let selected = resolve_linux_icon(&[hicolor], "fixture").unwrap();
        assert!(selected.to_string_lossy().contains("64x64"));

        let pixmaps = dir.path().join("pixmaps");
        std::fs::create_dir_all(&pixmaps).unwrap();
        std::fs::write(pixmaps.join("plain.svg"), SVG).unwrap();
        assert!(resolve_linux_icon(&[pixmaps], "plain").unwrap().ends_with("plain.svg"));
    }

    #[test]
    fn prefers_svg_over_upscaled_bitmap_and_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let hicolor = dir.path().join("hicolor");
        let bitmap = hicolor.join("32x32/apps");
        let scalable = hicolor.join("scalable/apps");
        std::fs::create_dir_all(&bitmap).unwrap();
        std::fs::create_dir_all(&scalable).unwrap();
        std::fs::write(bitmap.join("fixture.png"), PNG).unwrap();
        std::fs::write(scalable.join("fixture.svg"), SVG).unwrap();
        assert!(resolve_linux_icon(&[hicolor], "fixture").unwrap().ends_with("fixture.svg"));
        for source in ["", "../icon", "a/b", "a\\b"] {
            assert_eq!(resolve_linux_icon(&[], source), None);
        }
    }

    #[test]
    fn cache_path_changes_when_source_changes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.png");
        let cache = dir.path().join("profile-cache");
        std::fs::write(&source, PNG).unwrap();
        let first = cache_icon_file(&source, &cache).unwrap();
        let cached = validate_icon_file(&first).unwrap();
        assert_eq!(cached, first.canonicalize().unwrap());
        std::fs::write(&source, [PNG, b"changed"].concat()).unwrap();
        let second = cache_icon_file(&source, &cache).unwrap();
        assert_ne!(first, second);
        assert!(second.starts_with(&cache));
    }

    #[test]
    fn windows_icon_location_and_uwp_variant_selection() {
        assert_eq!(parse_windows_icon_location(r"C:\Apps\app.exe"), (r"C:\Apps\app.exe".into(), 0));
        assert_eq!(parse_windows_icon_location(r"C:\Apps\app.exe,2"), (r"C:\Apps\app.exe".into(), 2));
        assert_eq!(parse_windows_icon_location(r"C:\Apps,old\app.exe").0, r"C:\Apps,old\app.exe");

        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("Assets/Square44x44Logo");
        let candidates = vec![
            dir.path().join("Assets/Square44x44Logo.scale-100.png"),
            dir.path().join("Assets/Square44x44Logo.scale-150.png"),
            dir.path().join("Assets/Square44x44Logo.targetsize-64.png"),
        ];
        assert_eq!(select_uwp_logo(&base, &candidates), Some(candidates[2].clone()));
        assert_eq!(select_uwp_logo(&base, &candidates[..2]), Some(candidates[1].clone()));
        assert_eq!(select_uwp_logo(&PathBuf::from("ms-resource:logo"), &candidates), None);
    }
}
