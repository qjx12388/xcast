//! Saved color palette storage, unified CSS Color 4 parser/converter, and WCAG contrast engine.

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

/// High-precision sRGB color with components in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbaColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl RgbaColor {
    pub fn from_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: f64::from(r) / 255.0,
            g: f64::from(g) / 255.0,
            b: f64::from(b) / 255.0,
            a: f64::from(a) / 255.0,
        }
    }

    pub fn from_f64(r: f64, g: f64, b: f64, a: f64) -> Self {
        Self {
            r: r.clamp(0.0, 1.0),
            g: g.clamp(0.0, 1.0),
            b: b.clamp(0.0, 1.0),
            a: a.clamp(0.0, 1.0),
        }
    }

    pub fn to_u8(self) -> (u8, u8, u8, u8) {
        (
            (self.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    }

    pub fn is_translucent(self) -> bool {
        self.to_u8().3 < 255
    }

    pub fn with_opacity(self, alpha: f64) -> Self {
        Self {
            a: alpha.clamp(0.0, 1.0),
            ..self
        }
    }

    pub fn invert(self) -> Self {
        Self {
            r: (1.0 - self.r).clamp(0.0, 1.0),
            g: (1.0 - self.g).clamp(0.0, 1.0),
            b: (1.0 - self.b).clamp(0.0, 1.0),
            a: self.a,
        }
    }

    pub fn complement(self) -> Self {
        let (h, s, l) = srgb_to_hsl(self.r, self.g, self.b);
        let (r, g, b) = hsl_to_srgb((h + 180.0).rem_euclid(360.0), s, l);
        Self::from_f64(r, g, b, self.a)
    }

    /// Mixes `weight_self` (0.0..=1.0) of `self` with `(1.0 - weight_self)` of `other`
    /// using CSS Color 4 premultiplied sRGB interpolation.
    pub fn mix(self, other: Self, weight_self: f64) -> Self {
        let w1 = weight_self.clamp(0.0, 1.0);
        let w2 = 1.0 - w1;
        let alpha = self.a * w1 + other.a * w2;
        if alpha <= 1e-12 {
            return Self::from_f64(0.0, 0.0, 0.0, 0.0);
        }
        let r = (self.r * self.a * w1 + other.r * other.a * w2) / alpha;
        let g = (self.g * self.a * w1 + other.g * other.a * w2) / alpha;
        let b = (self.b * self.a * w1 + other.b * other.a * w2) / alpha;
        Self::from_f64(r, g, b, alpha)
    }
}

/// Extended color syntax and output target formats shared across color picker and calculator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorSyntax {
    Hex,
    Rgb,
    Hsl,
    Hwb,
    Lab,
    Lch,
    Oklab,
    Oklch,
    Hsv,
    Hsb,
    Cmyk,
    Srgb,
    Css,
    SwiftUi,
    NsColor,
    UiColor,
    Named,
}

