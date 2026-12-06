//! Desktop Color Picker wrapper around `xcast_core::colors` and `native_apple::pick_color`.

use anyhow::{bail, ensure, Context, Result};
use std::path::Path;
#[allow(unused_imports)]
pub use xcast_core::colors::{
    colors_path, format_css, format_hex, format_hsl, format_rgb, format_swiftui, load_colors_from,
    parse_color_literal, save_colors_to, sort_colors, ColorFormat, SavedColor,
};

const MAX_DESKTOP_SAVED_COLORS: usize = 200;

pub fn load_colors() -> Result<Vec<SavedColor>> {
    load_colors_from(&colors_path())
}

#[allow(dead_code)]
pub fn save_colors(colors: &[SavedColor]) -> Result<()> {
    save_colors_to(&colors_path(), colors)
}

#[allow(dead_code)]
pub fn pick_color() -> Result<Option<SavedColor>> {
    let Some(picked) = crate::native_apple::pick_color()? else {
        return Ok(None);
    };
    Ok(Some(SavedColor::new(
        picked.hex, picked.r, picked.g, picked.b, picked.a,
    )))
}

pub fn pick_and_save_color() -> Result<Option<SavedColor>> {
    pick_and_save_color_to(&colors_path())
}

pub fn pick_and_save_color_to(path: &Path) -> Result<Option<SavedColor>> {
    let Some(picked) = crate::native_apple::pick_color()? else {
        return Ok(None);
    };
    let saved = add_color_to(path, &picked.hex, picked.r, picked.g, picked.b, picked.a)?;
    Ok(Some(saved))
}

#[allow(dead_code)]
pub fn add_color(name: &str, r: u8, g: u8, b: u8, a: u8) -> Result<SavedColor> {
    add_color_to(&colors_path(), name, r, g, b, a)
}

pub fn add_color_to(path: &Path, name: &str, r: u8, g: u8, b: u8, a: u8) -> Result<SavedColor> {
    let mut colors = load_colors_from(path).unwrap_or_default();
    let now = xcast_core::focus::unix_now();
    let trimmed = name.trim();
    if let Some(existing) = colors
        .iter_mut()
        .find(|c| c.r == r && c.g == g && c.b == b && c.a == a)
    {
        if !trimmed.is_empty() && existing.name == existing.hex() {
            existing.name = trimmed.to_owned();
        }
        existing.created_at = now;
        let updated = existing.clone();
        sort_colors(&mut colors);
        save_colors_to(path, &colors)?;
        return Ok(updated);
    }

    let mut color = SavedColor::new(trimmed, r, g, b, a);
    color.created_at = now;
    colors.insert(0, color.clone());
    sort_colors(&mut colors);
    // Keep pinned entries intact while capping unpinned history.
    if colors.len() > MAX_DESKTOP_SAVED_COLORS {
        let mut kept = Vec::with_capacity(MAX_DESKTOP_SAVED_COLORS);
        for item in colors {
            if item.pinned || kept.len() < MAX_DESKTOP_SAVED_COLORS {
                kept.push(item);
            }
        }
        colors = kept;
    }
    save_colors_to(path, &colors)?;
    Ok(color)
}

#[allow(dead_code)]
pub fn add_color_from_literal(literal: &str, name: Option<&str>) -> Result<SavedColor> {
    add_color_from_literal_to(&colors_path(), literal, name)
}

pub fn add_color_from_literal_to(
    path: &Path,
    literal: &str,
    name: Option<&str>,
) -> Result<SavedColor> {
    let (r, g, b, a) = parse_color_literal(literal)
        .context("Enter a valid CSS color literal (HEX, rgb(), hsl(), or color(srgb ...))")?;
    let label = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format_hex(r, g, b, a));
    add_color_to(path, &label, r, g, b, a)
}

pub fn toggle_pin(id: &str) -> Result<SavedColor> {
    toggle_pin_in(&colors_path(), id)
}

pub fn toggle_pin_in(path: &Path, id: &str) -> Result<SavedColor> {
    let mut colors = load_colors_from(path)?;
    let Some(item) = colors.iter_mut().find(|c| c.id == id) else {
        bail!("Saved color not found");
    };
    item.pinned = !item.pinned;
    let updated = item.clone();
    sort_colors(&mut colors);
    save_colors_to(path, &colors)?;
    Ok(updated)
}

pub fn rename_color(id: &str, new_name: &str) -> Result<SavedColor> {
    rename_color_in(&colors_path(), id, new_name)
}

pub fn rename_color_in(path: &Path, id: &str, new_name: &str) -> Result<SavedColor> {
    let trimmed = new_name.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.chars().count() <= 80 && !trimmed.chars().any(char::is_control),
        "Color name must be 1..=80 printable characters"
    );
    let mut colors = load_colors_from(path)?;
    let Some(item) = colors.iter_mut().find(|c| c.id == id) else {
        bail!("Saved color not found");
    };
    item.name = trimmed.to_owned();
    let updated = item.clone();
    save_colors_to(path, &colors)?;
    Ok(updated)
}

pub fn delete_color(id: &str) -> Result<bool> {
    delete_color_in(&colors_path(), id)
}

pub fn delete_color_in(path: &Path, id: &str) -> Result<bool> {
    let mut colors = load_colors_from(path)?;
    let before = colors.len();
    colors.retain(|c| c.id != id);
    let removed = colors.len() != before;
    if removed {
        save_colors_to(path, &colors)?;
    }
    Ok(removed)
}

#[allow(dead_code)]
pub fn format_color(color: &SavedColor, format: ColorFormat) -> String {
    color.format(format)
}

#[allow(dead_code)]
pub fn all_formats(color: &SavedColor) -> Vec<(ColorFormat, String)> {
    ColorFormat::ALL
        .iter()
        .map(|&fmt| (fmt, color.format(fmt)))
        .collect()
}

pub fn copy_color(color: &SavedColor, format: ColorFormat) -> Result<String> {
    let formatted = color.format(format);
    crate::clipboard::request(&serde_json::json!({
        "method": "write",
        "text": formatted,
    }))?;
    Ok(formatted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_crud_pin_rename_delete_and_literal_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("colors.json");

        let coral = add_color_from_literal_to(&path, "#ff5733", Some("Coral"))?;
        assert_eq!(coral.name, "Coral");
        assert_eq!(coral.hex(), "#FF5733");
        assert_eq!(all_formats(&coral).len(), 5);

        let blue = add_color_to(&path, "", 0, 122, 255, 255)?;
        assert_eq!(blue.name, "#007AFF");

        // Adding same RGBA deduplicates instead of creating duplicates.
        let dup = add_color_to(&path, "System Blue", 0, 122, 255, 255)?;
        assert_eq!(dup.id, blue.id);
        assert_eq!(dup.name, "System Blue");
        assert_eq!(load_colors_from(&path)?.len(), 2);

        // Pinning moves Coral to index 0.
        let pinned = toggle_pin_in(&path, &coral.id)?;
        assert!(pinned.pinned);
        let list = load_colors_from(&path)?;
        assert_eq!(list[0].id, coral.id);

        // Rename validates and persists.
        assert!(rename_color_in(&path, &coral.id, "   ").is_err());
        let renamed = rename_color_in(&path, &coral.id, "Sunset Coral")?;
        assert_eq!(renamed.name, "Sunset Coral");

        // Delete removes entry.
        assert!(delete_color_in(&path, &coral.id)?);
        assert!(!delete_color_in(&path, "nonexistent")?);
        let remaining = load_colors_from(&path)?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, blue.id);
        Ok(())
    }
}
