use crate::{default_db_path, focus::write_json_atomic};
use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_GAP_PX: u32 = 64;
pub const MAX_UNDO_PER_WINDOW: usize = 10;
pub const MAX_UNDO_WINDOWS: usize = 64;
pub const MAX_LAYOUTS: usize = 50;
pub const WINDOW_CYCLE_TIMEOUT: Duration = Duration::from_secs(3);
const MIN_INCREMENTAL_WIDTH: f64 = 200.0;
const MIN_INCREMENTAL_HEIGHT: f64 = 150.0;
const NUDGE_STEP_PX: f64 = 80.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl WindowRect {
    pub fn overlap_area(&self, other: &Self) -> f64 {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.width).min(other.x + other.width);
        let y1 = (self.y + self.height).min(other.y + other.height);
        (x1 - x0).max(0.0) * (y1 - y0).max(0.0)
    }

    pub fn rounded(self) -> Self {
        Self {
            x: self.x.round(),
            y: self.y.round(),
            width: self.width.round().max(1.0),
            height: self.height.round().max(1.0),
        }
    }

    pub fn to_json_bounds(self) -> Value {
        json!({
            "position": { "x": self.x, "y": self.y },
            "size": { "width": self.width, "height": self.height },
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesktopInfo {
    pub id: String,
    pub screen_id: String,
    pub active: bool,
    pub desktop_type: String,
    pub frame: WindowRect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowInfo {
    pub id: String,
    pub active: bool,
    pub title: String,
    pub app_name: String,
    pub app_path: String,
    pub bundle_id: String,
    pub desktop_id: String,
    pub fullscreen: bool,
    pub positionable: bool,
    pub resizable: bool,
    pub fullscreen_settable: bool,
    pub bounds: Option<WindowRect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WindowGaps {
    pub outer: u32,
    pub inner: u32,
}

impl WindowGaps {
    pub fn path() -> PathBuf {
        default_db_path().with_file_name("window-gaps.json")
    }

    pub fn validate(self) -> Result<Self> {
        if self.outer > MAX_GAP_PX || self.inner > MAX_GAP_PX {
            bail!("Window gaps must be between 0 and {MAX_GAP_PX} pixels");
        }
        Ok(self)
    }

    pub fn parse_input(outer: &str, inner: &str) -> Result<Self> {
        let outer = parse_gap_value(outer, "Outer gap")?;
        let inner = parse_gap_value(inner, "Inner gap")?;
        Self { outer, inner }.validate()
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read(path)
            .with_context(|| format!("Failed to read window gaps from {}", path.display()))?;
        let parsed: Self = serde_json::from_slice(&raw)
            .with_context(|| format!("Invalid window gaps JSON in {}", path.display()))?;
        Ok(Self {
            outer: parsed.outer.min(MAX_GAP_PX),
            inner: parsed.inner.min(MAX_GAP_PX),
        })
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        self.validate()?;
        write_json_atomic(path, self)
    }
}

fn parse_gap_value(raw: &str, label: &str) -> Result<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    let value: u32 = trimmed
        .parse()
        .with_context(|| format!("{label} must be a whole number from 0 to {MAX_GAP_PX}"))?;
    if value > MAX_GAP_PX {
        bail!("{label} must be between 0 and {MAX_GAP_PX} pixels");
    }
    Ok(value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowPreset {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    TopLeftQuarter,
    TopRightQuarter,
    BottomLeftQuarter,
    BottomRightQuarter,
    FirstThird,
    CenterThird,
    LastThird,
    FirstTwoThirds,
    LastTwoThirds,
    TopLeftSixth,
    TopCenterSixth,
    TopRightSixth,
    BottomLeftSixth,
    BottomCenterSixth,
    BottomRightSixth,
    Maximize,
    MaximizeWidth,
    MaximizeHeight,
    AlmostMaximize,
    Center,
    ReasonableSize,
    MakeLarger,
    MakeSmaller,
    MakeWider,
    MakeNarrower,
    MakeTaller,
    MakeShorter,
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    NextDisplay,
    PreviousDisplay,
    NextDesktop,
    PreviousDesktop,
}

impl WindowPreset {
    pub const ALL: &'static [Self] = &[
        Self::LeftHalf,
        Self::RightHalf,
        Self::TopHalf,
        Self::BottomHalf,
        Self::TopLeftQuarter,
        Self::TopRightQuarter,
        Self::BottomLeftQuarter,
        Self::BottomRightQuarter,
        Self::FirstThird,
        Self::CenterThird,
        Self::LastThird,
        Self::FirstTwoThirds,
        Self::LastTwoThirds,
        Self::TopLeftSixth,
        Self::TopCenterSixth,
        Self::TopRightSixth,
        Self::BottomLeftSixth,
        Self::BottomCenterSixth,
        Self::BottomRightSixth,
        Self::Maximize,
        Self::MaximizeWidth,
        Self::MaximizeHeight,
        Self::AlmostMaximize,
        Self::Center,
        Self::ReasonableSize,
        Self::MakeLarger,
        Self::MakeSmaller,
        Self::MakeWider,
        Self::MakeNarrower,
        Self::MakeTaller,
        Self::MakeShorter,
        Self::MoveLeft,
        Self::MoveRight,
        Self::MoveUp,
        Self::MoveDown,
        Self::NextDisplay,
        Self::PreviousDisplay,
        Self::NextDesktop,
        Self::PreviousDesktop,
    ];

    pub fn id(self) -> &'static str {
        self.meta().0
    }

    pub fn title(self) -> &'static str {
        self.meta().1
    }

    pub fn subtitle(self) -> &'static str {
        self.meta().2
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|preset| preset.id() == id)
    }

    const fn meta(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::LeftHalf => (
                "xcast:win-left-half",
                "Window: Left Half",
                "Position active window on the left half of the screen",
            ),
            Self::RightHalf => (
                "xcast:win-right-half",
                "Window: Right Half",
                "Position active window on the right half of the screen",
            ),
            Self::TopHalf => (
                "xcast:win-top-half",
                "Window: Top Half",
                "Position active window on the top half of the screen",
            ),
            Self::BottomHalf => (
                "xcast:win-bottom-half",
                "Window: Bottom Half",
                "Position active window on the bottom half of the screen",
            ),
            Self::TopLeftQuarter => (
                "xcast:win-top-left",
                "Window: Top Left Quarter",
                "Position active window in the top-left quarter",
            ),
            Self::TopRightQuarter => (
                "xcast:win-top-right",
                "Window: Top Right Quarter",
                "Position active window in the top-right quarter",
            ),
            Self::BottomLeftQuarter => (
                "xcast:win-bottom-left",
                "Window: Bottom Left Quarter",
                "Position active window in the bottom-left quarter",
            ),
            Self::BottomRightQuarter => (
                "xcast:win-bottom-right",
                "Window: Bottom Right Quarter",
                "Position active window in the bottom-right quarter",
            ),
            Self::FirstThird => (
                "xcast:win-first-third",
                "Window: First Third",
                "Position active window in the first horizontal third",
            ),
            Self::CenterThird => (
                "xcast:win-center-third",
                "Window: Center Third",
                "Position active window in the center horizontal third",
            ),
            Self::LastThird => (
                "xcast:win-last-third",
                "Window: Last Third",
                "Position active window in the last horizontal third",
            ),
            Self::FirstTwoThirds => (
                "xcast:win-first-two-thirds",
                "Window: First Two Thirds",
                "Position active window across the first two thirds",
            ),
            Self::LastTwoThirds => (
                "xcast:win-last-two-thirds",
                "Window: Last Two Thirds",
                "Position active window across the last two thirds",
            ),
            Self::TopLeftSixth => (
                "xcast:win-top-left-sixth",
                "Window: Top Left Sixth",
                "Position active window in the top-left sixth",
            ),
            Self::TopCenterSixth => (
                "xcast:win-top-center-sixth",
                "Window: Top Center Sixth",
                "Position active window in the top-center sixth",
            ),
            Self::TopRightSixth => (
                "xcast:win-top-right-sixth",
                "Window: Top Right Sixth",
                "Position active window in the top-right sixth",
            ),
            Self::BottomLeftSixth => (
                "xcast:win-bottom-left-sixth",
                "Window: Bottom Left Sixth",
                "Position active window in the bottom-left sixth",
            ),
            Self::BottomCenterSixth => (
                "xcast:win-bottom-center-sixth",
                "Window: Bottom Center Sixth",
                "Position active window in the bottom-center sixth",
            ),
            Self::BottomRightSixth => (
                "xcast:win-bottom-right-sixth",
                "Window: Bottom Right Sixth",
                "Position active window in the bottom-right sixth",
            ),
            Self::Maximize => (
                "xcast:win-maximize",
                "Window: Maximize",
                "Expand active window to fill the visible screen",
            ),
            Self::MaximizeWidth => (
                "xcast:win-maximize-width",
                "Window: Maximize Width",
                "Expand active window to full visible width while keeping height",
            ),
            Self::MaximizeHeight => (
                "xcast:win-maximize-height",
                "Window: Maximize Height",
                "Expand active window to full visible height while keeping width",
            ),
            Self::AlmostMaximize => (
                "xcast:win-almost-maximize",
                "Window: Almost Maximize",
                "Resize active window to almost fill the visible screen",
            ),
            Self::Center => (
                "xcast:win-center",
                "Window: Center",
                "Center active window on its current display",
            ),
            Self::ReasonableSize => (
                "xcast:win-reasonable-size",
                "Window: Reasonable Size",
                "Resize active window to a comfortable centered size",
            ),
            Self::MakeLarger => (
                "xcast:win-make-larger",
                "Window: Make Larger",
                "Grow active window evenly while keeping it on screen",
            ),
            Self::MakeSmaller => (
                "xcast:win-make-smaller",
                "Window: Make Smaller",
                "Shrink active window evenly around its center",
            ),
            Self::MakeWider => (
                "xcast:win-make-wider",
                "Window: Make Wider",
                "Increase active window width by 10% of screen width",
            ),
            Self::MakeNarrower => (
                "xcast:win-make-narrower",
                "Window: Make Narrower",
                "Decrease active window width by 10% of screen width",
            ),
            Self::MakeTaller => (
                "xcast:win-make-taller",
                "Window: Make Taller",
                "Increase active window height by 10% of screen height",
            ),
            Self::MakeShorter => (
                "xcast:win-make-shorter",
                "Window: Make Shorter",
                "Decrease active window height by 10% of screen height",
            ),
            Self::MoveLeft => (
                "xcast:win-move-left",
                "Window: Move Left",
                "Nudge active window left on its current display",
            ),
            Self::MoveRight => (
                "xcast:win-move-right",
                "Window: Move Right",
                "Nudge active window right on its current display",
            ),
            Self::MoveUp => (
                "xcast:win-move-up",
                "Window: Move Up",
                "Nudge active window up on its current display",
            ),
            Self::MoveDown => (
                "xcast:win-move-down",
                "Window: Move Down",
                "Nudge active window down on its current display",
            ),
            Self::NextDisplay => (
                "xcast:win-next-display",
                "Window: Next Display",
                "Move active window to the next connected display",
            ),
            Self::PreviousDisplay => (
                "xcast:win-previous-display",
                "Window: Previous Display",
                "Move active window to the previous connected display",
            ),
            Self::NextDesktop => (
                "xcast:win-next-desktop",
                "Window: Next Desktop",
                "Move active window to the next macOS desktop Space",
            ),
            Self::PreviousDesktop => (
                "xcast:win-previous-desktop",
                "Window: Previous Desktop",
                "Move active window to the previous macOS desktop Space",
            ),
        }
    }

    const fn tile(self) -> Option<(f64, f64, f64, f64)> {
        Some(match self {
            Self::LeftHalf => (0.0, 0.0, 0.5, 1.0),
            Self::RightHalf => (0.5, 0.0, 0.5, 1.0),
            Self::TopHalf => (0.0, 0.0, 1.0, 0.5),
            Self::BottomHalf => (0.0, 0.5, 1.0, 0.5),
            Self::TopLeftQuarter => (0.0, 0.0, 0.5, 0.5),
            Self::TopRightQuarter => (0.5, 0.0, 0.5, 0.5),
            Self::BottomLeftQuarter => (0.0, 0.5, 0.5, 0.5),
            Self::BottomRightQuarter => (0.5, 0.5, 0.5, 0.5),
            Self::FirstThird => (0.0, 0.0, 1.0 / 3.0, 1.0),
            Self::CenterThird => (1.0 / 3.0, 0.0, 1.0 / 3.0, 1.0),
            Self::LastThird => (2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0),
            Self::FirstTwoThirds => (0.0, 0.0, 2.0 / 3.0, 1.0),
            Self::LastTwoThirds => (1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0),
            Self::TopLeftSixth => (0.0, 0.0, 1.0 / 3.0, 0.5),
            Self::TopCenterSixth => (1.0 / 3.0, 0.0, 1.0 / 3.0, 0.5),
            Self::TopRightSixth => (2.0 / 3.0, 0.0, 1.0 / 3.0, 0.5),
            Self::BottomLeftSixth => (0.0, 0.5, 1.0 / 3.0, 0.5),
            Self::BottomCenterSixth => (1.0 / 3.0, 0.5, 1.0 / 3.0, 0.5),
            Self::BottomRightSixth => (2.0 / 3.0, 0.5, 1.0 / 3.0, 0.5),
            Self::Maximize => (0.0, 0.0, 1.0, 1.0),
            _ => return None,
        })
    }

    const fn cycle_sequence(self) -> Option<&'static [Self]> {
        match self {
            Self::LeftHalf => Some(&[Self::LeftHalf, Self::FirstTwoThirds, Self::FirstThird]),
            Self::RightHalf => Some(&[Self::RightHalf, Self::LastTwoThirds, Self::LastThird]),
            Self::Center => Some(&[Self::Center, Self::ReasonableSize, Self::AlmostMaximize]),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct WindowCycleState {
    last: Option<(String, WindowPreset, usize, Instant)>,
}

impl WindowCycleState {
    pub fn resolve(&mut self, window_id: &str, base_preset: WindowPreset) -> WindowPreset {
        self.resolve_at(window_id, base_preset, Instant::now())
    }

    pub fn resolve_at(
        &mut self,
        window_id: &str,
        base_preset: WindowPreset,
        now: Instant,
    ) -> WindowPreset {
        let Some(sequence) = base_preset.cycle_sequence() else {
            self.last = None;
            return base_preset;
        };
        let next_step = match &self.last {
            Some((prev_window, prev_preset, prev_step, prev_instant))
                if prev_window == window_id
                    && *prev_preset == base_preset
                    && now.saturating_duration_since(*prev_instant) < WINDOW_CYCLE_TIMEOUT =>
            {
                (prev_step + 1) % sequence.len()
            }
            _ => 0,
        };
        self.last = Some((window_id.to_owned(), base_preset, next_step, now));
        sequence[next_step]
    }

    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PresetTarget {
    pub desktop_id: Option<String>,
    pub rect: WindowRect,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SavedBounds {
    Rect(WindowRect),
    Fullscreen,
}

impl SavedBounds {
    pub fn to_json_bounds(&self) -> Value {
        match self {
            Self::Rect(rect) => rect.to_json_bounds(),
            Self::Fullscreen => Value::String("fullscreen".to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UndoSnapshot {
    pub desktop_id: String,
    pub bounds: SavedBounds,
}

#[derive(Debug, Default)]
pub struct WindowUndoHistory {
    stacks: HashMap<String, Vec<UndoSnapshot>>,
    order: Vec<String>,
    last_window_id: Option<String>,
}

impl WindowUndoHistory {
    pub fn record(&mut self, window_id: &str, snapshot: UndoSnapshot) {
        let stack = self.stacks.entry(window_id.to_owned()).or_default();
        if stack.last() != Some(&snapshot) {
            stack.push(snapshot);
            if stack.len() > MAX_UNDO_PER_WINDOW {
                let overflow = stack.len() - MAX_UNDO_PER_WINDOW;
                stack.drain(0..overflow);
            }
        }
        self.order.retain(|existing| existing != window_id);
        self.order.push(window_id.to_owned());
        while self.order.len() > MAX_UNDO_WINDOWS {
            let evicted = self.order.remove(0);
            self.stacks.remove(&evicted);
        }
        self.last_window_id = Some(window_id.to_owned());
    }

    pub fn pop(&mut self, active_window_id: Option<&str>) -> Option<(String, UndoSnapshot)> {
        let key = active_window_id
            .filter(|id| self.stacks.contains_key(*id))
            .map(str::to_owned)
            .or_else(|| {
                self.last_window_id
                    .as_deref()
                    .filter(|id| self.stacks.contains_key(*id))
                    .map(str::to_owned)
            })
            .or_else(|| {
                self.order
                    .iter()
                    .rev()
                    .find(|id| self.stacks.contains_key(*id))
                    .cloned()
            })?;

        let snapshot = self.stacks.get_mut(&key)?.pop()?;
        if self.stacks.get(&key).is_some_and(Vec::is_empty) {
            self.stacks.remove(&key);
            self.order.retain(|existing| existing != &key);
        }
        self.last_window_id = self
            .last_window_id
            .take()
            .filter(|id| self.stacks.contains_key(id))
            .or_else(|| self.order.last().cloned());
        Some((key, snapshot))
    }

    pub fn len_for(&self, window_id: &str) -> usize {
        self.stacks.get(window_id).map_or(0, Vec::len)
    }

    pub fn window_count(&self) -> usize {
        self.stacks.len()
    }
}

pub type WindowUndoStack = WindowUndoHistory;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl NormalizedRect {
    pub fn from_bounds(bounds: WindowRect, frame: WindowRect) -> Self {
        let fw = frame.width.max(1.0);
        let fh = frame.height.max(1.0);
        let x = ((bounds.x - frame.x) / fw).clamp(0.0, 0.99);
        let y = ((bounds.y - frame.y) / fh).clamp(0.0, 0.99);
        let width = (bounds.width / fw).clamp(0.01, 1.0 - x);
        let height = (bounds.height / fh).clamp(0.01, 1.0 - y);
        Self { x, y, width, height }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutSlot {
    pub app_name: String,
    #[serde(default)]
    pub app_path: String,
    pub bundle_id: String,
    pub title_hint: String,
    pub display_index: usize,
    pub relative_bounds: NormalizedRect,
}

pub type WindowLayoutSlot = LayoutSlot;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowLayout {
    pub id: String,
    pub name: String,
    pub slots: Vec<LayoutSlot>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedWindowMove {
    pub window_id: String,
    pub desktop_id: Option<String>,
    pub previous: UndoSnapshot,
    pub target: WindowRect,
}

pub fn layouts_path() -> PathBuf {
    default_db_path().with_file_name("window-layouts.json")
}

pub fn load_layouts_from(path: &Path) -> Result<Vec<WindowLayout>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read(path)
        .with_context(|| format!("Failed to read window layouts from {}", path.display()))?;
    let mut layouts: Vec<WindowLayout> = serde_json::from_slice(&raw)
        .with_context(|| format!("Invalid window layouts JSON in {}", path.display()))?;
    layouts.truncate(MAX_LAYOUTS);
    Ok(layouts)
}

pub fn save_layouts_to(path: &Path, layouts: &[WindowLayout]) -> Result<()> {
    if layouts.len() > MAX_LAYOUTS {
        bail!("Maximum of {MAX_LAYOUTS} saved window layouts exceeded");
    }
    write_json_atomic(path, layouts)
}

pub fn upsert_layout(layouts: &mut Vec<WindowLayout>, layout: WindowLayout) -> Result<()> {
    let needle = layout.name.trim().to_lowercase();
    if let Some(existing) = layouts
        .iter_mut()
        .find(|item| item.name.trim().to_lowercase() == needle)
    {
        *existing = WindowLayout {
            id: existing.id.clone(),
            ..layout
        };
        return Ok(());
    }
    if layouts.len() >= MAX_LAYOUTS {
        bail!("Maximum of {MAX_LAYOUTS} window layouts reached; delete one before adding another");
    }
    layouts.push(layout);
    Ok(())
}

pub fn parse_desktops(value: &Value) -> Result<Vec<DesktopInfo>> {
    let items = value
        .as_array()
        .context("Native window helper returned invalid desktops list")?;
    let mut desktops = Vec::with_capacity(items.len());
    for item in items {
        let id = item["id"].as_str().context("Desktop id missing")?.to_owned();
        let screen_id = item["screenId"].as_str().unwrap_or("").to_owned();
        let active = item["active"].as_bool().unwrap_or(false);
        let desktop_type = item["type"].as_str().unwrap_or("user").to_owned();
        let frame = if item["frame"].is_object() {
            parse_rect_fields(
                item["frame"]["x"].as_f64(),
                item["frame"]["y"].as_f64(),
                item["frame"]["width"].as_f64(),
                item["frame"]["height"].as_f64(),
            )
        } else {
            parse_rect_fields(
                Some(0.0),
                Some(0.0),
                item["size"]["width"].as_f64(),
                item["size"]["height"].as_f64(),
            )
        }?;
        desktops.push(DesktopInfo {
            id,
            screen_id,
            active,
            desktop_type,
            frame,
        });
    }
    Ok(desktops)
}

pub fn parse_window(item: &Value) -> Result<WindowInfo> {
    let id = item["id"].as_str().context("Window id missing")?.to_owned();
    let active = item["active"].as_bool().unwrap_or(false);
    let title = item["title"].as_str().unwrap_or("").to_owned();
    let app_name = item["application"]["name"].as_str().unwrap_or("").to_owned();
    let app_path = item["application"]["path"].as_str().unwrap_or("").to_owned();
    let bundle_id = item["application"]["bundleId"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let desktop_id = item["desktopId"].as_str().unwrap_or("").to_owned();
    let (fullscreen, bounds) = if item["bounds"].as_str() == Some("fullscreen") {
        (true, None)
    } else if item["bounds"].is_object() {
        let rect = parse_rect_fields(
            item["bounds"]["position"]["x"].as_f64(),
            item["bounds"]["position"]["y"].as_f64(),
            item["bounds"]["size"]["width"].as_f64(),
            item["bounds"]["size"]["height"].as_f64(),
        )?;
        (false, Some(rect))
    } else {
        (false, None)
    };
    Ok(WindowInfo {
        id,
        active,
        title,
        app_name,
        app_path,
        bundle_id,
        desktop_id,
        fullscreen,
        positionable: item["positionable"].as_bool().unwrap_or(true),
        resizable: item["resizable"].as_bool().unwrap_or(true),
        fullscreen_settable: item["fullScreenSettable"].as_bool().unwrap_or(false),
        bounds,
    })
}

pub fn parse_windows(value: &Value) -> Result<Vec<WindowInfo>> {
    let items = value
        .as_array()
        .context("Native window helper returned invalid windows list")?;
    items.iter().map(parse_window).collect()
}

fn parse_rect_fields(
    x: Option<f64>,
    y: Option<f64>,
    w: Option<f64>,
    h: Option<f64>,
) -> Result<WindowRect> {
    let (Some(x), Some(y), Some(width), Some(height)) = (x, y, w, h) else {
        bail!("Window or display bounds incomplete");
    };
    if ![x, y, width, height].into_iter().all(f64::is_finite) {
        bail!("Window or display bounds contain non-finite coordinates");
    }
    Ok(WindowRect {
        x,
        y,
        width,
        height,
    })
}

pub fn usable_active_desktops(desktops: &[DesktopInfo]) -> Vec<DesktopInfo> {
    let mut active: Vec<DesktopInfo> = desktops
        .iter()
        .filter(|desktop| {
            desktop.active
                && desktop.desktop_type != "fullscreen"
                && desktop.frame.width > 0.0
                && desktop.frame.height > 0.0
        })
        .cloned()
        .collect();
    if active.is_empty() {
        active = desktops
            .iter()
            .filter(|desktop| {
                desktop.desktop_type != "fullscreen"
                    && desktop.frame.width > 0.0
                    && desktop.frame.height > 0.0
            })
            .cloned()
            .collect();
    }
    active.sort_by(|left, right| {
        left.frame
            .x
            .total_cmp(&right.frame.x)
            .then_with(|| left.frame.y.total_cmp(&right.frame.y))
            .then_with(|| left.screen_id.cmp(&right.screen_id))
            .then_with(|| left.id.cmp(&right.id))
    });
    active
}

pub fn resolve_desktop_index(window: &WindowInfo, active_desktops: &[DesktopInfo]) -> usize {
    if let Some(idx) = active_desktops
        .iter()
        .position(|desktop| !window.desktop_id.is_empty() && desktop.id == window.desktop_id)
    {
        return idx;
    }
    if let Some(bounds) = window.bounds {
        if let Some((idx, area)) = active_desktops
            .iter()
            .enumerate()
            .map(|(idx, desktop)| (idx, bounds.overlap_area(&desktop.frame)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
        {
            if area > 0.0 {
                return idx;
            }
        }
    }
    0
}

fn inset_outer(frame: WindowRect, outer: u32) -> WindowRect {
    let pad = f64::from(outer.min(MAX_GAP_PX));
    let max_pad_x = (frame.width - 100.0).max(0.0) / 2.0;
    let max_pad_y = (frame.height - 100.0).max(0.0) / 2.0;
    let px = pad.min(max_pad_x);
    let py = pad.min(max_pad_y);
    WindowRect {
        x: frame.x + px,
        y: frame.y + py,
        width: (frame.width - 2.0 * px).max(1.0),
        height: (frame.height - 2.0 * py).max(1.0),
    }
}

pub fn apply_normalized_with_gaps(
    frame: WindowRect,
    norm: NormalizedRect,
    gaps: WindowGaps,
) -> WindowRect {
    let area = inset_outer(frame, gaps.outer);
    let inner = f64::from(gaps.inner.min(MAX_GAP_PX));
    let eps = 1e-6;
    let nx0 = norm.x.clamp(0.0, 1.0);
    let ny0 = norm.y.clamp(0.0, 1.0);
    let nx1 = (nx0 + norm.width).clamp(nx0, 1.0);
    let ny1 = (ny0 + norm.height).clamp(ny0, 1.0);

    let left_pad = if nx0 <= eps { 0.0 } else { inner / 2.0 };
    let right_pad = if nx1 >= 1.0 - eps { 0.0 } else { inner / 2.0 };
    let top_pad = if ny0 <= eps { 0.0 } else { inner / 2.0 };
    let bottom_pad = if ny1 >= 1.0 - eps { 0.0 } else { inner / 2.0 };

    let x0 = area.x + nx0 * area.width + left_pad;
    let x1 = area.x + nx1 * area.width - right_pad;
    let y0 = area.y + ny0 * area.height + top_pad;
    let y1 = area.y + ny1 * area.height - bottom_pad;

    WindowRect {
        x: x0,
        y: y0,
        width: (x1 - x0).max(1.0),
        height: (y1 - y0).max(1.0),
    }
    .rounded()
}

pub fn compute_preset_target(
    preset: WindowPreset,
    window: &WindowInfo,
    desktops: &[DesktopInfo],
    gaps: WindowGaps,
) -> Result<PresetTarget> {
    if window.fullscreen {
        bail!("Exit fullscreen before positioning this window");
    }
    let current = window.bounds.context("Active window bounds unavailable")?;
    if !window.positionable && !window.resizable {
        bail!("Active window cannot be moved or resized via Accessibility");
    }
    let active = usable_active_desktops(desktops);
    if active.is_empty() {
        bail!("No active desktop display available");
    }
    let cur_idx = resolve_desktop_index(window, &active);
    let cur_frame = active[cur_idx].frame;

    if let Some((nx, ny, nw, nh)) = preset.tile() {
        if !window.resizable {
            bail!("Active window cannot be resized");
        }
        return Ok(PresetTarget {
            desktop_id: None,
            rect: apply_normalized_with_gaps(
                cur_frame,
                NormalizedRect {
                    x: nx,
                    y: ny,
                    width: nw,
                    height: nh,
                },
                gaps,
            ),
        });
    }

    let area = inset_outer(cur_frame, gaps.outer);
    match preset {
        WindowPreset::MaximizeWidth => {
            if !window.resizable {
                bail!("Active window cannot be resized");
            }
            let height = current.height.min(area.height);
            let y = current
                .y
                .clamp(area.y, area.y + (area.height - height).max(0.0));
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x: area.x,
                    y,
                    width: area.width,
                    height,
                }
                .rounded(),
            })
        }
        WindowPreset::MaximizeHeight => {
            if !window.resizable {
                bail!("Active window cannot be resized");
            }
            let width = current.width.min(area.width);
            let x = current
                .x
                .clamp(area.x, area.x + (area.width - width).max(0.0));
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x,
                    y: area.y,
                    width,
                    height: area.height,
                }
                .rounded(),
            })
        }
        WindowPreset::AlmostMaximize => {
            if !window.resizable {
                bail!("Active window cannot be resized");
            }
            let width = area.width * 0.9;
            let height = area.height * 0.9;
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x: area.x + (area.width - width) / 2.0,
                    y: area.y + (area.height - height) / 2.0,
                    width,
                    height,
                }
                .rounded(),
            })
        }
        WindowPreset::Center => {
            let (width, height) = if window.resizable {
                (current.width.min(area.width), current.height.min(area.height))
            } else {
                (current.width, current.height)
            };
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x: area.x + (area.width - width) / 2.0,
                    y: area.y + (area.height - height) / 2.0,
                    width,
                    height,
                }
                .rounded(),
            })
        }
        WindowPreset::ReasonableSize => {
            if !window.resizable {
                bail!("Active window cannot be resized");
            }
            let width = (area.width * (2.0 / 3.0)).max(900.0).min(area.width);
            let height = (area.height * 0.75).max(640.0).min(area.height);
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x: area.x + (area.width - width) / 2.0,
                    y: area.y + (area.height - height) / 2.0,
                    width,
                    height,
                }
                .rounded(),
            })
        }
        WindowPreset::MakeLarger | WindowPreset::MakeSmaller => {
            if !window.resizable {
                bail!("Active window cannot be resized");
            }
            let scale = if preset == WindowPreset::MakeLarger {
                1.1
            } else {
                0.9
            };
            let min_w = 240.0_f64.min(area.width);
            let min_h = 160.0_f64.min(area.height);
            let width = (current.width * scale).clamp(min_w, area.width);
            let height = (current.height * scale).clamp(min_h, area.height);
            let center_x = current.x + current.width / 2.0;
            let center_y = current.y + current.height / 2.0;
            let x = (center_x - width / 2.0).clamp(area.x, area.x + area.width - width);
            let y = (center_y - height / 2.0).clamp(area.y, area.y + area.height - height);
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x,
                    y,
                    width,
                    height,
                }
                .rounded(),
            })
        }
        WindowPreset::MakeWider | WindowPreset::MakeNarrower => {
            if !window.resizable {
                bail!("Active window cannot be resized");
            }
            let step = cur_frame.width * 0.10;
            let delta = if preset == WindowPreset::MakeWider {
                step
            } else {
                -step
            };
            let min_w = MIN_INCREMENTAL_WIDTH.min(area.width);
            let width = (current.width + delta).clamp(min_w, area.width);
            let center_x = current.x + current.width / 2.0;
            let x = (center_x - width / 2.0)
                .clamp(area.x, area.x + (area.width - width).max(0.0));
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x,
                    y: current.y,
                    width,
                    height: current.height,
                }
                .rounded(),
            })
        }
        WindowPreset::MakeTaller | WindowPreset::MakeShorter => {
            if !window.resizable {
                bail!("Active window cannot be resized");
            }
            let step = cur_frame.height * 0.10;
            let delta = if preset == WindowPreset::MakeTaller {
                step
            } else {
                -step
            };
            let min_h = MIN_INCREMENTAL_HEIGHT.min(area.height);
            let height = (current.height + delta).clamp(min_h, area.height);
            let center_y = current.y + current.height / 2.0;
            let y = (center_y - height / 2.0)
                .clamp(area.y, area.y + (area.height - height).max(0.0));
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x: current.x,
                    y,
                    width: current.width,
                    height,
                }
                .rounded(),
            })
        }
        WindowPreset::MoveLeft
        | WindowPreset::MoveRight
        | WindowPreset::MoveUp
        | WindowPreset::MoveDown => {
            if !window.positionable {
                bail!("Active window cannot be moved");
            }
            let (dx, dy) = match preset {
                WindowPreset::MoveLeft => (-NUDGE_STEP_PX, 0.0),
                WindowPreset::MoveRight => (NUDGE_STEP_PX, 0.0),
                WindowPreset::MoveUp => (0.0, -NUDGE_STEP_PX),
                WindowPreset::MoveDown => (0.0, NUDGE_STEP_PX),
                _ => unreachable!(),
            };
            let max_x = area.x + (area.width - current.width).max(0.0);
            let max_y = area.y + (area.height - current.height).max(0.0);
            let x = (current.x + dx).clamp(area.x, max_x);
            let y = (current.y + dy).clamp(area.y, max_y);
            Ok(PresetTarget {
                desktop_id: None,
                rect: WindowRect {
                    x,
                    y,
                    width: current.width,
                    height: current.height,
                }
                .rounded(),
            })
        }
        WindowPreset::NextDisplay | WindowPreset::PreviousDisplay => {
            if active.len() < 2 {
                bail!("Only one active display is available");
            }
            let target_idx = if preset == WindowPreset::NextDisplay {
                (cur_idx + 1) % active.len()
            } else {
                (cur_idx + active.len() - 1) % active.len()
            };
            let target_desktop = &active[target_idx];
            let target_area = inset_outer(target_desktop.frame, gaps.outer);
            let rel_x = ((current.x - cur_frame.x) / cur_frame.width.max(1.0)).clamp(0.0, 1.0);
            let rel_y = ((current.y - cur_frame.y) / cur_frame.height.max(1.0)).clamp(0.0, 1.0);
            let width = if window.resizable {
                let rel_w = (current.width / cur_frame.width.max(1.0)).clamp(0.1, 1.0);
                (rel_w * target_area.width)
                    .clamp(240.0_f64.min(target_area.width), target_area.width)
            } else {
                current.width
            };
            let height = if window.resizable {
                let rel_h = (current.height / cur_frame.height.max(1.0)).clamp(0.1, 1.0);
                (rel_h * target_area.height)
                    .clamp(160.0_f64.min(target_area.height), target_area.height)
            } else {
                current.height
            };
            let x = (target_area.x + rel_x * target_area.width)
                .clamp(target_area.x, target_area.x + (target_area.width - width).max(0.0));
            let y = (target_area.y + rel_y * target_area.height)
                .clamp(target_area.y, target_area.y + (target_area.height - height).max(0.0));
            Ok(PresetTarget {
                desktop_id: Some(target_desktop.id.clone()),
                rect: WindowRect {
                    x,
                    y,
                    width,
                    height,
                }
                .rounded(),
            })
        }
        WindowPreset::NextDesktop | WindowPreset::PreviousDesktop => {
            let current_screen_id = desktops
                .iter()
                .find(|d| !window.desktop_id.is_empty() && d.id == window.desktop_id)
                .map(|d| d.screen_id.as_str())
                .unwrap_or(active[cur_idx].screen_id.as_str());
            let user_spaces: Vec<&DesktopInfo> = desktops
                .iter()
                .filter(|d| d.desktop_type == "user" && d.screen_id == current_screen_id)
                .collect();
            if user_spaces.len() < 2 {
                bail!("Only one user desktop Space is available on this display");
            }
            let space_idx = user_spaces
                .iter()
                .position(|d| !window.desktop_id.is_empty() && d.id == window.desktop_id)
                .or_else(|| user_spaces.iter().position(|d| d.active))
                .unwrap_or(0);
            let target_space_idx = if preset == WindowPreset::NextDesktop {
                (space_idx + 1) % user_spaces.len()
            } else {
                (space_idx + user_spaces.len() - 1) % user_spaces.len()
            };
            Ok(PresetTarget {
                desktop_id: Some(user_spaces[target_space_idx].id.clone()),
                rect: current,
            })
        }
        _ => unreachable!(),
    }
}