impl ColorSyntax {
    pub fn parse_target(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hex" => Some(Self::Hex),
            "rgb" | "rgba" => Some(Self::Rgb),
            "hsl" | "hsla" => Some(Self::Hsl),
            "hwb" => Some(Self::Hwb),
            "lab" => Some(Self::Lab),
            "lch" => Some(Self::Lch),
            "oklab" => Some(Self::Oklab),
            "oklch" => Some(Self::Oklch),
            "hsv" => Some(Self::Hsv),
            "hsb" => Some(Self::Hsb),
            "cmyk" => Some(Self::Cmyk),
            "srgb" | "color(srgb)" | "css-srgb" => Some(Self::Srgb),
            "css" => Some(Self::Css),
            "swiftui" | "swift" => Some(Self::SwiftUi),
            "nscolor" => Some(Self::NsColor),
            "uicolor" => Some(Self::UiColor),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParsedColor {
    pub color: RgbaColor,
    pub source: ColorSyntax,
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

fn format_alpha_f64(a: f64) -> String {
    let formatted = format!("{:.2}", a.clamp(0.0, 1.0));
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn format_trim_f64(val: f64, places: usize) -> String {
    let rounded = if val.abs() < 1e-9 { 0.0 } else { val };
    let formatted = format!("{rounded:.places$}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn format_alpha_u8(a: u8) -> String {
    format_alpha_f64(f64::from(a) / 255.0)
}

pub fn format_hex(r: u8, g: u8, b: u8, a: u8) -> String {
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

pub fn format_hex_lower(r: u8, g: u8, b: u8, a: u8) -> String {
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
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

pub fn format_nscolor(color: RgbaColor) -> String {
    format!(
        "NSColor(red: {:.3}, green: {:.3}, blue: {:.3}, alpha: {:.3})",
        color.r, color.g, color.b, color.a
    )
}

pub fn format_uicolor(color: RgbaColor) -> String {
    format!(
        "UIColor(red: {:.3}, green: {:.3}, blue: {:.3}, alpha: {:.3})",
        color.r, color.g, color.b, color.a
    )
}

pub fn format_hwb(color: RgbaColor) -> String {
    let (h, w, b) = srgb_to_hwb(color.r, color.g, color.b);
    let (h, w, b) = (
        h.round().rem_euclid(360.0) as u16,
        w.round().clamp(0.0, 100.0) as u8,
        b.round().clamp(0.0, 100.0) as u8,
    );
    if color.is_translucent() {
        format!("hwb({h} {w}% {b}% / {})", format_alpha_f64(color.a))
    } else {
        format!("hwb({h} {w}% {b}%)")
    }
}

pub fn format_hsv(color: RgbaColor, label: &str) -> String {
    let (h, s, v) = srgb_to_hsv(color.r, color.g, color.b);
    let (h, s, v) = (
        h.round().rem_euclid(360.0) as u16,
        s.round().clamp(0.0, 100.0) as u8,
        v.round().clamp(0.0, 100.0) as u8,
    );
    if color.is_translucent() {
        format!("{label}({h}, {s}%, {v}%, {})", format_alpha_f64(color.a))
    } else {
        format!("{label}({h}, {s}%, {v}%)")
    }
}

pub fn format_cmyk(color: RgbaColor) -> String {
    let (c, m, y, k) = srgb_to_cmyk(color.r, color.g, color.b);
    let (c, m, y, k) = (
        c.round().clamp(0.0, 100.0) as u8,
        m.round().clamp(0.0, 100.0) as u8,
        y.round().clamp(0.0, 100.0) as u8,
        k.round().clamp(0.0, 100.0) as u8,
    );
    if color.is_translucent() {
        format!("cmyk({c}%, {m}%, {y}%, {k}% / {})", format_alpha_f64(color.a))
    } else {
        format!("cmyk({c}%, {m}%, {y}%, {k}%)")
    }
}

pub fn format_lab(color: RgbaColor) -> String {
    let (l, a, b) = srgb_to_lab(color.r, color.g, color.b);
    let (ls, as_, bs) = (
        format_trim_f64(l, 2),
        format_trim_f64(a, 2),
        format_trim_f64(b, 2),
    );
    if color.is_translucent() {
        format!("lab({ls}% {as_} {bs} / {})", format_alpha_f64(color.a))
    } else {
        format!("lab({ls}% {as_} {bs})")
    }
}

pub fn format_lch(color: RgbaColor) -> String {
    let (l, c, h) = srgb_to_lch(color.r, color.g, color.b);
    let (ls, cs, hs) = (
        format_trim_f64(l, 2),
        format_trim_f64(c, 2),
        format_trim_f64(h, 2),
    );
    if color.is_translucent() {
        format!("lch({ls}% {cs} {hs} / {})", format_alpha_f64(color.a))
    } else {
        format!("lch({ls}% {cs} {hs})")
    }
}

pub fn format_oklab(color: RgbaColor) -> String {
    let (l, a, b) = srgb_to_oklab(color.r, color.g, color.b);
    let (ls, as_, bs) = (
        format_trim_f64(l, 4),
        format_trim_f64(a, 4),
        format_trim_f64(b, 4),
    );
    if color.is_translucent() {
        format!("oklab({ls} {as_} {bs} / {})", format_alpha_f64(color.a))
    } else {
        format!("oklab({ls} {as_} {bs})")
    }
}

pub fn format_oklch(color: RgbaColor) -> String {
    let (l, c, h) = srgb_to_oklch(color.r, color.g, color.b);
    let (ls, cs, hs) = (
        format_trim_f64(l, 4),
        format_trim_f64(c, 4),
        format_trim_f64(h, 2),
    );
    if color.is_translucent() {
        format!("oklch({ls} {cs} {hs} / {})", format_alpha_f64(color.a))
    } else {
        format!("oklch({ls} {cs} {hs})")
    }
}

pub fn format_srgb(color: RgbaColor) -> String {
    let (rs, gs, bs) = (
        format_trim_f64(color.r, 4),
        format_trim_f64(color.g, 4),
        format_trim_f64(color.b, 4),
    );
    if color.is_translucent() {
        format!("color(srgb {rs} {gs} {bs} / {})", format_alpha_f64(color.a))
    } else {
        format!("color(srgb {rs} {gs} {bs})")
    }
}

pub fn format_color_syntax(color: RgbaColor, target: ColorSyntax, lowercase_hex: bool) -> String {
    let (r, g, b, a) = color.to_u8();
    match target {
        ColorSyntax::Hex | ColorSyntax::Named => {
            if lowercase_hex {
                format_hex_lower(r, g, b, a)
            } else {
                format_hex(r, g, b, a)
            }
        }
        ColorSyntax::Rgb => format_rgb(r, g, b, a),
        ColorSyntax::Hsl => format_hsl(r, g, b, a),
        ColorSyntax::Hwb => format_hwb(color),
        ColorSyntax::Lab => format_lab(color),
        ColorSyntax::Lch => format_lch(color),
        ColorSyntax::Oklab => format_oklab(color),
        ColorSyntax::Oklch => format_oklch(color),
        ColorSyntax::Hsv => format_hsv(color, "hsv"),
        ColorSyntax::Hsb => format_hsv(color, "hsb"),
        ColorSyntax::Cmyk => format_cmyk(color),
        ColorSyntax::Srgb => format_srgb(color),
        ColorSyntax::Css => format_css(r, g, b, a),
        ColorSyntax::SwiftUi => format_swiftui(r, g, b, a),
        ColorSyntax::NsColor => format_nscolor(color),
        ColorSyntax::UiColor => format_uicolor(color),
    }
}

fn srgb_channel_to_linear(c: f64) -> f64 {
    let abs = c.abs();
    let linear = if abs <= 0.04045 {
        abs / 12.92
    } else {
        ((abs + 0.055) / 1.055).powf(2.4)
    };
    linear.copysign(c)
}

fn linear_channel_to_srgb(c: f64) -> f64 {
    let abs = c.abs();
    let srgb = if abs <= 0.0031308 {
        12.92 * abs
    } else {
        1.055 * abs.powf(1.0 / 2.4) - 0.055
    };
    srgb.copysign(c)
}

/// WCAG 2.1 relative luminance in `0.0..=1.0`.
pub fn relative_luminance(color: RgbaColor) -> f64 {
    let r = srgb_channel_to_linear(color.r.clamp(0.0, 1.0));
    let g = srgb_channel_to_linear(color.g.clamp(0.0, 1.0));
    let b = srgb_channel_to_linear(color.b.clamp(0.0, 1.0));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG 2.1 contrast ratio in `1.0..=21.0`. Translucent foreground is composited over background.
pub fn wcag_contrast_ratio(fg: RgbaColor, bg: RgbaColor) -> f64 {
    let eff_fg = if fg.a < 1.0 {
        RgbaColor::from_f64(
            fg.r * fg.a + bg.r * (1.0 - fg.a),
            fg.g * fg.a + bg.g * (1.0 - fg.a),
            fg.b * fg.a + bg.b * (1.0 - fg.a),
            1.0,
        )
    } else {
        fg
    };
    let l1 = relative_luminance(eff_fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// WCAG 2.1 contrast rating tier (`AAA`, `AA`, `AA Large`, or `Fail`).
pub fn wcag_contrast_rating(ratio: f64) -> &'static str {
    if ratio >= 7.0 {
        "AAA"
    } else if ratio >= 4.5 {
        "AA"
    } else if ratio >= 3.0 {
        "AA Large"
    } else {
        "Fail"
    }
}

pub fn format_wcag_contrast(fg: RgbaColor, bg: RgbaColor) -> String {
    let ratio = wcag_contrast_ratio(fg, bg);
    let rating = wcag_contrast_rating(ratio);
    format!("{}:1 ({rating})", format_trim_f64(ratio, 2))
}

pub fn srgb_to_hsl(rf: f64, gf: f64, bf: f64) -> (f64, f64, f64) {
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let l = (max + min) / 2.0;
    if d <= 1e-12 {
        return (0.0, 0.0, (l * 100.0).clamp(0.0, 100.0));
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = 60.0
        * if (rf - max).abs() <= 1e-12 {
            (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
        } else if (gf - max).abs() <= 1e-12 {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        };
    (
        h.rem_euclid(360.0),
        (s * 100.0).clamp(0.0, 100.0),
        (l * 100.0).clamp(0.0, 100.0),
    )
}

pub fn hsl_to_srgb(h_deg: f64, s_pct: f64, l_pct: f64) -> (f64, f64, f64) {
    let h = h_deg.rem_euclid(360.0);
    let s = (s_pct / 100.0).clamp(0.0, 1.0);
    let l = (l_pct / 100.0).clamp(0.0, 1.0);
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
        (r1 + m).clamp(0.0, 1.0),
        (g1 + m).clamp(0.0, 1.0),
        (b1 + m).clamp(0.0, 1.0),
    )
}

pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let (h, s, l) = srgb_to_hsl(f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0);
    (
        (h.round().rem_euclid(360.0)) as u16,
        s.round().clamp(0.0, 100.0) as u8,
        l.round().clamp(0.0, 100.0) as u8,
    )
}

pub fn hsl_to_rgb(h_deg: f64, s_pct: f64, l_pct: f64) -> (u8, u8, u8) {
    let (r, g, b) = hsl_to_srgb(h_deg, s_pct, l_pct);
    (
        (r * 255.0).round().clamp(0.0, 255.0) as u8,
        (g * 255.0).round().clamp(0.0, 255.0) as u8,
        (b * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn srgb_to_hwb(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let (h, _, _) = srgb_to_hsl(r, g, b);
    (h, (min * 100.0).clamp(0.0, 100.0), ((1.0 - max) * 100.0).clamp(0.0, 100.0))
}

pub fn hwb_to_srgb(h_deg: f64, w_pct: f64, b_pct: f64) -> (f64, f64, f64) {
    let w = (w_pct / 100.0).clamp(0.0, 1.0);
    let b = (b_pct / 100.0).clamp(0.0, 1.0);
    if w + b >= 1.0 {
        let gray = w / (w + b);
        return (gray, gray, gray);
    }
    let (r, g, bl) = hsl_to_srgb(h_deg, 100.0, 50.0);
    let factor = 1.0 - w - b;
    (
        (r * factor + w).clamp(0.0, 1.0),
        (g * factor + w).clamp(0.0, 1.0),
        (bl * factor + w).clamp(0.0, 1.0),
    )
}

pub fn srgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let (h, _, _) = srgb_to_hsl(r, g, b);
    let s = if max <= 1e-12 { 0.0 } else { (d / max) * 100.0 };
    (h, s.clamp(0.0, 100.0), (max * 100.0).clamp(0.0, 100.0))
}

pub fn hsv_to_srgb(h_deg: f64, s_pct: f64, v_pct: f64) -> (f64, f64, f64) {
    let h = h_deg.rem_euclid(360.0);
    let s = (s_pct / 100.0).clamp(0.0, 1.0);
    let v = (v_pct / 100.0).clamp(0.0, 1.0);
    let c = v * s;
    let hp = h / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if hp < 1.0 {
        (c, x, 0.0)
    } else if hp < 2.0 {
        (x, c, 0.0)
    } else if hp < 3.0 {
        (0.0, c, x)
    } else if hp < 4.0 {
        (0.0, x, c)
    } else if hp < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = v - c;
    (
        (r1 + m).clamp(0.0, 1.0),
        (g1 + m).clamp(0.0, 1.0),
        (b1 + m).clamp(0.0, 1.0),
    )
}

pub fn srgb_to_cmyk(r: f64, g: f64, b: f64) -> (f64, f64, f64, f64) {
    let k = 1.0 - r.max(g).max(b);
    if (1.0 - k).abs() <= 1e-12 {
        return (0.0, 0.0, 0.0, 100.0);
    }
    let denom = 1.0 - k;
    (
        (((1.0 - r - k) / denom) * 100.0).clamp(0.0, 100.0),
        (((1.0 - g - k) / denom) * 100.0).clamp(0.0, 100.0),
        (((1.0 - b - k) / denom) * 100.0).clamp(0.0, 100.0),
        (k * 100.0).clamp(0.0, 100.0),
    )
}

pub fn cmyk_to_srgb(c_pct: f64, m_pct: f64, y_pct: f64, k_pct: f64) -> (f64, f64, f64) {
    let c = (c_pct / 100.0).clamp(0.0, 1.0);
    let m = (m_pct / 100.0).clamp(0.0, 1.0);
    let y = (y_pct / 100.0).clamp(0.0, 1.0);
    let k = (k_pct / 100.0).clamp(0.0, 1.0);
    (
        ((1.0 - c) * (1.0 - k)).clamp(0.0, 1.0),
        ((1.0 - m) * (1.0 - k)).clamp(0.0, 1.0),
        ((1.0 - y) * (1.0 - k)).clamp(0.0, 1.0),
    )
}

pub fn srgb_to_oklab(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let lr = srgb_channel_to_linear(r);
    let lg = srgb_channel_to_linear(g);
    let lb = srgb_channel_to_linear(b);
    let l = (0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb).cbrt();
    let m = (0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb).cbrt();
    let s = (0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb).cbrt();
    (
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    )
}

pub fn oklab_to_srgb(l_val: f64, a_val: f64, b_val: f64) -> (f64, f64, f64) {
    let l_ = l_val + 0.3963377774 * a_val + 0.2158037573 * b_val;
    let m_ = l_val - 0.1055613458 * a_val - 0.0638541728 * b_val;
    let s_ = l_val - 0.0894841775 * a_val - 1.2914855480 * b_val;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    let lr = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
    let lg = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
    let lb = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;
    (
        linear_channel_to_srgb(lr).clamp(0.0, 1.0),
        linear_channel_to_srgb(lg).clamp(0.0, 1.0),
        linear_channel_to_srgb(lb).clamp(0.0, 1.0),
    )
}

pub fn srgb_to_oklch(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let (l, a, b_ch) = srgb_to_oklab(r, g, b);
    let c = (a * a + b_ch * b_ch).sqrt();
    let h = if c < 1e-6 {
        0.0
    } else {
        b_ch.atan2(a).to_degrees().rem_euclid(360.0)
    };
    (l, c, h)
}

pub fn oklch_to_srgb(l: f64, c: f64, h_deg: f64) -> (f64, f64, f64) {
    let rad = h_deg.to_radians();
    oklab_to_srgb(l, c * rad.cos(), c * rad.sin())
}

const LAB_EPSILON: f64 = 216.0 / 24389.0;
const LAB_KAPPA: f64 = 24389.0 / 27.0;
const D50_XN: f64 = 0.3457 / 0.3585;
const D50_YN: f64 = 1.0;
const D50_ZN: f64 = (1.0 - 0.3457 - 0.3585) / 0.3585;

pub fn srgb_to_lab(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let lr = srgb_channel_to_linear(r);
    let lg = srgb_channel_to_linear(g);
    let lb = srgb_channel_to_linear(b);
    let x65 = 0.4123907992659595 * lr + 0.357584339383878 * lg + 0.1804807884018343 * lb;
    let y65 = 0.21263900587151036 * lr + 0.715168678767756 * lg + 0.07219231536073371 * lb;
    let z65 = 0.01933081871559185 * lr + 0.11919477979462599 * lg + 0.9505321522496607 * lb;
    let x50 = 1.0479298208405488 * x65 + 0.022946793341019088 * y65 - 0.05019222954313557 * z65;
    let y50 = 0.029627815688159344 * x65 + 0.990434484573249 * y65 - 0.01707382502938514 * z65;
    let z50 = -0.009243058152591178 * x65 + 0.015055144896577895 * y65 + 0.7518742899580008 * z65;
    let f = |t: f64| {
        if t > LAB_EPSILON {
            t.cbrt()
        } else {
            (LAB_KAPPA * t + 16.0) / 116.0
        }
    };
    let fx = f(x50 / D50_XN);
    let fy = f(y50 / D50_YN);
    let fz = f(z50 / D50_ZN);
    (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

pub fn lab_to_srgb(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let fy = (l + 16.0) / 116.0;
    let fx = a / 500.0 + fy;
    let fz = fy - b / 200.0;
    let fx3 = fx * fx * fx;
    let fz3 = fz * fz * fz;
    let xr = if fx3 > LAB_EPSILON {
        fx3
    } else {
        (116.0 * fx - 16.0) / LAB_KAPPA
    };
    let yr = if l > LAB_KAPPA * LAB_EPSILON {
        fy * fy * fy
    } else {
        l / LAB_KAPPA
    };
    let zr = if fz3 > LAB_EPSILON {
        fz3
    } else {
        (116.0 * fz - 16.0) / LAB_KAPPA
    };
    let (x50, y50, z50) = (xr * D50_XN, yr * D50_YN, zr * D50_ZN);
    let x65 = 0.9554734527042182 * x50 - 0.023098536874261423 * y50 + 0.0632593086610217 * z50;
    let y65 = -0.028369706963208136 * x50 + 1.0099954580058226 * y50 + 0.021041398966943008 * z50;
    let z65 = 0.012314001688319899 * x50 - 0.020507696433477912 * y50 + 1.3303659366080753 * z50;
    let lr = 3.2409699419045226 * x65 - 1.537383177570094 * y65 - 0.4986107602930034 * z65;
    let lg = -0.9692436362808796 * x65 + 1.8759675015077202 * y65 + 0.04155505740717559 * z65;
    let lb = 0.05563007969699366 * x65 - 0.20397695888897652 * y65 + 1.0569715142428786 * z65;
    (
        linear_channel_to_srgb(lr).clamp(0.0, 1.0),
        linear_channel_to_srgb(lg).clamp(0.0, 1.0),
        linear_channel_to_srgb(lb).clamp(0.0, 1.0),
    )
}

pub fn srgb_to_lch(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let (l, a, b_ch) = srgb_to_lab(r, g, b);
    let c = (a * a + b_ch * b_ch).sqrt();
    let h = if c < 1e-4 {
        0.0
    } else {
        b_ch.atan2(a).to_degrees().rem_euclid(360.0)
    };
    (l, c, h)
}

pub fn lch_to_srgb(l: f64, c: f64, h_deg: f64) -> (f64, f64, f64) {
    let rad = h_deg.to_radians();
    lab_to_srgb(l, c * rad.cos(), c * rad.sin())
}

/// Strictly parses a standalone CSS color literal into `(r, g, b, a)`.
///
/// Accepts `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, `rgb()`, `rgba()`,
/// `hsl()`, `hsla()`, `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()`,
/// `hsv()`, `hsb()`, `cmyk()`, and `color(srgb ...)`. Rejects prose,
/// bare CSS named colors, multi-line text, bare hex without `#`, and out-of-range components.
pub fn parse_color_literal(text: &str) -> Option<(u8, u8, u8, u8)> {
    parse_color_detailed(text, false).map(|parsed| parsed.color.to_u8())
}

/// Parses a color literal with full precision and source syntax metadata.
/// When `allow_named` is true, also accepts all 148 CSS Color 4 named colors.
pub fn parse_color_detailed(text: &str, allow_named: bool) -> Option<ParsedColor> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.contains(['\n', '\r', ';']) {
        return None;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        let (r, g, b, a) = parse_hex_literal(hex)?;
        return Some(ParsedColor {
            color: RgbaColor::from_u8(r, g, b, a),
            source: ColorSyntax::Hex,
        });
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(inner) = strip_strict_call(&lower, "rgb") {
        let color = parse_rgb_literal(inner, false)?;
        return Some(ParsedColor { color, source: ColorSyntax::Rgb });
    }
    if let Some(inner) = strip_strict_call(&lower, "rgba") {
        let color = parse_rgb_literal(inner, true)?;
        return Some(ParsedColor { color, source: ColorSyntax::Rgb });
    }
    if let Some(inner) = strip_strict_call(&lower, "hsl") {
        let color = parse_hsl_literal(inner, false)?;
        return Some(ParsedColor { color, source: ColorSyntax::Hsl });
    }
    if let Some(inner) = strip_strict_call(&lower, "hsla") {
        let color = parse_hsl_literal(inner, true)?;
        return Some(ParsedColor { color, source: ColorSyntax::Hsl });
    }
    if let Some(inner) = strip_strict_call(&lower, "hwb") {
        let color = parse_hwb_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Hwb });
    }
    if let Some(inner) = strip_strict_call(&lower, "hsv") {
        let color = parse_hsv_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Hsv });
    }
    if let Some(inner) = strip_strict_call(&lower, "hsb") {
        let color = parse_hsv_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Hsb });
    }
    if let Some(inner) = strip_strict_call(&lower, "cmyk") {
        let color = parse_cmyk_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Cmyk });
    }
    if let Some(inner) = strip_strict_call(&lower, "lab") {
        let color = parse_lab_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Lab });
    }
    if let Some(inner) = strip_strict_call(&lower, "lch") {
        let color = parse_lch_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Lch });
    }
    if let Some(inner) = strip_strict_call(&lower, "oklab") {
        let color = parse_oklab_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Oklab });
    }
    if let Some(inner) = strip_strict_call(&lower, "oklch") {
        let color = parse_oklch_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Oklch });
    }
    if let Some(inner) = strip_strict_call(&lower, "color") {
        let color = parse_css_srgb_literal(inner)?;
        return Some(ParsedColor { color, source: ColorSyntax::Srgb });
    }
    if allow_named {
        if let Some((r, g, b)) = parse_css_named_color(&lower) {
            return Some(ParsedColor {
                color: RgbaColor::from_u8(r, g, b, 255),
                source: ColorSyntax::Named,
            });
        }
    }
    None
}

