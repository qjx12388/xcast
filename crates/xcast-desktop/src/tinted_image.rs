use anyhow::{bail, Context as _, Result};
use image::{ImageReader, Limits, Rgba, RgbaImage};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

const TINTED_IMAGE_CACHE_MAX_ENTRIES: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct TintedImageCacheKey {
    source: PathBuf,
    cache: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    color: [u8; 4],
}

fn memory_cache() -> &'static Mutex<HashMap<TintedImageCacheKey, PathBuf>> {
    static CACHE: OnceLock<Mutex<HashMap<TintedImageCacheKey, PathBuf>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(test)]
thread_local! {
    static RENDER_MISSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn render(source: &Path, color: u32, cache: &Path) -> Result<PathBuf> {
    render_rgba(
        source,
        [(color >> 16) as u8, (color >> 8) as u8, color as u8, 255],
        cache,
    )
}

pub(crate) fn render_rgba(source: &Path, color: [u8; 4], cache: &Path) -> Result<PathBuf> {
    let meta = fs::metadata(source)?;
    if meta.len() > 2 * 1024 * 1024 {
        bail!("tinted image exceeds 2 MiB");
    }
    let key = TintedImageCacheKey {
        source: source.to_path_buf(),
        cache: cache.to_path_buf(),
        modified: meta.modified().ok(),
        len: meta.len(),
        color,
    };
    if let Some(cached) = memory_cache().lock().unwrap().get(&key).cloned() {
        if cached.exists() {
            return Ok(cached);
        }
    }
    #[cfg(test)]
    RENDER_MISSES.with(|count| count.set(count.get() + 1));
    let bytes = fs::read(source)?;
    if bytes.len() > 2 * 1024 * 1024 {
        bail!("tinted image exceeds 2 MiB");
    }
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    hasher.update(color);
    let digest = hasher.finalize();
    let output = cache.join(format!("tint-v2-{digest:x}.png"));
    if output.exists() {
        let mut guard = memory_cache().lock().unwrap();
        if guard.len() >= TINTED_IMAGE_CACHE_MAX_ENTRIES {
            guard.clear();
        }
        guard.insert(key, output.clone());
        return Ok(output);
    }
    let alpha = if source
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        let tree = resvg::usvg::Tree::from_data(&bytes, &resvg::usvg::Options::default())?;
        let size = tree.size();
        let (width, height) = (size.width().ceil() as u32, size.height().ceil() as u32);
        if width == 0
            || height == 0
            || width > 2048
            || height > 2048
            || width as u64 * height as u64 > 4_000_000
        {
            bail!("tinted SVG dimensions exceed limit");
        }
        // Rasterize small vector icons for Retina lists and 64-point grid previews.
        let scale = (128. / width.max(height) as f32).clamp(1., 8.);
        let (width, height) = ((width as f32 * scale).ceil() as u32, (height as f32 * scale).ceil() as u32);
        let mut pixmap =
            resvg::tiny_skia::Pixmap::new(width, height).context("invalid SVG dimensions")?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        (
            width,
            height,
            pixmap
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[3])
                .collect::<Vec<_>>(),
        )
    } else {
        let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(16 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode()?.to_rgba8();
        let (width, height) = image.dimensions();
        if width as u64 * height as u64 > 4_000_000 {
            bail!("tinted image dimensions exceed limit");
        }
        (
            width,
            height,
            image.pixels().map(|pixel| pixel[3]).collect::<Vec<_>>(),
        )
    };
    let (width, height, alpha) = alpha;
    let mut image = RgbaImage::new(width, height);
    for (pixel, alpha) in image.pixels_mut().zip(alpha) {
        *pixel = Rgba([
            color[0],
            color[1],
            color[2],
            ((u16::from(alpha) * u16::from(color[3]) + 127) / 255) as u8,
        ]);
    }
    fs::create_dir_all(cache)?;
    image.save(&output)?;
    {
        let mut guard = memory_cache().lock().unwrap();
        if guard.len() >= TINTED_IMAGE_CACHE_MAX_ENTRIES {
            guard.clear();
        }
        guard.insert(key, output.clone());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tints_svg_alpha_without_changing_transparent_pixels() {
        let root = std::env::temp_dir().join(format!("xcast-tint-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("icon.svg");
        fs::write(&source, b"<svg xmlns='http://www.w3.org/2000/svg' width='2' height='2'><rect width='1' height='2' fill='white'/></svg>").unwrap();
        let output = render(&source, 0xff8000, &root).unwrap();
        let image = image::open(output).unwrap().to_rgba8();
        assert_eq!(image.get_pixel(0, 0).0, [255, 128, 0, 255]);
        assert_eq!(image.get_pixel(image.width() - 1, 0).0[3], 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rasterizes_small_vector_icons_at_retina_grid_resolution() {
        let root = std::env::temp_dir().join(format!("xcast-tint-retina-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("icon.svg");
        fs::write(&source, b"<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'><rect width='16' height='16'/></svg>").unwrap();
        let output = render(&source, 0x12ab34, &root).unwrap();
        let image = image::open(output).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (128, 128));
        assert_eq!(image.get_pixel(64, 64).0, [0x12, 0xab, 0x34, 255]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tints_png_using_original_alpha() {
        let root =
            std::env::temp_dir().join(format!("xcast-tint-png-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("icon.png");
        let mut original = RgbaImage::new(1, 1);
        original.put_pixel(0, 0, Rgba([0, 0, 255, 128]));
        original.save(&source).unwrap();
        let output = render(&source, 0x12ab34, &root).unwrap();
        assert_eq!(
            image::open(output).unwrap().to_rgba8().get_pixel(0, 0).0,
            [0x12, 0xab, 0x34, 128]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn memory_cache_hits_unchanged_source_and_invalidates_when_source_changes() {
        let root = std::env::temp_dir().join(format!("xcast-tint-cache-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("icon.svg");
        fs::write(&source, b"<svg xmlns='http://www.w3.org/2000/svg' width='2' height='2'><rect width='1' height='2'/></svg>").unwrap();

        let out1 = render(&source, 0xff8000, &root).unwrap();
        let misses_after_first = RENDER_MISSES.with(|c| c.get());
        let out2 = render(&source, 0xff8000, &root).unwrap();
        assert_eq!(out1, out2);
        assert_eq!(RENDER_MISSES.with(|c| c.get()), misses_after_first);

        // Changing color or source file length invalidates cache.
        let out3 = render(&source, 0x00ff80, &root).unwrap();
        assert_ne!(out1, out3);
        fs::write(&source, b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><rect width='4' height='4'/></svg>").unwrap();
        let out4 = render(&source, 0xff8000, &root).unwrap();
        assert_ne!(out1, out4);
        fs::remove_dir_all(root).unwrap();
    }
}
