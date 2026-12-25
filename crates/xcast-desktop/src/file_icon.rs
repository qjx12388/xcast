use std::{
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
};

// Include bundle resources because installing/updating an icon need not change the .app directory.
fn cache_path(source: &str) -> Option<PathBuf> {
    let path = Path::new(source);
    if !path.is_absolute() || !path.exists() {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    fn stamp(path: &Path, hasher: &mut impl Hasher) {
        path.hash(hasher);
        let metadata = fs::metadata(path).ok();
        metadata
            .as_ref()
            .map(|m| (m.len(), m.modified().ok()))
            .hash(hasher);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            metadata.map(|m| (m.dev(), m.ino())).hash(hasher);
        }
    }
    stamp(path, &mut hasher);
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        stamp(&path.join("Contents/Info.plist"), &mut hasher);
        let resources = path.join("Contents/Resources");
        stamp(&resources, &mut hasher);
        let mut icons = fs::read_dir(resources)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|item| item.ok().map(|item| item.path()))
            .filter(|path| {
                path.extension().is_some_and(|ext| {
                    ["icns", "car", "icon", "png"]
                        .iter()
                        .any(|suffix| ext.eq_ignore_ascii_case(suffix))
                })
            })
            .collect::<Vec<_>>();
        icons.sort();
        for icon in icons {
            stamp(&icon, &mut hasher);
        }
    }
    Some(
        std::env::temp_dir()
            .join("xcast-file-icons")
            .join(format!("v3-{:016x}.png", hasher.finish())),
    )
}

pub(crate) fn is_current(source: &str, cached: &str) -> bool {
    cache_path(source).is_some_and(|path| path == Path::new(cached) && path.is_file())
}

const ICON_BATCH_SIZE: usize = 8;