/// Parses an alpha/opacity value (`50%` or `0.5`) in `0.0..=1.0`.
pub fn parse_opacity_value(raw: &str) -> Option<f64> {
    parse_alpha_f64(raw.trim())
}

/// Look up any of the 148 CSS Color Level 4 named colors (case-insensitive).
pub fn parse_css_named_color(name: &str) -> Option<(u8, u8, u8)> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 24 || !trimmed.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let hex = css_named_hex(&lower)?;
    Some(((hex >> 16) as u8, ((hex >> 8) & 0xFF) as u8, (hex & 0xFF) as u8))
}

fn css_named_hex(lower: &str) -> Option<u32> {
    CSS_NAMED_COLORS
        .iter()
        .find_map(|&(k, rgb)| (k == lower).then_some(rgb))
}

/// All 148 standard CSS Color Level 4 named colors grouped by hue family.
pub const CSS_NAMED_COLORS: &[(&str, u32)] = &[
    // Reds, pinks, and oranges (20)
    ("red", 0xFF0000), ("darkred", 0x8B0000), ("firebrick", 0xB22222), ("crimson", 0xDC143C),
    ("indianred", 0xCD5C5C), ("lightcoral", 0xF08080), ("salmon", 0xFA8072), ("darksalmon", 0xE9967A),
    ("lightsalmon", 0xFFA07A), ("pink", 0xFFC0CB), ("lightpink", 0xFFB6C1), ("hotpink", 0xFF69B4),
    ("deeppink", 0xFF1493), ("palevioletred", 0xDB7093), ("mediumvioletred", 0xC71585),
    ("coral", 0xFF7F50), ("tomato", 0xFF6347), ("orangered", 0xFF4500), ("darkorange", 0xFF8C00),
    ("orange", 0xFFA500),
    // Yellows (11)
    ("yellow", 0xFFFF00), ("gold", 0xFFD700), ("lightyellow", 0xFFFFE0), ("lemonchiffon", 0xFFFACD),
    ("lightgoldenrodyellow", 0xFAFAD2), ("papayawhip", 0xFFEFD5), ("moccasin", 0xFFE4B5),
    ("peachpuff", 0xFFDAB9), ("palegoldenrod", 0xEEE8AA), ("khaki", 0xF0E68C), ("darkkhaki", 0xBDB76B),
    // Purples and violets (19)
    ("lavender", 0xE6E6FA), ("thistle", 0xD8BFD8), ("plum", 0xDDA0DD), ("violet", 0xEE82EE),
    ("orchid", 0xDA70D6), ("fuchsia", 0xFF00FF), ("magenta", 0xFF00FF), ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB), ("rebeccapurple", 0x663399), ("blueviolet", 0x8A2BE2),
    ("darkviolet", 0x9400D3), ("darkorchid", 0x9932CC), ("darkmagenta", 0x8B008B),
    ("purple", 0x800080), ("indigo", 0x4B0082), ("slateblue", 0x6A5ACD), ("darkslateblue", 0x483D8B),
    ("mediumslateblue", 0x7B68EE),
    // Greens (20)
    ("greenyellow", 0xADFF2F), ("chartreuse", 0x7FFF00), ("lawngreen", 0x7CFC00), ("lime", 0x00FF00),
    ("limegreen", 0x32CD32), ("palegreen", 0x98FB98), ("lightgreen", 0x90EE90),
    ("mediumspringgreen", 0x00FA9A), ("springgreen", 0x00FF7F), ("mediumseagreen", 0x3CB371),
    ("seagreen", 0x2E8B57), ("forestgreen", 0x228B22), ("green", 0x008000), ("darkgreen", 0x006400),
    ("yellowgreen", 0x9ACD32), ("olivedrab", 0x6B8E23), ("olive", 0x808000),
    ("darkolivegreen", 0x556B2F), ("mediumaquamarine", 0x66CDAA), ("darkseagreen", 0x8FBC8F),
    // Cyans and teals (12)
    ("aqua", 0x00FFFF), ("cyan", 0x00FFFF), ("lightcyan", 0xE0FFFF), ("paleturquoise", 0xAFEEEE),
    ("aquamarine", 0x7FFFD4), ("turquoise", 0x40E0D0), ("mediumturquoise", 0x48D1CC),
    ("darkturquoise", 0x00CED1), ("cadetblue", 0x5F9EA0), ("lightseagreen", 0x20B2AA),
    ("darkcyan", 0x008B8B), ("teal", 0x008080),
    // Blues (15)
    ("steelblue", 0x4682B4), ("lightsteelblue", 0xB0C4DE), ("powderblue", 0xB0E0E6),
    ("lightblue", 0xADD8E6), ("skyblue", 0x87CEEB), ("lightskyblue", 0x87CEFA),
    ("deepskyblue", 0x00BFFF), ("dodgerblue", 0x1E90FF), ("cornflowerblue", 0x6495ED),
    ("royalblue", 0x4169E1), ("blue", 0x0000FF), ("mediumblue", 0x0000CD), ("darkblue", 0x00008B),
    ("navy", 0x000080), ("midnightblue", 0x191970),
    // Browns (17)
    ("cornsilk", 0xFFF8DC), ("blanchedalmond", 0xFFEBCD), ("bisque", 0xFFE4C4),
    ("navajowhite", 0xFFDEAD), ("wheat", 0xF5DEB3), ("burlywood", 0xDEB887), ("tan", 0xD2B48C),
    ("rosybrown", 0xBC8F8F), ("sandybrown", 0xF4A460), ("goldenrod", 0xDAA520),
    ("darkgoldenrod", 0xB8860B), ("peru", 0xCD853F), ("chocolate", 0xD2691E),
    ("saddlebrown", 0x8B4513), ("sienna", 0xA0522D), ("brown", 0xA52A2A), ("maroon", 0x800000),
    // Whites (17)
    ("white", 0xFFFFFF), ("snow", 0xFFFAFA), ("honeydew", 0xF0FFF0), ("mintcream", 0xF5FFFA),
    ("azure", 0xF0FFFF), ("aliceblue", 0xF0F8FF), ("ghostwhite", 0xF8F8FF), ("whitesmoke", 0xF5F5F5),
    ("seashell", 0xFFF5EE), ("beige", 0xF5F5DC), ("oldlace", 0xFDF5E6), ("floralwhite", 0xFFFAF0),
    ("ivory", 0xFFFFF0), ("antiquewhite", 0xFAEBD7), ("linen", 0xFAF0E6), ("lavenderblush", 0xFFF0F5),
    ("mistyrose", 0xFFE4E1),
    // Grays and blacks (17)
    ("gainsboro", 0xDCDCDC), ("lightgray", 0xD3D3D3), ("lightgrey", 0xD3D3D3), ("silver", 0xC0C0C0),
    ("darkgray", 0xA9A9A9), ("darkgrey", 0xA9A9A9), ("gray", 0x808080), ("grey", 0x808080),
    ("dimgray", 0x696969), ("dimgrey", 0x696969), ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899), ("slategray", 0x708090), ("slategrey", 0x708090),
    ("darkslategray", 0x2F4F4F), ("darkslategrey", 0x2F4F4F), ("black", 0x000000),
];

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

