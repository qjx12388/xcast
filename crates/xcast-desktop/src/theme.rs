use gpui::{rgb, rgba, App, Global, Rgba, WindowAppearance};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    cell::RefCell,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub struct BuiltinIcons(pub PathBuf);

impl gpui::AssetSource for BuiltinIcons {
    fn load(&self, name: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let path = Path::new(name);
        if path.file_name().and_then(|name| name.to_str()) != Some(name)
            || path.extension().and_then(|ext| ext.to_str()) != Some("svg")
        {
            return Ok(None);
        }
        match std::fs::read(self.0.join(path)) {
            Ok(bytes) => Ok(Some(Cow::Owned(bytes))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn list(&self, _: &str) -> anyhow::Result<Vec<gpui::SharedString>> {
        Ok(Vec::new())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Compact,
    #[default]
    Standard,
    Spacious,
}

impl Layout {
    pub fn load() -> Self {
        std::fs::read(xcast_core::default_db_path().with_file_name("layout.json"))
            .ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }
    pub fn save(self) -> anyhow::Result<()> {
        save_setting(&self, &xcast_core::default_db_path().with_file_name("layout.json"))
    }
    pub fn dimensions(self) -> (f32, f32) {
        match self { Self::Compact => (680., 440.), Self::Standard => (750., 475.), Self::Spacious => (900., 600.) }
    }
}

fn save_setting(value: &impl Serialize, path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        std::fs::write(&temporary, serde_json::to_vec(value)?)?;
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() { let _ = std::fs::remove_file(temporary); }
    result
}

impl Appearance {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(self, path: &Path) -> anyhow::Result<()> {
        save_setting(&self, path)
    }

    pub fn value(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTheme {
    pub name: String,
    pub dark: bool,
    pub background: String,
    pub surface: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub danger: String,
}

fn parse_hex_pair(s: &str) -> anyhow::Result<u8> {
    u8::from_str_radix(s, 16)
        .map_err(|_| anyhow::anyhow!("Invalid hex color byte '{s}'"))
}

fn parse_hex_nibble(s: &str) -> anyhow::Result<u8> {
    u8::from_str_radix(s, 16)
        .map(|n| n * 17)
        .map_err(|_| anyhow::anyhow!("Invalid hex color digit '{s}'"))
}

fn parse_color(value: &str) -> anyhow::Result<Rgba> {
    let trimmed = value.trim();
    anyhow::ensure!(!trimmed.is_empty(), "Color cannot be empty");
    let (r, g, b, a) = if let Some(hex) = trimmed.strip_prefix('#') {
        anyhow::ensure!(hex.is_ascii(), "Hex color must be ASCII");
        match hex.len() {
            3 => (
                parse_hex_nibble(&hex[0..1])?,
                parse_hex_nibble(&hex[1..2])?,
                parse_hex_nibble(&hex[2..3])?,
                1.0_f32,
            ),
            4 => (
                parse_hex_nibble(&hex[0..1])?,
                parse_hex_nibble(&hex[1..2])?,
                parse_hex_nibble(&hex[2..3])?,
                f32::from(parse_hex_nibble(&hex[3..4])?) / 255.0,
            ),
            6 => (
                parse_hex_pair(&hex[0..2])?,
                parse_hex_pair(&hex[2..4])?,
                parse_hex_pair(&hex[4..6])?,
                1.0_f32,
            ),
            8 => (
                parse_hex_pair(&hex[0..2])?,
                parse_hex_pair(&hex[2..4])?,
                parse_hex_pair(&hex[4..6])?,
                f32::from(parse_hex_pair(&hex[6..8])?) / 255.0,
            ),
            _ => anyhow::bail!("Unsupported hex color '{trimmed}'"),
        }
    } else {
        let lower = trimmed.to_ascii_lowercase();
        if let Some(inner) = lower
            .strip_prefix("rgb(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
            anyhow::ensure!(parts.len() == 3, "Invalid rgb() color '{trimmed}'");
            (
                parts[0].parse::<u8>()?,
                parts[1].parse::<u8>()?,
                parts[2].parse::<u8>()?,
                1.0_f32,
            )
        } else if let Some(inner) = lower
            .strip_prefix("rgba(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
            anyhow::ensure!(parts.len() == 4, "Invalid rgba() color '{trimmed}'");
            let alpha = parts[3].parse::<f32>()?;
            anyhow::ensure!(
                alpha.is_finite() && (0.0..=1.0).contains(&alpha),
                "Alpha out of range in '{trimmed}'"
            );
            (
                parts[0].parse::<u8>()?,
                parts[1].parse::<u8>()?,
                parts[2].parse::<u8>()?,
                alpha,
            )
        } else {
            anyhow::bail!("Invalid CSS color '{trimmed}'");
        }
    };
    Ok(Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a,
    })
}

fn luminance(color: Rgba) -> f32 {
    let channel = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn blend_rgba(fg: Rgba, bg: Rgba, weight: f32) -> Rgba {
    let w = weight.clamp(0.0, 1.0);
    Rgba {
        r: fg.r * w + bg.r * (1.0 - w),
        g: fg.g * w + bg.g * (1.0 - w),
        b: fg.b * w + bg.b * (1.0 - w),
        a: fg.a * w + bg.a * (1.0 - w),
    }
}

fn with_alpha(mut color: Rgba, a: f32) -> Rgba {
    color.a = a.clamp(0.0, 1.0);
    color
}

pub fn custom_theme_path() -> PathBuf {
    xcast_core::default_db_path().with_file_name("custom-theme.json")
}

impl CustomTheme {
    pub fn presets() -> Vec<Self> {
        vec![
            Self {
                name: "Midnight Indigo".into(),
                dark: true,
                background: "#141625".into(),
                surface: "#252945".into(),
                text: "#eef0ff".into(),
                muted: "#a8b0d8".into(),
                accent: "#8ea6ff".into(),
                danger: "#ff8b94".into(),
            },
            Self {
                name: "Nord Frost".into(),
                dark: true,
                background: "#242933".into(),
                surface: "#3b4252".into(),
                text: "#eceff4".into(),
                muted: "#b4bed2".into(),
                accent: "#88c0d0".into(),
                danger: "#f0808a".into(),
            },
            Self {
                name: "Warm Paper".into(),
                dark: false,
                background: "#f7f3eb".into(),
                surface: "#e9e2d4".into(),
                text: "#231f1b".into(),
                muted: "#61584f".into(),
                accent: "#175cbd".into(),
                danger: "#b42332".into(),
            },
            Self {
                name: "Solarized Dark".into(),
                dark: true,
                background: "#002b36".into(),
                surface: "#073642".into(),
                text: "#eee8d5".into(),
                muted: "#a8b6b8".into(),
                accent: "#6cb6ff".into(),
                danger: "#f27c77".into(),
            },
        ]
    }

    pub fn preset_palettes() -> &'static [(Self, Palette)] {
        static PRESET_PALETTES: OnceLock<Vec<(CustomTheme, Palette)>> = OnceLock::new();
        PRESET_PALETTES.get_or_init(|| {
            Self::presets()
                .into_iter()
                .filter_map(|preset| {
                    let palette = preset.to_palette().ok()?;
                    Some((preset, palette))
                })
                .collect()
        })
    }

    fn parse_and_validate(&self) -> anyhow::Result<[Rgba; 6]> {
        let name = self.name.trim();
        anyhow::ensure!(!name.is_empty() && name.len() <= 64, "Theme name must be 1–64 characters");
        let bg = parse_color(&self.background)?;
        let surface = parse_color(&self.surface)?;
        let text = parse_color(&self.text)?;
        let muted = parse_color(&self.muted)?;
        let accent = parse_color(&self.accent)?;
        let danger = parse_color(&self.danger)?;
        anyhow::ensure!(
            text.a >= 0.8 && bg.a >= 0.8 && surface.a >= 0.8,
            "Text, background, and surface colors must be at least 80% opaque"
        );
        anyhow::ensure!(
            contrast_ratio(text, bg) >= 3.0,
            "Text contrast against background must be at least 3.0"
        );
        anyhow::ensure!(
            contrast_ratio(text, surface) >= 3.0,
            "Text contrast against surface must be at least 3.0"
        );
        Ok([bg, surface, text, muted, accent, danger])
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        self.parse_and_validate().map(|_| ())
    }

    pub fn to_palette(&self) -> anyhow::Result<Palette> {
        let [bg, surface, text, muted, accent, danger] = self.parse_and_validate()?;
        let base = Palette::new(self.dark);
        Ok(Palette {
            text,
            muted,
            secondary: blend_rgba(text, muted, 0.45),
            background: bg,
            window: with_alpha(bg, if self.dark { 0.94 } else { 0.96 }),
            surface,
            input: blend_rgba(surface, bg, 0.35),
            code: blend_rgba(surface, bg, 0.5),
            card: blend_rgba(surface, bg, 0.75),
            selected: blend_rgba(surface, accent, 0.25),
            hover: base.hover,
            border: blend_rgba(surface, text, 0.22),
            focus: accent,
            divider: base.divider,
            subtle_divider: base.subtle_divider,
            wash: base.wash,
            badge: base.badge,
            keycap: base.keycap,
            link: accent,
            danger,
        })
    }

    pub fn load_active() -> Option<Self> {
        std::fs::read(custom_theme_path())
            .ok()
            .and_then(|bytes| (bytes.len() <= 65_536).then_some(bytes))
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|theme| theme.validate().is_ok())
    }

    pub fn save_active(theme: Option<&Self>) -> anyhow::Result<()> {
        let path = custom_theme_path();
        if let Some(theme) = theme {
            theme.validate()?;
            save_setting(theme, &path)
        } else {
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.into()),
            }
        }
    }

    pub fn import_json(path: &Path) -> anyhow::Result<Self> {
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(65_537).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() <= 65_536, "Theme file exceeds 64 KiB limit");
        let theme: Self = serde_json::from_slice(&bytes)?;
        theme.validate()?;
        Ok(theme)
    }

    pub fn export_json(&self, path: &Path) -> anyhow::Result<()> {
        self.validate()?;
        save_setting(self, path)
    }
}

pub struct Theme {
    pub appearance: Appearance,
    pub system: WindowAppearance,
    pub custom: Option<CustomTheme>,
}
impl Global for Theme {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub text: Rgba,
    pub muted: Rgba,
    pub secondary: Rgba,
    pub background: Rgba,
    pub window: Rgba,
    pub surface: Rgba,
    pub input: Rgba,
    pub code: Rgba,
    pub card: Rgba,
    pub selected: Rgba,
    pub hover: Rgba,
    pub border: Rgba,
    pub focus: Rgba,
    pub divider: Rgba,
    pub subtle_divider: Rgba,
    pub wash: Rgba,
    pub badge: Rgba,
    pub keycap: Rgba,
    pub link: Rgba,
    pub danger: Rgba,
}

impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                text: rgb(0xf2f5f9),
                muted: rgb(0x9aa6b8),
                secondary: rgb(0xc5cedb),
                background: rgb(0x12151b),
                window: rgba(0x12151beb),
                surface: rgb(0x232833),
                input: rgb(0x171b22),
                code: rgb(0x191e27),
                card: rgb(0x1a1e26),
                selected: rgb(0x2a3442),
                hover: rgba(0xffffff0e),
                border: rgb(0x2d3545),
                focus: rgb(0x5eead4),
                divider: rgba(0xffffff1a),
                subtle_divider: rgba(0xffffff10),
                wash: rgba(0x0b0e1466),
                badge: rgba(0xffffff10),
                keycap: rgba(0xffffff28),
                link: rgb(0x5eead4),
                danger: rgb(0xff8b94),
            }
        } else {
            Self {
                text: rgb(0x151b23),
                muted: rgb(0x535f6e),
                secondary: rgb(0x3d4754),
                background: rgb(0xf6f8fa),
                window: rgba(0xf6f8faf2),
                surface: rgb(0xe6ebf1),
                input: rgb(0xffffff),
                code: rgb(0xedf1f5),
                card: rgb(0xffffff),
                selected: rgb(0xd7e6e4),
                hover: rgba(0x0f172a0a),
                border: rgb(0xd0d7e2),
                focus: rgb(0x0f766e),
                divider: rgba(0x0f172a18),
                subtle_divider: rgba(0x0f172a10),
                wash: rgba(0x0f172a05),
                badge: rgba(0x0f172a0b),
                keycap: rgba(0x0f172a26),
                link: rgb(0x0f766e),
                danger: rgb(0xbe123c),
            }
        }
    }
}

