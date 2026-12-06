//! Saved color palette storage, exact CSS/SwiftUI formatters, and strict color literal parsing.

use crate::{
    default_db_path,
    focus::{unix_now, write_json_atomic},
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_COLORS_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SAVED_COLORS: usize = 500;

fn default_alpha() -> u8 {
    255
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedColor {
    pub id: String,
    pub name: String,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    #[serde(default = "default_alpha")]
    pub a: u8,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorFormat {
    Hex,
    Rgb,
    Hsl,
    Css,
    SwiftUi,
}

impl ColorFormat {
    pub const ALL: &'static [ColorFormat] = &[
        ColorFormat::Hex,
        ColorFormat::Rgb,
        ColorFormat::Hsl,
        ColorFormat::Css,
        ColorFormat::SwiftUi,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Hex => "hex",
            Self::Rgb => "rgb",
            Self::Hsl => "hsl",
            Self::Css => "css",
            Self::SwiftUi => "swiftui",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
            Self::Css => "CSS",
            Self::SwiftUi => "SwiftUI",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "hex" => Some(Self::Hex),
            "rgb" | "rgba" => Some(Self::Rgb),
            "hsl" | "hsla" => Some(Self::Hsl),
            "css" => Some(Self::Css),
            "swiftui" | "swift" => Some(Self::SwiftUi),
            _ => None,
        }
    }
}

impl SavedColor {
    pub fn new(name: impl Into<String>, r: u8, g: u8, b: u8, a: u8) -> Self {
        let raw_name = name.into();
        let trimmed = raw_name.trim();
        let name = if trimmed.is_empty() {
            format_hex(r, g, b, a)
        } else {
            trimmed.to_owned()
        };
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            r,
            g,
            b,
            a,
            pinned: false,
            created_at: unix_now(),
        }
    }

    pub fn hex(&self) -> String {
        format_hex(self.r, self.g, self.b, self.a)
    }

    pub fn rgb(&self) -> String {
        format_rgb(self.r, self.g, self.b, self.a)
    }

    pub fn hsl(&self) -> String {
        format_hsl(self.r, self.g, self.b, self.a)
    }

    pub fn css(&self) -> String {
        format_css(self.r, self.g, self.b, self.a)
    }

    pub fn swiftui(&self) -> String {
        format_swiftui(self.r, self.g, self.b, self.a)
    }

    pub fn format(&self, format: ColorFormat) -> String {
        match format {
            ColorFormat::Hex => self.hex(),
            ColorFormat::Rgb => self.rgb(),
            ColorFormat::Hsl => self.hsl(),
            ColorFormat::Css => self.css(),
            ColorFormat::SwiftUi => self.swiftui(),
        }
    }

    pub fn rgba_u32(&self) -> u32 {
        (u32::from(self.r) << 24)
            | (u32::from(self.g) << 16)
            | (u32::from(self.b) << 8)
            | u32::from(self.a)
    }
}

