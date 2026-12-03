use crate::{default_db_path, focus::write_json_atomic};
use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

pub const MAX_GAP_PX: u32 = 64;
pub const MAX_UNDO_PER_WINDOW: usize = 10;
pub const MAX_UNDO_WINDOWS: usize = 64;
pub const MAX_LAYOUTS: usize = 50;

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
    Maximize,
    AlmostMaximize,
    Center,
    ReasonableSize,
    MakeLarger,
    MakeSmaller,
    NextDisplay,
    PreviousDisplay,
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
        Self::Maximize,
        Self::AlmostMaximize,
        Self::Center,
        Self::ReasonableSize,
        Self::MakeLarger,
        Self::MakeSmaller,
        Self::NextDisplay,
        Self::PreviousDisplay,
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
            Self::Maximize => (
                "xcast:win-maximize",
                "Window: Maximize",
                "Expand active window to fill the visible screen",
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
            Self::Maximize => (0.0, 0.0, 1.0, 1.0),
            _ => return None,
        })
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