struct CachedPalette {
    appearance: Appearance,
    system_dark: bool,
    custom: Option<CustomTheme>,
    palette: Palette,
}

thread_local! {
    static PALETTE_CACHE: RefCell<Option<CachedPalette>> = const { RefCell::new(None) };
    #[cfg(test)]
    static PALETTE_CACHE_MISSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn resolve_palette(
    appearance: Appearance,
    system: WindowAppearance,
    custom: Option<&CustomTheme>,
) -> Palette {
    let system_dark = matches!(
        system,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    PALETTE_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(cached) = slot.as_ref() {
            if cached.appearance == appearance
                && cached.system_dark == system_dark
                && cached.custom.as_ref() == custom
            {
                return cached.palette;
            }
        }
        #[cfg(test)]
        PALETTE_CACHE_MISSES.with(|misses| misses.set(misses.get() + 1));
        let palette = custom
            .and_then(|theme| theme.to_palette().ok())
            .unwrap_or_else(|| {
                let dark = match appearance {
                    Appearance::Dark => true,
                    Appearance::Light => false,
                    Appearance::System => system_dark,
                };
                Palette::new(dark)
            });
        *slot = Some(CachedPalette {
            appearance,
            system_dark,
            custom: custom.cloned(),
            palette,
        });
        palette
    })
}