fn format_alpha_u8(a: u8) -> String {
    let val = f64::from(a) / 255.0;
    let formatted = format!("{val:.2}");
    formatted
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

pub fn format_hex(r: u8, g: u8, b: u8, a: u8) -> String {
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

pub fn format_rgb(r: u8, g: u8, b: u8, a: u8) -> String {
    if a == 255 {
        format!("rgb({r}, {g}, {b})")
    } else {
        format!("rgba({r}, {g}, {b}, {})", format_alpha_u8(a))
    }
}

pub fn format_hsl(r: u8, g: u8, b: u8, a: u8) -> String {
    let (h, s, l) = rgb_to_hsl(r, g, b);
    if a == 255 {
        format!("hsl({h}, {s}%, {l}%)")
    } else {
        format!("hsla({h}, {s}%, {l}%, {})", format_alpha_u8(a))
    }
}

/// Formats as modern CSS Color Level 4 `rgb(R G B)` or `rgb(R G B / A)`.
pub fn format_css(r: u8, g: u8, b: u8, a: u8) -> String {
    if a == 255 {
        format!("rgb({r} {g} {b})")
    } else {
        format!("rgb({r} {g} {b} / {})", format_alpha_u8(a))
    }
}

pub fn format_swiftui(r: u8, g: u8, b: u8, a: u8) -> String {
    let rf = f64::from(r) / 255.0;
    let gf = f64::from(g) / 255.0;
    let bf = f64::from(b) / 255.0;
    if a == 255 {
        format!("Color(red: {rf:.3}, green: {gf:.3}, blue: {bf:.3})")
    } else {
        let af = f64::from(a) / 255.0;
        format!("Color(red: {rf:.3}, green: {gf:.3}, blue: {bf:.3}, opacity: {af:.3})")
    }
}

pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = f64::from(r) / 255.0;
    let gf = f64::from(g) / 255.0;
    let bf = f64::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let l = (max + min) / 2.0;
    if d == 0.0 {
        return (0, 0, (l * 100.0).round().clamp(0.0, 100.0) as u8);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = 60.0
        * if (rf - max).abs() < f64::EPSILON {
            (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
        } else if (gf - max).abs() < f64::EPSILON {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        };
    (
        (h.round().rem_euclid(360.0)) as u16,
        (s * 100.0).round().clamp(0.0, 100.0) as u8,
        (l * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

pub fn hsl_to_rgb(h_deg: f64, s_pct: f64, l_pct: f64) -> (u8, u8, u8) {
    let h = h_deg.rem_euclid(360.0);
    let s = s_pct / 100.0;
    let l = l_pct / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h_prime = h / 60.0;
    let x = c * (1.0 - (h_prime % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if h_prime < 1.0 {
        (c, x, 0.0)
    } else if h_prime < 2.0 {
        (x, c, 0.0)
    } else if h_prime < 3.0 {
        (0.0, c, x)
    } else if h_prime < 4.0 {
        (0.0, x, c)
    } else if h_prime < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c / 2.0;
    (
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

/// Strictly parses a standalone CSS color literal into `(r, g, b, a)`.
///
/// Accepts `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, `rgb(...)`, `rgba(...)`,
/// `hsl(...)`, `hsla(...)`, and `color(srgb r g b [/ a])`. Rejects prose,
/// multi-line text, bare hex without `#`, and out-of-range components.
pub fn parse_color_literal(text: &str) -> Option<(u8, u8, u8, u8)> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 96 || trimmed.contains(['\n', '\r', ';']) {
        return None;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        return parse_hex_literal(hex);
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(inner) = strip_strict_call(&lower, "rgb") {
        return parse_rgb_literal(inner, false);
    }
    if let Some(inner) = strip_strict_call(&lower, "rgba") {
        return parse_rgb_literal(inner, true);
    }
    if let Some(inner) = strip_strict_call(&lower, "hsl") {
        return parse_hsl_literal(inner, false);
    }
    if let Some(inner) = strip_strict_call(&lower, "hsla") {
        return parse_hsl_literal(inner, true);
    }
    if let Some(inner) = strip_strict_call(&lower, "color") {
        return parse_css_srgb_literal(inner);
    }
    None
}

fn strip_strict_call<'a>(lower: &'a str, name: &str) -> Option<&'a str> {
    let rest = lower.strip_prefix(name)?;
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    if inner.contains('(') || inner.contains(')') {
        return None;
    }
    Some(inner.trim())
}

fn expand_nibble(hex_byte: u8) -> Option<u8> {
    let nibble = match hex_byte {
        b'0'..=b'9' => hex_byte - b'0',
        b'a'..=b'f' => hex_byte - b'a' + 10,
        b'A'..=b'F' => hex_byte - b'A' + 10,
        _ => return None,
    };
    Some((nibble << 4) | nibble)
}

fn parse_hex_literal(hex: &str) -> Option<(u8, u8, u8, u8)> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let bytes = hex.as_bytes();
            Some((
                expand_nibble(bytes[0])?,
                expand_nibble(bytes[1])?,
                expand_nibble(bytes[2])?,
                255,
            ))
        }
        4 => {
            let bytes = hex.as_bytes();
            Some((
                expand_nibble(bytes[0])?,
                expand_nibble(bytes[1])?,
                expand_nibble(bytes[2])?,
                expand_nibble(bytes[3])?,
            ))
        }
        6 => Some((
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            255,
        )),
        8 => Some((
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            u8::from_str_radix(&hex[6..8], 16).ok()?,
        )),
        _ => None,
    }
}

fn split_strict_channels(inner: &str) -> Option<(Vec<&str>, Option<&str>)> {
    if inner.is_empty() {
        return None;
    }
    if inner.contains('/') {
        let mut slash_parts = inner.split('/');
        let head = slash_parts.next()?.trim();
        let alpha = slash_parts.next()?.trim();
        if slash_parts.next().is_some() || alpha.is_empty() || head.contains(',') {
            return None;
        }
        let channels: Vec<&str> = head.split_whitespace().collect();
        return (channels.len() == 3).then_some((channels, Some(alpha)));
    }
    if inner.contains(',') {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty() || p.contains(char::is_whitespace)) {
            return None;
        }
        match parts.len() {
            3 => Some((parts, None)),
            4 => Some((parts[..3].to_vec(), Some(parts[3]))),
            _ => None,
        }
    } else {
        let parts: Vec<&str> = inner.split_whitespace().collect();
        (parts.len() == 3).then_some((parts, None))
    }
}

fn parse_rgb_channel(raw: &str) -> Option<(u8, bool)> {
    if let Some(pct_str) = raw.strip_suffix('%') {
        if pct_str.contains(char::is_whitespace) {
            return None;
        }
        let pct: f64 = pct_str.parse().ok()?;
        if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
            return None;
        }
        return Some((((pct / 100.0) * 255.0).round().clamp(0.0, 255.0) as u8, true));
    }
    let val: f64 = raw.parse().ok()?;
    if !val.is_finite() || !(0.0..=255.0).contains(&val) {
        return None;
    }
    Some((val.round().clamp(0.0, 255.0) as u8, false))
}

fn parse_alpha_u8(raw: &str) -> Option<u8> {
    let val = if let Some(pct_str) = raw.strip_suffix('%') {
        if pct_str.contains(char::is_whitespace) {
            return None;
        }
        pct_str.parse::<f64>().ok()? / 100.0
    } else {
        raw.parse::<f64>().ok()?
    };
    if !val.is_finite() || !(0.0..=1.0).contains(&val) {
        return None;
    }
    Some((val * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn parse_rgb_literal(inner: &str, require_alpha: bool) -> Option<(u8, u8, u8, u8)> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    if require_alpha && alpha_str.is_none() {
        return None;
    }
    let (r, r_pct) = parse_rgb_channel(channels[0])?;
    let (g, g_pct) = parse_rgb_channel(channels[1])?;
    let (b, b_pct) = parse_rgb_channel(channels[2])?;
    // Reject mixed percentage and numeric RGB channels.
    if r_pct != g_pct || g_pct != b_pct {
        return None;
    }
    let a = match alpha_str {
        Some(raw) => parse_alpha_u8(raw)?,
        None => 255,
    };
    Some((r, g, b, a))
}

fn parse_hue_degrees(raw: &str) -> Option<f64> {
    if let Some(v) = raw.strip_suffix("deg") {
        let deg: f64 = v.parse().ok()?;
        return deg.is_finite().then_some(deg);
    }
    if let Some(v) = raw.strip_suffix("turn") {
        let turns: f64 = v.parse().ok()?;
        return turns.is_finite().then_some(turns * 360.0);
    }
    if let Some(v) = raw.strip_suffix("rad") {
        let rad: f64 = v.parse().ok()?;
        return rad.is_finite().then_some(rad.to_degrees());
    }
    let deg: f64 = raw.parse().ok()?;
    (deg.is_finite() && (-360.0..=360.0).contains(&deg)).then_some(deg)
}

fn parse_percent_0_100(raw: &str) -> Option<f64> {
    let pct_str = raw.strip_suffix('%')?;
    if pct_str.contains(char::is_whitespace) {
        return None;
    }
    let pct: f64 = pct_str.parse().ok()?;
    (pct.is_finite() && (0.0..=100.0).contains(&pct)).then_some(pct)
}

fn parse_hsl_literal(inner: &str, require_alpha: bool) -> Option<(u8, u8, u8, u8)> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    if require_alpha && alpha_str.is_none() {
        return None;
    }
    let h = parse_hue_degrees(channels[0])?;
    let s = parse_percent_0_100(channels[1])?;
    let l = parse_percent_0_100(channels[2])?;
    let a = match alpha_str {
        Some(raw) => parse_alpha_u8(raw)?,
        None => 255,
    };
    let (r, g, b) = hsl_to_rgb(h, s, l);
    Some((r, g, b, a))
}

fn parse_css_srgb_literal(inner: &str) -> Option<(u8, u8, u8, u8)> {
    let (head, alpha_str) = if let Some((l, r)) = inner.split_once('/') {
        if r.contains('/') {
            return None;
        }
        (l.trim(), Some(r.trim()))
    } else {
        (inner.trim(), None)
    };
    let tokens: Vec<&str> = head.split_whitespace().collect();
    if tokens.len() != 4 || tokens[0] != "srgb" {
        return None;
    }
    let parse_unit = |raw: &str| -> Option<u8> {
        let val = if let Some(p) = raw.strip_suffix('%') {
            p.parse::<f64>().ok()? / 100.0
        } else {
            raw.parse::<f64>().ok()?
        };
        if !val.is_finite() || !(0.0..=1.0).contains(&val) {
            return None;
        }
        Some((val * 255.0).round().clamp(0.0, 255.0) as u8)
    };
    let r = parse_unit(tokens[1])?;
    let g = parse_unit(tokens[2])?;
    let b = parse_unit(tokens[3])?;
    let a = match alpha_str {
        Some(raw) => parse_alpha_u8(raw)?,
        None => 255,
    };
    Some((r, g, b, a))
}

pub fn sort_colors(colors: &mut [SavedColor]) {
    colors.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

pub fn colors_path() -> PathBuf {
    default_db_path().with_file_name("colors.json")
}

pub fn load_colors_from(path: &Path) -> Result<Vec<SavedColor>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let meta = std::fs::metadata(path)
        .with_context(|| format!("Failed to inspect colors store at {}", path.display()))?;
    if meta.len() > MAX_COLORS_FILE_BYTES {
        bail!("Saved colors file exceeds 2 MiB safety limit");
    }
    let raw = std::fs::read(path)
        .with_context(|| format!("Failed to read saved colors from {}", path.display()))?;
    let mut colors: Vec<SavedColor> = serde_json::from_slice(&raw)
        .with_context(|| format!("Invalid saved colors JSON in {}", path.display()))?;
    sort_colors(&mut colors);
    colors.truncate(MAX_SAVED_COLORS);
    Ok(colors)
}

pub fn save_colors_to(path: &Path, colors: &[SavedColor]) -> Result<()> {
    let mut normalized = colors.to_vec();
    sort_colors(&mut normalized);
    normalized.truncate(MAX_SAVED_COLORS);
    write_json_atomic(path, &normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatters_produce_exact_opaque_and_translucent_outputs() {
        assert_eq!(format_hex(255, 87, 51, 255), "#FF5733");
        assert_eq!(format_hex(255, 87, 51, 128), "#FF573380");

        assert_eq!(format_rgb(255, 87, 51, 255), "rgb(255, 87, 51)");
        assert_eq!(format_rgb(255, 87, 51, 128), "rgba(255, 87, 51, 0.5)");

        assert_eq!(format_hsl(255, 87, 51, 255), "hsl(11, 100%, 60%)");
        assert_eq!(format_hsl(255, 87, 51, 128), "hsla(11, 100%, 60%, 0.5)");

        assert_eq!(format_css(255, 87, 51, 255), "rgb(255 87 51)");
        assert_eq!(format_css(255, 87, 51, 128), "rgb(255 87 51 / 0.5)");

        assert_eq!(
            format_swiftui(255, 87, 51, 255),
            "Color(red: 1.000, green: 0.341, blue: 0.200)"
        );
        assert_eq!(
            format_swiftui(255, 87, 51, 128),
            "Color(red: 1.000, green: 0.341, blue: 0.200, opacity: 0.502)"
        );
    }

    #[test]
    fn parse_color_literal_accepts_valid_hex_rgb_hsl_and_css4_syntaxes() {
        assert_eq!(parse_color_literal("#f53"), Some((255, 85, 51, 255)));
        assert_eq!(parse_color_literal("#f538"), Some((255, 85, 51, 136)));
        assert_eq!(parse_color_literal("#FF5733"), Some((255, 87, 51, 255)));
        assert_eq!(parse_color_literal("  #ff573380 "), Some((255, 87, 51, 128)));

        assert_eq!(parse_color_literal("rgb(255, 87, 51)"), Some((255, 87, 51, 255)));
        assert_eq!(parse_color_literal("RGB(100%, 0%, 50%)"), Some((255, 0, 128, 255)));
        assert_eq!(parse_color_literal("rgba(255, 87, 51, 0.5)"), Some((255, 87, 51, 128)));
        assert_eq!(parse_color_literal("rgb(255 87 51)"), Some((255, 87, 51, 255)));
        assert_eq!(parse_color_literal("rgb(255 87 51 / 50%)"), Some((255, 87, 51, 128)));
        assert_eq!(parse_color_literal("rgb(255 87 51 / 0.5)"), Some((255, 87, 51, 128)));

        assert_eq!(parse_color_literal("hsl(0, 100%, 50%)"), Some((255, 0, 0, 255)));
        assert_eq!(parse_color_literal("hsl(120deg 100% 50% / 50%)"), Some((0, 255, 0, 128)));
        assert_eq!(parse_color_literal("hsla(240, 100%, 50%, 0.2)"), Some((0, 0, 255, 51)));
        assert_eq!(parse_color_literal("hsl(0.5turn, 100%, 50%)"), Some((0, 255, 255, 255)));
        assert_eq!(parse_color_literal("color(srgb 1 0 0.5 / 0.5)"), Some((255, 0, 128, 128)));

        // Every formatted CSS/HEX/RGB/HSL value round-trips through parse_color_literal.
        assert_eq!(parse_color_literal(&format_hex(12, 34, 56, 200)), Some((12, 34, 56, 200)));
        assert_eq!(parse_color_literal(&format_rgb(12, 34, 56, 255)), Some((12, 34, 56, 255)));
        assert_eq!(parse_color_literal(&format_css(12, 34, 56, 255)), Some((12, 34, 56, 255)));
    }

    #[test]
    fn parse_color_literal_strictly_rejects_non_colors_and_malformed_inputs() {
        for bad in [
            "",
            "   ",
            "red",
            "ff5733",
            "#12",
            "#12345",
            "#1234567",
            "#123456789",
            "#GGGGGG",
            "#FF5733 is coral",
            "rgb(256, 0, 0)",
            "rgb(-1, 0, 0)",
            "rgb(255, 50%, 0)",
            "rgba(255, 0, 0)",
            "rgba(255, 0, 0, 1.5)",
            "rgb (255, 0, 0)",
            "rgb(255, 0, 0); color: red",
            "rgb(255, 0, 0 / 0.5)",
            "hsl(120, 50, 50)",
            "hsl(120, 101%, 50%)",
            "hsla(120, 50%, 50%)",
            "color(display-p3 1 0 0)",
            "hello\n#ff5733",
        ] {
            assert_eq!(parse_color_literal(bad), None, "should reject {bad:?}");
        }
    }

    #[test]
    fn atomic_store_round_trip_sorts_pinned_then_newest() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("colors.json");
        assert!(load_colors_from(&path)?.is_empty());

        let old_unpinned = SavedColor {
            id: "c1".into(),
            name: "Coral".into(),
            r: 255,
            g: 87,
            b: 51,
            a: 255,
            pinned: false,
            created_at: 100,
        };
        let pinned = SavedColor {
            id: "c2".into(),
            name: "Ocean".into(),
            r: 0,
            g: 122,
            b: 255,
            a: 255,
            pinned: true,
            created_at: 50,
        };
        let newer_unpinned = SavedColor {
            id: "c3".into(),
            name: "Mint".into(),
            r: 52,
            g: 199,
            b: 89,
            a: 204,
            pinned: false,
            created_at: 200,
        };

        save_colors_to(&path, &[old_unpinned.clone(), pinned.clone(), newer_unpinned.clone()])?;
        let loaded = load_colors_from(&path)?;
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[0], pinned);
        assert_eq!(loaded[1], newer_unpinned);
        assert_eq!(loaded[2], old_unpinned);
        assert_eq!(loaded[0].format(ColorFormat::Hex), "#007AFF");
        Ok(())
    }
}
