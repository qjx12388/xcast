use anyhow::{ensure, Context, Result};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MAX_ICON_BYTES: u64 = 2 * 1024 * 1024;

fn valid_svg(bytes: &[u8]) -> bool {
    let mut text = String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').to_owned();
    loop {
        text = text.trim_start().to_owned();
        if let Some(rest) = text.strip_prefix("<?xml") {
            let Some((_, after)) = rest.split_once("?>") else { return false };
            text = after.to_owned();
        } else if let Some(rest) = text.strip_prefix("<!--") {
            let Some((_, after)) = rest.split_once("-->") else { return false };
            text = after.to_owned();
        } else {
            break;
        }
    }
    text.strip_prefix("<svg")
        .and_then(|rest| rest.chars().next())
        .is_some_and(|character| character.is_whitespace() || matches!(character, '>' | '/'))
}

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
        "svg" => valid_svg(&bytes),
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
    if cache_dir
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        anyhow::bail!("Icon cache directory cannot be a symlink");
    }
    std::fs::create_dir_all(cache_dir)?;
    if cache_dir
        .symlink_metadata()?
        .file_type()
        .is_symlink()
    {
        anyhow::bail!("Icon cache directory cannot be a symlink");
    }
    let cache_dir = cache_dir.canonicalize()?;
    #[cfg(unix)]
    std::fs::set_permissions(&cache_dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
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
    if Path::new(source).is_absolute() {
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
        let suffix = name.strip_prefix(stem)?;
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

pub fn sources_to_schedule(
    sources: &std::collections::HashMap<String, String>,
    pending: &std::collections::HashSet<String>,
) -> Vec<(String, String)> {
    let mut sources = sources
        .iter()
        .filter(|(id, _)| !pending.contains(*id))
        .map(|(id, source)| (id.clone(), source.clone()))
        .collect::<Vec<_>>();
    sources.sort_by(|left, right| left.0.cmp(&right.0));
    sources
}

pub fn path_is_within(directory: &Path, path: &Path) -> bool {
    let directory = directory.canonicalize().unwrap_or_else(|_| directory.to_path_buf());
    let path = path.canonicalize().unwrap_or_else(|_| {
        let parent = path
            .parent()
            .and_then(|parent| parent.canonicalize().ok())
            .unwrap_or_else(|| path.parent().unwrap_or(Path::new("")).to_path_buf());
        parent.join(path.file_name().unwrap_or_default())
    });
    path.starts_with(directory)
}

pub fn prune_catalog_icons(
    icons: &mut std::collections::HashMap<String, Option<PathBuf>>,
    current_ids: &[String],
) {
    let current: std::collections::HashSet<&str> =
        current_ids.iter().map(String::as_str).collect();
    icons.retain(|id, path| path.is_some() && current.contains(id.as_str()));
}

pub fn apply_icon_results(
    icons: &mut std::collections::HashMap<String, Option<PathBuf>>,
    current_generation: u64,
    result_generation: u64,
    results: Vec<(String, Option<PathBuf>)>,
) -> bool {
    if current_generation != result_generation {
        return false;
    }
    icons.extend(results);
    true
}

pub fn linux_icon_roots() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    let mut roots = vec![data.join("icons/hicolor"), home.join(".icons/hicolor")];
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    roots.extend(
        std::env::split_paths(&dirs)
            .filter(|path| path.is_absolute())
            .map(|path| path.join("icons/hicolor")),
    );
    roots.extend(
        std::env::split_paths(&dirs)
            .filter(|path| path.is_absolute())
            .map(|path| path.join("pixmaps")),
    );
    roots.push(PathBuf::from("/usr/share/pixmaps"));
    roots
}

pub fn resolve_batch(
    sources: Vec<(String, String)>,
    roots: &[PathBuf],
    cache_dir: &Path,
) -> Vec<(String, Option<PathBuf>)> {
    #[cfg(target_os = "windows")]
    {
        let _ = roots;
        resolve_windows_batch(&sources, cache_dir)
    }
    #[cfg(target_os = "linux")]
    {
        sources
            .into_iter()
            .map(|(id, source)| {
                let path = resolve_linux_icon(roots, &source)
                    .and_then(|path| cache_icon_file(&path, cache_dir).ok());
                (id, path)
            })
            .collect()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (roots, cache_dir);
        sources.into_iter().map(|(id, _)| (id, None)).collect()
    }
}

#[cfg(target_os = "windows")]
pub fn resolve_windows_batch(
    sources: &[(String, String)],
    cache_dir: &Path,
) -> Vec<(String, Option<PathBuf>)> {
    #[derive(serde::Serialize)]
    struct Input<'a> {
        id: &'a str,
        target: &'a str,
        cache: &'a str,
    }
    #[derive(serde::Deserialize)]
    struct Output {
        #[serde(rename = "Id")]
        id: String,
        #[serde(rename = "Path")]
        path: Option<String>,
        #[serde(rename = "Base")]
        base: Option<String>,
        #[serde(rename = "Candidates")]
        candidates: Option<Vec<String>>,
        #[serde(rename = "Package")]
        package: Option<String>,
        #[serde(rename = "Error")]
        error: Option<String>,
    }
    const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$records = Get-Content -Raw -LiteralPath $env:XCAST_POWERSHELL_INPUT | ConvertFrom-Json
$results = @()
foreach ($record in @($records)) {
    try {
        $cache = [string]$record.Cache
        $target = [string]$record.Target
        $appId = if ($target.StartsWith('shell:AppsFolder\')) { $target.Substring(17) } else { $target }
        if ($appId.Contains('!')) {
            $parts = $appId.Split('!', 2)
            $package = Get-AppxPackage | Where-Object { $_.PackageFamilyName -eq $parts[0] } | Select-Object -First 1
            if ($null -eq $package) { continue }
            [xml]$manifest = Get-Content -Raw -LiteralPath (Join-Path $package.InstallLocation 'AppxManifest.xml')
            $application = @($manifest.Package.Applications.Application) | Where-Object { $_.Id -eq $parts[1] } | Select-Object -First 1
            $logo = if ($null -ne $application) { $application.VisualElements.GetAttribute('Square44x44Logo') } else { '' }
            if ([string]::IsNullOrWhiteSpace($logo)) { $logo = $manifest.Package.Properties.Logo }
            if ([string]::IsNullOrWhiteSpace($logo) -or $logo.StartsWith('ms-resource:')) { continue }
            $base = Join-Path $package.InstallLocation $logo
            $directory = Split-Path -Parent $base
            $candidates = @(Get-ChildItem -LiteralPath $directory -File | ForEach-Object { $_.FullName })
            $results += @{ Id = $record.Id; Base = $base; Candidates = $candidates; Package = $package.InstallLocation }
            continue
        }
        $path = $appId
        if ($path.EndsWith('.lnk')) {
            $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($path)
            if ($shortcut.IconLocation) {
                $location = [string]$shortcut.IconLocation
                $match = [regex]::Match($location, '^(.*),(-?\d+)$')
                if ($match.Success -and [int]$match.Groups[2].Value -ne 0) {
                    $path = $shortcut.TargetPath
                } elseif ($match.Success) {
                    $path = $match.Groups[1].Value
                } else {
                    $path = $location
                }
            } else {
                $path = $shortcut.TargetPath
            }
        }
        if ($path.EndsWith('.appref-ms') -or -not (Test-Path -LiteralPath $path -PathType Leaf)) { continue }
        $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($path)
        $bitmap = $icon.ToBitmap()
        $extracted = Join-Path $cache ('extract-' + [guid]::NewGuid().ToString('N') + '.png')
        $bitmap.Save($extracted, [System.Drawing.Imaging.ImageFormat]::Png)
        $bitmap.Dispose()
        $icon.Dispose()
        $results += @{ Id = $record.Id; Path = $extracted }
    } catch {
        $results += @{ Id = $record.Id; Error = $_.Exception.Message }
    }
}
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
ConvertTo-Json -InputObject @($results) -Depth 4 -Compress
"#;
    let fallback = || sources.iter().map(|(id, _)| (id.clone(), None)).collect::<Vec<_>>();
    if sources.is_empty() || sources.len() > 16 {
        return fallback();
    }
    let result = (|| -> Result<Vec<Output>> {
        std::fs::create_dir_all(cache_dir)?;
        let input = cache_dir.join(format!("sources-{}.json", uuid::Uuid::new_v4()));
        let cache = cache_dir.to_string_lossy();
        let inputs = sources
            .iter()
            .map(|(id, target)| Input { id, target, cache: &cache })
            .collect::<Vec<_>>();
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&input)?
            .write_all(&serde_json::to_vec(&inputs)?)?;
        let output = crate::catalog::run_windows_powershell(SCRIPT, Some(&input));
        let _ = std::fs::remove_file(&input);
        let bytes = output?;
        if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
            return Ok(Vec::new());
        }
        Ok(serde_json::from_slice(&bytes)?)
    })();
    let records = match result {
        Ok(records) => records,
        Err(error) => {
            eprintln!("xcast: Windows icon batch failed: {error:#}");
            return fallback();
        }
    };
    sources
        .iter()
        .map(|(id, _)| {
            let record = records.iter().find(|record| record.id == *id);
            if let Some(error) = record.and_then(|record| record.error.as_ref()) {
                eprintln!("xcast: icon {id} failed: {error}");
            }
            let source = record.and_then(|record| {
                if let Some(path) = &record.path {
                    Some(PathBuf::from(path))
                } else {
                    let base = PathBuf::from(record.base.as_ref()?);
                    let candidates = record
                        .candidates
                        .as_ref()?
                        .iter()
                        .map(PathBuf::from)
                        .collect::<Vec<_>>();
                    select_uwp_logo(&base, &candidates).filter(|path| {
                        record
                            .package
                            .as_ref()
                            .is_some_and(|package| path_is_within(Path::new(package), path))
                    })
                }
            });
            let cached = source.and_then(|path| match cache_icon_file(&path, cache_dir) {
                Ok(path) => Some(path),
                Err(error) => {
                    eprintln!("xcast: icon {id} cache failed: {error:#}");
                    None
                }
            });
            if let Some(path) = record.and_then(|record| record.path.as_ref()) {
                let _ = std::fs::remove_file(path);
            }
            (id.clone(), cached)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::{HashMap, HashSet}, path::PathBuf};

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
        assert!(second.starts_with(cache.canonicalize().unwrap()));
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

    #[test]
    fn new_catalog_keeps_hits_and_retries_failures_only_for_current_ids() {
        let mut icons = HashMap::from([
            ("kept".to_string(), Some(PathBuf::from("icon.png"))),
            ("failed".to_string(), None),
            ("removed".to_string(), Some(PathBuf::from("old.png"))),
        ]);
        prune_catalog_icons(&mut icons, &["kept".into(), "failed".into(), "new".into()]);
        assert_eq!(icons.len(), 1);
        assert_eq!(icons.get("kept"), Some(&Some(PathBuf::from("icon.png"))));
    }

    #[test]
    fn stale_generation_does_not_apply_results() {
        let mut icons = HashMap::new();
        assert!(!apply_icon_results(
            &mut icons,
            2,
            1,
            vec![("app".into(), Some(PathBuf::from("old.png")))],
        ));
        assert!(icons.is_empty());
        assert!(apply_icon_results(&mut icons, 2, 2, vec![("app".into(), None)]));
        assert_eq!(icons.get("app"), Some(&None));
    }

    #[test]
    fn schedules_current_sources_again_without_pending_duplicates() {
        let sources = HashMap::from([
            ("changed".into(), "same-path.png".into()),
            ("pending".into(), "pending.png".into()),
        ]);
        let pending = HashSet::from(["pending".into()]);
        assert_eq!(sources_to_schedule(&sources, &pending), vec![("changed".into(), "same-path.png".into())]);
    }

    #[test]
    fn rejects_fake_uwp_prefix_and_package_escape() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("package");
        let assets = package.join("Assets");
        std::fs::create_dir_all(&assets).unwrap();
        let base = assets.join("Square44x44Logo");
        let valid = assets.join("Square44x44Logo.scale-150.png");
        let fake = assets.join("Fake.scale-150.png");
        assert_eq!(select_uwp_logo(&base, &[valid.clone(), fake]), Some(valid.clone()));
        assert!(path_is_within(&package, &valid));
        let outside = dir.path().join("outside.png");
        assert!(!path_is_within(&package, &outside));
        #[cfg(unix)]
        {
            let link = assets.join("escape.png");
            std::fs::write(&outside, PNG).unwrap();
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(!path_is_within(&package, &link));
        }
    }

    #[test]
    fn rejects_svg_lookalikes_and_cache_directory_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let html = dir.path().join("fake.svg");
        std::fs::write(&html, b"<html><svg></svg></html>").unwrap();
        assert!(validate_icon_file(&html).is_err());
        let source = dir.path().join("source.png");
        std::fs::write(&source, PNG).unwrap();
        #[cfg(unix)]
        {
            let actual = dir.path().join("actual");
            let link = dir.path().join("linked");
            std::os::unix::fs::symlink(&actual, &link).unwrap();
            assert!(cache_icon_file(&source, &link).is_err());
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn extracts_a_real_executable_icon() {
        let cache = tempfile::tempdir().unwrap();
        let executable = PathBuf::from(r"C:\Windows\System32\notepad.exe");
        assert!(executable.is_file());
        let shortcut_dir = cache.path().join("comma,directory");
        std::fs::create_dir_all(&shortcut_dir).unwrap();
        let shortcut = shortcut_dir.join("fixture.lnk");
        let indexed = shortcut_dir.join("indexed.lnk");
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:XCAST_TEST_LINK); $s.TargetPath=$env:XCAST_TEST_TARGET; $s.IconLocation=$env:XCAST_TEST_ICON; $s.Save()"])
            .env("XCAST_TEST_TARGET", &executable)
            .env("XCAST_TEST_ICON", format!("{},0", executable.display()))
            .env("XCAST_TEST_LINK", &shortcut)
            .status()
            .unwrap();
        assert!(status.success());
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:XCAST_TEST_LINK); $s.TargetPath=$env:XCAST_TEST_TARGET; $s.IconLocation=$env:XCAST_TEST_ICON; $s.Save()"])
            .env("XCAST_TEST_TARGET", &executable)
            .env("XCAST_TEST_ICON", format!("{},2", executable.display()))
            .env("XCAST_TEST_LINK", &indexed)
            .status()
            .unwrap();
        assert!(status.success());
        let sources = vec![
            ("executable".to_string(), executable.to_string_lossy().into_owned()),
            ("shortcut".to_string(), shortcut.to_string_lossy().into_owned()),
            ("indexed".to_string(), indexed.to_string_lossy().into_owned()),
        ];
        let result = resolve_windows_batch(&sources, cache.path());
        for (_, path) in result {
            let path = path.expect("executable or shortcut icon");
            let bytes = std::fs::read(path).unwrap();
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(bytes.len() > 100);
        }
    }
}
