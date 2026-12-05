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

/// Resolve bundle icons before LaunchServices registration; use NSWorkspace for other file icons.
pub(crate) fn resolve(source: &str) -> Option<String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = source;
        None
    }
    #[cfg(target_os = "macos")]
    {
        let output = cache_path(source)?;
        if output.is_file() {
            return Some(output.to_string_lossy().into_owned());
        }
        let cache = output.parent()?;
        fs::create_dir_all(cache).ok()?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(cache, fs::Permissions::from_mode(0o700)).ok()?;
        let script = r#"
ObjC.import('AppKit'); ObjC.import('Foundation');
function run(argv) {
  const input = $.NSString.stringWithString(argv[0]);
  const output = $.NSString.stringWithString(argv[1]);
  const fm = $.NSFileManager.defaultManager;
  const workspace = $.NSWorkspace.sharedWorkspace;
  const isApp = argv[0].toLowerCase().endsWith('.app');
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
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const c = rep.colorAtXY(x, y);
        if (c && !c.isNil() && c.alphaComponent > 0) return true;
      }
    }
    return false;
  }
  function workspaceIcon() {
    const candidate = workspace.iconForFile(input);
    if (!candidate || candidate.isNil()) return null;
    if (isApp) {
      const candidateTiff = candidate.TIFFRepresentation;
      const genericTiff = workspace.iconForFileType('app').TIFFRepresentation;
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
"#;
        let result = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", script, source, output.to_str()?])
            .output()
            .ok()?;
        (result.status.success() && output.is_file()).then(|| output.to_string_lossy().into_owned())
    }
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
}