fn split_strict_n_channels(inner: &str, count: usize) -> Option<(Vec<&str>, Option<&str>)> {
    if inner.is_empty() {
        return None;
    }
    if inner.contains('/') {
        let mut slash_parts = inner.split('/');
        let head = slash_parts.next()?.trim();
        let alpha = slash_parts.next()?.trim();
        if slash_parts.next().is_some() || alpha.is_empty() {
            return None;
        }
        // Reject comma + slash mix for 3-channel CSS functions (`rgb(255, 0, 0 / 0.5)`).
        if count == 3 && head.contains(',') {
            return None;
        }
        let channels: Vec<&str> = if head.contains(',') {
            let parts: Vec<&str> = head.split(',').map(str::trim).collect();
            if parts.iter().any(|p| p.is_empty() || p.contains(char::is_whitespace)) {
                return None;
            }
            parts
        } else {
            head.split_whitespace().collect()
        };
        return (channels.len() == count).then_some((channels, Some(alpha)));
    }
    if inner.contains(',') {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty() || p.contains(char::is_whitespace)) {
            return None;
        }
        if parts.len() == count {
            Some((parts, None))
        } else if parts.len() == count + 1 {
            Some((parts[..count].to_vec(), Some(parts[count])))
        } else {
            None
        }
    } else {
        let parts: Vec<&str> = inner.split_whitespace().collect();
        (parts.len() == count).then_some((parts, None))
    }
}