pub fn capture_layout(
    name: &str,
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
) -> Result<WindowLayout> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        bail!("Layout name is required");
    }
    let active = usable_active_desktops(desktops);
    if active.is_empty() {
        bail!("No active display available to capture layout");
    }
    let mut slots = Vec::new();
    for window in windows {
        if window.fullscreen || (!window.positionable && !window.resizable) {
            continue;
        }
        let Some(bounds) = window.bounds else {
            continue;
        };
        let display_index = resolve_desktop_index(window, &active);
        slots.push(LayoutSlot {
            app_name: window.app_name.clone(),
            app_path: window.app_path.clone(),
            bundle_id: window.bundle_id.clone(),
            title_hint: window.title.clone(),
            display_index,
            relative_bounds: NormalizedRect::from_bounds(bounds, active[display_index].frame),
        });
    }
    if slots.is_empty() {
        bail!("No positionable windows available to capture");
    }
    Ok(WindowLayout {
        id: uuid::Uuid::new_v4().to_string(),
        name: trimmed.to_owned(),
        slots,
    })
}

pub fn plan_layout_apply(
    layout: &WindowLayout,
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    gaps: WindowGaps,
) -> Vec<PlannedWindowMove> {
    let active = usable_active_desktops(desktops);
    if active.is_empty() {
        return Vec::new();
    }
    let mut used = HashSet::new();
    let mut moves = Vec::new();

    for slot in &layout.slots {
        let candidate = pick_slot_window(slot, windows, &used);
        let Some(window) = candidate else {
            continue;
        };
        used.insert(window.id.clone());
        let target_desktop = &active[slot.display_index % active.len()];
        let target = apply_normalized_with_gaps(
            target_desktop.frame,
            slot.relative_bounds.clone(),
            gaps,
        );
        let previous_bounds = match window.bounds {
            Some(rect) => SavedBounds::Rect(rect),
            None => SavedBounds::Fullscreen,
        };
        moves.push(PlannedWindowMove {
            window_id: window.id.clone(),
            desktop_id: (window.desktop_id != target_desktop.id).then(|| target_desktop.id.clone()),
            previous: UndoSnapshot {
                desktop_id: window.desktop_id.clone(),
                bounds: previous_bounds,
            },
            target,
        });
    }
    moves
}

