use gpui::{rgb, rgba, App, Global, Rgba, WindowAppearance};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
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

pub struct Theme {
    pub appearance: Appearance,
    pub system: WindowAppearance,
}
impl Global for Theme {}

#[derive(Clone, Copy)]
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
                text: rgb(0xeeeeee),
                muted: rgb(0xa0a0a0),
                secondary: rgb(0xc7c7c7),
                background: rgb(0x1c1c1c),
                window: rgba(0x1c1c1ce8),
                surface: rgb(0x343434),
                input: rgb(0x202020),
                code: rgb(0x262626),
                card: rgb(0x2c2c2c),
                selected: rgb(0x505050),
                hover: rgba(0xffffff0d),
                border: rgb(0x454545),
                focus: rgb(0x909090),
                divider: rgba(0xffffff18),
                subtle_divider: rgba(0xffffff12),
                wash: rgba(0xffffff04),
                badge: rgba(0xffffff08),
                keycap: rgba(0xffffff38),
                link: rgb(0x91b9ff),
                danger: rgb(0xff8b8b),
            }
        } else {
            Self {
                text: rgb(0x242424),
                muted: rgb(0x686868),
                secondary: rgb(0x505050),
                background: rgb(0xf7f7f7),
                window: rgba(0xf7f7f7f5),
                surface: rgb(0xe7e7e7),
                input: rgb(0xffffff),
                code: rgb(0xededed),
                card: rgb(0xeeeeee),
                selected: rgb(0xd3d3d3),
                hover: rgba(0x0000000a),
                border: rgb(0xc8c8c8),
                focus: rgb(0x777777),
                divider: rgba(0x00000018),
                subtle_divider: rgba(0x00000012),
                wash: rgba(0x00000003),
                badge: rgba(0x00000006),
                keycap: rgba(0x00000030),
                link: rgb(0x175cbd),
                danger: rgb(0xb42332),
            }
        }
    }
}

pub fn palette(cx: &App) -> Palette {
    let dark = cx
        .try_global::<Theme>()
        .is_none_or(|theme| match theme.appearance {
            Appearance::Dark => true,
            Appearance::Light => false,
            Appearance::System => matches!(
                theme.system,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        });
    Palette::new(dark)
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
        let luminance = |color: Rgba| {
            let channel = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
        };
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
                    let (a, b) = (luminance(text), luminance(bg));
                    assert!(
                        (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                        "contrast {dark}: {text:?} on {bg:?}"
                    );
                }
            }
        }
    }
}