fn split_strict_channels(inner: &str) -> Option<(Vec<&str>, Option<&str>)> {
    split_strict_n_channels(inner, 3)
}

fn parse_rgb_channel_f64(raw: &str) -> Option<(f64, bool)> {
    if let Some(pct_str) = raw.strip_suffix('%') {
        if pct_str.contains(char::is_whitespace) {
            return None;
        }
        let pct: f64 = pct_str.parse().ok()?;
        if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
            return None;
        }
        return Some((pct / 100.0, true));
    }
    let val: f64 = raw.parse().ok()?;
    if !val.is_finite() || !(0.0..=255.0).contains(&val) {
        return None;
    }
    Some((val / 255.0, false))
}

fn parse_alpha_f64(raw: &str) -> Option<f64> {
    let val = if let Some(pct_str) = raw.strip_suffix('%') {
        if pct_str.contains(char::is_whitespace) {
            return None;
        }
        pct_str.parse::<f64>().ok()? / 100.0
    } else {
        raw.parse::<f64>().ok()?
    };
    (val.is_finite() && (0.0..=1.0).contains(&val)).then_some(val)
}

fn parse_optional_alpha(alpha_str: Option<&str>) -> Option<f64> {
    match alpha_str {
        Some(raw) => parse_alpha_f64(raw),
        None => Some(1.0),
    }
}