pub fn missing_layout_slots<'a>(
    layout: &'a WindowLayout,
    windows: &[WindowInfo],
) -> Vec<&'a LayoutSlot> {
    let mut used = HashSet::new();
    let mut missing = Vec::new();
    for slot in &layout.slots {
        if let Some(win) = pick_slot_window(slot, windows, &used) {
            used.insert(win.id.clone());
        } else {
            missing.push(slot);
        }
    }
    missing
}

pub fn pick_slot_window<'a>(
    slot: &LayoutSlot,
    windows: &'a [WindowInfo],
    used: &HashSet<String>,
) -> Option<&'a WindowInfo> {
    let eligible = |window: &&WindowInfo| -> bool {
        !used.contains(&window.id) && !window.fullscreen && (window.positionable || window.resizable)
    };
    if !slot.bundle_id.is_empty() && !slot.title_hint.is_empty() {
        if let Some(found) = windows.iter().find(|window| {
            eligible(window) && window.bundle_id == slot.bundle_id && window.title == slot.title_hint
        }) {
            return Some(found);
        }
    }
    if !slot.bundle_id.is_empty() {
        if let Some(found) = windows
            .iter()
            .find(|window| eligible(window) && window.bundle_id == slot.bundle_id)
        {
            return Some(found);
        }
    }
    if !slot.app_name.is_empty() {
        let needle = slot.app_name.to_lowercase();
        if let Some(found) = windows
            .iter()
            .find(|window| eligible(window) && window.app_name.to_lowercase() == needle)
        {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop(
        id: &str,
        screen_id: &str,
        active: bool,
        desktop_type: &str,
        frame: WindowRect,
    ) -> DesktopInfo {
        DesktopInfo {
            id: id.to_owned(),
            screen_id: screen_id.to_owned(),
            active,
            desktop_type: desktop_type.to_owned(),
            frame,
        }
    }

    fn test_window(id: &str, desktop_id: &str, bounds: WindowRect) -> WindowInfo {
        WindowInfo {
            id: id.to_owned(),
            active: true,
            title: "Test".into(),
            app_name: "TestApp".into(),
            app_path: "/Applications/TestApp.app".into(),
            bundle_id: "com.example.test".into(),
            desktop_id: desktop_id.to_owned(),
            fullscreen: false,
            positionable: true,
            resizable: true,
            fullscreen_settable: true,
            bounds: Some(bounds),
        }
    }

    #[test]
    fn all_39_presets_have_unique_ids_and_lookup_metadata() {
        assert_eq!(WindowPreset::ALL.len(), 39);
        let mut ids = HashSet::new();
        for &preset in WindowPreset::ALL {
            assert!(ids.insert(preset.id()), "duplicate id: {}", preset.id());
            assert_eq!(WindowPreset::from_id(preset.id()), Some(preset));
            assert!(preset.title().starts_with("Window: "));
            assert!(!preset.subtitle().is_empty());
        }
    }

    #[test]
    fn sixth_presets_tile_3x2_grid_with_gaps() {
        let frame = WindowRect {
            x: 0.0,
            y: 30.0,
            width: 1800.0,
            height: 1000.0,
        };
        let displays = vec![desktop("space:1", "disp-1", true, "user", frame)];
        let win = test_window(
            "1:1",
            "space:1",
            WindowRect {
                x: 100.0,
                y: 100.0,
                width: 600.0,
                height: 400.0,
            },
        );
        let gaps = WindowGaps {
            outer: 12,
            inner: 10,
        };

        let tl = compute_preset_target(WindowPreset::TopLeftSixth, &win, &displays, gaps).unwrap();
        let tc =
            compute_preset_target(WindowPreset::TopCenterSixth, &win, &displays, gaps).unwrap();
        let tr = compute_preset_target(WindowPreset::TopRightSixth, &win, &displays, gaps).unwrap();
        let bl =
            compute_preset_target(WindowPreset::BottomLeftSixth, &win, &displays, gaps).unwrap();
        let bc =
            compute_preset_target(WindowPreset::BottomCenterSixth, &win, &displays, gaps).unwrap();
        let br =
            compute_preset_target(WindowPreset::BottomRightSixth, &win, &displays, gaps).unwrap();

        // Outer margins respected.
        assert_eq!(tl.rect.x, 12.0);
        assert_eq!(tl.rect.y, 42.0);
        assert_eq!(tr.rect.x + tr.rect.width, 1800.0 - 12.0);
        assert_eq!(bl.rect.x, 12.0);
        assert_eq!(br.rect.x + br.rect.width, 1800.0 - 12.0);
        assert_eq!(br.rect.y + br.rect.height, 1030.0 - 12.0);

        // Inner horizontal and vertical gaps respected.
        assert_eq!(tc.rect.x - (tl.rect.x + tl.rect.width), 10.0);
        assert_eq!(tr.rect.x - (tc.rect.x + tc.rect.width), 10.0);
        assert_eq!(bc.rect.x - (bl.rect.x + bl.rect.width), 10.0);
        assert_eq!(br.rect.x - (bc.rect.x + bc.rect.width), 10.0);
        assert_eq!(bl.rect.y - (tl.rect.y + tl.rect.height), 10.0);
        assert_eq!(bc.rect.y - (tc.rect.y + tc.rect.height), 10.0);
        assert_eq!(br.rect.y - (tr.rect.y + tr.rect.height), 10.0);
    }

    #[test]
    fn axis_maximize_preserves_other_axis_and_clamps() {
        let frame = WindowRect {
            x: 0.0,
            y: 25.0,
            width: 1440.0,
            height: 875.0,
        };
        let displays = vec![desktop("space:1", "disp-1", true, "user", frame)];
        let win = test_window(
            "1:2",
            "space:1",
            WindowRect {
                x: 200.0,
                y: 150.0,
                width: 600.0,
                height: 400.0,
            },
        );
        let gaps = WindowGaps {
            outer: 10,
            inner: 8,
        };

        let max_w =
            compute_preset_target(WindowPreset::MaximizeWidth, &win, &displays, gaps).unwrap();
        assert_eq!(
            max_w.rect,
            WindowRect {
                x: 10.0,
                y: 150.0,
                width: 1420.0,
                height: 400.0,
            }
        );

        let max_h =
            compute_preset_target(WindowPreset::MaximizeHeight, &win, &displays, gaps).unwrap();
        assert_eq!(
            max_h.rect,
            WindowRect {
                x: 200.0,
                y: 35.0,
                width: 600.0,
                height: 855.0,
            }
        );
    }

    #[test]
    fn incremental_resize_presets_step_10_percent_and_clamp_bounds() {
        let frame = WindowRect {
            x: 0.0,
            y: 25.0,
            width: 1000.0,
            height: 800.0,
        };
        let displays = vec![desktop("space:1", "disp-1", true, "user", frame)];
        let gaps = WindowGaps::default();
        let mid = test_window(
            "1:3",
            "space:1",
            WindowRect {
                x: 300.0,
                y: 200.0,
                width: 400.0,
                height: 400.0,
            },
        );

        let wider = compute_preset_target(WindowPreset::MakeWider, &mid, &displays, gaps).unwrap();
        assert_eq!(
            wider.rect,
            WindowRect {
                x: 250.0,
                y: 200.0,
                width: 500.0,
                height: 400.0,
            }
        );

        let narrower =
            compute_preset_target(WindowPreset::MakeNarrower, &mid, &displays, gaps).unwrap();
        assert_eq!(
            narrower.rect,
            WindowRect {
                x: 350.0,
                y: 200.0,
                width: 300.0,
                height: 400.0,
            }
        );

        let taller =
            compute_preset_target(WindowPreset::MakeTaller, &mid, &displays, gaps).unwrap();
        assert_eq!(
            taller.rect,
            WindowRect {
                x: 300.0,
                y: 160.0,
                width: 400.0,
                height: 480.0,
            }
        );

        let shorter =
            compute_preset_target(WindowPreset::MakeShorter, &mid, &displays, gaps).unwrap();
        assert_eq!(
            shorter.rect,
            WindowRect {
                x: 300.0,
                y: 240.0,
                width: 400.0,
                height: 320.0,
            }
        );

        // Clamp minimum 200x150 and maximum visible screen frame.
        let tiny = test_window(
            "1:4",
            "space:1",
            WindowRect {
                x: 400.0,
                y: 300.0,
                width: 220.0,
                height: 170.0,
            },
        );
        assert_eq!(
            compute_preset_target(WindowPreset::MakeNarrower, &tiny, &displays, gaps)
                .unwrap()
                .rect
                .width,
            200.0
        );
        assert_eq!(
            compute_preset_target(WindowPreset::MakeShorter, &tiny, &displays, gaps)
                .unwrap()
                .rect
                .height,
            150.0
        );

        let huge = test_window(
            "1:5",
            "space:1",
            WindowRect {
                x: 20.0,
                y: 30.0,
                width: 960.0,
                height: 780.0,
            },
        );
        let clamped_w =
            compute_preset_target(WindowPreset::MakeWider, &huge, &displays, gaps).unwrap();
        assert_eq!(clamped_w.rect.x, 0.0);
        assert_eq!(clamped_w.rect.width, 1000.0);
        let clamped_h =
            compute_preset_target(WindowPreset::MakeTaller, &huge, &displays, gaps).unwrap();
        assert_eq!(clamped_h.rect.y, 25.0);
        assert_eq!(clamped_h.rect.height, 800.0);
    }

    #[test]
    fn directional_nudges_move_80px_and_clamp_to_visible_frame() {
        let frame = WindowRect {
            x: 0.0,
            y: 25.0,
            width: 1440.0,
            height: 875.0,
        };
        let displays = vec![desktop("space:1", "disp-1", true, "user", frame)];
        let gaps = WindowGaps::default();
        let mid = test_window(
            "1:6",
            "space:1",
            WindowRect {
                x: 500.0,
                y: 300.0,
                width: 400.0,
                height: 300.0,
            },
        );

        assert_eq!(
            compute_preset_target(WindowPreset::MoveLeft, &mid, &displays, gaps)
                .unwrap()
                .rect
                .x,
            420.0
        );
        assert_eq!(
            compute_preset_target(WindowPreset::MoveRight, &mid, &displays, gaps)
                .unwrap()
                .rect
                .x,
            580.0
        );
        assert_eq!(
            compute_preset_target(WindowPreset::MoveUp, &mid, &displays, gaps)
                .unwrap()
                .rect
                .y,
            220.0
        );
        assert_eq!(
            compute_preset_target(WindowPreset::MoveDown, &mid, &displays, gaps)
                .unwrap()
                .rect
                .y,
            380.0
        );

        // Edge clamping on all 4 edges (also works on non-resizable windows).
        let mut edge = test_window(
            "1:7",
            "space:1",
            WindowRect {
                x: 30.0,
                y: 40.0,
                width: 400.0,
                height: 300.0,
            },
        );
        edge.resizable = false;
        assert_eq!(
            compute_preset_target(WindowPreset::MoveLeft, &edge, &displays, gaps)
                .unwrap()
                .rect
                .x,
            0.0
        );
        assert_eq!(
            compute_preset_target(WindowPreset::MoveUp, &edge, &displays, gaps)
                .unwrap()
                .rect
                .y,
            25.0
        );

        let bottom_right = test_window(
            "1:8",
            "space:1",
            WindowRect {
                x: 1020.0,
                y: 590.0,
                width: 400.0,
                height: 300.0,
            },
        );
        assert_eq!(
            compute_preset_target(WindowPreset::MoveRight, &bottom_right, &displays, gaps)
                .unwrap()
                .rect
                .x,
            1040.0
        );
        assert_eq!(
            compute_preset_target(WindowPreset::MoveDown, &bottom_right, &displays, gaps)
                .unwrap()
                .rect
                .y,
            600.0
        );
    }

    #[test]
    fn next_and_previous_desktop_wrap_user_spaces_on_active_screen_preserving_bounds() {
        let frame_a = WindowRect {
            x: 0.0,
            y: 25.0,
            width: 1440.0,
            height: 875.0,
        };
        let frame_b = WindowRect {
            x: 1440.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        let desktops = vec![
            desktop("space:1", "disp-A", true, "user", frame_a),
            desktop("space:2", "disp-A", false, "user", frame_a),
            desktop("space:3", "disp-A", false, "fullscreen", frame_a),
            desktop("space:4", "disp-A", false, "user", frame_a),
            desktop("space:10", "disp-B", true, "user", frame_b),
            desktop("space:11", "disp-B", false, "user", frame_b),
        ];
        let bounds = WindowRect {
            x: 120.0,
            y: 140.0,
            width: 720.0,
            height: 540.0,
        };
        let win_s1 = test_window("2:1", "space:1", bounds);
        let gaps = WindowGaps {
            outer: 16,
            inner: 12,
        };

        let next_from_1 =
            compute_preset_target(WindowPreset::NextDesktop, &win_s1, &desktops, gaps).unwrap();
        assert_eq!(next_from_1.desktop_id.as_deref(), Some("space:2"));
        assert_eq!(next_from_1.rect, bounds);

        // Previous from first wraps to last user Space on disp-A (skipping disp-B & fullscreen).
        let prev_from_1 =
            compute_preset_target(WindowPreset::PreviousDesktop, &win_s1, &desktops, gaps).unwrap();
        assert_eq!(prev_from_1.desktop_id.as_deref(), Some("space:4"));
        assert_eq!(prev_from_1.rect, bounds);

        // Next from space:2 skips fullscreen space:3 and lands on space:4.
        let win_s2 = test_window("2:1", "space:2", bounds);
        let next_from_2 =
            compute_preset_target(WindowPreset::NextDesktop, &win_s2, &desktops, gaps).unwrap();
        assert_eq!(next_from_2.desktop_id.as_deref(), Some("space:4"));

        // Next from space:4 wraps back to space:1.
        let win_s4 = test_window("2:1", "space:4", bounds);
        let next_from_4 =
            compute_preset_target(WindowPreset::NextDesktop, &win_s4, &desktops, gaps).unwrap();
        assert_eq!(next_from_4.desktop_id.as_deref(), Some("space:1"));

        // Single user space on active screen returns an informative error.
        let single_space = vec![
            desktop("space:1", "disp-A", true, "user", frame_a),
            desktop("space:3", "disp-A", false, "fullscreen", frame_a),
            desktop("space:10", "disp-B", true, "user", frame_b),
        ];
        assert!(
            compute_preset_target(WindowPreset::NextDesktop, &win_s1, &single_space, gaps).is_err()
        );
    }

    #[test]
    fn window_cycle_state_cycles_halves_and_center_and_resets_after_timeout() {
        let mut cycle = WindowCycleState::default();
        let t0 = Instant::now();

        // LeftHalf cycle: LeftHalf -> FirstTwoThirds -> FirstThird -> LeftHalf
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::LeftHalf, t0),
            WindowPreset::LeftHalf
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::LeftHalf, t0 + Duration::from_millis(500)),
            WindowPreset::FirstTwoThirds
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::LeftHalf, t0 + Duration::from_secs(1)),
            WindowPreset::FirstThird
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::LeftHalf, t0 + Duration::from_millis(1500)),
            WindowPreset::LeftHalf
        );

        // RightHalf cycle: RightHalf -> LastTwoThirds -> LastThird -> RightHalf
        let t1 = t0 + Duration::from_secs(2);
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::RightHalf, t1),
            WindowPreset::RightHalf
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::RightHalf, t1 + Duration::from_millis(300)),
            WindowPreset::LastTwoThirds
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::RightHalf, t1 + Duration::from_millis(600)),
            WindowPreset::LastThird
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::RightHalf, t1 + Duration::from_millis(900)),
            WindowPreset::RightHalf
        );

        // Center cycle: Center -> ReasonableSize -> AlmostMaximize -> Center
        let t2 = t1 + Duration::from_secs(1);
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::Center, t2),
            WindowPreset::Center
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::Center, t2 + Duration::from_millis(400)),
            WindowPreset::ReasonableSize
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::Center, t2 + Duration::from_millis(800)),
            WindowPreset::AlmostMaximize
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::Center, t2 + Duration::from_millis(1200)),
            WindowPreset::Center
        );

        // Timeout (>= 3s) resets cycle back to step 0.
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::Center, t2 + Duration::from_millis(1600)),
            WindowPreset::ReasonableSize
        );
        assert_eq!(
            cycle.resolve_at(
                "10:1",
                WindowPreset::Center,
                t2 + Duration::from_millis(1600) + WINDOW_CYCLE_TIMEOUT
            ),
            WindowPreset::Center
        );

        // Switching windows resets cycle.
        assert_eq!(
            cycle.resolve_at(
                "10:2",
                WindowPreset::Center,
                t2 + Duration::from_millis(1700) + WINDOW_CYCLE_TIMEOUT
            ),
            WindowPreset::Center
        );

        // Non-cycling presets pass through unchanged and reset any pending cycle.
        let t3 = t2 + Duration::from_secs(10);
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::LeftHalf, t3),
            WindowPreset::LeftHalf
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::Maximize, t3 + Duration::from_millis(200)),
            WindowPreset::Maximize
        );
        assert_eq!(
            cycle.resolve_at("10:1", WindowPreset::LeftHalf, t3 + Duration::from_millis(400)),
            WindowPreset::LeftHalf
        );
    }
}