const BATCH_ICON_SCRIPT: &str = r#"
ObjC.import('AppKit'); ObjC.import('Foundation'); ObjC.import('CoreImage');
function run(argv) {
  const fm = $.NSFileManager.defaultManager;
  const workspace = $.NSWorkspace.sharedWorkspace;
  let genericAppTiff = null;
  function getGenericAppTiff() {
    if (genericAppTiff === null) {
      const generic = workspace.iconForFileType('app');
      genericAppTiff = (generic && !generic.isNil()) ? generic.TIFFRepresentation : false;
    }
    return genericAppTiff || null;
  }
  function hasVisiblePixels(img) {
    if (!img || img.isNil()) return false;
    const probe = $.NSImage.alloc.initWithSize($.NSMakeSize(16, 16));
    probe.lockFocus;
    img.drawInRectFromRectOperationFraction($.NSMakeRect(0, 0, 16, 16), $.NSZeroRect, $.NSCompositingOperationCopy, 1);
    probe.unlockFocus;
    const tiff = probe.TIFFRepresentation;
    if (!tiff || tiff.isNil()) return false;
    const rep = $.NSBitmapImageRep.alloc.initWithData(tiff);
    if (!rep || rep.isNil()) return false;
    const w = rep.pixelsWide, h = rep.pixelsHigh;
    const ciImage = $.CIImage.alloc.initWithBitmapImageRep(rep);
    const filter = ciImage && !ciImage.isNil() ? $.CIFilter.filterWithName('CIAreaMaximumAlpha') : null;
    if (filter && !filter.isNil()) {
      filter.setValueForKey(ciImage, 'inputImage');
      filter.setValueForKey($.CIVector.vectorWithCGRect($.CGRectMake(0, 0, w, h)), 'inputExtent');
      const out = filter.outputImage;
      if (out && !out.isNil()) {
        const outRep = $.NSBitmapImageRep.alloc.initWithCIImage(out);
        if (outRep && !outRep.isNil()) {
          const c = outRep.colorAtXY(0, 0);
          if (c && !c.isNil()) return c.alphaComponent > 0;
        }
      }
    }
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const c = rep.colorAtXY(x, y);
        if (c && !c.isNil() && c.alphaComponent > 0) return true;
      }
    }
    return false;
  }
  function resolveOne(sourceStr, outputStr) {
    const input = $.NSString.stringWithString(sourceStr);
    const output = $.NSString.stringWithString(outputStr);
    const isApp = sourceStr.toLowerCase().endsWith('.app');
    function workspaceIcon() {
      const candidate = workspace.iconForFile(input);
      if (!candidate || candidate.isNil()) return null;
      if (isApp) {
        const candidateTiff = candidate.TIFFRepresentation;
        const genericTiff = getGenericAppTiff();
        if (candidateTiff && genericTiff && candidateTiff.isEqualToData(genericTiff)) return null;
      }
      return hasVisiblePixels(candidate) ? candidate : null;
    }
    let image = null;
    if (isApp) {
      const resources = input.stringByAppendingPathComponent('Contents/Resources').stringByStandardizingPath;
      const plist = $.NSDictionary.dictionaryWithContentsOfFile(input.stringByAppendingPathComponent('Contents/Info.plist'));
      const info = ObjC.deepUnwrap(plist) || {};
      const iconName = info.CFBundleIconName;
      if (typeof iconName === 'string' && iconName.length) {
        const assetsCar = resources.stringByAppendingPathComponent('Assets.car').stringByStandardizingPath;
        const iconDirName = iconName.toLowerCase().endsWith('.icon') ? iconName : iconName + '.icon';
        const iconBundle = resources.stringByAppendingPathComponent(iconDirName).stringByStandardizingPath;
        const hasIconBundle = ObjC.unwrap(iconBundle).startsWith(ObjC.unwrap(resources) + '/') && fm.fileExistsAtPath(iconBundle);
        if (fm.fileExistsAtPath(assetsCar) || hasIconBundle) {
          image = workspaceIcon();
        }
      }
      if (!image) {
        const name = info.CFBundleIconFile;
        if (typeof name === 'string' && name.length) {
          for (const candidate of [name, name + '.icns']) {
            const file = resources.stringByAppendingPathComponent(candidate).stringByStandardizingPath;
            if (ObjC.unwrap(file).startsWith(ObjC.unwrap(resources) + '/')) {
              const candidateImage = $.NSImage.alloc.initWithContentsOfFile(file);
              if (candidateImage && !candidateImage.isNil() && hasVisiblePixels(candidateImage)) {
                image = candidateImage;
                break;
              }
            }
          }
        }
      }
    }
    if (!image) image = workspaceIcon();
    if (!image || image.isNil()) return;
    const canvas = $.NSImage.alloc.initWithSize($.NSMakeSize(128, 128));
    canvas.lockFocus;
    image.drawInRectFromRectOperationFraction($.NSMakeRect(0, 0, 128, 128), $.NSZeroRect, $.NSCompositingOperationCopy, 1);
    canvas.unlockFocus;
    const rep = $.NSBitmapImageRep.alloc.initWithData(canvas.TIFFRepresentation);
    if (!rep || rep.isNil()) return;
    const data = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}));
    if (data && !data.isNil()) data.writeToFileAtomically(output, true);
  }
  for (let i = 0; i + 1 < argv.length; i += 2) {
    try {
      resolveOne(argv[i], argv[i + 1]);
    } catch (_) {}
  }
}
"#;

#[cfg(all(test, target_os = "macos"))]
thread_local! {
    static JXA_INVOCATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(target_os = "macos")]