fn parse_rgb_literal(inner: &str, require_alpha: bool) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    if require_alpha && alpha_str.is_none() {
        return None;
    }
    let (r, r_pct) = parse_rgb_channel_f64(channels[0])?;
    let (g, g_pct) = parse_rgb_channel_f64(channels[1])?;
    let (b, b_pct) = parse_rgb_channel_f64(channels[2])?;
    // Reject mixed percentage and numeric RGB channels.
    if r_pct != g_pct || g_pct != b_pct {
        return None;
    }
    let a = parse_optional_alpha(alpha_str)?;
    Some(RgbaColor::from_f64(r, g, b, a))
}

fn parse_hue_degrees(raw: &str) -> Option<f64> {
    if let Some(v) = raw.strip_suffix("deg") {
        let deg: f64 = v.parse().ok()?;
        return deg.is_finite().then_some(deg);
    }
    if let Some(v) = raw.strip_suffix("grad") {
        let grad: f64 = v.parse().ok()?;
        return grad.is_finite().then_some(grad * 0.9);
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
    deg.is_finite().then_some(deg)
}

fn parse_percent_0_100(raw: &str) -> Option<f64> {
    let pct_str = raw.strip_suffix('%')?;
    if pct_str.contains(char::is_whitespace) {
        return None;
    }
    let pct: f64 = pct_str.parse().ok()?;
    (pct.is_finite() && (0.0..=100.0).contains(&pct)).then_some(pct)
}

fn parse_unit_or_percent_100(raw: &str) -> Option<f64> {
    if let Some(pct_str) = raw.strip_suffix('%') {
        if pct_str.contains(char::is_whitespace) {
            return None;
        }
        let pct: f64 = pct_str.parse().ok()?;
        return (pct.is_finite() && (0.0..=100.0).contains(&pct)).then_some(pct);
    }
    let val: f64 = raw.parse().ok()?;
    (val.is_finite() && (0.0..=1.0).contains(&val)).then_some(val * 100.0)
}

fn parse_hsl_literal(inner: &str, require_alpha: bool) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    if require_alpha && alpha_str.is_none() {
        return None;
    }
    let h = parse_hue_degrees(channels[0])?;
    let s = parse_percent_0_100(channels[1])?;
    let l = parse_percent_0_100(channels[2])?;
    let a = parse_optional_alpha(alpha_str)?;
    let (r, g, b) = hsl_to_srgb(h, s, l);
    Some(RgbaColor::from_f64(r, g, b, a))
}