pub fn palette(cx: &App) -> Palette {
    let Some(theme) = cx.try_global::<Theme>() else {
        return Palette::new(true);
    };
    resolve_palette(theme.appearance, theme.system, theme.custom.as_ref())
}

pub fn reduce_motion() -> bool {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::{class, msg_send, sel, sel_impl};
        let workspace: *mut objc::runtime::Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        let reduce: bool = msg_send![workspace, accessibilityDisplayShouldReduceMotion];
        reduce
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builtin_icons_load_only_named_svg_assets() {
        use gpui::AssetSource;
        let icons = BuiltinIcons(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/bridge/icons"));
        assert!(icons.load("chevron-left-16.svg").unwrap().is_some());
        for name in [
            "../package.json",
            "/etc/passwd",
            "icons/cog-16.svg",
            "missing.svg",
        ] {
            assert!(icons.load(name).unwrap().is_none(), "{name}");
        }
    }
    #[test]
    fn appearance_persists_and_invalid_settings_fall_back_to_system() {
        let dir = std::env::temp_dir().join(format!("xcast-theme-{}", uuid::Uuid::new_v4()));
        let path = dir.join("appearance.json");
        assert_eq!(Appearance::load(&path), Appearance::System);
        Appearance::Light.save(&path).unwrap();
        assert_eq!(Appearance::load(&path), Appearance::Light);
        std::fs::write(&path, b"bad settings").unwrap();
        assert_eq!(Appearance::load(&path), Appearance::System);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn all_window_presets_fit_supported_forms_and_round_trip() {
        for layout in [Layout::Compact, Layout::Standard, Layout::Spacious] {
            let value = serde_json::to_value(layout).unwrap();
            assert_eq!(serde_json::from_value::<Layout>(value).unwrap(), layout);
            let (width,height) = layout.dimensions();
            assert!(width >= 640. && height >= 400.);
        }
        assert!(serde_json::from_str::<Layout>("\"giant\"").is_err());
    }
    #[test]
    fn both_palettes_keep_text_readable() {
        for dark in [true, false] {
            let colors = Palette::new(dark);
            for text in [
                colors.text,
                colors.muted,
                colors.secondary,
                colors.link,
                colors.danger,
            ] {
                for bg in [colors.background, colors.surface] {
                    assert!(
                        contrast_ratio(text, bg) >= 4.5,
                        "contrast {dark}: {text:?} on {bg:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn custom_theme_presets_validate_and_reject_invalid_and_oversized() {
        let presets = CustomTheme::presets();
        assert_eq!(presets.len(), 4);
        for preset in &presets {
            preset.validate().expect("preset validates");
            let palette = preset.to_palette().expect("preset converts to palette");
            assert!(contrast_ratio(palette.text, palette.background) >= 3.0);
            assert!(contrast_ratio(palette.text, palette.surface) >= 3.0);
        }

        let mut bad_contrast = presets[0].clone();
        bad_contrast.text = "#1c1f30".into();
        assert!(bad_contrast.validate().is_err());

        let mut bad_color = presets[0].clone();
        bad_color.accent = "not-a-color".into();
        assert!(bad_color.validate().is_err());

        for valid_css in ["#fff", "#f0f8ff", "rgb(238, 240, 255)", "rgba(238, 240, 255, 0.95)"] {
            let mut themed = presets[0].clone();
            themed.text = valid_css.into();
            themed.validate().expect(valid_css);
        }
        for invalid_css in ["#12345", "rgb(300, 0, 0)", "rgba(0, 0, 0, 1.5)"] {
            let mut themed = presets[0].clone();
            themed.accent = invalid_css.into();
            assert!(themed.validate().is_err(), "{invalid_css}");
        }

        let mut bad_alpha = presets[0].clone();
        bad_alpha.background = "rgba(20, 22, 37, 0.2)".into();
        assert!(bad_alpha.validate().is_err());

        let mut bad_name = presets[0].clone();
        bad_name.name = "   ".into();
        assert!(bad_name.validate().is_err());

        let dir = std::env::temp_dir().join(format!("xcast-custom-theme-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("theme.json");
        presets[0].export_json(&file).unwrap();
        assert_eq!(CustomTheme::import_json(&file).unwrap(), presets[0]);

        let oversized = dir.join("big.json");
        std::fs::write(&oversized, vec![b' '; 65_537]).unwrap();
        assert!(CustomTheme::import_json(&oversized).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn palette_cache_hits_on_unchanged_inputs_and_invalidates_on_changes() {
        PALETTE_CACHE.with(|c| *c.borrow_mut() = None);
        PALETTE_CACHE_MISSES.with(|m| m.set(0));

        let presets = CustomTheme::presets();
        let p0 = resolve_palette(Appearance::System, WindowAppearance::Dark, Some(&presets[0]));
        assert_eq!(PALETTE_CACHE_MISSES.with(|m| m.get()), 1);
        assert_eq!(p0, presets[0].to_palette().unwrap());

        let p0_cached = resolve_palette(Appearance::System, WindowAppearance::Dark, Some(&presets[0]));
        assert_eq!(p0_cached, p0);
        assert_eq!(PALETTE_CACHE_MISSES.with(|m| m.get()), 1);

        // Changing custom theme invalidates cache.
        let p1 = resolve_palette(Appearance::System, WindowAppearance::Dark, Some(&presets[1]));
        assert_eq!(p1, presets[1].to_palette().unwrap());
        assert_eq!(PALETTE_CACHE_MISSES.with(|m| m.get()), 2);

        // Clearing custom theme + switching appearance/system invalidates cache.
        let light = resolve_palette(Appearance::Light, WindowAppearance::Dark, None);
        assert_eq!(light, Palette::new(false));
        assert_eq!(PALETTE_CACHE_MISSES.with(|m| m.get()), 3);

        let sys_light = resolve_palette(Appearance::System, WindowAppearance::Light, None);
        assert_eq!(sys_light, Palette::new(false));
        assert_eq!(PALETTE_CACHE_MISSES.with(|m| m.get()), 4);

        let sys_dark = resolve_palette(Appearance::System, WindowAppearance::VibrantDark, None);
        assert_eq!(sys_dark, Palette::new(true));
        assert_eq!(PALETTE_CACHE_MISSES.with(|m| m.get()), 5);

        assert_eq!(CustomTheme::preset_palettes().len(), 4);
        assert_eq!(CustomTheme::preset_palettes()[0].1, p0);
    }
}