fn ensure_cache_dir(cache: &Path) -> bool {
    if fs::create_dir_all(cache).is_err() {
        return false;
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(cache, fs::Permissions::from_mode(0o700)).is_ok()
}

#[cfg(target_os = "macos")]
fn run_jxa_batch(items: &[(&str, &Path)]) {
    let mut args = vec!["-l", "JavaScript", "-e", BATCH_ICON_SCRIPT];
    let mut owned = Vec::with_capacity(items.len() * 2);
    for (source, output) in items {
        if let Some(output_str) = output.to_str() {
            owned.push((*source, output_str));
        }
    }
    if owned.is_empty() {
        return;
    }
    if let Some(cache) = items[0].1.parent() {
        if !ensure_cache_dir(cache) {
            return;
        }
    }
    for (source, output_str) in &owned {
        args.push(source);
        args.push(output_str);
    }
    #[cfg(test)]
    JXA_INVOCATIONS.with(|count| count.set(count.get() + 1));
    let _ = Command::new("/usr/bin/osascript").args(&args).output();
}

/// Resolve bundle icons before LaunchServices registration; use NSWorkspace for other file icons.
pub(crate) fn resolve(source: &str) -> Option<String> {
    resolve_batch(&[source.to_owned()])
        .into_iter()
        .next()
        .and_then(|(_, icon)| icon)
}

/// Resolve a chunk of paths in a single JXA invocation for cache misses, returning cache hits immediately.
pub(crate) fn resolve_batch(sources: &[String]) -> Vec<(String, Option<String>)> {
    #[cfg(not(target_os = "macos"))]
    {
        return sources.iter().cloned().map(|s| (s, None)).collect();
    }
    #[cfg(target_os = "macos")]
    {
        let mut results: Vec<(String, Option<String>)> = Vec::with_capacity(sources.len());
        let mut missing: Vec<(usize, PathBuf)> = Vec::new();
        for (idx, source) in sources.iter().enumerate() {
            let output = cache_path(source);
            if let Some(path) = output.as_ref().filter(|p| p.is_file()) {
                results.push((source.clone(), Some(path.to_string_lossy().into_owned())));
            } else {
                if let Some(path) = output {
                    missing.push((idx, path));
                }
                results.push((source.clone(), None));
            }
        }
        for chunk in missing.chunks(ICON_BATCH_SIZE) {
            let batch: Vec<(&str, &Path)> = chunk
                .iter()
                .map(|(idx, path)| (sources[*idx].as_str(), path.as_path()))
                .collect();
            run_jxa_batch(&batch);
            for (idx, path) in chunk {
                if path.is_file() {
                    results[*idx].1 = Some(path.to_string_lossy().into_owned());
                }
            }
        }
        results
    }
}

pub(crate) fn chunk_size() -> usize {
    ICON_BATCH_SIZE
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::{fs, io::Cursor};

    fn assert_color(path: &str, channel: usize) {
        let pixel = image::open(path).unwrap().to_rgba8().get_pixel(64, 64).0;
        // AppKit applies the display color profile when rasterizing.
        assert!(pixel[3] == 255, "{pixel:?}");
        for other in 0..3 {
            if other != channel {
                assert!(
                    pixel[channel] >= 128 && pixel[channel] > pixel[other].saturating_mul(2),
                    "{pixel:?}"
                );
            }
        }
    }

    fn write_icon(resources: &Path, color: [u8; 4]) {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(128, 128, image::Rgba(color))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let mut icns = b"icns".to_vec();
        icns.extend(((png.len() + 16) as u32).to_be_bytes());
        icns.extend(b"ic07");
        icns.extend(((png.len() + 8) as u32).to_be_bytes());
        icns.extend(png);
        fs::write(resources.join("Fixture.icns"), icns).unwrap();
    }

    #[test]
    fn unlaunched_app_replaces_placeholder_and_refreshes_changed_icon() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("Never Launched.app");
        let resources = app.join("Contents/Resources");
        fs::create_dir_all(&resources).unwrap();
        let plist = app.join("Contents/Info.plist");
        fs::write(
            &plist,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.xcast.unlaunched-icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>Fixture</string>
</dict></plist>"#,
        )
        .unwrap();
        let source = app.to_str().unwrap();
        let placeholder = resolve(source);
        write_icon(&resources, [255, 0, 0, 255]);
        let red = resolve(source).expect("bundle icon must load without launching app");
        assert_color(&red, 0);
        assert!(is_current(source, &red));
        write_icon(&resources, [0, 0, 255, 255]);
        assert!(!is_current(source, &red));
        let blue = resolve(source).expect("updated bundle icon");
        assert_ne!(red, blue, "updated resource must invalidate the PNG cache");
        assert_color(&blue, 2);
        // Both CFBundleIconFile conventions are used by installed applications.
        let contents = fs::read_to_string(&plist)
            .unwrap()
            .replace("<string>Fixture</string>", "<string>Fixture.icns</string>");
        fs::write(plist, contents).unwrap();
        let with_extension = resolve(source).unwrap();
        assert_color(&with_extension, 2);
        for image in placeholder.into_iter().chain([red, blue, with_extension]) {
            let _ = fs::remove_file(image);
        }
    }

    #[test]
    fn transparent_bundle_icns_is_skipped_and_books_resolves_visible_icon() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("Transparent Icon.app");
        let resources = app.join("Contents/Resources");
        fs::create_dir_all(&resources).unwrap();
        fs::write(
            app.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.xcast.transparent-icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>Fixture</string>
</dict></plist>"#,
        )
        .unwrap();
        write_icon(&resources, [0, 0, 0, 0]);
        if let Some(path) = resolve(app.to_str().unwrap()) {
            let visible = image::open(&path)
                .unwrap()
                .to_rgba8()
                .pixels()
                .any(|p| p.0[3] > 0);
            let _ = fs::remove_file(&path);
            assert!(
                visible,
                "transparent CFBundleIconFile must be skipped rather than cached as blank: {path}"
            );
        }

        let books = Path::new("/System/Applications/Books.app");
        if books.is_dir() {
            let path = resolve(books.to_str().unwrap())
                .expect("Books.app should resolve via asset catalog");
            assert!(
                Path::new(&path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("v3-")),
                "{path}"
            );
            assert!(
                image::open(&path)
                    .unwrap()
                    .to_rgba8()
                    .pixels()
                    .any(|p| p.0[3] > 0),
                "resolved Books.app icon should have visible pixels: {path}"
            );
        }
    }

    #[test]
    fn batch_resolve_shares_one_jxa_call_hits_cache_and_skips_missing() {
        let temp = tempfile::tempdir().unwrap();
        let make_app = |name: &str, id: &str, color: [u8; 4]| {
            let app = temp.path().join(name);
            let resources = app.join("Contents/Resources");
            fs::create_dir_all(&resources).unwrap();
            fs::write(
                app.join("Contents/Info.plist"),
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>Fixture</string>
</dict></plist>"#
                ),
            )
            .unwrap();
            write_icon(&resources, color);
            app.to_string_lossy().into_owned()
        };
        let red_app = make_app("Batch Red.app", "dev.xcast.batch-red", [255, 0, 0, 255]);
        let green_app = make_app("Batch Green.app", "dev.xcast.batch-green", [0, 255, 0, 255]);
        let missing = temp.path().join("Missing.app").to_string_lossy().into_owned();
        let batch = vec![red_app.clone(), missing.clone(), green_app.clone()];

        let before = JXA_INVOCATIONS.with(|c| c.get());
        let first = resolve_batch(&batch);
        assert_eq!(JXA_INVOCATIONS.with(|c| c.get()), before + 1);
        assert_eq!(first.len(), 3);
        let red_png = first[0].1.clone().expect("red app icon");
        assert!(first[1].1.is_none(), "missing app should return None");
        let green_png = first[2].1.clone().expect("green app icon");
        assert_color(&red_png, 0);
        assert_color(&green_png, 1);

        // Second call serves both apps directly from cache without spawning osascript.
        let second = resolve_batch(&batch);
        assert_eq!(JXA_INVOCATIONS.with(|c| c.get()), before + 1);
        assert_eq!(second[0].1.as_deref(), Some(red_png.as_str()));
        assert!(second[1].1.is_none());
        assert_eq!(second[2].1.as_deref(), Some(green_png.as_str()));

        for image in [red_png, green_png] {
            let _ = fs::remove_file(image);
        }
    }
}