fn parse_hwb_literal(inner: &str) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    let h = parse_hue_degrees(channels[0])?;
    let w = parse_percent_0_100(channels[1])?;
    let bl = parse_percent_0_100(channels[2])?;
    let a = parse_optional_alpha(alpha_str)?;
    let (r, g, b) = hwb_to_srgb(h, w, bl);
    Some(RgbaColor::from_f64(r, g, b, a))
}

fn parse_hsv_literal(inner: &str) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    let h = parse_hue_degrees(channels[0])?;
    let s = parse_percent_0_100(channels[1])?;
    let v = parse_percent_0_100(channels[2])?;
    let a = parse_optional_alpha(alpha_str)?;
    let (r, g, b) = hsv_to_srgb(h, s, v);
    Some(RgbaColor::from_f64(r, g, b, a))
}

fn parse_cmyk_literal(inner: &str) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_n_channels(inner, 4)?;
    let c = parse_unit_or_percent_100(channels[0])?;
    let m = parse_unit_or_percent_100(channels[1])?;
    let y = parse_unit_or_percent_100(channels[2])?;
    let k = parse_unit_or_percent_100(channels[3])?;
    let a = parse_optional_alpha(alpha_str)?;
    let (r, g, b) = cmyk_to_srgb(c, m, y, k);
    Some(RgbaColor::from_f64(r, g, b, a))
}

fn parse_signed_or_percent(raw: &str, pct_scale: f64, max_abs: f64) -> Option<f64> {
    let val = if let Some(p) = raw.strip_suffix('%') {
        if p.contains(char::is_whitespace) {
            return None;
        }
        p.parse::<f64>().ok()? * (pct_scale / 100.0)
    } else {
        raw.parse::<f64>().ok()?
    };
    (val.is_finite() && val.abs() <= max_abs).then_some(val)
}

fn parse_lab_literal(inner: &str) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    let l = if let Some(p) = channels[0].strip_suffix('%') {
        p.parse::<f64>().ok()?
    } else {
        channels[0].parse::<f64>().ok()?
    };
    if !l.is_finite() || !(0.0..=100.0).contains(&l) {
        return None;
    }
    let a_ch = parse_signed_or_percent(channels[1], 125.0, 200.0)?;
    let b_ch = parse_signed_or_percent(channels[2], 125.0, 200.0)?;
    let alpha = parse_optional_alpha(alpha_str)?;
    let (r, g, b) = lab_to_srgb(l, a_ch, b_ch);
    Some(RgbaColor::from_f64(r, g, b, alpha))
}

fn parse_lch_literal(inner: &str) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    let l = if let Some(p) = channels[0].strip_suffix('%') {
        p.parse::<f64>().ok()?
    } else {
        channels[0].parse::<f64>().ok()?
    };
    if !l.is_finite() || !(0.0..=100.0).contains(&l) {
        return None;
    }
    let c = parse_signed_or_percent(channels[1], 150.0, 250.0)?;
    if c < 0.0 {
        return None;
    }
    let h = parse_hue_degrees(channels[2])?;
    let alpha = parse_optional_alpha(alpha_str)?;
    let (r, g, b) = lch_to_srgb(l, c, h);
    Some(RgbaColor::from_f64(r, g, b, alpha))
}

fn parse_oklab_literal(inner: &str) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    let l = if let Some(p) = channels[0].strip_suffix('%') {
        p.parse::<f64>().ok()? / 100.0
    } else {
        channels[0].parse::<f64>().ok()?
    };
    if !l.is_finite() || !(0.0..=1.0).contains(&l) {
        return None;
    }
    let a_ch = parse_signed_or_percent(channels[1], 0.4, 1.0)?;
    let b_ch = parse_signed_or_percent(channels[2], 0.4, 1.0)?;
    let alpha = parse_optional_alpha(alpha_str)?;
    let (r, g, b) = oklab_to_srgb(l, a_ch, b_ch);
    Some(RgbaColor::from_f64(r, g, b, alpha))
}

fn parse_oklch_literal(inner: &str) -> Option<RgbaColor> {
    let (channels, alpha_str) = split_strict_channels(inner)?;
    let l = if let Some(p) = channels[0].strip_suffix('%') {
        p.parse::<f64>().ok()? / 100.0
    } else {
        channels[0].parse::<f64>().ok()?
    };
    if !l.is_finite() || !(0.0..=1.0).contains(&l) {
        return None;
    }
    let c = parse_signed_or_percent(channels[1], 0.4, 1.0)?;
    if c < 0.0 {
        return None;
    }
    let h = parse_hue_degrees(channels[2])?;
    let alpha = parse_optional_alpha(alpha_str)?;
    let (r, g, b) = oklch_to_srgb(l, c, h);
    Some(RgbaColor::from_f64(r, g, b, alpha))
}

fn parse_css_srgb_literal(inner: &str) -> Option<RgbaColor> {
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
    let parse_unit = |raw: &str| -> Option<f64> {
        let val = if let Some(p) = raw.strip_suffix('%') {
            p.parse::<f64>().ok()? / 100.0
        } else {
            raw.parse::<f64>().ok()?
        };
        (val.is_finite() && (0.0..=1.0).contains(&val)).then_some(val)
    };
    let r = parse_unit(tokens[1])?;
    let g = parse_unit(tokens[2])?;
    let b = parse_unit(tokens[3])?;
    let a = parse_optional_alpha(alpha_str)?;
    Some(RgbaColor::from_f64(r, g, b, a))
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

    #[test]
    fn all_148_css_named_colors_are_unique_and_lookup_correctly() {
        assert_eq!(CSS_NAMED_COLORS.len(), 148);
        let mut seen = std::collections::HashSet::new();
        for &(name, rgb) in CSS_NAMED_COLORS {
            assert!(seen.insert(name), "duplicate CSS named color: {name}");
            assert!(rgb <= 0xFF_FFFF);
            assert_eq!(
                parse_css_named_color(&name.to_ascii_uppercase()),
                Some(((rgb >> 16) as u8, ((rgb >> 8) & 0xFF) as u8, (rgb & 0xFF) as u8))
            );
        }
        assert_eq!(parse_css_named_color("rebeccapurple"), Some((102, 51, 153)));
        assert_eq!(parse_css_named_color("tomato"), Some((255, 99, 71)));
        assert_eq!(parse_css_named_color("darkgray"), parse_css_named_color("darkgrey"));
        assert_eq!(parse_css_named_color("notacolor"), None);
    }

    #[test]
    fn advanced_color_spaces_round_trip_and_wcag_contrast_tiers_hold() {
        let samples = [
            RgbaColor::from_u8(255, 87, 51, 255),
            RgbaColor::from_u8(102, 51, 153, 255),
            RgbaColor::from_u8(0, 128, 128, 128),
            RgbaColor::from_u8(255, 255, 255, 255),
            RgbaColor::from_u8(0, 0, 0, 255),
        ];
        for sample in samples {
            let (sr, sg, sb, sa) = sample.to_u8();
            for fmt in [
                ColorSyntax::Hwb,
                ColorSyntax::Hsv,
                ColorSyntax::Hsb,
                ColorSyntax::Cmyk,
                ColorSyntax::Lab,
                ColorSyntax::Lch,
                ColorSyntax::Oklab,
                ColorSyntax::Oklch,
                ColorSyntax::Srgb,
            ] {
                let text = format_color_syntax(sample, fmt, false);
                let parsed = parse_color_literal(&text)
                    .unwrap_or_else(|| panic!("failed to re-parse {fmt:?}: {text}"));
                // Allow ±3 rounding tolerance for integer-rounded spaces (HWB/HSV/CMYK).
                assert!(sr.abs_diff(parsed.0) <= 3, "{fmt:?} {text}: {parsed:?} vs {sr},{sg},{sb},{sa}");
                assert!(sg.abs_diff(parsed.1) <= 3, "{fmt:?} {text}: {parsed:?} vs {sr},{sg},{sb},{sa}");
                assert!(sb.abs_diff(parsed.2) <= 3, "{fmt:?} {text}: {parsed:?} vs {sr},{sg},{sb},{sa}");
                assert!(sa.abs_diff(parsed.3) <= 3, "{fmt:?} {text}: {parsed:?} vs {sr},{sg},{sb},{sa}");
            }
        }
        let white = RgbaColor::from_u8(255, 255, 255, 255);
        let black = RgbaColor::from_u8(0, 0, 0, 255);
        assert!((wcag_contrast_ratio(white, black) - 21.0).abs() < 1e-6);
        assert_eq!(wcag_contrast_rating(21.0), "AAA");
        assert_eq!(wcag_contrast_rating(4.5), "AA");
        assert_eq!(wcag_contrast_rating(3.0), "AA Large");
        assert_eq!(wcag_contrast_rating(2.99), "Fail");
    }
}
