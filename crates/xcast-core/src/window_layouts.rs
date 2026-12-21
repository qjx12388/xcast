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
pub const MAX_UNDO_BATCHES: usize = 10;
pub const MAX_LAYOUTS: usize = 50;
pub const MAX_CUSTOM_GRID_DIM: u8 = 6;
pub const WINDOW_CYCLE_TIMEOUT: Duration = Duration::from_secs(3);
const MIN_INCREMENTAL_WIDTH: f64 = 200.0;
const MIN_INCREMENTAL_HEIGHT: f64 = 150.0;
const NUDGE_STEP_PX: f64 = 80.0;
const TILE_SORT_Y_BUCKET_PX: f64 = 48.0;
const CASCADE_STEP_PX: f64 = 36.0;
const CASCADE_WINDOW_RATIO: f64 = 0.72;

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

#[derive(Debug, Clone, PartialEq)]
pub struct UndoBatch {
    pub label: String,
    pub entries: Vec<(String, UndoSnapshot)>,
}

#[derive(Debug, Default)]
pub struct WindowUndoHistory {
    stacks: HashMap<String, Vec<UndoSnapshot>>,
    order: Vec<String>,
    last_window_id: Option<String>,
    batches: Vec<UndoBatch>,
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

    pub fn record_batch(
        &mut self,
        label: impl Into<String>,
        entries: Vec<(String, UndoSnapshot)>,
    ) {
        if entries.is_empty() {
            return;
        }
        let mut seen = HashSet::with_capacity(entries.len());
        let mut deduped = Vec::with_capacity(entries.len());
        for (window_id, snapshot) in entries {
            if seen.insert(window_id.clone()) {
                deduped.push((window_id, snapshot));
            }
        }
        // Record in reverse order so the primary (first/active) window stays most-recent
        // for single-window fallback restore while every tiled window is individually restorable.
        for (window_id, snapshot) in deduped.iter().rev() {
            self.record(window_id, snapshot.clone());
        }
        self.batches.push(UndoBatch {
            label: label.into(),
            entries: deduped,
        });
        if self.batches.len() > MAX_UNDO_BATCHES {
            let overflow = self.batches.len() - MAX_UNDO_BATCHES;
            self.batches.drain(0..overflow);
        }
    }

    pub fn pop_batch(&mut self) -> Option<UndoBatch> {
        let batch = self.batches.pop()?;
        for (window_id, snapshot) in &batch.entries {
            if self
                .stacks
                .get(window_id)
                .and_then(|stack| stack.last())
                == Some(snapshot)
            {
                if let Some(stack) = self.stacks.get_mut(window_id) {
                    stack.pop();
                    if stack.is_empty() {
                        self.stacks.remove(window_id);
                        self.order.retain(|existing| existing != window_id);
                    }
                }
            }
        }
        self.last_window_id = self
            .last_window_id
            .take()
            .filter(|id| self.stacks.contains_key(id))
            .or_else(|| self.order.last().cloned());
        Some(batch)
    }

    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }

    pub fn peek_batch(&self) -> Option<&UndoBatch> {
        self.batches.last()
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

// ============================================================================
// Pixel-Exact Grid Geometry, Individual Grid Slot Catalog & Same-App Tiling
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GridCellSpec {
    pub cols: u8,
    pub rows: u8,
    pub col: u8,
    pub row: u8,
    pub col_span: u8,
    pub row_span: u8,
}

impl GridCellSpec {
    pub fn new(cols: u8, rows: u8, col: u8, row: u8) -> Result<Self> {
        Self::with_span(cols, rows, col, row, 1, 1)
    }

    pub fn with_span(
        cols: u8,
        rows: u8,
        col: u8,
        row: u8,
        col_span: u8,
        row_span: u8,
    ) -> Result<Self> {
        let spec = Self {
            cols,
            rows,
            col,
            row,
            col_span,
            row_span,
        };
        spec.validate()
    }

    pub fn validate(self) -> Result<Self> {
        validate_grid_cell(
            self.cols,
            self.rows,
            self.col,
            self.row,
            self.col_span,
            self.row_span,
        )?;
        Ok(self)
    }

    pub fn slot_index(self) -> usize {
        usize::from(self.row) * usize::from(self.cols) + usize::from(self.col)
    }

    pub fn slot_number(self) -> usize {
        self.slot_index() + 1
    }
}

fn validate_grid_cell(
    cols: u8,
    rows: u8,
    col: u8,
    row: u8,
    col_span: u8,
    row_span: u8,
) -> Result<()> {
    if cols == 0 || rows == 0 {
        bail!("Grid dimensions must be at least 1x1 (got {cols}x{rows})");
    }
    if col_span == 0 || row_span == 0 {
        bail!("Grid cell span must be at least 1x1 (got {col_span}x{row_span})");
    }
    if u16::from(col) + u16::from(col_span) > u16::from(cols) {
        bail!(
            "Grid column range {}..{} exceeds {cols} columns",
            col,
            u16::from(col) + u16::from(col_span)
        );
    }
    if u16::from(row) + u16::from(row_span) > u16::from(rows) {
        bail!(
            "Grid row range {}..{} exceeds {rows} rows",
            row,
            u16::from(row) + u16::from(row_span)
        );
    }
    Ok(())
}

fn validate_frame(frame: WindowRect) -> Result<()> {
    if ![frame.x, frame.y, frame.width, frame.height]
        .into_iter()
        .all(f64::is_finite)
    {
        bail!("Display frame contains non-finite coordinates");
    }
    if frame.width <= 0.0 || frame.height <= 0.0 {
        bail!(
            "Display frame dimensions must be positive (got {}x{})",
            frame.width,
            frame.height
        );
    }
    Ok(())
}

/// Partition a 1D display span `[frame_start, frame_start + frame_len]` into `count`
/// integer-aligned cells with perimeter `outer` and inter-cell `inner` gaps.
///
/// Adjacent spans `[c0..c1]` and `[c1..c2]` are guaranteed to be separated by the exact
/// clamped `inner` gap (0 when `inner == 0`) with zero 1px rounding seams or overlaps,
/// and every returned segment has length `>= 1.0`.
fn partition_axis_span(
    frame_start: f64,
    frame_len: f64,
    gaps: WindowGaps,
    count: usize,
    index: usize,
    span: usize,
) -> (f64, f64) {
    let start = frame_start.round();
    let end = (frame_start + frame_len).round().max(start + 1.0);
    let total_len = end - start;
    let count_f = count as f64;

    if total_len < count_f {
        let seg_start = start
            + (total_len * (index as f64) / count_f)
                .floor()
                .min((total_len - 1.0).max(0.0));
        let seg_end = (start + (total_len * ((index + span) as f64) / count_f).ceil())
            .max(seg_start + 1.0);
        return (seg_start, (seg_end - seg_start).max(1.0));
    }

    let req_outer = f64::from(gaps.outer.min(MAX_GAP_PX));
    let req_inner = f64::from(gaps.inner.min(MAX_GAP_PX));
    let inner_count = count.saturating_sub(1) as f64;
    let budget = (total_len - count_f).max(0.0);
    let requested_total_gaps = 2.0 * req_outer + inner_count * req_inner;

    let (outer, inner) = if requested_total_gaps <= budget || requested_total_gaps <= 0.0 {
        (req_outer, req_inner)
    } else {
        let scale = budget / requested_total_gaps;
        ((req_outer * scale).floor(), (req_inner * scale).floor())
    };

    let usable = (total_len - 2.0 * outer - inner_count * inner).max(count_f);
    let usable_int = usable.round() as u128;
    let count_int = count as u128;

    let edge = |k: usize| -> f64 {
        let k_int = k as u128;
        ((2 * usable_int * k_int + count_int) / (2 * count_int)) as f64
    };

    let area_start = start + outer;
    let c0 = index;
    let c1 = index + span;
    let p0 = area_start + edge(c0) + (c0 as f64) * inner;
    let p1 = area_start + edge(c1) + ((c1 - 1) as f64) * inner;
    (p0, (p1 - p0).max(1.0))
}

#[allow(clippy::too_many_arguments)]
pub fn compute_grid_cell_rect(
    frame: WindowRect,
    gaps: WindowGaps,
    cols: u8,
    rows: u8,
    col: u8,
    row: u8,
    col_span: u8,
    row_span: u8,
) -> Result<WindowRect> {
    validate_frame(frame)?;
    validate_grid_cell(cols, rows, col, row, col_span, row_span)?;
    let (x, width) = partition_axis_span(
        frame.x,
        frame.width,
        gaps,
        usize::from(cols),
        usize::from(col),
        usize::from(col_span),
    );
    let (y, height) = partition_axis_span(
        frame.y,
        frame.height,
        gaps,
        usize::from(rows),
        usize::from(row),
        usize::from(row_span),
    );
    Ok(WindowRect {
        x,
        y,
        width,
        height,
    })
}

pub fn compute_grid_cell_spec_rect(
    frame: WindowRect,
    gaps: WindowGaps,
    cell: GridCellSpec,
) -> Result<WindowRect> {
    compute_grid_cell_rect(
        frame,
        gaps,
        cell.cols,
        cell.rows,
        cell.col,
        cell.row,
        cell.col_span,
        cell.row_span,
    )
}

fn has_any_active_user_desktop(desktops: &[DesktopInfo]) -> bool {
    desktops.iter().any(|desktop| {
        desktop.active
            && desktop.desktop_type != "fullscreen"
            && desktop.frame.width > 0.0
            && desktop.frame.height > 0.0
    })
}

fn window_is_on_inactive_space(
    window: &WindowInfo,
    desktops: &[DesktopInfo],
    active_desktops: &[DesktopInfo],
) -> bool {
    if window.desktop_id.is_empty() || !has_any_active_user_desktop(desktops) {
        return false;
    }
    if let Some(found) = desktops.iter().find(|d| d.id == window.desktop_id) {
        return !found.active || found.desktop_type == "fullscreen";
    }
    if window.desktop_id.starts_with("space:")
        && desktops.iter().any(|d| d.id.starts_with("space:"))
    {
        return !active_desktops.iter().any(|d| d.id == window.desktop_id);
    }
    false
}

pub fn compute_grid_cell_target(
    window: &WindowInfo,
    desktops: &[DesktopInfo],
    gaps: WindowGaps,
    cell: GridCellSpec,
    target_desktop_id: Option<&str>,
) -> Result<PresetTarget> {
    cell.validate()?;
    if window.fullscreen {
        bail!("Exit fullscreen before positioning this window");
    }
    if !window.positionable {
        bail!("Window cannot be moved via Accessibility");
    }
    if !window.resizable {
        bail!("Window cannot be resized");
    }
    let active = usable_active_desktops(desktops);
    if active.is_empty() {
        bail!("No active desktop display available");
    }

    let window_desktop = desktops
        .iter()
        .find(|d| !window.desktop_id.is_empty() && d.id == window.desktop_id);
    let cur_idx = resolve_desktop_index(window, &active);
    let cur_active = &active[cur_idx];
    let has_active = has_any_active_user_desktop(desktops);

    let (target_desktop, emit_desktop_id) =
        if let Some(tid) = target_desktop_id.map(str::trim).filter(|s| !s.is_empty()) {
            let target = desktops
                .iter()
                .find(|d| d.id == tid)
                .with_context(|| format!("Target desktop `{tid}` is unavailable"))?;
            if target.desktop_type == "fullscreen"
                || target.frame.width <= 0.0
                || target.frame.height <= 0.0
            {
                bail!("Target desktop `{tid}` is not a usable display");
            }
            let desktop_differs = if !window.desktop_id.is_empty() {
                window.desktop_id != target.id
            } else {
                cur_active.id != target.id
            };
            if desktop_differs {
                if has_active && !target.active {
                    bail!(
                        "Cannot move window to inactive desktop Space `{}`",
                        target.id
                    );
                }
                if window_is_on_inactive_space(window, desktops, &active) {
                    bail!(
                        "Cannot move window from inactive desktop Space `{}`",
                        window.desktop_id
                    );
                }
                let win_screen = window_desktop
                    .map(|d| d.screen_id.as_str())
                    .unwrap_or(cur_active.screen_id.as_str());
                if !win_screen.is_empty()
                    && !target.screen_id.is_empty()
                    && win_screen == target.screen_id
                {
                    bail!(
                        "Cannot move window across Spaces on the same display (`{}` -> `{}`)",
                        window.desktop_id,
                        target.id
                    );
                }
            }
            (target, desktop_differs.then(|| target.id.clone()))
        } else {
            let resolved = if let Some(wd) = window_desktop {
                if has_active && !wd.active {
                    if let Some(same_screen_active) = active
                        .iter()
                        .find(|d| !wd.screen_id.is_empty() && d.screen_id == wd.screen_id)
                    {
                        same_screen_active
                    } else {
                        cur_active
                    }
                } else {
                    cur_active
                }
            } else {
                cur_active
            };
            (resolved, None)
        };

    let rect = compute_grid_cell_spec_rect(target_desktop.frame, gaps, cell)?;
    Ok(PresetTarget {
        desktop_id: emit_desktop_id,
        rect,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppTileLayout {
    AutoGrid,
    HalvesHorizontal,
    HalvesVertical,
    Quarters,
    ThirdsHorizontal,
    ThirdsVertical,
    FourthsHorizontal,
    FifthsHorizontal,
    Sixths,
    SixthsVertical,
    Eighths,
    EighthsVertical,
    Ninths,
    Tenths,
    TenthsVertical,
    Twelfths,
    TwelfthsVertical,
    MasterStackHalf,
    MasterStackTwoThirds,
    Cascade,
    CustomGrid { cols: u8, rows: u8 },
}

pub fn auto_grid_dimensions(window_count: usize) -> (u8, u8) {
    match window_count {
        0 | 1 => (1, 1),
        2 => (2, 1),
        3 => (3, 1),
        4 => (2, 2),
        5..=6 => (3, 2),
        7..=8 => (4, 2),
        9 => (3, 3),
        10 => (5, 2),
        11..=12 => (4, 3),
        n => {
            let cols = (n as f64).sqrt().ceil() as usize;
            let rows = n.div_ceil(cols.max(1));
            (
                cols.min(usize::from(u8::MAX)) as u8,
                rows.min(usize::from(u8::MAX)) as u8,
            )
        }
    }
}

impl AppTileLayout {
    pub const BUILTIN_ALL: &'static [Self] = &[
        Self::AutoGrid,
        Self::HalvesHorizontal,
        Self::HalvesVertical,
        Self::Quarters,
        Self::ThirdsHorizontal,
        Self::ThirdsVertical,
        Self::FourthsHorizontal,
        Self::FifthsHorizontal,
        Self::Sixths,
        Self::SixthsVertical,
        Self::Eighths,
        Self::EighthsVertical,
        Self::Ninths,
        Self::Tenths,
        Self::TenthsVertical,
        Self::Twelfths,
        Self::TwelfthsVertical,
        Self::MasterStackHalf,
        Self::MasterStackTwoThirds,
        Self::Cascade,
    ];

    pub fn custom_grid(cols: u8, rows: u8) -> Result<Self> {
        if !(1..=MAX_CUSTOM_GRID_DIM).contains(&cols) || !(1..=MAX_CUSTOM_GRID_DIM).contains(&rows)
        {
            bail!(
                "Custom grid dimensions must be between 1x1 and {MAX_CUSTOM_GRID_DIM}x{MAX_CUSTOM_GRID_DIM} (got {cols}x{rows})"
            );
        }
        Ok(Self::CustomGrid { cols, rows })
    }

    pub fn from_grid_dims(cols: u8, rows: u8) -> Option<Self> {
        if !(1..=MAX_CUSTOM_GRID_DIM).contains(&cols) || !(1..=MAX_CUSTOM_GRID_DIM).contains(&rows)
        {
            return None;
        }
        Some(match (cols, rows) {
            (2, 1) => Self::HalvesHorizontal,
            (1, 2) => Self::HalvesVertical,
            (2, 2) => Self::Quarters,
            (3, 1) => Self::ThirdsHorizontal,
            (1, 3) => Self::ThirdsVertical,
            (4, 1) => Self::FourthsHorizontal,
            (5, 1) => Self::FifthsHorizontal,
            (3, 2) => Self::Sixths,
            (2, 3) => Self::SixthsVertical,
            (4, 2) => Self::Eighths,
            (2, 4) => Self::EighthsVertical,
            (3, 3) => Self::Ninths,
            (5, 2) => Self::Tenths,
            (2, 5) => Self::TenthsVertical,
            (4, 3) => Self::Twelfths,
            (3, 4) => Self::TwelfthsVertical,
            _ => Self::CustomGrid { cols, rows },
        })
    }

    pub fn grid_dimensions(self) -> Option<(u8, u8)> {
        match self {
            Self::HalvesHorizontal => Some((2, 1)),
            Self::HalvesVertical => Some((1, 2)),
            Self::Quarters => Some((2, 2)),
            Self::ThirdsHorizontal => Some((3, 1)),
            Self::ThirdsVertical => Some((1, 3)),
            Self::FourthsHorizontal => Some((4, 1)),
            Self::FifthsHorizontal => Some((5, 1)),
            Self::Sixths => Some((3, 2)),
            Self::SixthsVertical => Some((2, 3)),
            Self::Eighths => Some((4, 2)),
            Self::EighthsVertical => Some((2, 4)),
            Self::Ninths => Some((3, 3)),
            Self::Tenths => Some((5, 2)),
            Self::TenthsVertical => Some((2, 5)),
            Self::Twelfths => Some((4, 3)),
            Self::TwelfthsVertical => Some((3, 4)),
            Self::CustomGrid { cols, rows }
                if (1..=MAX_CUSTOM_GRID_DIM).contains(&cols)
                    && (1..=MAX_CUSTOM_GRID_DIM).contains(&rows) =>
            {
                Some((cols, rows))
            }
            Self::AutoGrid
            | Self::MasterStackHalf
            | Self::MasterStackTwoThirds
            | Self::Cascade
            | Self::CustomGrid { .. } => None,
        }
    }

    pub fn id(self) -> String {
        match self {
            Self::AutoGrid => "auto".to_owned(),
            Self::HalvesHorizontal => "halves-horizontal".to_owned(),
            Self::HalvesVertical => "halves-vertical".to_owned(),
            Self::Quarters => "quarters".to_owned(),
            Self::ThirdsHorizontal => "thirds-horizontal".to_owned(),
            Self::ThirdsVertical => "thirds-vertical".to_owned(),
            Self::FourthsHorizontal => "fourths-horizontal".to_owned(),
            Self::FifthsHorizontal => "fifths-horizontal".to_owned(),
            Self::Sixths => "sixths".to_owned(),
            Self::SixthsVertical => "sixths-vertical".to_owned(),
            Self::Eighths => "eighths".to_owned(),
            Self::EighthsVertical => "eighths-vertical".to_owned(),
            Self::Ninths => "ninths".to_owned(),
            Self::Tenths => "tenths".to_owned(),
            Self::TenthsVertical => "tenths-vertical".to_owned(),
            Self::Twelfths => "twelfths".to_owned(),
            Self::TwelfthsVertical => "twelfths-vertical".to_owned(),
            Self::MasterStackHalf => "master-stack-half".to_owned(),
            Self::MasterStackTwoThirds => "master-stack-two-thirds".to_owned(),
            Self::Cascade => "cascade".to_owned(),
            Self::CustomGrid { cols, rows } => format!("custom-{cols}x{rows}"),
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::AutoGrid => "Auto Grid".to_owned(),
            Self::HalvesHorizontal => "Halves (Left / Right)".to_owned(),
            Self::HalvesVertical => "Halves (Top / Bottom)".to_owned(),
            Self::Quarters => "Quarters (2×2)".to_owned(),
            Self::ThirdsHorizontal => "Thirds (3 Columns)".to_owned(),
            Self::ThirdsVertical => "Thirds (3 Rows)".to_owned(),
            Self::FourthsHorizontal => "Fourths (4 Columns)".to_owned(),
            Self::FifthsHorizontal => "Fifths (5 Columns)".to_owned(),
            Self::Sixths => "Sixths (3×2)".to_owned(),
            Self::SixthsVertical => "Sixths Vertical (2×3)".to_owned(),
            Self::Eighths => "Eighths (4×2)".to_owned(),
            Self::EighthsVertical => "Eighths Vertical (2×4)".to_owned(),
            Self::Ninths => "Ninths (3×3)".to_owned(),
            Self::Tenths => "Tenths (5×2)".to_owned(),
            Self::TenthsVertical => "Tenths Vertical (2×5)".to_owned(),
            Self::Twelfths => "Twelfths (4×3)".to_owned(),
            Self::TwelfthsVertical => "Twelfths Vertical (3×4)".to_owned(),
            Self::MasterStackHalf => "Master + Stack (1/2)".to_owned(),
            Self::MasterStackTwoThirds => "Master + Stack (2/3)".to_owned(),
            Self::Cascade => "Cascade".to_owned(),
            Self::CustomGrid { cols, rows } => format!("Custom Grid ({cols}×{rows})"),
        }
    }

    pub fn subtitle(self) -> String {
        match self {
            Self::AutoGrid => "Automatically pick the best grid for the open window count".to_owned(),
            Self::HalvesHorizontal => "2 side-by-side columns (2×1)".to_owned(),
            Self::HalvesVertical => "2 stacked rows (1×2)".to_owned(),
            Self::Quarters => "4 equal quadrants (2×2)".to_owned(),
            Self::ThirdsHorizontal => "3 side-by-side columns (3×1)".to_owned(),
            Self::ThirdsVertical => "3 stacked rows (1×3)".to_owned(),
            Self::FourthsHorizontal => "4 side-by-side columns (4×1)".to_owned(),
            Self::FifthsHorizontal => "5 side-by-side columns (5×1)".to_owned(),
            Self::Sixths => "6 tiles in 3 columns × 2 rows".to_owned(),
            Self::SixthsVertical => "6 tiles in 2 columns × 3 rows".to_owned(),
            Self::Eighths => "8 tiles in 4 columns × 2 rows".to_owned(),
            Self::EighthsVertical => "8 tiles in 2 columns × 4 rows".to_owned(),
            Self::Ninths => "9 tiles in 3 columns × 3 rows".to_owned(),
            Self::Tenths => "10 tiles in 5 columns × 2 rows".to_owned(),
            Self::TenthsVertical => "10 tiles in 2 columns × 5 rows".to_owned(),
            Self::Twelfths => "12 tiles in 4 columns × 3 rows".to_owned(),
            Self::TwelfthsVertical => "12 tiles in 3 columns × 4 rows".to_owned(),
            Self::MasterStackHalf => "Active window on left half, remaining windows stacked on right".to_owned(),
            Self::MasterStackTwoThirds => "Active window on left two-thirds, remaining windows stacked on right".to_owned(),
            Self::Cascade => "Stepped diagonal cascade bounded inside the display".to_owned(),
            Self::CustomGrid { cols, rows } => {
                format!("{} tiles in {cols} columns × {rows} rows", usize::from(cols) * usize::from(rows))
            }
        }
    }

    pub fn slot_count(self, window_count: usize) -> usize {
        match self {
            Self::AutoGrid => {
                if window_count == 0 {
                    0
                } else {
                    let (cols, rows) = auto_grid_dimensions(window_count);
                    usize::from(cols) * usize::from(rows)
                }
            }
            Self::MasterStackHalf | Self::MasterStackTwoThirds | Self::Cascade => window_count,
            _ => self
                .grid_dimensions()
                .map_or(0, |(cols, rows)| usize::from(cols) * usize::from(rows)),
        }
    }

    pub fn keywords(self) -> Vec<String> {
        let base: &[&str] = match self {
            Self::AutoGrid => &["auto", "automatic", "grid", "smart", "tile"],
            Self::HalvesHorizontal => &["halves", "half", "2x1", "left/right", "side by side"],
            Self::HalvesVertical => &["halves", "half", "1x2", "top/bottom", "vertical", "stacked"],
            Self::Quarters => &["quarters", "quarter", "2x2", "quad", "quadrants", "4"],
            Self::ThirdsHorizontal => &["thirds", "third", "3x1", "3 columns"],
            Self::ThirdsVertical => &["thirds", "third", "1x3", "3 rows", "vertical"],
            Self::FourthsHorizontal => &["fourths", "fourth", "4x1", "4 columns"],
            Self::FifthsHorizontal => &["fifths", "fifth", "5x1", "5 columns"],
            Self::Sixths => &["sixths", "sixth", "3x2", "6"],
            Self::SixthsVertical => &["sixths", "sixth", "2x3", "vertical", "6"],
            Self::Eighths => &["eighths", "eighth", "4x2", "8"],
            Self::EighthsVertical => &["eighths", "eighth", "2x4", "vertical", "8"],
            Self::Ninths => &["ninths", "ninth", "3x3", "9"],
            Self::Tenths => &["tenths", "tenth", "5x2", "10"],
            Self::TenthsVertical => &["tenths", "tenth", "2x5", "vertical", "10"],
            Self::Twelfths => &["twelfths", "twelfth", "4x3", "12"],
            Self::TwelfthsVertical => &["twelfths", "twelfth", "3x4", "vertical", "12"],
            Self::MasterStackHalf => &["master", "stack", "master stack", "1/2", "half"],
            Self::MasterStackTwoThirds => &["master", "stack", "2/3", "two thirds", "master 2/3"],
            Self::Cascade => &["cascade", "stepped", "diagonal", "staircase"],
            Self::CustomGrid { cols, rows } => {
                return vec![
                    "custom".to_owned(),
                    "grid".to_owned(),
                    format!("{cols}x{rows}"),
                    format!("{cols}×{rows}"),
                    format!("custom-{cols}x{rows}"),
                ];
            }
        };
        base.iter().map(|item| (*item).to_owned()).collect()
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let normalized = normalize_query_text(raw);
        if normalized.is_empty() {
            return None;
        }
        if let Some(rest) = normalized
            .strip_prefix("custom-")
            .or_else(|| normalized.strip_prefix("custom "))
        {
            let (cols, rows) = parse_cxr_dims(rest.trim())?;
            return Self::custom_grid(cols, rows).ok();
        }
        if let Some((cols, rows)) = parse_cxr_dims(&normalized) {
            return Self::from_grid_dims(cols, rows);
        }
        match normalized.as_str() {
            "auto" | "auto-grid" | "auto grid" | "automatic" | "grid" => Some(Self::AutoGrid),
            "halves" | "half" | "halves-horizontal" | "halves horizontal" | "left/right"
            | "left right" | "side by side" | "side-by-side" => Some(Self::HalvesHorizontal),
            "halves-vertical" | "halves vertical" | "top/bottom" | "top bottom" | "stacked" => {
                Some(Self::HalvesVertical)
            }
            "quarters" | "quarter" | "quad" | "quadrants" => Some(Self::Quarters),
            "thirds" | "third" | "thirds-horizontal" | "thirds horizontal" | "3 columns" => {
                Some(Self::ThirdsHorizontal)
            }
            "thirds-vertical" | "thirds vertical" | "3 rows" => Some(Self::ThirdsVertical),
            "fourths" | "fourth" | "fourths-horizontal" | "fourths horizontal" | "4 columns" => {
                Some(Self::FourthsHorizontal)
            }
            "fifths" | "fifth" | "fifths-horizontal" | "fifths horizontal" | "5 columns" => {
                Some(Self::FifthsHorizontal)
            }
            "sixths" | "sixth" | "sixths-horizontal" | "sixths horizontal" => Some(Self::Sixths),
            "sixths-vertical" | "sixths vertical" => Some(Self::SixthsVertical),
            "eighths" | "eighth" | "eighths-horizontal" | "eighths horizontal" => {
                Some(Self::Eighths)
            }
            "eighths-vertical" | "eighths vertical" => Some(Self::EighthsVertical),
            "ninths" | "ninth" => Some(Self::Ninths),
            "tenths" | "tenth" | "tenths-horizontal" | "tenths horizontal" => Some(Self::Tenths),
            "tenths-vertical" | "tenths vertical" => Some(Self::TenthsVertical),
            "twelfths" | "twelfth" | "twelfths-horizontal" | "twelfths horizontal" => {
                Some(Self::Twelfths)
            }
            "twelfths-vertical" | "twelfths vertical" => Some(Self::TwelfthsVertical),
            "master" | "master-stack" | "master stack" | "master-stack-half"
            | "master stack half" | "master 1/2" | "master half" | "main stack" | "main+stack" => {
                Some(Self::MasterStackHalf)
            }
            "master 2/3"
            | "master-2/3"
            | "master two thirds"
            | "master two-thirds"
            | "master-two-thirds"
            | "master-stack-two-thirds"
            | "master stack two thirds"
            | "master stack two-thirds"
            | "2/3 master" => Some(Self::MasterStackTwoThirds),
            "cascade" | "stepped" | "diagonal" | "staircase" => Some(Self::Cascade),
            _ => None,
        }
    }
}

fn normalize_query_text(raw: &str) -> String {
    let lowered = raw.trim().to_lowercase().replace('×', "x");
    lowered
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_cxr_dims(token: &str) -> Option<(u8, u8)> {
    let trimmed = token.trim();
    let (left, right) = trimmed
        .split_once('x')
        .or_else(|| trimmed.split_once(" by "))?;
    let cols: u8 = left.trim().parse().ok()?;
    let rows: u8 = right.trim().parse().ok()?;
    if (1..=MAX_CUSTOM_GRID_DIM).contains(&cols) && (1..=MAX_CUSTOM_GRID_DIM).contains(&rows) {
        Some((cols, rows))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridPositionSlot {
    pub id: String,
    pub layout: AppTileLayout,
    pub cell: GridCellSpec,
    pub index: usize,
    pub label: String,
    pub short_label: String,
    pub keywords: Vec<String>,
}

fn row_position_word(row: u8, rows: u8) -> String {
    match (row, rows) {
        (0, 2) => "Top Row".to_owned(),
        (1, 2) => "Bottom Row".to_owned(),
        (0, 3) => "Top Row".to_owned(),
        (1, 3) => "Middle Row".to_owned(),
        (2, 3) => "Bottom Row".to_owned(),
        _ => format!("Row {}/{rows}", row + 1),
    }
}

fn grid_cell_label_and_short(
    layout: AppTileLayout,
    cols: u8,
    rows: u8,
    col: u8,
    row: u8,
) -> (String, String) {
    let slot_num = usize::from(row) * usize::from(cols) + usize::from(col) + 1;
    match layout {
        AppTileLayout::HalvesHorizontal => match col {
            0 => ("Left Half".to_owned(), "Left".to_owned()),
            _ => ("Right Half".to_owned(), "Right".to_owned()),
        },
        AppTileLayout::HalvesVertical => match row {
            0 => ("Top Half".to_owned(), "Top".to_owned()),
            _ => ("Bottom Half".to_owned(), "Bottom".to_owned()),
        },
        AppTileLayout::Quarters => match (row, col) {
            (0, 0) => ("Top-Left Quarter".to_owned(), "TL".to_owned()),
            (0, 1) => ("Top-Right Quarter".to_owned(), "TR".to_owned()),
            (1, 0) => ("Bottom-Left Quarter".to_owned(), "BL".to_owned()),
            _ => ("Bottom-Right Quarter".to_owned(), "BR".to_owned()),
        },
        AppTileLayout::ThirdsHorizontal => match col {
            0 => ("Left Third".to_owned(), "Left".to_owned()),
            1 => ("Center Third".to_owned(), "Center".to_owned()),
            _ => ("Right Third".to_owned(), "Right".to_owned()),
        },
        AppTileLayout::ThirdsVertical => match row {
            0 => ("Top Third".to_owned(), "Top".to_owned()),
            1 => ("Middle Third".to_owned(), "Middle".to_owned()),
            _ => ("Bottom Third".to_owned(), "Bottom".to_owned()),
        },
        AppTileLayout::FourthsHorizontal => (
            format!("Col {}/4 (Fourth #{slot_num})", col + 1),
            format!("C{}", col + 1),
        ),
        AppTileLayout::FifthsHorizontal => (
            format!("Col {}/5 (Fifth #{slot_num})", col + 1),
            format!("C{}", col + 1),
        ),
        AppTileLayout::Sixths => match (row, col) {
            (0, 0) => ("Top-Left Sixth".to_owned(), "TL".to_owned()),
            (0, 1) => ("Top-Center Sixth".to_owned(), "TC".to_owned()),
            (0, 2) => ("Top-Right Sixth".to_owned(), "TR".to_owned()),
            (1, 0) => ("Bottom-Left Sixth".to_owned(), "BL".to_owned()),
            (1, 1) => ("Bottom-Center Sixth".to_owned(), "BC".to_owned()),
            _ => ("Bottom-Right Sixth".to_owned(), "BR".to_owned()),
        },
        AppTileLayout::SixthsVertical => {
            let side = if col == 0 { "Left" } else { "Right" };
            (
                format!(
                    "{} · {side} (Sixth #{slot_num})",
                    row_position_word(row, rows)
                ),
                format!("R{}C{}", row + 1, col + 1),
            )
        }
        AppTileLayout::Eighths => (
            format!(
                "{} · Col {}/4 (Eighth #{slot_num})",
                row_position_word(row, rows),
                col + 1
            ),
            format!("R{}C{}", row + 1, col + 1),
        ),
        AppTileLayout::EighthsVertical => {
            let side = if col == 0 { "Left" } else { "Right" };
            (
                format!("Row {}/4 · {side} (Eighth #{slot_num})", row + 1),
                format!("R{}C{}", row + 1, col + 1),
            )
        }
        AppTileLayout::Ninths => match (row, col) {
            (0, 0) => ("Top-Left Ninth".to_owned(), "TL".to_owned()),
            (0, 1) => ("Top-Center Ninth".to_owned(), "TC".to_owned()),
            (0, 2) => ("Top-Right Ninth".to_owned(), "TR".to_owned()),
            (1, 0) => ("Middle-Left Ninth".to_owned(), "ML".to_owned()),
            (1, 1) => ("Center Ninth".to_owned(), "C".to_owned()),
            (1, 2) => ("Middle-Right Ninth".to_owned(), "MR".to_owned()),
            (2, 0) => ("Bottom-Left Ninth".to_owned(), "BL".to_owned()),
            (2, 1) => ("Bottom-Center Ninth".to_owned(), "BC".to_owned()),
            _ => ("Bottom-Right Ninth".to_owned(), "BR".to_owned()),
        },
        AppTileLayout::Tenths => (
            format!(
                "{} · Col {}/5 (Tenth #{slot_num})",
                row_position_word(row, rows),
                col + 1
            ),
            format!("R{}C{}", row + 1, col + 1),
        ),
        AppTileLayout::TenthsVertical => {
            let side = if col == 0 { "Left" } else { "Right" };
            (
                format!("Row {}/5 · {side} (Tenth #{slot_num})", row + 1),
                format!("R{}C{}", row + 1, col + 1),
            )
        }
        AppTileLayout::Twelfths => (
            format!(
                "{} · Col {}/4 (Twelfth #{slot_num})",
                row_position_word(row, rows),
                col + 1
            ),
            format!("R{}C{}", row + 1, col + 1),
        ),
        AppTileLayout::TwelfthsVertical => (
            format!(
                "Row {}/4 · Col {}/3 (Twelfth #{slot_num})",
                row + 1,
                col + 1
            ),
            format!("R{}C{}", row + 1, col + 1),
        ),
        _ => {
            let label = if cols == 1 && rows == 1 {
                "Full Display (1×1)".to_owned()
            } else if rows == 1 {
                format!("Col {}/{cols} ({cols}×1 Grid · #{slot_num})", col + 1)
            } else if cols == 1 {
                format!("Row {}/{rows} (1×{rows} Grid · #{slot_num})", row + 1)
            } else {
                format!(
                    "{} · Col {}/{cols} ({cols}×{rows} Grid · #{slot_num})",
                    row_position_word(row, rows),
                    col + 1
                )
            };
            (label, format!("R{}C{}", row + 1, col + 1))
        }
    }
}

pub fn grid_position_slots_for_layout(layout: AppTileLayout) -> Vec<GridPositionSlot> {
    match layout {
        AppTileLayout::MasterStackHalf => {
            let left = GridCellSpec {
                cols: 2,
                rows: 1,
                col: 0,
                row: 0,
                col_span: 1,
                row_span: 1,
            };
            let right = GridCellSpec {
                cols: 2,
                rows: 1,
                col: 1,
                row: 0,
                col_span: 1,
                row_span: 1,
            };
            return vec![
                GridPositionSlot {
                    id: "grid:master-stack-half:0".to_owned(),
                    layout,
                    cell: left,
                    index: 0,
                    label: "Master Left Half".to_owned(),
                    short_label: "Master".to_owned(),
                    keywords: vec![
                        "master".to_owned(),
                        "left".to_owned(),
                        "half".to_owned(),
                        "1".to_owned(),
                    ],
                },
                GridPositionSlot {
                    id: "grid:master-stack-half:1".to_owned(),
                    layout,
                    cell: right,
                    index: 1,
                    label: "Stack Right Half".to_owned(),
                    short_label: "Stack".to_owned(),
                    keywords: vec![
                        "stack".to_owned(),
                        "right".to_owned(),
                        "half".to_owned(),
                        "2".to_owned(),
                    ],
                },
            ];
        }
        AppTileLayout::MasterStackTwoThirds => {
            let left = GridCellSpec {
                cols: 3,
                rows: 1,
                col: 0,
                row: 0,
                col_span: 2,
                row_span: 1,
            };
            let right = GridCellSpec {
                cols: 3,
                rows: 1,
                col: 2,
                row: 0,
                col_span: 1,
                row_span: 1,
            };
            return vec![
                GridPositionSlot {
                    id: "grid:master-stack-two-thirds:0".to_owned(),
                    layout,
                    cell: left,
                    index: 0,
                    label: "Master Left Two-Thirds".to_owned(),
                    short_label: "2/3".to_owned(),
                    keywords: vec![
                        "master".to_owned(),
                        "two thirds".to_owned(),
                        "2/3".to_owned(),
                        "left".to_owned(),
                    ],
                },
                GridPositionSlot {
                    id: "grid:master-stack-two-thirds:1".to_owned(),
                    layout,
                    cell: right,
                    index: 1,
                    label: "Stack Right Third".to_owned(),
                    short_label: "1/3".to_owned(),
                    keywords: vec![
                        "stack".to_owned(),
                        "right".to_owned(),
                        "third".to_owned(),
                        "1/3".to_owned(),
                    ],
                },
            ];
        }
        _ => {}
    }

    let Some((cols, rows)) = layout.grid_dimensions() else {
        return Vec::new();
    };
    let layout_id = layout.id();
    let total = usize::from(cols) * usize::from(rows);
    let mut slots = Vec::with_capacity(total);
    for row in 0..rows {
        for col in 0..cols {
            let index = usize::from(row) * usize::from(cols) + usize::from(col);
            let slot_num = index + 1;
            let cell = GridCellSpec {
                cols,
                rows,
                col,
                row,
                col_span: 1,
                row_span: 1,
            };
            let (label, short_label) = grid_cell_label_and_short(layout, cols, rows, col, row);
            let mut keywords = layout.keywords();
            keywords.push(format!("{cols}x{rows} {slot_num}"));
            keywords.push(format!("{cols}x{rows} {},{}", row + 1, col + 1));
            keywords.push(format!("r{}c{}", row + 1, col + 1));
            keywords.push(label.to_lowercase());
            slots.push(GridPositionSlot {
                id: format!("grid:{layout_id}:{row},{col}"),
                layout,
                cell,
                index,
                label,
                short_label,
                keywords,
            });
        }
    }
    slots
}

fn slot_tuple_at(layout: AppTileLayout, index: usize) -> Option<(AppTileLayout, GridCellSpec, String)> {
    let slots = grid_position_slots_for_layout(layout);
    let slot = slots.get(index)?;
    Some((slot.layout, slot.cell, slot.label.clone()))
}

fn parse_named_grid_phrase(phrase: &str) -> Option<(AppTileLayout, usize)> {
    let clean = phrase.replace(['-', '_'], " ");
    let normalized = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    match normalized.as_str() {
        "left half" | "first half" => Some((AppTileLayout::HalvesHorizontal, 0)),
        "right half" | "second half" | "last half" => Some((AppTileLayout::HalvesHorizontal, 1)),
        "top half" | "upper half" => Some((AppTileLayout::HalvesVertical, 0)),
        "bottom half" | "lower half" => Some((AppTileLayout::HalvesVertical, 1)),

        "top left quarter" | "upper left quarter" | "tl quarter" | "first quarter" => {
            Some((AppTileLayout::Quarters, 0))
        }
        "top right quarter" | "upper right quarter" | "tr quarter" | "second quarter" => {
            Some((AppTileLayout::Quarters, 1))
        }
        "bottom left quarter" | "lower left quarter" | "bl quarter" | "third quarter" => {
            Some((AppTileLayout::Quarters, 2))
        }
        "bottom right quarter"
        | "lower right quarter"
        | "br quarter"
        | "fourth quarter"
        | "last quarter" => Some((AppTileLayout::Quarters, 3)),

        "left third" | "first third" => Some((AppTileLayout::ThirdsHorizontal, 0)),
        "center third" | "middle third" | "second third" => {
            Some((AppTileLayout::ThirdsHorizontal, 1))
        }
        "right third" | "last third" | "third third" => Some((AppTileLayout::ThirdsHorizontal, 2)),
        "top third" | "upper third" => Some((AppTileLayout::ThirdsVertical, 0)),
        "bottom third" | "lower third" => Some((AppTileLayout::ThirdsVertical, 2)),

        "first fourth" | "left fourth" => Some((AppTileLayout::FourthsHorizontal, 0)),
        "second fourth" => Some((AppTileLayout::FourthsHorizontal, 1)),
        "third fourth" => Some((AppTileLayout::FourthsHorizontal, 2)),
        "fourth fourth" | "last fourth" | "right fourth" => {
            Some((AppTileLayout::FourthsHorizontal, 3))
        }

        "first fifth" | "left fifth" => Some((AppTileLayout::FifthsHorizontal, 0)),
        "second fifth" => Some((AppTileLayout::FifthsHorizontal, 1)),
        "third fifth" => Some((AppTileLayout::FifthsHorizontal, 2)),
        "fourth fifth" => Some((AppTileLayout::FifthsHorizontal, 3)),
        "fifth fifth" | "last fifth" | "right fifth" => Some((AppTileLayout::FifthsHorizontal, 4)),

        "top left sixth" | "tl sixth" => Some((AppTileLayout::Sixths, 0)),
        "top center sixth" | "top middle sixth" | "tc sixth" => Some((AppTileLayout::Sixths, 1)),
        "top right sixth" | "tr sixth" => Some((AppTileLayout::Sixths, 2)),
        "bottom left sixth" | "bl sixth" => Some((AppTileLayout::Sixths, 3)),
        "bottom center sixth" | "bottom middle sixth" | "bc sixth" => {
            Some((AppTileLayout::Sixths, 4))
        }
        "bottom right sixth" | "br sixth" => Some((AppTileLayout::Sixths, 5)),

        "top left ninth" | "tl ninth" => Some((AppTileLayout::Ninths, 0)),
        "top center ninth" | "top middle ninth" | "tc ninth" => Some((AppTileLayout::Ninths, 1)),
        "top right ninth" | "tr ninth" => Some((AppTileLayout::Ninths, 2)),
        "middle left ninth" | "center left ninth" | "ml ninth" => Some((AppTileLayout::Ninths, 3)),
        "center ninth" | "middle ninth" | "middle center ninth" => Some((AppTileLayout::Ninths, 4)),
        "middle right ninth" | "center right ninth" | "mr ninth" => {
            Some((AppTileLayout::Ninths, 5))
        }
        "bottom left ninth" | "bl ninth" => Some((AppTileLayout::Ninths, 6)),
        "bottom center ninth" | "bottom middle ninth" | "bc ninth" => {
            Some((AppTileLayout::Ninths, 7))
        }
        "bottom right ninth" | "br ninth" => Some((AppTileLayout::Ninths, 8)),

        _ => None,
    }
}

fn parse_cell_index_for_layout(layout: AppTileLayout, cell_spec: &str) -> Option<usize> {
    let (cols, rows) = layout.grid_dimensions()?;
    let total = usize::from(cols) * usize::from(rows);
    let mut spec = cell_spec.trim();
    for prefix in ["slot ", "cell ", "#"] {
        if let Some(rest) = spec.strip_prefix(prefix) {
            spec = rest.trim();
        }
    }
    if spec.is_empty() {
        return None;
    }

    // 1. 1-based linear slot index, e.g. "1", "3", "10".
    if let Ok(slot_num) = spec.parse::<usize>() {
        if (1..=total).contains(&slot_num) {
            return Some(slot_num - 1);
        }
        return None;
    }

    // 2. Explicit labeled coordinates: "r2c3", "r2 c3", "row 2 col 3", "row 2, col 3", "c3r2", "col 3 row 2".
    if let Some((row_num, col_num)) = parse_labeled_row_col(spec) {
        if (1..=rows).contains(&row_num) && (1..=cols).contains(&col_num) {
            return Some(usize::from(row_num - 1) * usize::from(cols) + usize::from(col_num - 1));
        }
        return None;
    }

    // 3. 1-based row,col coordinate pair, e.g. "2,3" or "2, 3".
    if let Some((row_part, col_part)) = spec.split_once(',') {
        let row_num: u8 = row_part.trim().parse().ok()?;
        let col_num: u8 = col_part.trim().parse().ok()?;
        if (1..=rows).contains(&row_num) && (1..=cols).contains(&col_num) {
            return Some(usize::from(row_num - 1) * usize::from(cols) + usize::from(col_num - 1));
        }
        return None;
    }

    // 4. Layout-specific named cell positions.
    let clean = spec
        .replace(['-', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match layout {
        AppTileLayout::HalvesHorizontal => match clean.as_str() {
            "left" | "l" | "first" => Some(0),
            "right" | "r" | "second" | "last" => Some(1),
            _ => None,
        },
        AppTileLayout::HalvesVertical => match clean.as_str() {
            "top" | "t" | "upper" | "first" => Some(0),
            "bottom" | "b" | "lower" | "second" | "last" => Some(1),
            _ => None,
        },
        AppTileLayout::Quarters => match clean.as_str() {
            "top left" | "upper left" | "tl" | "first" => Some(0),
            "top right" | "upper right" | "tr" | "second" => Some(1),
            "bottom left" | "lower left" | "bl" | "third" => Some(2),
            "bottom right" | "lower right" | "br" | "fourth" | "last" => Some(3),
            _ => None,
        },
        AppTileLayout::ThirdsHorizontal => match clean.as_str() {
            "left" | "l" | "first" => Some(0),
            "center" | "middle" | "c" | "m" | "second" => Some(1),
            "right" | "r" | "third" | "last" => Some(2),
            _ => None,
        },
        AppTileLayout::ThirdsVertical => match clean.as_str() {
            "top" | "t" | "upper" | "first" => Some(0),
            "middle" | "center" | "m" | "c" | "second" => Some(1),
            "bottom" | "b" | "lower" | "third" | "last" => Some(2),
            _ => None,
        },
        AppTileLayout::Sixths => match clean.as_str() {
            "top left" | "tl" => Some(0),
            "top center" | "top middle" | "tc" => Some(1),
            "top right" | "tr" => Some(2),
            "bottom left" | "bl" => Some(3),
            "bottom center" | "bottom middle" | "bc" => Some(4),
            "bottom right" | "br" => Some(5),
            _ => None,
        },
        AppTileLayout::Ninths => match clean.as_str() {
            "top left" | "tl" => Some(0),
            "top center" | "top middle" | "tc" => Some(1),
            "top right" | "tr" => Some(2),
            "middle left" | "center left" | "ml" => Some(3),
            "center" | "middle" | "middle center" | "c" => Some(4),
            "middle right" | "center right" | "mr" => Some(5),
            "bottom left" | "bl" => Some(6),
            "bottom center" | "bottom middle" | "bc" => Some(7),
            "bottom right" | "br" => Some(8),
            _ => None,
        },
        _ => None,
    }
}

fn parse_labeled_row_col(spec: &str) -> Option<(u8, u8)> {
    let compact = spec.replace([' ', ','], "");
    if let Some(rest) = compact.strip_prefix("row") {
        let (r, c) = rest
            .split_once("col")
            .or_else(|| rest.split_once('c'))?;
        return Some((r.parse().ok()?, c.parse().ok()?));
    }
    if let Some(rest) = compact.strip_prefix("col") {
        let (c, r) = rest
            .split_once("row")
            .or_else(|| rest.split_once('r'))?;
        return Some((r.parse().ok()?, c.parse().ok()?));
    }
    if let Some(rest) = compact.strip_prefix('r') {
        let (r, c) = rest.split_once('c')?;
        return Some((r.parse().ok()?, c.parse().ok()?));
    }
    if let Some(rest) = compact.strip_prefix('c') {
        let (c, r) = rest.split_once('r')?;
        return Some((r.parse().ok()?, c.parse().ok()?));
    }
    None
}

pub fn parse_grid_position(input: &str) -> Option<(AppTileLayout, GridCellSpec, String)> {
    let normalized = normalize_query_text(input);
    if normalized.is_empty() {
        return None;
    }

    if let Some((layout, idx)) = parse_named_grid_phrase(&normalized) {
        return slot_tuple_at(layout, idx);
    }

    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }

    // Try 2-token layout prefixes first (e.g. "sixths vertical 4", "custom 6x2 5"),
    // then 1-token layout prefixes (e.g. "quarters 1", "4x2 2,3", "halves left").
    for prefix_len in [2usize, 1usize] {
        if tokens.len() <= prefix_len {
            continue;
        }
        let prefix = tokens[..prefix_len].join(" ");
        let rest = tokens[prefix_len..].join(" ");

        let Some(mut layout) = AppTileLayout::parse(&prefix) else {
            continue;
        };
        if layout.grid_dimensions().is_none() {
            continue;
        }

        // Allow "halves top"/"halves bottom" and "thirds top"/"thirds bottom" to route
        // directly to the vertical variant.
        let rest_clean = rest.replace(['-', '_'], " ");
        if prefix_len == 1 {
            if layout == AppTileLayout::HalvesHorizontal
                && matches!(rest_clean.as_str(), "top" | "bottom" | "upper" | "lower")
            {
                layout = AppTileLayout::HalvesVertical;
            } else if layout == AppTileLayout::ThirdsHorizontal
                && matches!(rest_clean.as_str(), "top" | "bottom" | "upper" | "lower")
            {
                layout = AppTileLayout::ThirdsVertical;
            }
        }

        if let Some(idx) = parse_cell_index_for_layout(layout, &rest) {
            return slot_tuple_at(layout, idx);
        }
    }

    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TileScope {
    #[default]
    ActiveDisplay,
    AllDisplays,
}

impl TileScope {
    pub fn id(self) -> &'static str {
        match self {
            Self::ActiveDisplay => "active-display",
            Self::AllDisplays => "all-displays",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::ActiveDisplay => "Current Display",
            Self::AllDisplays => "All Displays",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match normalize_query_text(raw).as_str() {
            "active" | "active-display" | "active display" | "current" | "current-display"
            | "current display" | "display" => Some(Self::ActiveDisplay),
            "all" | "all-displays" | "all displays" | "every display" | "gather" => {
                Some(Self::AllDisplays)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppMatch {
    ActiveApp,
    BundleId(String),
    AppName(String),
    BundleOrName {
        bundle_id: String,
        app_name: String,
    },
}

impl AppMatch {
    pub fn from_window(window: &WindowInfo) -> Self {
        Self::BundleOrName {
            bundle_id: window.bundle_id.clone(),
            app_name: window.app_name.clone(),
        }
    }

    pub fn from_group(group: &AppWindowGroup) -> Self {
        Self::BundleOrName {
            bundle_id: group.bundle_id.clone(),
            app_name: group.app_name.clone(),
        }
    }

    pub fn matches(&self, window: &WindowInfo) -> bool {
        match self {
            Self::ActiveApp => false,
            Self::BundleId(target) => {
                let target = target.trim();
                !target.is_empty() && window.bundle_id.trim().eq_ignore_ascii_case(target)
            }
            Self::AppName(target) => {
                let target = target.trim();
                !target.is_empty() && window.app_name.trim().eq_ignore_ascii_case(target)
            }
            Self::BundleOrName {
                bundle_id,
                app_name,
            } => {
                let tb = bundle_id.trim();
                let ta = app_name.trim();
                let wb = window.bundle_id.trim();
                let wa = window.app_name.trim();
                if !tb.is_empty() && !wb.is_empty() {
                    wb.eq_ignore_ascii_case(tb)
                } else if !ta.is_empty() && !wa.is_empty() {
                    wa.eq_ignore_ascii_case(ta)
                } else if !tb.is_empty() {
                    wb.eq_ignore_ascii_case(tb)
                } else {
                    false
                }
            }
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::ActiveApp => "active application".to_owned(),
            Self::BundleId(bundle) => bundle.trim().to_owned(),
            Self::AppName(name) => name.trim().to_owned(),
            Self::BundleOrName {
                bundle_id,
                app_name,
            } => {
                if !app_name.trim().is_empty() {
                    app_name.trim().to_owned()
                } else {
                    bundle_id.trim().to_owned()
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppWindowGroup {
    pub display_name: String,
    pub app_name: String,
    pub bundle_id: String,
    pub on_target_display_count: usize,
    pub total_window_count: usize,
    pub has_active_window: bool,
}

impl AppWindowGroup {
    pub fn to_app_match(&self) -> AppMatch {
        AppMatch::from_group(self)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppTileAssignment {
    pub window_id: String,
    pub window_title: String,
    pub slot_index: usize,
    pub slot_label: String,
    pub desktop_id: Option<String>,
    pub previous: UndoSnapshot,
    pub target: WindowRect,
    pub resizable: bool,
    pub wrapped: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppTilePlan {
    pub app_name: String,
    pub bundle_id: String,
    pub target_desktop_id: String,
    pub target_screen_id: String,
    pub layout: AppTileLayout,
    pub scope: TileScope,
    pub assignments: Vec<AppTileAssignment>,
    pub skipped_fullscreen: usize,
    pub skipped_unpositionable: usize,
    pub wrapped_count: usize,
}

pub fn is_xcast_self_window(window: &WindowInfo) -> bool {
    let bundle = window.bundle_id.trim();
    if bundle.eq_ignore_ascii_case("dev.xcast.xcast")
        || bundle.eq_ignore_ascii_case("dev.xcast.desktop")
        || bundle.eq_ignore_ascii_case("com.xcast.desktop")
        || bundle.eq_ignore_ascii_case("dev.xcast.launcher")
        || bundle.eq_ignore_ascii_case("com.xcast.launcher")
        || bundle.eq_ignore_ascii_case("cc.corrin.xcast.desktop")
        || bundle.eq_ignore_ascii_case("cc.corrin.xcast.launcher")
    {
        return true;
    }
    window.app_name.trim().eq_ignore_ascii_case("xcast")
}

fn app_group_key(window: &WindowInfo) -> Option<String> {
    let bundle = window.bundle_id.trim();
    if !bundle.is_empty() {
        return Some(format!("bundle:{}", bundle.to_lowercase()));
    }
    let name = window.app_name.trim();
    if !name.is_empty() {
        return Some(format!("name:{}", name.to_lowercase()));
    }
    None
}

fn resolve_target_desktop<'a>(
    windows: &[WindowInfo],
    desktops: &'a [DesktopInfo],
    active: &'a [DesktopInfo],
    target_desktop_id: Option<&str>,
) -> Result<&'a DesktopInfo> {
    if active.is_empty() {
        bail!("No active desktop display available");
    }
    if let Some(tid) = target_desktop_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = active.iter().find(|desktop| desktop.id == tid) {
            return Ok(found);
        }
        if let Some(found) = desktops.iter().find(|desktop| desktop.id == tid) {
            if found.desktop_type == "fullscreen" {
                bail!("Target desktop `{tid}` is a fullscreen Space");
            }
            if !found.active {
                bail!("Target desktop `{tid}` is an inactive Space");
            }
            bail!("Target desktop `{tid}` is not a usable display");
        }
        bail!("Target desktop `{tid}` is unavailable");
    }

    if let Some(active_win) = windows
        .iter()
        .find(|w| w.active && !is_xcast_self_window(w))
        .or_else(|| windows.iter().find(|w| w.active))
    {
        let idx = resolve_desktop_index(active_win, active);
        return Ok(&active[idx]);
    }
    Ok(&active[0])
}

fn window_on_target_desktop(
    window: &WindowInfo,
    target_desktop: &DesktopInfo,
    desktops: &[DesktopInfo],
    active: &[DesktopInfo],
) -> bool {
    if window_is_on_inactive_space(window, desktops, active) {
        return false;
    }
    if !window.desktop_id.is_empty() && active.iter().any(|d| d.id == window.desktop_id) {
        return window.desktop_id == target_desktop.id;
    }
    if active.is_empty() {
        return false;
    }
    active[resolve_desktop_index(window, active)].id == target_desktop.id
}

pub fn list_tileable_app_groups(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    target_desktop_id: Option<&str>,
) -> Vec<AppWindowGroup> {
    let active = usable_active_desktops(desktops);
    let target_desktop = if active.is_empty() {
        None
    } else if let Some(tid) = target_desktop_id.map(str::trim).filter(|s| !s.is_empty()) {
        active.iter().find(|d| d.id == tid)
    } else {
        resolve_target_desktop(windows, desktops, &active, None).ok()
    };

    let mut groups: HashMap<String, AppWindowGroup> = HashMap::new();
    for window in windows {
        if is_xcast_self_window(window) || window.fullscreen || !window.positionable {
            continue;
        }
        if !active.is_empty() && window_is_on_inactive_space(window, desktops, &active) {
            continue;
        }
        let Some(key) = app_group_key(window) else {
            continue;
        };
        let on_target = target_desktop
            .is_some_and(|td| window_on_target_desktop(window, td, desktops, &active));
        let entry = groups.entry(key).or_insert_with(|| {
            let trimmed_name = window.app_name.trim();
            let trimmed_bundle = window.bundle_id.trim();
            let display_name = if !trimmed_name.is_empty() {
                trimmed_name.to_owned()
            } else {
                trimmed_bundle.to_owned()
            };
            AppWindowGroup {
                display_name,
                app_name: trimmed_name.to_owned(),
                bundle_id: trimmed_bundle.to_owned(),
                on_target_display_count: 0,
                total_window_count: 0,
                has_active_window: false,
            }
        });
        if entry.app_name.is_empty() && !window.app_name.trim().is_empty() {
            entry.app_name = window.app_name.trim().to_owned();
            entry.display_name = entry.app_name.clone();
        }
        if entry.bundle_id.is_empty() && !window.bundle_id.trim().is_empty() {
            entry.bundle_id = window.bundle_id.trim().to_owned();
        }
        entry.total_window_count += 1;
        if on_target {
            entry.on_target_display_count += 1;
        }
        if window.active {
            entry.has_active_window = true;
        }
    }

    let mut result: Vec<AppWindowGroup> = groups.into_values().collect();
    result.sort_by(|left, right| {
        right
            .has_active_window
            .cmp(&left.has_active_window)
            .then_with(|| right.on_target_display_count.cmp(&left.on_target_display_count))
            .then_with(|| right.total_window_count.cmp(&left.total_window_count))
            .then_with(|| {
                left.display_name
                    .to_lowercase()
                    .cmp(&right.display_name.to_lowercase())
            })
            .then_with(|| left.bundle_id.cmp(&right.bundle_id))
    });
    result
}

fn compute_layout_slots(
    frame: WindowRect,
    gaps: WindowGaps,
    layout: AppTileLayout,
    window_count: usize,
) -> Result<Vec<(WindowRect, String)>> {
    validate_frame(frame)?;
    if window_count == 0 {
        return Ok(Vec::new());
    }

    match layout {
        AppTileLayout::AutoGrid => {
            let (cols, rows) = auto_grid_dimensions(window_count);
            let canonical = AppTileLayout::from_grid_dims(cols, rows)
                .unwrap_or(AppTileLayout::AutoGrid);
            let total = usize::from(cols) * usize::from(rows);
            let mut out = Vec::with_capacity(total);
            for row in 0..rows {
                for col in 0..cols {
                    let rect = compute_grid_cell_rect(frame, gaps, cols, rows, col, row, 1, 1)?;
                    let (label, _) = grid_cell_label_and_short(canonical, cols, rows, col, row);
                    out.push((rect, label));
                }
            }
            Ok(out)
        }
        AppTileLayout::MasterStackHalf | AppTileLayout::MasterStackTwoThirds => {
            if window_count == 1 {
                let rect = compute_grid_cell_rect(frame, gaps, 1, 1, 0, 0, 1, 1)?;
                return Ok(vec![(rect, "Master (Full Display)".to_owned())]);
            }
            let (cols, master_span, stack_col, master_label) = match layout {
                AppTileLayout::MasterStackHalf => (2usize, 1usize, 1usize, "Master Left Half"),
                AppTileLayout::MasterStackTwoThirds => {
                    (3usize, 2usize, 2usize, "Master Left Two-Thirds")
                }
                _ => unreachable!(),
            };
            let stack_count = window_count - 1;
            let (master_x, master_w) =
                partition_axis_span(frame.x, frame.width, gaps, cols, 0, master_span);
            let (stack_x, stack_w) =
                partition_axis_span(frame.x, frame.width, gaps, cols, stack_col, 1);

            let mut stack_rects = Vec::with_capacity(stack_count);
            for idx in 0..stack_count {
                let (sy, sh) =
                    partition_axis_span(frame.y, frame.height, gaps, stack_count, idx, 1);
                stack_rects.push((
                    WindowRect {
                        x: stack_x,
                        y: sy,
                        width: stack_w,
                        height: sh,
                    },
                    format!("Stack {}/{stack_count}", idx + 1),
                ));
            }
            let master_y0 = stack_rects[0].0.y;
            let last_stack = &stack_rects[stack_count - 1].0;
            let master_y1 = last_stack.y + last_stack.height;
            let master_rect = WindowRect {
                x: master_x,
                y: master_y0,
                width: master_w,
                height: (master_y1 - master_y0).max(1.0),
            };
            let mut out = Vec::with_capacity(window_count);
            out.push((master_rect, master_label.to_owned()));
            out.extend(stack_rects);
            Ok(out)
        }
        AppTileLayout::Cascade => {
            let start_x = frame.x.round();
            let end_x = (frame.x + frame.width).round().max(start_x + 1.0);
            let len_x = end_x - start_x;
            let start_y = frame.y.round();
            let end_y = (frame.y + frame.height).round().max(start_y + 1.0);
            let len_y = end_y - start_y;

            let req_outer = f64::from(gaps.outer.min(MAX_GAP_PX));
            let outer_x = req_outer.min(((len_x - 1.0) / 2.0).floor().max(0.0));
            let outer_y = req_outer.min(((len_y - 1.0) / 2.0).floor().max(0.0));
            let area = WindowRect {
                x: start_x + outer_x,
                y: start_y + outer_y,
                width: (len_x - 2.0 * outer_x).max(1.0),
                height: (len_y - 2.0 * outer_y).max(1.0),
            };

            if window_count == 1 {
                return Ok(vec![(area, "Cascade #1".to_owned())]);
            }

            let win_w = (area.width * CASCADE_WINDOW_RATIO)
                .round()
                .clamp(1.0, area.width);
            let win_h = (area.height * CASCADE_WINDOW_RATIO)
                .round()
                .clamp(1.0, area.height);
            let max_travel_x = (area.width - win_w).max(0.0);
            let max_travel_y = (area.height - win_h).max(0.0);
            let steps = (window_count - 1) as f64;
            let dx = if steps * CASCADE_STEP_PX <= max_travel_x {
                CASCADE_STEP_PX
            } else {
                max_travel_x / steps
            };
            let dy = if steps * CASCADE_STEP_PX <= max_travel_y {
                CASCADE_STEP_PX
            } else {
                max_travel_y / steps
            };

            let mut out = Vec::with_capacity(window_count);
            for i in 0..window_count {
                let x = (area.x + (i as f64) * dx)
                    .round()
                    .clamp(area.x, area.x + max_travel_x);
                let y = (area.y + (i as f64) * dy)
                    .round()
                    .clamp(area.y, area.y + max_travel_y);
                out.push((
                    WindowRect {
                        x,
                        y,
                        width: win_w,
                        height: win_h,
                    },
                    format!("Cascade #{}", i + 1),
                ));
            }
            Ok(out)
        }
        AppTileLayout::CustomGrid { cols, rows } => {
            AppTileLayout::custom_grid(cols, rows)?;
            let mut out = Vec::with_capacity(usize::from(cols) * usize::from(rows));
            for row in 0..rows {
                for col in 0..cols {
                    let rect = compute_grid_cell_rect(frame, gaps, cols, rows, col, row, 1, 1)?;
                    let (label, _) = grid_cell_label_and_short(layout, cols, rows, col, row);
                    out.push((rect, label));
                }
            }
            Ok(out)
        }
        fixed => {
            let (cols, rows) = fixed
                .grid_dimensions()
                .context("Unsupported tiling layout")?;
            let mut out = Vec::with_capacity(usize::from(cols) * usize::from(rows));
            for row in 0..rows {
                for col in 0..cols {
                    let rect = compute_grid_cell_rect(frame, gaps, cols, rows, col, row, 1, 1)?;
                    let (label, _) = grid_cell_label_and_short(fixed, cols, rows, col, row);
                    out.push((rect, label));
                }
            }
            Ok(out)
        }
    }
}

fn sort_windows_for_tiling(windows: &mut [&WindowInfo]) {
    let y_bucket = |w: &WindowInfo| -> i64 {
        w.bounds
            .map_or(i64::MAX, |b| (b.y / TILE_SORT_Y_BUCKET_PX).floor() as i64)
    };
    let x_pos = |w: &WindowInfo| -> f64 { w.bounds.map_or(f64::INFINITY, |b| b.x) };

    windows.sort_by(|left, right| {
        right
            .active
            .cmp(&left.active)
            .then_with(|| y_bucket(left).cmp(&y_bucket(right)))
            .then_with(|| x_pos(left).total_cmp(&x_pos(right)))
            .then_with(|| left.id.cmp(&right.id))
    });
}

pub fn resolve_tile_scope_after_display_switch(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    target_app: Option<&AppMatch>,
    new_target_desktop_id: &str,
    current_scope: TileScope,
) -> TileScope {
    if current_scope == TileScope::AllDisplays {
        return TileScope::AllDisplays;
    }
    let active = usable_active_desktops(desktops);
    let Some(target_desktop) = active.iter().find(|d| d.id == new_target_desktop_id) else {
        return current_scope;
    };
    let effective_match = match target_app {
        Some(app) if !matches!(app, AppMatch::ActiveApp) => app.clone(),
        _ => {
            let Some(source) = windows
                .iter()
                .find(|w| {
                    w.active
                        && !is_xcast_self_window(w)
                        && !window_is_on_inactive_space(w, desktops, &active)
                })
                .or_else(|| {
                    windows.iter().find(|w| {
                        !is_xcast_self_window(w)
                            && !w.fullscreen
                            && w.positionable
                            && !window_is_on_inactive_space(w, desktops, &active)
                    })
                })
            else {
                return current_scope;
            };
            AppMatch::from_window(source)
        }
    };
    let mut on_target = 0usize;
    let mut on_other = 0usize;
    for window in windows {
        if is_xcast_self_window(window)
            || !effective_match.matches(window)
            || window.fullscreen
            || !window.positionable
            || window_is_on_inactive_space(window, desktops, &active)
        {
            continue;
        }
        if window_on_target_desktop(window, target_desktop, desktops, &active) {
            on_target += 1;
        } else {
            on_other += 1;
        }
    }
    if on_target == 0 && on_other > 0 {
        TileScope::AllDisplays
    } else {
        current_scope
    }
}

pub fn plan_app_window_tiling(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    target_app: &AppMatch,
    target_desktop_id: Option<&str>,
    scope: TileScope,
    layout: AppTileLayout,
    gaps: WindowGaps,
) -> Result<AppTilePlan> {
    if let AppTileLayout::CustomGrid { cols, rows } = layout {
        AppTileLayout::custom_grid(cols, rows)?;
    }
    let active = usable_active_desktops(desktops);
    let target_desktop = resolve_target_desktop(windows, desktops, &active, target_desktop_id)?;

    let effective_match = match target_app {
        AppMatch::ActiveApp => {
            let source = windows
                .iter()
                .find(|w| {
                    w.active
                        && !is_xcast_self_window(w)
                        && !window_is_on_inactive_space(w, desktops, &active)
                })
                .or_else(|| {
                    windows.iter().find(|w| {
                        !is_xcast_self_window(w)
                            && !w.fullscreen
                            && w.positionable
                            && window_on_target_desktop(w, target_desktop, desktops, &active)
                    })
                })
                .or_else(|| {
                    windows.iter().find(|w| {
                        !is_xcast_self_window(w)
                            && !w.fullscreen
                            && w.positionable
                            && !window_is_on_inactive_space(w, desktops, &active)
                    })
                })
                .context("No active application window available to tile")?;
            AppMatch::from_window(source)
        }
        other => other.clone(),
    };

    let mut eligible: Vec<&WindowInfo> = Vec::new();
    let mut skipped_fullscreen = 0usize;
    let mut skipped_unpositionable = 0usize;
    let mut other_display_tileable = 0usize;

    for window in windows {
        if is_xcast_self_window(window) || !effective_match.matches(window) {
            continue;
        }
        let win_desktop = desktops
            .iter()
            .find(|d| !window.desktop_id.is_empty() && d.id == window.desktop_id);

        if window.fullscreen {
            let relevant_for_scope = match scope {
                TileScope::AllDisplays => true,
                TileScope::ActiveDisplay => {
                    window.desktop_id == target_desktop.id
                        || window.desktop_id.is_empty()
                        || win_desktop.is_some_and(|d| {
                            !d.screen_id.is_empty() && d.screen_id == target_desktop.screen_id
                        })
                }
            };
            if relevant_for_scope {
                skipped_fullscreen += 1;
            }
            continue;
        }

        // Never move windows across macOS Spaces from an inactive Space.
        if window_is_on_inactive_space(window, desktops, &active) {
            continue;
        }

        let on_target = window_on_target_desktop(window, target_desktop, desktops, &active);
        if scope == TileScope::ActiveDisplay && !on_target {
            if window.positionable {
                other_display_tileable += 1;
            }
            continue;
        }

        // Even under AllDisplays, never emit a same-screen cross-Space move.
        if !on_target {
            let win_active = &active[resolve_desktop_index(window, &active)];
            if !win_active.screen_id.is_empty()
                && !target_desktop.screen_id.is_empty()
                && win_active.screen_id == target_desktop.screen_id
                && win_active.id != target_desktop.id
            {
                continue;
            }
        }

        if !window.positionable {
            skipped_unpositionable += 1;
            continue;
        }

        eligible.push(window);
    }

    if eligible.is_empty() {
        let app_label = effective_match.describe();
        if skipped_fullscreen > 0 || skipped_unpositionable > 0 {
            bail!(
                "No tileable windows for {app_label} ({skipped_fullscreen} fullscreen, {skipped_unpositionable} unpositionable skipped)"
            );
        }
        if scope == TileScope::ActiveDisplay && other_display_tileable > 0 {
            bail!(
                "No tileable windows for {app_label} on the current display ({other_display_tileable} available across All Displays)"
            );
        }
        bail!("No tileable windows found for {app_label}");
    }

    sort_windows_for_tiling(&mut eligible);

    let slots = compute_layout_slots(target_desktop.frame, gaps, layout, eligible.len())?;
    if slots.is_empty() {
        bail!("Layout `{}` produced no tile slots", layout.title());
    }

    let app_name = eligible
        .iter()
        .map(|w| w.app_name.trim())
        .find(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| effective_match.describe());
    let bundle_id = eligible
        .iter()
        .map(|w| w.bundle_id.trim())
        .find(|bundle| !bundle.is_empty())
        .unwrap_or("")
        .to_owned();

    let mut wrapped_count = 0usize;
    let mut assignments = Vec::with_capacity(eligible.len());
    for (idx, window) in eligible.iter().enumerate() {
        let wrapped = idx >= slots.len();
        if wrapped {
            wrapped_count += 1;
        }
        let slot_index = idx % slots.len();
        let (target_rect, slot_label) = &slots[slot_index];
        let on_target = window_on_target_desktop(window, target_desktop, desktops, &active);
        let desktop_id = (!on_target).then(|| target_desktop.id.clone());
        let previous = UndoSnapshot {
            desktop_id: window.desktop_id.clone(),
            bounds: match window.bounds {
                Some(rect) => SavedBounds::Rect(rect),
                None => SavedBounds::Fullscreen,
            },
        };
        assignments.push(AppTileAssignment {
            window_id: window.id.clone(),
            window_title: window.title.clone(),
            slot_index,
            slot_label: slot_label.clone(),
            desktop_id,
            previous,
            target: *target_rect,
            resizable: window.resizable,
            wrapped,
        });
    }

    Ok(AppTilePlan {
        app_name,
        bundle_id,
        target_desktop_id: target_desktop.id.clone(),
        target_screen_id: target_desktop.screen_id.clone(),
        layout,
        scope,
        assignments,
        skipped_fullscreen,
        skipped_unpositionable,
        wrapped_count,
    })
}

pub fn plan_specific_windows_tiling(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    selected_window_ids: &[String],
    target_desktop_id: Option<&str>,
    layout: AppTileLayout,
    gaps: WindowGaps,
) -> Result<AppTilePlan> {
    if let AppTileLayout::CustomGrid { cols, rows } = layout {
        AppTileLayout::custom_grid(cols, rows)?;
    }

    let mut ordered_ids: Vec<&str> = Vec::with_capacity(selected_window_ids.len());
    let mut seen_ids = std::collections::HashSet::new();
    for raw in selected_window_ids {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen_ids.insert(trimmed) {
            ordered_ids.push(trimmed);
        }
    }
    if ordered_ids.is_empty() {
        bail!("Select at least one window to tile");
    }

    let active = usable_active_desktops(desktops);
    if active.is_empty() {
        bail!("No active desktop display available");
    }

    let target_desktop = if target_desktop_id.is_some_and(|id| !id.trim().is_empty()) {
        resolve_target_desktop(windows, desktops, &active, target_desktop_id)?
    } else if let Some(first_selected) = ordered_ids.iter().find_map(|id| {
        windows.iter().find(|w| {
            w.id == *id
                && !is_xcast_self_window(w)
                && !window_is_on_inactive_space(w, desktops, &active)
        })
    }) {
        &active[resolve_desktop_index(first_selected, &active)]
    } else {
        resolve_target_desktop(windows, desktops, &active, None)?
    };

    let mut eligible: Vec<&WindowInfo> = Vec::with_capacity(ordered_ids.len());
    let mut skipped_fullscreen = 0usize;
    let mut skipped_unpositionable = 0usize;

    for id in ordered_ids {
        let Some(window) = windows
            .iter()
            .find(|w| w.id == id && !is_xcast_self_window(w))
        else {
            continue;
        };

        if window.fullscreen {
            skipped_fullscreen += 1;
            continue;
        }

        // Never move windows across macOS Spaces from an inactive Space.
        if window_is_on_inactive_space(window, desktops, &active) {
            continue;
        }

        // Never emit a same-screen cross-Space move.
        let on_target = window_on_target_desktop(window, target_desktop, desktops, &active);
        if !on_target {
            let win_active = &active[resolve_desktop_index(window, &active)];
            if !win_active.screen_id.is_empty()
                && !target_desktop.screen_id.is_empty()
                && win_active.screen_id == target_desktop.screen_id
                && win_active.id != target_desktop.id
            {
                continue;
            }
        }

        if !window.positionable {
            skipped_unpositionable += 1;
            continue;
        }

        eligible.push(window);
    }

    if eligible.is_empty() {
        if skipped_fullscreen > 0 || skipped_unpositionable > 0 {
            bail!(
                "No selected windows could be tiled ({skipped_fullscreen} fullscreen, {skipped_unpositionable} unpositionable skipped)"
            );
        }
        bail!("No selected windows are available to tile");
    }

    let slots = compute_layout_slots(target_desktop.frame, gaps, layout, eligible.len())?;
    if slots.is_empty() {
        bail!("Layout `{}` produced no tile slots", layout.title());
    }

    let distinct_apps: std::collections::HashSet<String> = eligible
        .iter()
        .filter_map(|w| app_group_key(w))
        .collect();
    let (app_name, bundle_id) = if distinct_apps.len() == 1 {
        let name = eligible
            .iter()
            .map(|w| w.app_name.trim())
            .find(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| "Selected Windows".to_owned());
        let bundle = eligible
            .iter()
            .map(|w| w.bundle_id.trim())
            .find(|b| !b.is_empty())
            .unwrap_or("")
            .to_owned();
        (name, bundle)
    } else {
        ("Selected Windows".to_owned(), String::new())
    };

    let mut wrapped_count = 0usize;
    let mut any_cross_display = false;
    let mut assignments = Vec::with_capacity(eligible.len());
    for (idx, window) in eligible.iter().enumerate() {
        let wrapped = idx >= slots.len();
        if wrapped {
            wrapped_count += 1;
        }
        let slot_index = idx % slots.len();
        let (target_rect, slot_label) = &slots[slot_index];
        let on_target = window_on_target_desktop(window, target_desktop, desktops, &active);
        if !on_target {
            any_cross_display = true;
        }
        let desktop_id = (!on_target).then(|| target_desktop.id.clone());
        let previous = UndoSnapshot {
            desktop_id: window.desktop_id.clone(),
            bounds: match window.bounds {
                Some(rect) => SavedBounds::Rect(rect),
                None => SavedBounds::Fullscreen,
            },
        };
        assignments.push(AppTileAssignment {
            window_id: window.id.clone(),
            window_title: window.title.clone(),
            slot_index,
            slot_label: slot_label.clone(),
            desktop_id,
            previous,
            target: *target_rect,
            resizable: window.resizable,
            wrapped,
        });
    }

    let scope = if any_cross_display {
        TileScope::AllDisplays
    } else {
        TileScope::ActiveDisplay
    };

    Ok(AppTilePlan {
        app_name,
        bundle_id,
        target_desktop_id: target_desktop.id.clone(),
        target_screen_id: target_desktop.screen_id.clone(),
        layout,
        scope,
        assignments,
        skipped_fullscreen,
        skipped_unpositionable,
        wrapped_count,
    })
}

fn rects_overlap_beyond_tolerance(a: WindowRect, b: WindowRect, tolerance: f64) -> bool {
    let overlap_w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let overlap_h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    overlap_w > tolerance && overlap_h > tolerance
}

/// Reflows tiled window assignments when an app enforces a minimum window size
/// (such as Chrome's ~500 px minimum width on macOS) that causes distinct slots to
/// overlap or overflow `display_frame`.
///
/// Strategy:
/// 1. If clamped windows in each planned row still fit inside `display_frame` with
///    `gaps.outer`/`gaps.inner`, pack rows cleanly left-to-right with zero overlap while
///    preserving the layout's row structure.
/// 2. Otherwise reduce columns to `max_cols = floor((usable_w + inner) / (min_w + inner)).max(1)`
///    and compute clean non-overlapping rows (`ceil(N / max_cols)` bounded by `max_rows`).
pub fn reflow_clamped_tile_assignments(
    plan: &AppTilePlan,
    settled_rects: &HashMap<String, WindowRect>,
    display_frame: WindowRect,
    gaps: WindowGaps,
) -> Option<Vec<AppTileAssignment>> {
    if plan.layout == AppTileLayout::Cascade || plan.assignments.is_empty() {
        return None;
    }

    let outer = f64::from(gaps.outer.min(MAX_GAP_PX));
    let inner = f64::from(gaps.inner.min(MAX_GAP_PX));
    let usable_x = display_frame.x + outer;
    let usable_y = display_frame.y + outer;
    let usable_w = (display_frame.width - 2.0 * outer).max(1.0);
    let usable_h = (display_frame.height - 2.0 * outer).max(1.0);
    let max_x = display_frame.x + display_frame.width;
    let max_y = display_frame.y + display_frame.height;

    let mut min_clamped_w = 0.0_f64;
    let mut min_clamped_h = 0.0_f64;
    let mut any_clamped = false;

    for a in &plan.assignments {
        let Some(actual) = settled_rects.get(&a.window_id) else {
            continue;
        };
        if actual.width > a.target.width + 2.0 {
            any_clamped = true;
            min_clamped_w = min_clamped_w.max(actual.width);
        }
        if actual.height > a.target.height + 2.0 {
            any_clamped = true;
            min_clamped_h = min_clamped_h.max(actual.height);
        }
    }
    if !any_clamped {
        return None;
    }

    let mut has_conflict = false;
    for (i, a) in plan.assignments.iter().enumerate() {
        let Some(&ra) = settled_rects.get(&a.window_id) else {
            continue;
        };
        if ra.x < display_frame.x - 2.0
            || ra.y < display_frame.y - 2.0
            || ra.x + ra.width > max_x + 2.0
            || ra.y + ra.height > max_y + 2.0
        {
            has_conflict = true;
            break;
        }
        for b in plan.assignments.iter().skip(i + 1) {
            if a.slot_index == b.slot_index {
                continue;
            }
            let Some(&rb) = settled_rects.get(&b.window_id) else {
                continue;
            };
            if rects_overlap_beyond_tolerance(ra, rb, 2.0) {
                has_conflict = true;
                break;
            }
        }
        if has_conflict {
            break;
        }
    }
    if !has_conflict {
        return None;
    }

    // Attempt 1: pack existing planned rows left-to-right if all rows fit within display_frame.
    let non_wrapped_indices: Vec<usize> = plan
        .assignments
        .iter()
        .enumerate()
        .filter(|(_, a)| !a.wrapped)
        .map(|(i, _)| i)
        .collect();
    if non_wrapped_indices.len() == plan.assignments.len() {
        let mut row_groups: Vec<(f64, Vec<usize>)> = Vec::new();
        for &idx in &non_wrapped_indices {
            let y = plan.assignments[idx].target.y;
            if let Some((_, group)) = row_groups.iter_mut().find(|(ry, _)| (*ry - y).abs() <= 2.0) {
                group.push(idx);
            } else {
                row_groups.push((y, vec![idx]));
            }
        }
        row_groups.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, group) in &mut row_groups {
            group.sort_by(|&i, &j| {
                plan.assignments[i]
                    .target
                    .x
                    .total_cmp(&plan.assignments[j].target.x)
            });
        }

        type RowCellSpec = (usize, f64, f64);
        let mut row_specs: Vec<(f64, Vec<RowCellSpec>)> = Vec::with_capacity(row_groups.len());
        let mut all_rows_fit = true;
        let mut total_h = 0.0_f64;

        for (row_idx, (_, group)) in row_groups.iter().enumerate() {
            let mut row_w = 0.0_f64;
            let mut row_h = 0.0_f64;
            let mut cells = Vec::with_capacity(group.len());
            for (col_idx, &idx) in group.iter().enumerate() {
                let a = &plan.assignments[idx];
                let settled = settled_rects.get(&a.window_id).copied().unwrap_or(a.target);
                let w = a.target.width.max(settled.width).ceil();
                let h = a.target.height.max(settled.height).ceil();
                if col_idx > 0 {
                    row_w += inner;
                }
                row_w += w;
                row_h = row_h.max(h);
                cells.push((idx, w, h));
            }
            if row_w > usable_w + 0.5 {
                all_rows_fit = false;
                break;
            }
            if row_idx > 0 {
                total_h += inner;
            }
            total_h += row_h;
            row_specs.push((row_h, cells));
        }

        if all_rows_fit && total_h <= usable_h + 0.5 {
            let mut updated = plan.assignments.clone();
            let mut cur_y = usable_y;
            for (row_idx, (row_h, cells)) in row_specs.iter().enumerate() {
                if row_idx > 0 {
                    cur_y += inner;
                }
                let mut cur_x = usable_x;
                for (col_idx, &(idx, w, h)) in cells.iter().enumerate() {
                    if col_idx > 0 {
                        cur_x += inner;
                    }
                    updated[idx].target = WindowRect {
                        x: cur_x,
                        y: cur_y,
                        width: w,
                        height: h,
                    };
                    cur_x += w;
                }
                cur_y += row_h;
            }
            return Some(updated);
        }
    }

    // Attempt 2: reduce columns to what fits with the app's observed minimum width/height
    // and partition display_frame into clean non-overlapping grid cells.
    let n = plan.assignments.len();
    let min_planned_w = plan
        .assignments
        .iter()
        .map(|a| a.target.width)
        .filter(|w| w.is_finite() && *w > 0.0)
        .fold(f64::INFINITY, f64::min);
    let max_cols = if min_clamped_w > 0.0 {
        ((usable_w + inner) / (min_clamped_w + inner))
            .floor()
            .max(1.0) as usize
    } else if min_planned_w.is_finite() && min_planned_w > 0.0 {
        ((usable_w + inner) / (min_planned_w + inner))
            .floor()
            .max(1.0) as usize
    } else {
        n.clamp(1, 6)
    };
    let cols = max_cols.min(n).clamp(1, u8::MAX as usize);
    let needed_rows = n.div_ceil(cols).max(1);
    let max_rows = if min_clamped_h > 0.0 {
        ((usable_h + inner) / (min_clamped_h + inner))
            .floor()
            .max(1.0) as usize
    } else {
        needed_rows
    };
    let rows = needed_rows.min(max_rows).clamp(1, u8::MAX as usize);
    let slot_count = cols * rows;

    let mut updated = plan.assignments.clone();
    for (idx, assignment) in updated.iter_mut().enumerate() {
        let slot_idx = idx % slot_count;
        let row = slot_idx / cols;
        let col = slot_idx % cols;
        if let Ok(rect) = compute_grid_cell_rect(
            display_frame,
            gaps,
            cols as u8,
            rows as u8,
            col as u8,
            row as u8,
            1,
            1,
        ) {
            assignment.slot_index = slot_idx;
            assignment.wrapped = idx >= slot_count;
            assignment.target = rect;
            assignment.slot_label = format!("R{} C{} ({cols}×{rows})", row + 1, col + 1);
        }
    }
    Some(updated)
}

pub const PINNED_TILE_DRIFT_TOLERANCE_PX: f64 = 3.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedTileWindow {
    pub window_id: String,
    pub locked_rect: WindowRect,
    pub desktop_id: String,
    pub app_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedTileState {
    pub layout_title: String,
    #[serde(default)]
    pub layout: Option<AppTileLayout>,
    #[serde(default)]
    pub source_desktop_id: Option<String>,
    pub entries: Vec<PinnedTileWindow>,
}

impl PinnedTileState {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn set_session(&mut self, layout_title: impl Into<String>, entries: Vec<PinnedTileWindow>) {
        let source_desktop_id = entries
            .first()
            .map(|entry| entry.desktop_id.trim().to_owned())
            .filter(|id| !id.is_empty());
        self.set_session_with_layout(layout_title, None, source_desktop_id, entries);
    }

    pub fn set_session_with_layout(
        &mut self,
        layout_title: impl Into<String>,
        layout: Option<AppTileLayout>,
        source_desktop_id: Option<String>,
        entries: Vec<PinnedTileWindow>,
    ) {
        if entries.is_empty() {
            self.clear();
            return;
        }
        self.layout_title = layout_title.into();
        self.layout = layout;
        self.source_desktop_id = source_desktop_id
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty());
        self.entries = entries;
    }

    pub fn detach_window(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.window_id != id);
        if self.entries.is_empty() {
            self.layout_title.clear();
            self.layout = None;
            self.source_desktop_id = None;
        }
        self.entries.len() != before
    }

    pub fn clear(&mut self) -> usize {
        let count = self.entries.len();
        self.entries.clear();
        self.layout_title.clear();
        self.layout = None;
        self.source_desktop_id = None;
        count
    }

    /// Prunes entries whose windows are no longer present in `live_windows`,
    /// preserving entries residing on temporarily inactive Spaces.
    pub fn prune_closed_windows(
        &mut self,
        live_windows: &[WindowInfo],
        live_desktops: &[DesktopInfo],
    ) -> usize {
        let before = self.entries.len();
        let live_ids: std::collections::HashSet<&str> =
            live_windows.iter().map(|w| w.id.as_str()).collect();
        self.entries.retain(|entry| {
            if live_ids.contains(entry.window_id.as_str()) {
                return true;
            }
            if entry.desktop_id.is_empty() || live_desktops.is_empty() {
                return false;
            }
            // Keep entry if its recorded Space currently exists but is inactive (user switched Spaces).
            live_desktops
                .iter()
                .any(|d| d.id == entry.desktop_id && !d.active && d.desktop_type != "fullscreen")
        });
        if self.entries.is_empty() {
            self.layout_title.clear();
            self.layout = None;
            self.source_desktop_id = None;
        }
        before - self.entries.len()
    }

    /// Returns locked entries whose live window bounds have drifted by more than
    /// `PINNED_TILE_DRIFT_TOLERANCE_PX` (> 3 px), skipping fullscreen, unpositionable,
    /// missing, or inactive-Space windows.
    pub fn detect_drifted_pinned_windows(
        &self,
        live_windows: &[WindowInfo],
        live_desktops: &[DesktopInfo],
    ) -> Vec<PinnedTileWindow> {
        let active_desktops = usable_active_desktops(live_desktops);
        let mut drifted = Vec::new();
        for entry in &self.entries {
            let Some(live) = live_windows.iter().find(|w| w.id == entry.window_id) else {
                continue;
            };
            if live.fullscreen || !live.positionable {
                continue;
            }
            let Some(actual) = live.bounds else {
                continue;
            };
            if window_is_on_inactive_space(live, live_desktops, &active_desktops) {
                continue;
            }
            if !entry.desktop_id.is_empty()
                && live_desktops
                    .iter()
                    .any(|d| d.id == entry.desktop_id && (!d.active || d.desktop_type == "fullscreen"))
            {
                continue;
            }
            let pos_drifted = (actual.x - entry.locked_rect.x).abs() > PINNED_TILE_DRIFT_TOLERANCE_PX
                || (actual.y - entry.locked_rect.y).abs() > PINNED_TILE_DRIFT_TOLERANCE_PX;
            let size_drifted = live.resizable
                && ((actual.width - entry.locked_rect.width).abs() > PINNED_TILE_DRIFT_TOLERANCE_PX
                    || (actual.height - entry.locked_rect.height).abs()
                        > PINNED_TILE_DRIFT_TOLERANCE_PX);
            if pos_drifted || size_drifted {
                drifted.push(entry.clone());
            }
        }
        drifted
    }
}

// ============================================================================
// One-Step Move Tiled Windows & Layout to Another Display
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DisplayMoveDirection {
    Next,
    Previous,
}

/// Returns usable active user desktops sorted deterministically by
/// `(frame.x, frame.y, screen_id, id)` with unique non-empty `screen_id`,
/// matching `usable_active_desktops` and `WindowPreset::NextDisplay`.
pub fn list_active_displays(desktops: &[DesktopInfo]) -> Vec<&DesktopInfo> {
    let mut active: Vec<&DesktopInfo> = desktops
        .iter()
        .filter(|desktop| {
            desktop.active
                && desktop.desktop_type != "fullscreen"
                && desktop.frame.width > 0.0
                && desktop.frame.height > 0.0
        })
        .collect();
    if active.is_empty() {
        active = desktops
            .iter()
            .filter(|desktop| {
                desktop.desktop_type != "fullscreen"
                    && desktop.frame.width > 0.0
                    && desktop.frame.height > 0.0
            })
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
    let mut seen_ids = HashSet::with_capacity(active.len());
    let mut seen_screens = HashSet::with_capacity(active.len());
    active.retain(|desktop| {
        if !seen_ids.insert(desktop.id.as_str()) {
            return false;
        }
        if desktop.screen_id.is_empty() {
            true
        } else {
            seen_screens.insert(desktop.screen_id.as_str())
        }
    });
    active
}

fn resolve_explicit_active_display<'a>(
    id: &str,
    desktops: &'a [DesktopInfo],
    active_displays: &[&'a DesktopInfo],
    role: &str,
) -> Result<&'a DesktopInfo> {
    if let Some(found) = active_displays.iter().copied().find(|d| d.id == id) {
        return Ok(found);
    }
    if let Some(found) = desktops.iter().find(|d| d.id == id) {
        if found.desktop_type == "fullscreen" {
            bail!("{role} display `{id}` is a fullscreen Space");
        }
        if !found.active {
            bail!("{role} display `{id}` is an inactive Space");
        }
        bail!("{role} display `{id}` is not a usable active display");
    }
    bail!("{role} display `{id}` is unavailable");
}

pub fn resolve_move_target_display<'a>(
    source_desktop_id: &str,
    desktops: &'a [DesktopInfo],
    direction: Option<DisplayMoveDirection>,
    explicit_target_desktop_id: Option<&str>,
) -> Result<&'a DesktopInfo> {
    let active_displays = list_active_displays(desktops);
    if active_displays.is_empty() {
        bail!("No active desktop display available");
    }
    if active_displays.len() < 2 {
        bail!("Only one active display is available");
    }

    let source_id = source_desktop_id.trim();
    let source_desktop = desktops
        .iter()
        .find(|d| !source_id.is_empty() && d.id == source_id);
    let source_idx = active_displays
        .iter()
        .position(|d| !source_id.is_empty() && d.id == source_id)
        .or_else(|| {
            source_desktop
                .filter(|src| !src.screen_id.is_empty())
                .and_then(|src| {
                    active_displays
                        .iter()
                        .position(|d| d.screen_id == src.screen_id)
                })
        });

    if let Some(tid) = explicit_target_desktop_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let target = resolve_explicit_active_display(tid, desktops, &active_displays, "Target")?;
        let is_same_display = target.id == source_id
            || source_idx.is_some_and(|idx| {
                let src = active_displays[idx];
                src.id == target.id
                    || (!src.screen_id.is_empty() && src.screen_id == target.screen_id)
            })
            || source_desktop.is_some_and(|src| {
                !src.screen_id.is_empty() && src.screen_id == target.screen_id
            });
        if is_same_display {
            bail!("Target display `{tid}` is the same as the source display");
        }
        return Ok(target);
    }

    let cur_idx = match source_idx {
        Some(idx) => idx,
        None if source_id.is_empty() => 0,
        None => bail!("Source display `{source_id}` is unavailable"),
    };

    let dir = direction.unwrap_or(DisplayMoveDirection::Next);
    let target_idx = match dir {
        DisplayMoveDirection::Next => (cur_idx + 1) % active_displays.len(),
        DisplayMoveDirection::Previous => {
            (cur_idx + active_displays.len() - 1) % active_displays.len()
        }
    };
    Ok(active_displays[target_idx])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveTiledSourceMode {
    PinnedLayout {
        layout: Option<AppTileLayout>,
        layout_title: String,
    },
    DisplayProportional,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MoveTiledPlan {
    pub source_desktop_id: String,
    pub target_desktop_id: String,
    pub target_screen_id: String,
    pub source_mode: MoveTiledSourceMode,
    pub layout: Option<AppTileLayout>,
    pub layout_title: String,
    pub preserve_lock: bool,
    pub assignments: Vec<AppTileAssignment>,
    pub skipped_fullscreen: usize,
    pub skipped_unpositionable: usize,
    pub wrapped_count: usize,
}

fn is_valid_rect(rect: WindowRect) -> bool {
    rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width > 0.0
        && rect.height > 0.0
}

fn map_axis_edge_rounded(
    rect_start: f64,
    rect_len: f64,
    src_start: f64,
    src_len: f64,
    dst_start: f64,
    dst_end: f64,
) -> (f64, f64) {
    let src_len = src_len.max(1.0);
    let dst_len = (dst_end - dst_start).max(1.0);
    let rect_len = rect_len.max(1.0);
    let rect_end = rect_start + rect_len;

    if rect_end <= src_start || rect_start >= src_start + src_len {
        let scaled_len = ((rect_len / src_len) * dst_len)
            .round()
            .clamp(1.0, dst_len);
        let pos = if rect_end <= src_start {
            dst_start
        } else {
            (dst_end - scaled_len).max(dst_start)
        };
        return (pos, scaled_len);
    }

    let rel0 = ((rect_start - src_start) / src_len).clamp(0.0, 1.0);
    let rel1 = ((rect_end - src_start) / src_len).clamp(rel0, 1.0);
    let mut p0 = (dst_start + rel0 * dst_len)
        .round()
        .clamp(dst_start, dst_end - 1.0);
    let mut p1 = (dst_start + rel1 * dst_len)
        .round()
        .clamp(dst_start + 1.0, dst_end);
    if p1 <= p0 {
        if p0 + 1.0 <= dst_end {
            p1 = p0 + 1.0;
        } else {
            p0 = (dst_end - 1.0).max(dst_start);
            p1 = dst_end;
        }
    }
    (p0, (p1 - p0).max(1.0))
}

fn map_rect_proportionally(
    rect: WindowRect,
    src: WindowRect,
    dst: WindowRect,
    resizable: bool,
) -> WindowRect {
    let dst_x0 = dst.x.round();
    let dst_y0 = dst.y.round();
    let dst_x1 = (dst.x + dst.width).round().max(dst_x0 + 1.0);
    let dst_y1 = (dst.y + dst.height).round().max(dst_y0 + 1.0);
    let dst_w = dst_x1 - dst_x0;
    let dst_h = dst_y1 - dst_y0;

    if !resizable {
        let src_w = src.width.max(1.0);
        let src_h = src.height.max(1.0);
        let rel_x = ((rect.x - src.x) / src_w).clamp(0.0, 1.0);
        let rel_y = ((rect.y - src.y) / src_h).clamp(0.0, 1.0);
        let width = rect.width.round().max(1.0);
        let height = rect.height.round().max(1.0);
        let max_x = dst_x0 + (dst_w - width).max(0.0);
        let max_y = dst_y0 + (dst_h - height).max(0.0);
        let x = (dst_x0 + rel_x * dst_w).round().clamp(dst_x0, max_x);
        let y = (dst_y0 + rel_y * dst_h).round().clamp(dst_y0, max_y);
        return WindowRect {
            x,
            y,
            width,
            height,
        };
    }

    let (x, width) = map_axis_edge_rounded(
        rect.x,
        rect.width,
        src.x,
        src.width,
        dst_x0,
        dst_x1,
    );
    let (y, height) = map_axis_edge_rounded(
        rect.y,
        rect.height,
        src.y,
        src.height,
        dst_y0,
        dst_y1,
    );
    WindowRect {
        x,
        y,
        width,
        height,
    }
}

fn fullscreen_window_on_source_display(
    window: &WindowInfo,
    source_desktop: &DesktopInfo,
    desktops: &[DesktopInfo],
    active_owned: &[DesktopInfo],
) -> bool {
    if window.desktop_id == source_desktop.id {
        return true;
    }
    if !window.desktop_id.is_empty() {
        if let Some(win_desktop) = desktops.iter().find(|d| d.id == window.desktop_id) {
            return !win_desktop.screen_id.is_empty()
                && win_desktop.screen_id == source_desktop.screen_id;
        }
        return false;
    }
    active_owned
        .get(resolve_desktop_index(window, active_owned))
        .is_some_and(|d| d.id == source_desktop.id)
}

fn pinned_entry_source_rect(
    entry: &PinnedTileWindow,
    window: &WindowInfo,
    source_frame: WindowRect,
) -> Option<WindowRect> {
    if !window.resizable {
        return window
            .bounds
            .filter(|r| is_valid_rect(*r))
            .or_else(|| is_valid_rect(entry.locked_rect).then_some(entry.locked_rect));
    }
    if is_valid_rect(entry.locked_rect) && entry.locked_rect.overlap_area(&source_frame) > 0.0 {
        Some(entry.locked_rect)
    } else {
        window
            .bounds
            .filter(|r| is_valid_rect(*r))
            .or_else(|| is_valid_rect(entry.locked_rect).then_some(entry.locked_rect))
    }
}

fn make_undo_snapshot(window: &WindowInfo, source_desktop_id: &str) -> UndoSnapshot {
    UndoSnapshot {
        desktop_id: if !window.desktop_id.is_empty() {
            window.desktop_id.clone()
        } else {
            source_desktop_id.to_owned()
        },
        bounds: match window.bounds {
            Some(rect) => SavedBounds::Rect(rect),
            None => SavedBounds::Fullscreen,
        },
    }
}

pub fn plan_move_tiled_windows_to_display(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    pinned: Option<&PinnedTileState>,
    explicit_source_desktop_id: Option<&str>,
    direction: Option<DisplayMoveDirection>,
    explicit_target_desktop_id: Option<&str>,
    gaps: WindowGaps,
) -> Result<MoveTiledPlan> {
    let active_displays = list_active_displays(desktops);
    if active_displays.is_empty() {
        bail!("No active desktop display available");
    }
    if active_displays.len() < 2 {
        bail!("Only one active display is available");
    }
    let active_owned: Vec<DesktopInfo> = active_displays.iter().map(|d| (*d).clone()).collect();

    let explicit_source = if let Some(src_id) = explicit_source_desktop_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(resolve_explicit_active_display(
            src_id,
            desktops,
            &active_displays,
            "Source",
        )?)
    } else {
        None
    };

    // Case A: Active Pinned Tile Session exists on the source display.
    if let Some(pinned_state) = pinned.filter(|state| !state.is_empty()) {
        let mut seen_ids = HashSet::with_capacity(pinned_state.entries.len());
        let mut live_pinned: Vec<(&PinnedTileWindow, &WindowInfo)> =
            Vec::with_capacity(pinned_state.entries.len());
        for entry in &pinned_state.entries {
            let id = entry.window_id.trim();
            if id.is_empty() || !seen_ids.insert(id) {
                continue;
            }
            if let Some(win) = windows
                .iter()
                .find(|w| w.id == id && !is_xcast_self_window(w))
            {
                live_pinned.push((entry, win));
            }
        }

        let is_movable_pinned_on =
            |entry: &PinnedTileWindow, win: &WindowInfo, desktop: &DesktopInfo| -> bool {
                if win.fullscreen
                    || !win.positionable
                    || window_is_on_inactive_space(win, desktops, &active_owned)
                    || !window_on_target_desktop(win, desktop, desktops, &active_owned)
                {
                    return false;
                }
                if pinned_state.layout.is_none() {
                    pinned_entry_source_rect(entry, win, desktop.frame).is_some()
                } else {
                    true
                }
            };

        let pinned_source = if let Some(explicit) = explicit_source {
            live_pinned
                .iter()
                .any(|(entry, win)| is_movable_pinned_on(entry, win, explicit))
                .then_some(explicit)
        } else {
            pinned_state
                .source_desktop_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|sid| active_displays.iter().copied().find(|d| d.id == sid))
                .filter(|src| {
                    live_pinned
                        .iter()
                        .any(|(entry, win)| is_movable_pinned_on(entry, win, src))
                })
                .or_else(|| {
                    live_pinned.iter().find_map(|(entry, win)| {
                        if win.fullscreen
                            || !win.positionable
                            || window_is_on_inactive_space(win, desktops, &active_owned)
                        {
                            return None;
                        }
                        let candidate =
                            active_displays[resolve_desktop_index(win, &active_owned)];
                        is_movable_pinned_on(entry, win, candidate).then_some(candidate)
                    })
                })
        };

        if let Some(source_desktop) = pinned_source {
            let target_desktop = resolve_move_target_display(
                &source_desktop.id,
                desktops,
                direction,
                explicit_target_desktop_id,
            )?;
            validate_frame(source_desktop.frame)?;
            validate_frame(target_desktop.frame)?;

            let mut movable_pinned: Vec<(&PinnedTileWindow, &WindowInfo)> =
                Vec::with_capacity(live_pinned.len());
            let mut skipped_fullscreen = 0usize;
            let mut skipped_unpositionable = 0usize;

            for (entry, win) in live_pinned {
                if win.fullscreen {
                    if fullscreen_window_on_source_display(
                        win,
                        source_desktop,
                        desktops,
                        &active_owned,
                    ) {
                        skipped_fullscreen += 1;
                    }
                    continue;
                }
                if window_is_on_inactive_space(win, desktops, &active_owned)
                    || !window_on_target_desktop(win, source_desktop, desktops, &active_owned)
                {
                    continue;
                }
                if !win.positionable {
                    skipped_unpositionable += 1;
                    continue;
                }
                if pinned_state.layout.is_none()
                    && pinned_entry_source_rect(entry, win, source_desktop.frame).is_none()
                {
                    skipped_unpositionable += 1;
                    continue;
                }
                movable_pinned.push((entry, win));
            }

            if !movable_pinned.is_empty() {
                if let Some(layout) = pinned_state.layout {
                    let ordered_live_pinned_ids: Vec<String> = movable_pinned
                        .iter()
                        .map(|(_, win)| win.id.clone())
                        .collect();
                    let mut tile_plan = plan_specific_windows_tiling(
                        windows,
                        desktops,
                        &ordered_live_pinned_ids,
                        Some(&target_desktop.id),
                        layout,
                        gaps,
                    )?;
                    for assignment in &mut tile_plan.assignments {
                        assignment.desktop_id = Some(target_desktop.id.clone());
                        if assignment.previous.desktop_id.is_empty() {
                            assignment.previous.desktop_id = source_desktop.id.clone();
                        }
                    }
                    let layout_title = if !pinned_state.layout_title.trim().is_empty() {
                        pinned_state.layout_title.clone()
                    } else {
                        layout.title()
                    };
                    return Ok(MoveTiledPlan {
                        source_desktop_id: source_desktop.id.clone(),
                        target_desktop_id: target_desktop.id.clone(),
                        target_screen_id: target_desktop.screen_id.clone(),
                        source_mode: MoveTiledSourceMode::PinnedLayout {
                            layout: Some(layout),
                            layout_title: layout_title.clone(),
                        },
                        layout: Some(layout),
                        layout_title,
                        preserve_lock: true,
                        assignments: tile_plan.assignments,
                        skipped_fullscreen: skipped_fullscreen + tile_plan.skipped_fullscreen,
                        skipped_unpositionable: skipped_unpositionable
                            + tile_plan.skipped_unpositionable,
                        wrapped_count: tile_plan.wrapped_count,
                    });
                }

                let mut assignments = Vec::with_capacity(movable_pinned.len());
                for (idx, (entry, win)) in movable_pinned.iter().enumerate() {
                    let src_rect = pinned_entry_source_rect(entry, win, source_desktop.frame)
                        .expect("validated source rect");
                    let target = map_rect_proportionally(
                        src_rect,
                        source_desktop.frame,
                        target_desktop.frame,
                        win.resizable,
                    );
                    assignments.push(AppTileAssignment {
                        window_id: win.id.clone(),
                        window_title: win.title.clone(),
                        slot_index: idx,
                        slot_label: format!("Pinned #{}", idx + 1),
                        desktop_id: Some(target_desktop.id.clone()),
                        previous: make_undo_snapshot(win, &source_desktop.id),
                        target,
                        resizable: win.resizable,
                        wrapped: false,
                    });
                }
                let layout_title = if !pinned_state.layout_title.trim().is_empty() {
                    pinned_state.layout_title.clone()
                } else {
                    "Pinned Layout".to_owned()
                };
                return Ok(MoveTiledPlan {
                    source_desktop_id: source_desktop.id.clone(),
                    target_desktop_id: target_desktop.id.clone(),
                    target_screen_id: target_desktop.screen_id.clone(),
                    source_mode: MoveTiledSourceMode::PinnedLayout {
                        layout: None,
                        layout_title: layout_title.clone(),
                    },
                    layout: None,
                    layout_title,
                    preserve_lock: true,
                    assignments,
                    skipped_fullscreen,
                    skipped_unpositionable,
                    wrapped_count: 0,
                });
            }
        }
    }

    // Case B: No active pinned tile session on the source display (Unlocked Proportional Fallback).
    let source_desktop = if let Some(explicit) = explicit_source {
        explicit
    } else if let Some(active_win) = windows.iter().find(|w| {
        w.active
            && !is_xcast_self_window(w)
            && !w.fullscreen
            && !window_is_on_inactive_space(w, desktops, &active_owned)
    }) {
        active_displays[resolve_desktop_index(active_win, &active_owned)]
    } else if let Some(with_movable) = active_displays.iter().copied().find(|display| {
        windows.iter().any(|w| {
            !is_xcast_self_window(w)
                && !w.fullscreen
                && w.positionable
                && w.bounds.is_some_and(is_valid_rect)
                && window_on_target_desktop(w, display, desktops, &active_owned)
        })
    }) {
        with_movable
    } else if let Some(with_any) = active_displays.iter().copied().find(|display| {
        windows.iter().any(|w| {
            !is_xcast_self_window(w)
                && ((w.fullscreen
                    && fullscreen_window_on_source_display(w, display, desktops, &active_owned))
                    || window_on_target_desktop(w, display, desktops, &active_owned))
        })
    }) {
        with_any
    } else {
        active_displays[0]
    };

    let target_desktop = resolve_move_target_display(
        &source_desktop.id,
        desktops,
        direction,
        explicit_target_desktop_id,
    )?;
    validate_frame(source_desktop.frame)?;
    validate_frame(target_desktop.frame)?;

    let mut eligible: Vec<&WindowInfo> = Vec::new();
    let mut skipped_fullscreen = 0usize;
    let mut skipped_unpositionable = 0usize;

    for window in windows {
        if is_xcast_self_window(window) {
            continue;
        }
        if window.fullscreen {
            if fullscreen_window_on_source_display(window, source_desktop, desktops, &active_owned)
            {
                skipped_fullscreen += 1;
            }
            continue;
        }
        if window_is_on_inactive_space(window, desktops, &active_owned) {
            continue;
        }
        if !window_on_target_desktop(window, source_desktop, desktops, &active_owned) {
            continue;
        }
        if !window.positionable || !window.bounds.is_some_and(is_valid_rect) {
            skipped_unpositionable += 1;
            continue;
        }
        eligible.push(window);
    }

    if eligible.is_empty() {
        if skipped_fullscreen > 0 || skipped_unpositionable > 0 {
            bail!(
                "No movable windows on display `{}` ({skipped_fullscreen} fullscreen, {skipped_unpositionable} unpositionable skipped)",
                source_desktop.id
            );
        }
        bail!("No movable windows found on display `{}`", source_desktop.id);
    }

    sort_windows_for_tiling(&mut eligible);

    let mut assignments = Vec::with_capacity(eligible.len());
    for (idx, window) in eligible.iter().enumerate() {
        let src_rect = window.bounds.expect("validated bounds");
        let target = map_rect_proportionally(
            src_rect,
            source_desktop.frame,
            target_desktop.frame,
            window.resizable,
        );
        assignments.push(AppTileAssignment {
            window_id: window.id.clone(),
            window_title: window.title.clone(),
            slot_index: idx,
            slot_label: format!("Window #{}", idx + 1),
            desktop_id: Some(target_desktop.id.clone()),
            previous: make_undo_snapshot(window, &source_desktop.id),
            target,
            resizable: window.resizable,
            wrapped: false,
        });
    }

    Ok(MoveTiledPlan {
        source_desktop_id: source_desktop.id.clone(),
        target_desktop_id: target_desktop.id.clone(),
        target_screen_id: target_desktop.screen_id.clone(),
        source_mode: MoveTiledSourceMode::DisplayProportional,
        layout: None,
        layout_title: "Display Layout".to_owned(),
        preserve_lock: false,
        assignments,
        skipped_fullscreen,
        skipped_unpositionable,
        wrapped_count: 0,
    })
}

pub fn parse_display_move_query(
    raw: &str,
    desktops: &[DesktopInfo],
    source_desktop_id: &str,
) -> Option<String> {
    let normalized = normalize_query_text(raw);
    if normalized.is_empty() {
        return None;
    }
    let active = list_active_displays(desktops);
    if active.len() < 2 {
        return None;
    }

    match normalized.as_str() {
        "next" | "next display" | "next-display" | "other" | "other display" => {
            return resolve_move_target_display(
                source_desktop_id,
                desktops,
                Some(DisplayMoveDirection::Next),
                None,
            )
            .ok()
            .map(|d| d.id.clone());
        }
        "prev" | "previous" | "prev display" | "previous display" | "prev-display"
        | "previous-display" => {
            return resolve_move_target_display(
                source_desktop_id,
                desktops,
                Some(DisplayMoveDirection::Previous),
                None,
            )
            .ok()
            .map(|d| d.id.clone());
        }
        _ => {}
    }

    let is_valid_target = |candidate: &DesktopInfo| -> bool {
        resolve_move_target_display(source_desktop_id, desktops, None, Some(&candidate.id)).is_ok()
    };

    if let Some(exact) = active.iter().copied().find(|d| {
        d.id.eq_ignore_ascii_case(&normalized)
            || (!d.screen_id.is_empty() && d.screen_id.eq_ignore_ascii_case(&normalized))
    }) {
        return is_valid_target(exact).then(|| exact.id.clone());
    }

    for prefix in [
        "display ",
        "display-",
        "screen ",
        "screen-",
        "monitor ",
        "monitor-",
        "#",
    ] {
        if let Some(rest) = normalized.strip_prefix(prefix) {
            if let Ok(index) = rest.trim().parse::<usize>() {
                if index == 0 || index > active.len() {
                    return None;
                }
                let candidate = active[index - 1];
                return is_valid_target(candidate).then(|| candidate.id.clone());
            }
        }
    }

    if normalized.chars().all(|c| c.is_ascii_digit()) {
        let num = normalized.parse::<usize>().ok()?;
        if num == 0 {
            return None;
        }
        if num <= active.len() {
            let candidate = active[num - 1];
            return is_valid_target(candidate).then(|| candidate.id.clone());
        }
        if num >= 100 {
            return active
                .iter()
                .copied()
                .find(|d| {
                    if !is_valid_target(d) {
                        return false;
                    }
                    let w = d.frame.width.round() as usize;
                    let h = d.frame.height.round() as usize;
                    w == num || h == num || format!("{w}x{h}").contains(&normalized)
                })
                .map(|d| d.id.clone());
        }
        return None;
    }

    let compact = normalized.replace(' ', "");
    let query_tokens: Vec<&str> = normalized
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '·' | ','))
        .filter(|tok| !tok.is_empty())
        .collect();
    active
        .iter()
        .copied()
        .enumerate()
        .find(|(idx, d)| {
            if !is_valid_target(d) {
                return false;
            }
            let w = d.frame.width.round() as i64;
            let h = d.frame.height.round() as i64;
            let res = format!("{w}x{h}");
            let id_lower = d.id.to_lowercase();
            let screen_lower = d.screen_id.to_lowercase();
            let full_label = format!("display {} {res} {id_lower} {screen_lower}", idx + 1);
            id_lower.contains(&normalized)
                || screen_lower.contains(&normalized)
                || res.contains(&compact)
                || (query_tokens.len() > 1
                    && query_tokens.iter().all(|tok| full_label.contains(tok)))
        })
        .map(|(_, d)| d.id.clone())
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

    fn app_window(
        id: &str,
        app_name: &str,
        bundle_id: &str,
        desktop_id: &str,
        active: bool,
        bounds: WindowRect,
    ) -> WindowInfo {
        WindowInfo {
            id: id.to_owned(),
            active,
            title: format!("{app_name} {id}"),
            app_name: app_name.to_owned(),
            app_path: format!("/Applications/{app_name}.app"),
            bundle_id: bundle_id.to_owned(),
            desktop_id: desktop_id.to_owned(),
            fullscreen: false,
            positionable: true,
            resizable: true,
            fullscreen_settable: true,
            bounds: Some(bounds),
        }
    }

    #[test]
    fn grid_cell_rect_is_pixel_exact_with_zero_seams_and_overlaps_across_all_grids() {
        let frames = [
            WindowRect {
                x: 0.0,
                y: 25.0,
                width: 1920.0,
                height: 1055.0,
            },
            WindowRect {
                x: -2560.0,
                y: -900.0,
                width: 1730.0,
                height: 1091.0,
            },
            WindowRect {
                x: 13.0,
                y: 37.0,
                width: 1367.0,
                height: 769.0,
            },
        ];
        let grids: &[(u8, u8)] = &[
            (2, 1),
            (1, 2),
            (2, 2),
            (3, 1),
            (1, 3),
            (4, 1),
            (5, 1),
            (3, 2),
            (2, 3),
            (4, 2),
            (2, 4),
            (3, 3),
            (5, 2),
            (2, 5),
            (4, 3),
            (3, 4),
            (6, 2),
            (6, 6),
        ];
        let gap_cases = [
            WindowGaps { outer: 0, inner: 0 },
            WindowGaps {
                outer: 12,
                inner: 10,
            },
            WindowGaps {
                outer: 13,
                inner: 7,
            },
        ];

        for frame in frames {
            for gaps in gap_cases {
                for &(cols, rows) in grids {
                    let mut cells = Vec::with_capacity(usize::from(cols) * usize::from(rows));
                    for r in 0..rows {
                        for c in 0..cols {
                            let rect =
                                compute_grid_cell_rect(frame, gaps, cols, rows, c, r, 1, 1)
                                    .unwrap();
                            assert!(rect.width >= 1.0 && rect.height >= 1.0);
                            assert_eq!(rect.x, rect.x.round());
                            assert_eq!(rect.y, rect.y.round());
                            assert_eq!(rect.width, rect.width.round());
                            assert_eq!(rect.height, rect.height.round());
                            cells.push((c, r, rect));
                        }
                    }

                    let outer = f64::from(gaps.outer);
                    let inner = f64::from(gaps.inner);
                    let at = |c: u8, r: u8| -> WindowRect {
                        cells[usize::from(r) * usize::from(cols) + usize::from(c)].2
                    };

                    // Perimeter margins exact.
                    for r in 0..rows {
                        assert_eq!(at(0, r).x, frame.x + outer);
                        let last = at(cols - 1, r);
                        assert_eq!(last.x + last.width, frame.x + frame.width - outer);
                    }
                    for c in 0..cols {
                        assert_eq!(at(c, 0).y, frame.y + outer);
                        let last = at(c, rows - 1);
                        assert_eq!(last.y + last.height, frame.y + frame.height - outer);
                    }

                    // Adjacent gaps exact (zero seams when inner == 0).
                    for r in 0..rows {
                        for c in 0..(cols - 1) {
                            let left = at(c, r);
                            let right = at(c + 1, r);
                            assert_eq!(right.x - (left.x + left.width), inner);
                        }
                    }
                    for c in 0..cols {
                        for r in 0..(rows - 1) {
                            let top = at(c, r);
                            let bottom = at(c, r + 1);
                            assert_eq!(bottom.y - (top.y + top.height), inner);
                        }
                    }

                    // Zero overlaps between any two distinct cells.
                    for i in 0..cells.len() {
                        for j in (i + 1)..cells.len() {
                            assert_eq!(cells[i].2.overlap_area(&cells[j].2), 0.0);
                        }
                    }
                }
            }
        }

        // Spanned cell (first 2/3 + last 1/3) maintains exact inner gap & outer bounds.
        let frame = WindowRect {
            x: 0.0,
            y: 25.0,
            width: 1730.0,
            height: 1091.0,
        };
        let gaps = WindowGaps {
            outer: 11,
            inner: 9,
        };
        let two_thirds = compute_grid_cell_rect(frame, gaps, 3, 1, 0, 0, 2, 1).unwrap();
        let last_third = compute_grid_cell_rect(frame, gaps, 3, 1, 2, 0, 1, 1).unwrap();
        assert_eq!(two_thirds.x, 11.0);
        assert_eq!(last_third.x - (two_thirds.x + two_thirds.width), 9.0);
        assert_eq!(last_third.x + last_third.width, 1730.0 - 11.0);
    }

    #[test]
    fn grid_cell_rect_clamps_gaps_on_tiny_screens_and_validates_bounds() {
        let tiny = WindowRect {
            x: 10.0,
            y: 20.0,
            width: 50.0,
            height: 40.0,
        };
        let huge_gaps = WindowGaps {
            outer: 64,
            inner: 64,
        };
        let mut cells = Vec::new();
        for r in 0..6 {
            for c in 0..6 {
                let rect = compute_grid_cell_rect(tiny, huge_gaps, 6, 6, c, r, 1, 1).unwrap();
                assert!(rect.width >= 1.0 && rect.height >= 1.0);
                assert!(rect.x >= tiny.x);
                assert!(rect.y >= tiny.y);
                assert!(rect.x + rect.width <= tiny.x + tiny.width);
                assert!(rect.y + rect.height <= tiny.y + tiny.height);
                cells.push(rect);
            }
        }
        for i in 0..cells.len() {
            for j in (i + 1)..cells.len() {
                assert_eq!(cells[i].overlap_area(&cells[j]), 0.0);
            }
        }

        // Ultra-tiny screen smaller than column count still produces >= 1px cells without panic.
        let micro = WindowRect {
            x: 0.0,
            y: 0.0,
            width: 3.0,
            height: 2.0,
        };
        for r in 0..4 {
            for c in 0..5 {
                let rect = compute_grid_cell_rect(micro, huge_gaps, 5, 4, c, r, 1, 1).unwrap();
                assert!(rect.width >= 1.0 && rect.height >= 1.0);
            }
        }

        // Bounds validation failures.
        let ok_frame = WindowRect {
            x: 0.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0,
        };
        let gaps = WindowGaps::default();
        assert!(compute_grid_cell_rect(ok_frame, gaps, 0, 2, 0, 0, 1, 1).is_err());
        assert!(compute_grid_cell_rect(ok_frame, gaps, 2, 0, 0, 0, 1, 1).is_err());
        assert!(compute_grid_cell_rect(ok_frame, gaps, 2, 2, 0, 0, 0, 1).is_err());
        assert!(compute_grid_cell_rect(ok_frame, gaps, 2, 2, 0, 0, 1, 0).is_err());
        assert!(compute_grid_cell_rect(ok_frame, gaps, 2, 2, 2, 0, 1, 1).is_err());
        assert!(compute_grid_cell_rect(ok_frame, gaps, 2, 2, 1, 0, 2, 1).is_err());
        assert!(compute_grid_cell_rect(ok_frame, gaps, 2, 2, 0, 1, 1, 2).is_err());
        assert!(compute_grid_cell_rect(ok_frame, gaps, 2, 2, u8::MAX, 0, 2, 1).is_err());
        assert!(compute_grid_cell_rect(
            WindowRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 900.0,
            },
            gaps,
            2,
            2,
            0,
            0,
            1,
            1,
        )
        .is_err());
        assert!(compute_grid_cell_rect(
            WindowRect {
                x: f64::NAN,
                y: 0.0,
                width: 1000.0,
                height: 900.0,
            },
            gaps,
            2,
            2,
            0,
            0,
            1,
            1,
        )
        .is_err());
    }

    #[test]
    fn compute_grid_cell_target_enforces_macos_spaces_safety_and_multi_display() {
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
            desktop("space:10", "disp-B", true, "user", frame_b),
            desktop("space:11", "disp-B", false, "user", frame_b),
        ];
        let win = app_window(
            "10:1",
            "Google Chrome",
            "com.google.Chrome",
            "space:1",
            true,
            WindowRect {
                x: 100.0,
                y: 100.0,
                width: 700.0,
                height: 500.0,
            },
        );
        let cell = GridCellSpec::new(4, 2, 2, 0).unwrap();
        let gaps = WindowGaps {
            outer: 12,
            inner: 8,
        };

        // Default (None) stays on disp-A without emitting desktop_id.
        let local = compute_grid_cell_target(&win, &desktops, gaps, cell, None).unwrap();
        assert_eq!(local.desktop_id, None);
        assert_eq!(
            local.rect,
            compute_grid_cell_spec_rect(frame_a, gaps, cell).unwrap()
        );

        // Explicit same desktop_id avoids redundant Space move.
        let same = compute_grid_cell_target(&win, &desktops, gaps, cell, Some("space:1")).unwrap();
        assert_eq!(same.desktop_id, None);
        assert_eq!(same.rect, local.rect);

        // Cross-display move between two active displays succeeds and targets disp-B frame.
        let other_disp =
            compute_grid_cell_target(&win, &desktops, gaps, cell, Some("space:10")).unwrap();
        assert_eq!(other_disp.desktop_id.as_deref(), Some("space:10"));
        assert_eq!(
            other_disp.rect,
            compute_grid_cell_spec_rect(frame_b, gaps, cell).unwrap()
        );

        // Cross-Space on same screen or inactive Space on another screen is rejected.
        assert!(compute_grid_cell_target(&win, &desktops, gaps, cell, Some("space:2")).is_err());
        assert!(compute_grid_cell_target(&win, &desktops, gaps, cell, Some("space:3")).is_err());
        assert!(compute_grid_cell_target(&win, &desktops, gaps, cell, Some("space:11")).is_err());
        assert!(compute_grid_cell_target(&win, &desktops, gaps, cell, Some("space:999")).is_err());

        // Window sitting on an inactive Space cannot be cross-Space moved to active space.
        let inactive_win = app_window(
            "10:2",
            "Google Chrome",
            "com.google.Chrome",
            "space:2",
            false,
            WindowRect {
                x: 100.0,
                y: 100.0,
                width: 700.0,
                height: 500.0,
            },
        );
        assert!(
            compute_grid_cell_target(&inactive_win, &desktops, gaps, cell, Some("space:1"))
                .is_err()
        );
        assert!(
            compute_grid_cell_target(&inactive_win, &desktops, gaps, cell, Some("space:10"))
                .is_err()
        );

        // Fullscreen / unpositionable / non-resizable rejected.
        let mut fs = win.clone();
        fs.fullscreen = true;
        assert!(compute_grid_cell_target(&fs, &desktops, gaps, cell, None).is_err());
        let mut unpos = win.clone();
        unpos.positionable = false;
        assert!(compute_grid_cell_target(&unpos, &desktops, gaps, cell, None).is_err());
        let mut unres = win;
        unres.resizable = false;
        assert!(compute_grid_cell_target(&unres, &desktops, gaps, cell, None).is_err());
    }

    #[test]
    fn grid_position_slot_catalog_and_parser_cover_all_layouts_and_queries() {
        let expected_counts = [
            (AppTileLayout::HalvesHorizontal, 2usize),
            (AppTileLayout::HalvesVertical, 2),
            (AppTileLayout::Quarters, 4),
            (AppTileLayout::ThirdsHorizontal, 3),
            (AppTileLayout::ThirdsVertical, 3),
            (AppTileLayout::FourthsHorizontal, 4),
            (AppTileLayout::FifthsHorizontal, 5),
            (AppTileLayout::Sixths, 6),
            (AppTileLayout::SixthsVertical, 6),
            (AppTileLayout::Eighths, 8),
            (AppTileLayout::EighthsVertical, 8),
            (AppTileLayout::Ninths, 9),
            (AppTileLayout::Tenths, 10),
            (AppTileLayout::TenthsVertical, 10),
            (AppTileLayout::Twelfths, 12),
            (AppTileLayout::TwelfthsVertical, 12),
            (AppTileLayout::CustomGrid { cols: 6, rows: 2 }, 12),
            (AppTileLayout::CustomGrid { cols: 6, rows: 6 }, 36),
            (AppTileLayout::CustomGrid { cols: 1, rows: 1 }, 1),
        ];
        for (layout, expected) in expected_counts {
            let slots = grid_position_slots_for_layout(layout);
            assert_eq!(slots.len(), expected, "slot count mismatch for {layout:?}");
            let mut ids = HashSet::new();
            for (idx, slot) in slots.iter().enumerate() {
                assert_eq!(slot.index, idx);
                assert_eq!(slot.layout, layout);
                assert!(ids.insert(slot.id.clone()));
                assert!(slot.cell.validate().is_ok());
                assert!(!slot.label.is_empty());
            }
        }
        assert!(grid_position_slots_for_layout(AppTileLayout::AutoGrid).is_empty());
        assert!(grid_position_slots_for_layout(AppTileLayout::Cascade).is_empty());
        assert!(grid_position_slots_for_layout(AppTileLayout::CustomGrid { cols: 7, rows: 2 })
            .is_empty());

        // Exact human-readable labels & concise query parsing.
        let (layout, cell, label) = parse_grid_position("quarters 1").unwrap();
        assert_eq!(layout, AppTileLayout::Quarters);
        assert_eq!(cell, GridCellSpec::new(2, 2, 0, 0).unwrap());
        assert_eq!(label, "Top-Left Quarter");

        let (layout, cell, label) = parse_grid_position("bottom-right quarter").unwrap();
        assert_eq!(layout, AppTileLayout::Quarters);
        assert_eq!(cell, GridCellSpec::new(2, 2, 1, 1).unwrap());
        assert_eq!(label, "Bottom-Right Quarter");

        let (layout, cell, label) = parse_grid_position("eighths 3").unwrap();
        assert_eq!(layout, AppTileLayout::Eighths);
        assert_eq!(cell, GridCellSpec::new(4, 2, 2, 0).unwrap());
        assert_eq!(label, "Top Row · Col 3/4 (Eighth #3)");

        let (layout, cell, label) = parse_grid_position("tenths 10").unwrap();
        assert_eq!(layout, AppTileLayout::Tenths);
        assert_eq!(cell, GridCellSpec::new(5, 2, 4, 1).unwrap());
        assert_eq!(label, "Bottom Row · Col 5/5 (Tenth #10)");

        let (layout, cell, label) = parse_grid_position("4x2 2,3").unwrap();
        assert_eq!(layout, AppTileLayout::Eighths);
        assert_eq!(cell, GridCellSpec::new(4, 2, 2, 1).unwrap());
        assert_eq!(label, "Bottom Row · Col 3/4 (Eighth #7)");

        let (layout, cell, label) = parse_grid_position("5x2 7").unwrap();
        assert_eq!(layout, AppTileLayout::Tenths);
        assert_eq!(cell, GridCellSpec::new(5, 2, 1, 1).unwrap());
        assert_eq!(label, "Bottom Row · Col 2/5 (Tenth #7)");

        let (layout, cell, label) = parse_grid_position("thirds 2").unwrap();
        assert_eq!(layout, AppTileLayout::ThirdsHorizontal);
        assert_eq!(cell, GridCellSpec::new(3, 1, 1, 0).unwrap());
        assert_eq!(label, "Center Third");

        let (layout, cell, label) = parse_grid_position("sixths 5").unwrap();
        assert_eq!(layout, AppTileLayout::Sixths);
        assert_eq!(cell, GridCellSpec::new(3, 2, 1, 1).unwrap());
        assert_eq!(label, "Bottom-Center Sixth");

        let (layout, cell, label) = parse_grid_position("halves left").unwrap();
        assert_eq!(layout, AppTileLayout::HalvesHorizontal);
        assert_eq!(cell, GridCellSpec::new(2, 1, 0, 0).unwrap());
        assert_eq!(label, "Left Half");

        let (layout, cell, label) = parse_grid_position("halves right").unwrap();
        assert_eq!(layout, AppTileLayout::HalvesHorizontal);
        assert_eq!(cell, GridCellSpec::new(2, 1, 1, 0).unwrap());
        assert_eq!(label, "Right Half");

        // Extra variants: vertical halves, Unicode multiplication sign, labeled coords, custom 6x2, 3x4.
        assert_eq!(
            parse_grid_position("halves top").unwrap().0,
            AppTileLayout::HalvesVertical
        );
        assert_eq!(
            parse_grid_position("4×2 r2c3").unwrap().1,
            GridCellSpec::new(4, 2, 2, 1).unwrap()
        );
        assert_eq!(
            parse_grid_position("4x2 row 2, col 3").unwrap().1,
            GridCellSpec::new(4, 2, 2, 1).unwrap()
        );
        assert_eq!(
            parse_grid_position("6x2 12").unwrap().1,
            GridCellSpec::new(6, 2, 5, 1).unwrap()
        );
        assert_eq!(
            parse_grid_position("3x4 12").unwrap().0,
            AppTileLayout::TwelfthsVertical
        );
        assert_eq!(
            parse_grid_position("eighths #3").unwrap().1,
            GridCellSpec::new(4, 2, 2, 0).unwrap()
        );

        // Invalid queries return None.
        for bad in [
            "",
            "quarters",
            "quarters 0",
            "quarters 5",
            "eighths 9",
            "tenths 11",
            "4x2 0,1",
            "4x2 3,1",
            "4x2 2,5",
            "7x2 1",
            "nonsense 1",
        ] {
            assert_eq!(parse_grid_position(bad), None, "expected None for `{bad}`");
        }
    }

    #[test]
    fn app_tile_layout_metadata_aliases_and_auto_grid_dimensions() {
        let mut ids = HashSet::new();
        for &layout in AppTileLayout::BUILTIN_ALL {
            let id = layout.id();
            assert!(ids.insert(id.clone()), "duplicate layout id {id}");
            assert!(!layout.title().is_empty());
            assert!(!layout.subtitle().is_empty());
            assert!(!layout.keywords().is_empty());
            assert_eq!(AppTileLayout::parse(&id), Some(layout));
        }

        let alias_cases = [
            ("auto", AppTileLayout::AutoGrid),
            ("halves", AppTileLayout::HalvesHorizontal),
            ("left/right", AppTileLayout::HalvesHorizontal),
            ("top/bottom", AppTileLayout::HalvesVertical),
            ("quarters", AppTileLayout::Quarters),
            ("2x2", AppTileLayout::Quarters),
            ("thirds", AppTileLayout::ThirdsHorizontal),
            ("fourths", AppTileLayout::FourthsHorizontal),
            ("fifths", AppTileLayout::FifthsHorizontal),
            ("sixths", AppTileLayout::Sixths),
            ("eighths", AppTileLayout::Eighths),
            ("4x2", AppTileLayout::Eighths),
            ("ninths", AppTileLayout::Ninths),
            ("3x3", AppTileLayout::Ninths),
            ("tenths", AppTileLayout::Tenths),
            ("5x2", AppTileLayout::Tenths),
            ("twelfths", AppTileLayout::Twelfths),
            ("4x3", AppTileLayout::Twelfths),
            ("3x4", AppTileLayout::TwelfthsVertical),
            ("master", AppTileLayout::MasterStackHalf),
            ("master 2/3", AppTileLayout::MasterStackTwoThirds),
            ("cascade", AppTileLayout::Cascade),
            ("6x2", AppTileLayout::CustomGrid { cols: 6, rows: 2 }),
            ("custom-6x2", AppTileLayout::CustomGrid { cols: 6, rows: 2 }),
        ];
        for (raw, expected) in alias_cases {
            assert_eq!(AppTileLayout::parse(raw), Some(expected), "failed for `{raw}`");
        }
        assert_eq!(AppTileLayout::parse("7x2"), None);
        assert_eq!(AppTileLayout::parse("0x2"), None);
        assert_eq!(AppTileLayout::parse(""), None);

        // Exact AutoGrid dimension schedule.
        let schedule = [
            (1, (1, 1)),
            (2, (2, 1)),
            (3, (3, 1)),
            (4, (2, 2)),
            (5, (3, 2)),
            (6, (3, 2)),
            (7, (4, 2)),
            (8, (4, 2)),
            (9, (3, 3)),
            (10, (5, 2)),
            (11, (4, 3)),
            (12, (4, 3)),
            (13, (4, 4)),
            (16, (4, 4)),
            (17, (5, 4)),
            (20, (5, 4)),
            (21, (5, 5)),
            (37, (7, 6)),
        ];
        for (n, (ec, er)) in schedule {
            assert_eq!(auto_grid_dimensions(n), (ec, er), "auto_grid({n})");
            assert!(usize::from(ec) * usize::from(er) >= n);
        }
    }

    #[test]
    fn four_chrome_windows_tile_accurately_across_every_layout() {
        let frame = WindowRect {
            x: 0.0,
            y: 25.0,
            width: 1920.0,
            height: 1055.0,
        };
        let desktops = vec![desktop("space:1", "disp-1", true, "user", frame)];
        let gaps = WindowGaps {
            outer: 12,
            inner: 8,
        };
        let chrome_windows = vec![
            app_window(
                "100:1",
                "Google Chrome",
                "com.google.Chrome",
                "space:1",
                false,
                WindowRect {
                    x: 400.0,
                    y: 400.0,
                    width: 800.0,
                    height: 600.0,
                },
            ),
            app_window(
                "100:2",
                "Google Chrome",
                "com.google.Chrome",
                "space:1",
                true,
                WindowRect {
                    x: 900.0,
                    y: 500.0,
                    width: 800.0,
                    height: 600.0,
                },
            ),
            app_window(
                "100:3",
                "Google Chrome",
                "com.google.Chrome",
                "space:1",
                false,
                WindowRect {
                    x: 50.0,
                    y: 80.0,
                    width: 800.0,
                    height: 600.0,
                },
            ),
            app_window(
                "100:4",
                "Google Chrome",
                "com.google.Chrome",
                "space:1",
                false,
                WindowRect {
                    x: 300.0,
                    y: 90.0,
                    width: 800.0,
                    height: 600.0,
                },
            ),
        ];

        let target = AppMatch::BundleId("com.google.Chrome".to_owned());
        let layouts_to_verify = [
            (AppTileLayout::HalvesHorizontal, 2usize),
            (AppTileLayout::HalvesVertical, 2),
            (AppTileLayout::Quarters, 0),
            (AppTileLayout::ThirdsHorizontal, 1),
            (AppTileLayout::ThirdsVertical, 1),
            (AppTileLayout::FourthsHorizontal, 0),
            (AppTileLayout::FifthsHorizontal, 0),
            (AppTileLayout::Sixths, 0),
            (AppTileLayout::SixthsVertical, 0),
            (AppTileLayout::Eighths, 0),
            (AppTileLayout::EighthsVertical, 0),
            (AppTileLayout::Ninths, 0),
            (AppTileLayout::Tenths, 0),
            (AppTileLayout::TenthsVertical, 0),
            (AppTileLayout::Twelfths, 0),
            (AppTileLayout::TwelfthsVertical, 0),
            (AppTileLayout::AutoGrid, 0),
            (AppTileLayout::MasterStackHalf, 0),
            (AppTileLayout::MasterStackTwoThirds, 0),
            (AppTileLayout::Cascade, 0),
            (AppTileLayout::CustomGrid { cols: 4, rows: 2 }, 0),
            (AppTileLayout::CustomGrid { cols: 6, rows: 2 }, 0),
        ];

        for (layout, expected_wrapped) in layouts_to_verify {
            let plan = plan_app_window_tiling(
                &chrome_windows,
                &desktops,
                &target,
                None,
                TileScope::ActiveDisplay,
                layout,
                gaps,
            )
            .unwrap();
            assert_eq!(plan.app_name, "Google Chrome");
            assert_eq!(plan.bundle_id, "com.google.Chrome");
            assert_eq!(plan.assignments.len(), 4);
            assert_eq!(plan.wrapped_count, expected_wrapped, "wrapped for {layout:?}");
            // Active window ("100:2") is always first.
            assert_eq!(plan.assignments[0].window_id, "100:2");
            for a in &plan.assignments {
                assert_eq!(a.desktop_id, None);
                assert!(a.target.x >= frame.x + f64::from(gaps.outer));
                assert!(a.target.y >= frame.y + f64::from(gaps.outer));
                assert!(a.target.x + a.target.width <= frame.x + frame.width - f64::from(gaps.outer));
                assert!(a.target.y + a.target.height <= frame.y + frame.height - f64::from(gaps.outer));
            }
        }

        // Verify Master+Stack 1/2 exact alignment (1 master + 3 right-column stack rows).
        let ms_half = plan_app_window_tiling(
            &chrome_windows,
            &desktops,
            &target,
            None,
            TileScope::ActiveDisplay,
            AppTileLayout::MasterStackHalf,
            gaps,
        )
        .unwrap();
        let master = ms_half.assignments[0].target;
        let s0 = ms_half.assignments[1].target;
        let s1 = ms_half.assignments[2].target;
        let s2 = ms_half.assignments[3].target;
        assert_eq!(s0.x - (master.x + master.width), 8.0);
        assert_eq!(s0.y, master.y);
        assert_eq!(s1.y - (s0.y + s0.height), 8.0);
        assert_eq!(s2.y - (s1.y + s1.height), 8.0);
        assert_eq!(s2.y + s2.height, master.y + master.height);

        // Verify Master+Stack 2/3 single-window maximizes cleanly.
        let single_plan = plan_app_window_tiling(
            &chrome_windows[1..2],
            &desktops,
            &target,
            None,
            TileScope::ActiveDisplay,
            AppTileLayout::MasterStackTwoThirds,
            gaps,
        )
        .unwrap();
        assert_eq!(single_plan.assignments.len(), 1);
        assert_eq!(
            single_plan.assignments[0].target,
            compute_grid_cell_rect(frame, gaps, 1, 1, 0, 0, 1, 1).unwrap()
        );

        // Verify Cascade steps monotonically down-right and stays strictly bounded.
        let cascade = plan_app_window_tiling(
            &chrome_windows,
            &desktops,
            &target,
            None,
            TileScope::ActiveDisplay,
            AppTileLayout::Cascade,
            gaps,
        )
        .unwrap();
        for pair in cascade.assignments.windows(2) {
            assert!(pair[1].target.x > pair[0].target.x);
            assert!(pair[1].target.y > pair[0].target.y);
        }
    }

    #[test]
    fn tiling_handles_active_vs_all_displays_spaces_safety_skips_and_xcast_exclusion() {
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
            desktop("space:10", "disp-B", true, "user", frame_b),
            desktop("space:11", "disp-B", false, "user", frame_b),
        ];

        let mut fs_chrome = app_window(
            "10:fs",
            "Google Chrome",
            "com.google.Chrome",
            "space:3",
            false,
            WindowRect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 900.0,
            },
        );
        fs_chrome.fullscreen = true;
        fs_chrome.bounds = None;

        let mut unpos_chrome = app_window(
            "10:unpos",
            "Google Chrome",
            "com.google.Chrome",
            "space:1",
            false,
            WindowRect {
                x: 50.0,
                y: 50.0,
                width: 400.0,
                height: 300.0,
            },
        );
        unpos_chrome.positionable = false;

        let xcast_win = app_window(
            "1:1",
            "XCast",
            "dev.xcast.desktop",
            "space:1",
            true,
            WindowRect {
                x: 300.0,
                y: 200.0,
                width: 750.0,
                height: 480.0,
            },
        );
        assert!(is_xcast_self_window(&xcast_win));
        let mut xcast_bundle_prod = xcast_win.clone();
        xcast_bundle_prod.bundle_id = "dev.xcast.XCast".to_owned();
        xcast_bundle_prod.app_name = "Other".to_owned();
        assert!(is_xcast_self_window(&xcast_bundle_prod));
        let mut xcast_by_name = xcast_win.clone();
        xcast_by_name.bundle_id.clear();
        assert!(is_xcast_self_window(&xcast_by_name));

        let windows = vec![
            xcast_win,
            app_window(
                "10:1",
                "Google Chrome",
                "com.google.Chrome",
                "space:1",
                false,
                WindowRect {
                    x: 100.0,
                    y: 100.0,
                    width: 600.0,
                    height: 400.0,
                },
            ),
            app_window(
                "10:2",
                "Google Chrome",
                "com.google.Chrome",
                "space:1",
                false,
                WindowRect {
                    x: 400.0,
                    y: 110.0,
                    width: 600.0,
                    height: 400.0,
                },
            ),
            // Inactive Space on disp-A — MUST NOT be tiled or moved cross-Space!
            app_window(
                "10:inactive-a",
                "Google Chrome",
                "com.google.Chrome",
                "space:2",
                false,
                WindowRect {
                    x: 200.0,
                    y: 200.0,
                    width: 600.0,
                    height: 400.0,
                },
            ),
            fs_chrome,
            unpos_chrome,
            // Active display B Chrome window — included ONLY under AllDisplays.
            app_window(
                "10:b",
                "Google Chrome",
                "com.google.Chrome",
                "space:10",
                false,
                WindowRect {
                    x: 1500.0,
                    y: 100.0,
                    width: 700.0,
                    height: 500.0,
                },
            ),
            // Inactive Space on disp-B — MUST NOT be tiled even under AllDisplays!
            app_window(
                "10:inactive-b",
                "Google Chrome",
                "com.google.Chrome",
                "space:11",
                false,
                WindowRect {
                    x: 1500.0,
                    y: 100.0,
                    width: 700.0,
                    height: 500.0,
                },
            ),
            // Another app (Terminal) with 1 window on space:1 and active=false, plus Safari with active=true on disp-B.
            app_window(
                "20:1",
                "Terminal",
                "",
                "space:1",
                false,
                WindowRect {
                    x: 100.0,
                    y: 300.0,
                    width: 600.0,
                    height: 400.0,
                },
            ),
            app_window(
                "30:1",
                "Safari",
                "com.apple.Safari",
                "space:10",
                true,
                WindowRect {
                    x: 1600.0,
                    y: 120.0,
                    width: 800.0,
                    height: 600.0,
                },
            ),
        ];

        // list_tileable_app_groups excludes XCast, fullscreen, unpositionable, and inactive-Space windows.
        let groups = list_tileable_app_groups(&windows, &desktops, Some("space:1"));
        assert_eq!(groups.len(), 3);
        assert!(!groups.iter().any(|g| g.app_name == "XCast"));
        // Active app (Safari) sorted first even though on disp-B.
        assert_eq!(groups[0].display_name, "Safari");
        assert!(groups[0].has_active_window);
        assert_eq!(groups[0].on_target_display_count, 0);
        assert_eq!(groups[0].total_window_count, 1);
        // Next highest on_target_display_count: Chrome (2 on space:1, 3 total across active displays).
        assert_eq!(groups[1].display_name, "Google Chrome");
        assert_eq!(groups[1].on_target_display_count, 2);
        assert_eq!(groups[1].total_window_count, 3);
        // Terminal grouped by app_name fallback (empty bundle_id).
        assert_eq!(groups[2].display_name, "Terminal");
        assert_eq!(groups[2].bundle_id, "");
        assert_eq!(groups[2].on_target_display_count, 1);

        // ActiveDisplay scope on space:1: tiles only 10:1 and 10:2; skips fullscreen & unpositionable.
        let active_plan = plan_app_window_tiling(
            &windows,
            &desktops,
            &AppMatch::BundleId("com.google.Chrome".to_owned()),
            Some("space:1"),
            TileScope::ActiveDisplay,
            AppTileLayout::AutoGrid,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(active_plan.assignments.len(), 2);
        assert_eq!(active_plan.skipped_fullscreen, 1);
        assert_eq!(active_plan.skipped_unpositionable, 1);
        assert!(active_plan.assignments.iter().all(|a| a.desktop_id.is_none()));

        // AllDisplays scope on space:1: gathers 10:b from active space:10, NEVER moves inactive spaces!
        let all_plan = plan_app_window_tiling(
            &windows,
            &desktops,
            &AppMatch::BundleId("com.google.Chrome".to_owned()),
            Some("space:1"),
            TileScope::AllDisplays,
            AppTileLayout::ThirdsHorizontal,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(all_plan.assignments.len(), 3);
        assert_eq!(all_plan.skipped_fullscreen, 1);
        assert_eq!(all_plan.skipped_unpositionable, 1);
        let gathered = all_plan
            .assignments
            .iter()
            .find(|a| a.window_id == "10:b")
            .unwrap();
        assert_eq!(gathered.desktop_id.as_deref(), Some("space:1"));
        assert!(!all_plan
            .assignments
            .iter()
            .any(|a| a.window_id.contains("inactive")));

        // Targeting an inactive Space explicitly is rejected.
        assert!(plan_app_window_tiling(
            &windows,
            &desktops,
            &AppMatch::BundleId("com.google.Chrome".to_owned()),
            Some("space:2"),
            TileScope::ActiveDisplay,
            AppTileLayout::Quarters,
            WindowGaps::default(),
        )
        .is_err());

        // AppMatch::ActiveApp ignores XCast self-window and picks Safari.
        let active_app_plan = plan_app_window_tiling(
            &windows,
            &desktops,
            &AppMatch::ActiveApp,
            None,
            TileScope::ActiveDisplay,
            AppTileLayout::AutoGrid,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(active_app_plan.app_name, "Safari");
        assert_eq!(active_app_plan.target_desktop_id, "space:10");
    }

    #[test]
    fn tiling_orders_active_first_then_reading_order_and_wraps_overflow() {
        let frame = WindowRect {
            x: 0.0,
            y: 0.0,
            width: 1600.0,
            height: 900.0,
        };
        let desktops = vec![desktop("space:1", "disp-1", true, "user", frame)];
        let windows = vec![
            app_window(
                "w:right-top",
                "Notes",
                "com.apple.Notes",
                "space:1",
                false,
                WindowRect {
                    x: 800.0,
                    y: 100.0,
                    width: 400.0,
                    height: 300.0,
                },
            ),
            app_window(
                "w:left-top-b",
                "Notes",
                "com.apple.Notes",
                "space:1",
                false,
                WindowRect {
                    x: 100.0,
                    y: 120.0, // Same 48px bucket as y=100 (bucket 2)
                    width: 400.0,
                    height: 300.0,
                },
            ),
            app_window(
                "w:left-top-a",
                "Notes",
                "com.apple.Notes",
                "space:1",
                false,
                WindowRect {
                    x: 100.0,
                    y: 120.0, // Ties bucket & x -> ordered by id before w:left-top-b
                    width: 400.0,
                    height: 300.0,
                },
            ),
            app_window(
                "w:active-bottom",
                "Notes",
                "com.apple.Notes",
                "space:1",
                true,
                WindowRect {
                    x: 900.0,
                    y: 600.0,
                    width: 400.0,
                    height: 300.0,
                },
            ),
            app_window(
                "w:lower-row",
                "Notes",
                "com.apple.Notes",
                "space:1",
                false,
                WindowRect {
                    x: 50.0,
                    y: 300.0, // Lower 48px bucket (bucket 6)
                    width: 400.0,
                    height: 300.0,
                },
            ),
        ];

        let plan = plan_app_window_tiling(
            &windows,
            &desktops,
            &AppMatch::AppName("Notes".to_owned()),
            None,
            TileScope::ActiveDisplay,
            AppTileLayout::HalvesHorizontal,
            WindowGaps::default(),
        )
        .unwrap();

        let ordered_ids: Vec<&str> = plan
            .assignments
            .iter()
            .map(|a| a.window_id.as_str())
            .collect();
        assert_eq!(
            ordered_ids,
            vec![
                "w:active-bottom",
                "w:left-top-a",
                "w:left-top-b",
                "w:right-top",
                "w:lower-row",
            ]
        );
        // 5 windows into 2 Halves slots -> 3 wrapped windows cycling slots [0, 1, 0, 1, 0].
        assert_eq!(plan.wrapped_count, 3);
        let slot_indices: Vec<usize> = plan.assignments.iter().map(|a| a.slot_index).collect();
        assert_eq!(slot_indices, vec![0, 1, 0, 1, 0]);
        assert!(!plan.assignments[0].wrapped);
        assert!(!plan.assignments[1].wrapped);
        assert!(plan.assignments[2].wrapped);
        assert!(plan.assignments[3].wrapped);
        assert!(plan.assignments[4].wrapped);
    }

    #[test]
    fn undo_history_supports_batch_restore_single_window_interop_and_bounded_cap() {
        let snap = |x: f64| UndoSnapshot {
            desktop_id: "space:1".to_owned(),
            bounds: SavedBounds::Rect(WindowRect {
                x,
                y: 50.0,
                width: 600.0,
                height: 400.0,
            }),
        };

        let mut history = WindowUndoHistory::default();
        // Pre-existing single-window history on w1.
        history.record("w1", snap(10.0));
        assert_eq!(history.len_for("w1"), 1);

        // Empty batch is a no-op.
        history.record_batch("Empty", Vec::new());
        assert_eq!(history.batch_count(), 0);

        // Record a 3-window tiling batch (also writes per-window stacks for single-window restore).
        history.record_batch(
            "Tile Chrome · Quarters",
            vec![
                ("w1".to_owned(), snap(100.0)),
                ("w2".to_owned(), snap(200.0)),
                ("w3".to_owned(), snap(300.0)),
            ],
        );
        assert_eq!(history.batch_count(), 1);
        assert_eq!(
            history.peek_batch().unwrap().label,
            "Tile Chrome · Quarters"
        );
        assert_eq!(history.len_for("w1"), 2);
        assert_eq!(history.len_for("w2"), 1);
        assert_eq!(history.len_for("w3"), 1);

        // Single-window pop works on w2 without breaking the batch.
        assert_eq!(history.pop(Some("w2")), Some(("w2".to_owned(), snap(200.0))));
        assert_eq!(history.len_for("w2"), 0);
        assert_eq!(history.batch_count(), 1);

        // Batch pop returns all recorded entries and pops matching top per-window snapshots,
        // preserving w1's earlier single-window snapshot (x=10.0).
        let popped = history.pop_batch().unwrap();
        assert_eq!(popped.label, "Tile Chrome · Quarters");
        assert_eq!(popped.entries.len(), 3);
        assert_eq!(history.batch_count(), 0);
        assert_eq!(history.len_for("w3"), 0);
        assert_eq!(history.len_for("w1"), 1);
        assert_eq!(history.pop(Some("w1")), Some(("w1".to_owned(), snap(10.0))));

        // Bounded MAX_UNDO_BATCHES cap retains only the newest batches.
        for i in 0..(MAX_UNDO_BATCHES + 5) {
            history.record_batch(
                format!("Batch {i}"),
                vec![(format!("win:{i}"), snap(i as f64))],
            );
        }
        assert_eq!(history.batch_count(), MAX_UNDO_BATCHES);
        let latest = history.pop_batch().unwrap();
        assert_eq!(latest.label, format!("Batch {}", MAX_UNDO_BATCHES + 4));
    }

    #[test]
    fn plan_specific_windows_tiling_preserves_exact_order_and_supports_cross_app_subsets() {
        let d1 = desktop(
            "space:1",
            "disp-1",
            true,
            "user",
            WindowRect {
                x: 0.0,
                y: 25.0,
                width: 1800.0,
                height: 1080.0,
            },
        );
        let d2 = desktop(
            "space:2",
            "disp-2",
            true,
            "user",
            WindowRect {
                x: -2560.0,
                y: 0.0,
                width: 2560.0,
                height: 1440.0,
            },
        );
        let d1_inactive = desktop(
            "space:1-off",
            "disp-1",
            false,
            "user",
            WindowRect {
                x: 0.0,
                y: 25.0,
                width: 1800.0,
                height: 1080.0,
            },
        );
        let desktops = vec![d1, d2, d1_inactive];

        let c1 = app_window(
            "10:1",
            "Google Chrome",
            "com.google.Chrome",
            "space:1",
            true,
            WindowRect {
                x: 10.0,
                y: 40.0,
                width: 600.0,
                height: 500.0,
            },
        );
        let c2 = app_window(
            "10:2",
            "Google Chrome",
            "com.google.Chrome",
            "space:1",
            false,
            WindowRect {
                x: 700.0,
                y: 40.0,
                width: 600.0,
                height: 500.0,
            },
        );
        let term = app_window(
            "20:1",
            "Terminal",
            "com.apple.Terminal",
            "space:2",
            false,
            WindowRect {
                x: -2400.0,
                y: 100.0,
                width: 800.0,
                height: 600.0,
            },
        );
        let mut fs_win = app_window(
            "10:3",
            "Google Chrome",
            "com.google.Chrome",
            "space:1",
            false,
            WindowRect {
                x: 0.0,
                y: 0.0,
                width: 1800.0,
                height: 1169.0,
            },
        );
        fs_win.fullscreen = true;
        fs_win.bounds = None;
        let mut unpos = app_window(
            "10:4",
            "Google Chrome",
            "com.google.Chrome",
            "space:1",
            false,
            WindowRect {
                x: 200.0,
                y: 200.0,
                width: 300.0,
                height: 200.0,
            },
        );
        unpos.positionable = false;
        let off_space = app_window(
            "10:5",
            "Google Chrome",
            "com.google.Chrome",
            "space:1-off",
            false,
            WindowRect {
                x: 50.0,
                y: 50.0,
                width: 500.0,
                height: 400.0,
            },
        );
        let windows = vec![c1, c2, term, fs_win, unpos, off_space];

        // Reverse order (c2 before c1, plus cross-app Terminal from Display 2, plus skipped entries)
        let selected = vec![
            "10:2".to_owned(),
            "20:1".to_owned(),
            "10:1".to_owned(),
            "10:2".to_owned(), // duplicate ignored
            "10:3".to_owned(), // fullscreen skipped
            "10:4".to_owned(), // unpositionable skipped
            "10:5".to_owned(), // inactive space skipped
        ];
        let plan = plan_specific_windows_tiling(
            &windows,
            &desktops,
            &selected,
            Some("space:1"),
            AppTileLayout::HalvesHorizontal,
            WindowGaps::default(),
        )
        .unwrap();

        assert_eq!(plan.app_name, "Selected Windows");
        assert!(plan.bundle_id.is_empty());
        assert_eq!(plan.scope, TileScope::AllDisplays);
        assert_eq!(plan.skipped_fullscreen, 1);
        assert_eq!(plan.skipped_unpositionable, 1);
        assert_eq!(plan.wrapped_count, 1);
        assert_eq!(plan.assignments.len(), 3);
        // Exact user order preserved: Slot 1 = 10:2, Slot 2 = 20:1 (gathered), Slot 3 wraps = 10:1
        assert_eq!(plan.assignments[0].window_id, "10:2");
        assert_eq!(plan.assignments[0].slot_index, 0);
        assert_eq!(plan.assignments[0].desktop_id, None);
        assert_eq!(plan.assignments[1].window_id, "20:1");
        assert_eq!(plan.assignments[1].slot_index, 1);
        assert_eq!(plan.assignments[1].desktop_id.as_deref(), Some("space:1"));
        assert_eq!(plan.assignments[2].window_id, "10:1");
        assert_eq!(plan.assignments[2].slot_index, 0);
        assert!(plan.assignments[2].wrapped);

        // Single-app subset preserves app name and bundle ID
        let single_app_plan = plan_specific_windows_tiling(
            &windows,
            &desktops,
            &["10:2".to_owned(), "10:1".to_owned()],
            Some("space:1"),
            AppTileLayout::HalvesHorizontal,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(single_app_plan.app_name, "Google Chrome");
        assert_eq!(single_app_plan.bundle_id, "com.google.Chrome");
        assert_eq!(single_app_plan.assignments[0].window_id, "10:2");
        assert_eq!(single_app_plan.assignments[1].window_id, "10:1");

        // Empty selection errors
        assert!(plan_specific_windows_tiling(
            &windows,
            &desktops,
            &[],
            Some("space:1"),
            AppTileLayout::HalvesHorizontal,
            WindowGaps::default(),
        )
        .is_err());
    }

    #[test]
    fn pinned_tile_state_detects_drift_skips_fullscreen_or_inactive_and_prunes_closed() {
        let active_d1 = desktop(
            "space:1",
            "disp-1",
            true,
            "user",
            WindowRect {
                x: 0.0,
                y: 25.0,
                width: 1800.0,
                height: 1080.0,
            },
        );
        let inactive_d2 = desktop(
            "space:2",
            "disp-1",
            false,
            "user",
            WindowRect {
                x: 0.0,
                y: 25.0,
                width: 1800.0,
                height: 1080.0,
            },
        );
        let desktops = vec![active_d1, inactive_d2];

        let locked_a = WindowRect {
            x: 0.0,
            y: 25.0,
            width: 900.0,
            height: 1080.0,
        };
        let locked_b = WindowRect {
            x: 900.0,
            y: 25.0,
            width: 900.0,
            height: 1080.0,
        };

        let mut state = PinnedTileState::default();
        assert!(state.is_empty());
        state.set_session(
            "Chrome · Halves",
            vec![
                PinnedTileWindow {
                    window_id: "1:1".to_owned(),
                    locked_rect: locked_a,
                    desktop_id: "space:1".to_owned(),
                    app_name: "Chrome".to_owned(),
                },
                PinnedTileWindow {
                    window_id: "1:2".to_owned(),
                    locked_rect: locked_b,
                    desktop_id: "space:1".to_owned(),
                    app_name: "Chrome".to_owned(),
                },
                PinnedTileWindow {
                    window_id: "1:3".to_owned(),
                    locked_rect: locked_a,
                    desktop_id: "space:1".to_owned(),
                    app_name: "Chrome".to_owned(),
                },
                PinnedTileWindow {
                    window_id: "1:4".to_owned(),
                    locked_rect: locked_a,
                    desktop_id: "space:2".to_owned(),
                    app_name: "Chrome".to_owned(),
                },
            ],
        );
        assert_eq!(state.len(), 4);

        // 1:1 within 3px tolerance (not drifted), 1:2 drifted by 12px (flagged),
        // 1:3 closed on active space:1 (pruned), 1:4 absent because space:2 is inactive (preserved).
        let w1_jitter = app_window(
            "1:1",
            "Chrome",
            "com.google.Chrome",
            "space:1",
            false,
            WindowRect {
                x: 2.5,
                y: 26.0,
                width: 898.0,
                height: 1080.0,
            },
        );
        let w2_drifted = app_window(
            "1:2",
            "Chrome",
            "com.google.Chrome",
            "space:1",
            false,
            WindowRect {
                x: 912.0,
                y: 25.0,
                width: 900.0,
                height: 1080.0,
            },
        );
        let live = vec![w1_jitter, w2_drifted.clone()];

        let pruned = state.prune_closed_windows(&live, &desktops);
        assert_eq!(pruned, 1);
        assert_eq!(state.len(), 3);
        assert!(state.entries.iter().any(|e| e.window_id == "1:4"));

        let drifted = state.detect_drifted_pinned_windows(&live, &desktops);
        assert_eq!(drifted.len(), 1);
        assert_eq!(drifted[0].window_id, "1:2");

        // Fullscreen window is skipped by drift detection
        let mut w2_fs = w2_drifted;
        w2_fs.fullscreen = true;
        assert!(state
            .detect_drifted_pinned_windows(&[w2_fs], &desktops)
            .is_empty());

        // Detach and clear
        assert!(state.detach_window("1:2"));
        assert!(!state.detach_window("1:2"));
        assert_eq!(state.len(), 2);
        assert_eq!(state.clear(), 2);
        assert!(state.is_empty());
        assert!(state.layout_title.is_empty());
    }

    #[test]
    fn reflow_clamped_tile_assignments_eliminates_chrome_min_width_overlap_for_3_and_4_windows() {
        let frame = WindowRect {
            x: 0.0,
            y: 39.0,
            width: 1800.0,
            height: 1084.0,
        };
        let d1 = desktop("space:5", "disp-1", true, "user", frame);
        let desktops = vec![d1];

        let make_chrome = |id: &str, x: f64| {
            app_window(
                id,
                "Google Chrome",
                "com.google.Chrome",
                "space:5",
                false,
                WindowRect {
                    x,
                    y: 39.0,
                    width: 800.0,
                    height: 600.0,
                },
            )
        };

        // Case A: 3 Chrome windows in Eighths (4×2, 450×542 cells) on 1800×1084 -> Chrome clamps to 500px.
        // 3 × 500 = 1500 <= 1800 -> row packs cleanly with 0px² overlap inside display.
        let three_windows = vec![
            make_chrome("10:1", 0.0),
            make_chrome("10:2", 200.0),
            make_chrome("10:3", 400.0),
        ];
        let plan3 = plan_app_window_tiling(
            &three_windows,
            &desktops,
            &AppMatch::from_window(&three_windows[0]),
            Some("space:5"),
            TileScope::ActiveDisplay,
            AppTileLayout::Eighths,
            WindowGaps::default(),
        )
        .unwrap();
        let mut settled3 = HashMap::new();
        for a in &plan3.assignments {
            settled3.insert(
                a.window_id.clone(),
                WindowRect {
                    x: a.target.x,
                    y: a.target.y,
                    width: a.target.width.max(500.0),
                    height: a.target.height,
                },
            );
        }
        let reflowed3 =
            reflow_clamped_tile_assignments(&plan3, &settled3, frame, WindowGaps::default())
                .expect("3 clamped Chrome windows should reflow");
        assert_eq!(reflowed3.len(), 3);
        assert_eq!(reflowed3[0].target, WindowRect { x: 0.0, y: 39.0, width: 500.0, height: 542.0 });
        assert_eq!(reflowed3[1].target, WindowRect { x: 500.0, y: 39.0, width: 500.0, height: 542.0 });
        assert_eq!(reflowed3[2].target, WindowRect { x: 1000.0, y: 39.0, width: 500.0, height: 542.0 });
        for (i, a) in reflowed3.iter().enumerate() {
            assert!(a.target.x >= frame.x && a.target.x + a.target.width <= frame.x + frame.width);
            assert!(a.target.y >= frame.y && a.target.y + a.target.height <= frame.y + frame.height);
            for b in reflowed3.iter().skip(i + 1) {
                assert!(!rects_overlap_beyond_tolerance(a.target, b.target, 0.0));
            }
        }

        // Case B: 4 Chrome windows in Eighths (4×2, 450×542 cells) on 1800×1084 -> 4 × 500 = 2000 > 1800.
        // Automatically reduces to 3×2 (600×542 cells) with 0px² overlap and stays inside display.
        let four_windows = vec![
            make_chrome("10:1", 0.0),
            make_chrome("10:2", 200.0),
            make_chrome("10:3", 400.0),
            make_chrome("10:4", 600.0),
        ];
        let plan4 = plan_app_window_tiling(
            &four_windows,
            &desktops,
            &AppMatch::from_window(&four_windows[0]),
            Some("space:5"),
            TileScope::ActiveDisplay,
            AppTileLayout::Eighths,
            WindowGaps::default(),
        )
        .unwrap();
        let mut settled4 = HashMap::new();
        for a in &plan4.assignments {
            settled4.insert(
                a.window_id.clone(),
                WindowRect {
                    x: a.target.x,
                    y: a.target.y,
                    width: a.target.width.max(500.0),
                    height: a.target.height,
                },
            );
        }
        let reflowed4 =
            reflow_clamped_tile_assignments(&plan4, &settled4, frame, WindowGaps::default())
                .expect("4 clamped Chrome windows should reflow to 3x2");
        assert_eq!(reflowed4.len(), 4);
        assert_eq!(reflowed4[0].target, WindowRect { x: 0.0, y: 39.0, width: 600.0, height: 542.0 });
        assert_eq!(reflowed4[1].target, WindowRect { x: 600.0, y: 39.0, width: 600.0, height: 542.0 });
        assert_eq!(reflowed4[2].target, WindowRect { x: 1200.0, y: 39.0, width: 600.0, height: 542.0 });
        assert_eq!(reflowed4[3].target, WindowRect { x: 0.0, y: 581.0, width: 600.0, height: 542.0 });
        for (i, a) in reflowed4.iter().enumerate() {
            assert!(a.target.width >= 500.0);
            assert!(a.target.x >= frame.x && a.target.x + a.target.width <= frame.x + frame.width);
            assert!(a.target.y >= frame.y && a.target.y + a.target.height <= frame.y + frame.height);
            for b in reflowed4.iter().skip(i + 1) {
                assert!(!rects_overlap_beyond_tolerance(a.target, b.target, 0.0));
            }
        }

        // Case C: Height-only clamping (4 windows in Quarters 640×400 on 1280×800 where height
        // clamps to 420px, min_clamped_w == 0) must NOT squeeze width narrower than planned 640px.
        let h_frame = WindowRect {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 800.0,
        };
        let h_desktops = vec![desktop("space:9", "disp-9", true, "user", h_frame)];
        let h_windows = vec![
            app_window("9:1", "App", "com.example.App", "space:9", false, WindowRect { x: 0.0, y: 0.0, width: 640.0, height: 420.0 }),
            app_window("9:2", "App", "com.example.App", "space:9", false, WindowRect { x: 640.0, y: 0.0, width: 640.0, height: 420.0 }),
            app_window("9:3", "App", "com.example.App", "space:9", false, WindowRect { x: 0.0, y: 400.0, width: 640.0, height: 420.0 }),
            app_window("9:4", "App", "com.example.App", "space:9", false, WindowRect { x: 640.0, y: 400.0, width: 640.0, height: 420.0 }),
        ];
        let plan_h = plan_app_window_tiling(
            &h_windows,
            &h_desktops,
            &AppMatch::from_window(&h_windows[0]),
            Some("space:9"),
            TileScope::ActiveDisplay,
            AppTileLayout::Quarters,
            WindowGaps::default(),
        )
        .unwrap();
        let mut settled_h = HashMap::new();
        for a in &plan_h.assignments {
            settled_h.insert(
                a.window_id.clone(),
                WindowRect {
                    x: a.target.x,
                    y: a.target.y,
                    width: a.target.width,
                    height: 420.0,
                },
            );
        }
        let reflowed_h =
            reflow_clamped_tile_assignments(&plan_h, &settled_h, h_frame, WindowGaps::default())
                .expect("height-only clamping should reflow");
        assert!(reflowed_h.iter().all(|a| a.target.width >= 640.0));
    }

    #[test]
    fn pinned_tile_state_layout_metadata_backward_compat_and_serde() {
        let entry = |id: &str, desktop_id: &str| PinnedTileWindow {
            window_id: id.to_owned(),
            locked_rect: WindowRect {
                x: 0.0,
                y: 39.0,
                width: 900.0,
                height: 542.0,
            },
            desktop_id: desktop_id.to_owned(),
            app_name: "Google Chrome".to_owned(),
        };

        let mut state = PinnedTileState::default();
        assert_eq!(state.layout, None);
        assert_eq!(state.source_desktop_id, None);

        // Backward-compatible set_session sets layout=None and derives source_desktop_id from first entry.
        state.set_session(
            "Chrome · Quarters",
            vec![entry("10:1", "space:1"), entry("10:2", "space:1")],
        );
        assert_eq!(state.layout, None);
        assert_eq!(state.source_desktop_id.as_deref(), Some("space:1"));
        assert_eq!(state.len(), 2);

        // set_session_with_layout records explicit layout & source_desktop_id.
        state.set_session_with_layout(
            "Chrome · Quarters (2×2)",
            Some(AppTileLayout::Quarters),
            Some("space:1".to_owned()),
            vec![entry("10:1", "space:1")],
        );
        assert_eq!(state.layout, Some(AppTileLayout::Quarters));
        assert_eq!(state.source_desktop_id.as_deref(), Some("space:1"));

        // Serde round-trip with new fields and backward-compatible deserialization of legacy JSON.
        let serialized = serde_json::to_string(&state).unwrap();
        let roundtrip: PinnedTileState = serde_json::from_str(&serialized).unwrap();
        assert_eq!(roundtrip, state);

        let legacy_json = json!({
            "layoutTitle": "Legacy Session",
            "entries": [{
                "windowId": "10:1",
                "lockedRect": { "x": 0.0, "y": 39.0, "width": 900.0, "height": 542.0 },
                "desktopId": "space:1",
                "appName": "Chrome"
            }]
        });
        let legacy: PinnedTileState = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(legacy.layout_title, "Legacy Session");
        assert_eq!(legacy.layout, None);
        assert_eq!(legacy.source_desktop_id, None);
        assert_eq!(legacy.entries.len(), 1);

        // Detaching the final window resets layout & source_desktop_id.
        assert!(state.detach_window("10:1"));
        assert!(state.is_empty());
        assert_eq!(state.layout, None);
        assert_eq!(state.source_desktop_id, None);

        // clear() resets layout & source_desktop_id.
        state.set_session_with_layout(
            "Chrome · Eighths",
            Some(AppTileLayout::Eighths),
            Some("space:1".to_owned()),
            vec![entry("10:1", "space:1"), entry("10:2", "space:1")],
        );
        assert_eq!(state.clear(), 2);
        assert!(state.is_empty());
        assert!(state.layout_title.is_empty());
        assert_eq!(state.layout, None);
        assert_eq!(state.source_desktop_id, None);
    }

    #[test]
    fn move_tiled_pinned_quarters_and_eighths_across_dual_negative_x_displays() {
        let frame_d1 = WindowRect {
            x: 0.0,
            y: 39.0,
            width: 1800.0,
            height: 1084.0,
        };
        let frame_d2 = WindowRect {
            x: -2560.0,
            y: 0.0,
            width: 2560.0,
            height: 1440.0,
        };
        let desktops = vec![
            desktop("space:1", "disp-1", true, "user", frame_d1),
            desktop("space:2", "disp-2", true, "user", frame_d2),
        ];

        // 4 Quarters on Display 1 in custom slot order [10:4, 10:2, 10:1, 10:3] where 10:3 is active.
        let q_rects_d1 = [
            WindowRect { x: 0.0, y: 39.0, width: 900.0, height: 542.0 },
            WindowRect { x: 900.0, y: 39.0, width: 900.0, height: 542.0 },
            WindowRect { x: 0.0, y: 581.0, width: 900.0, height: 542.0 },
            WindowRect { x: 900.0, y: 581.0, width: 900.0, height: 542.0 },
        ];
        let q_windows = vec![
            app_window("10:1", "Google Chrome", "com.google.Chrome", "space:1", false, q_rects_d1[2]),
            app_window("10:2", "Google Chrome", "com.google.Chrome", "space:1", false, q_rects_d1[1]),
            app_window("10:3", "Google Chrome", "com.google.Chrome", "space:1", true, q_rects_d1[3]),
            app_window("10:4", "Google Chrome", "com.google.Chrome", "space:1", false, q_rects_d1[0]),
        ];
        let pinned_order = ["10:4", "10:2", "10:1", "10:3"];
        let mut pinned_q = PinnedTileState::default();
        pinned_q.set_session_with_layout(
            "Google Chrome · Quarters (2×2)",
            Some(AppTileLayout::Quarters),
            Some("space:1".to_owned()),
            pinned_order
                .iter()
                .enumerate()
                .map(|(i, id)| PinnedTileWindow {
                    window_id: (*id).to_owned(),
                    locked_rect: q_rects_d1[i],
                    desktop_id: "space:1".to_owned(),
                    app_name: "Google Chrome".to_owned(),
                })
                .collect(),
        );

        let plan_q = plan_move_tiled_windows_to_display(
            &q_windows,
            &desktops,
            Some(&pinned_q),
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();

        assert_eq!(plan_q.source_desktop_id, "space:1");
        assert_eq!(plan_q.target_desktop_id, "space:2");
        assert_eq!(plan_q.target_screen_id, "disp-2");
        assert_eq!(plan_q.layout, Some(AppTileLayout::Quarters));
        assert_eq!(plan_q.layout_title, "Google Chrome · Quarters (2×2)");
        assert_eq!(
            plan_q.source_mode,
            MoveTiledSourceMode::PinnedLayout {
                layout: Some(AppTileLayout::Quarters),
                layout_title: "Google Chrome · Quarters (2×2)".to_owned(),
            }
        );
        assert!(plan_q.preserve_lock);
        assert_eq!(plan_q.wrapped_count, 0);
        assert_eq!(plan_q.assignments.len(), 4);

        let expected_q_d2 = [
            WindowRect { x: -2560.0, y: 0.0, width: 1280.0, height: 720.0 },
            WindowRect { x: -1280.0, y: 0.0, width: 1280.0, height: 720.0 },
            WindowRect { x: -2560.0, y: 720.0, width: 1280.0, height: 720.0 },
            WindowRect { x: -1280.0, y: 720.0, width: 1280.0, height: 720.0 },
        ];
        for (idx, a) in plan_q.assignments.iter().enumerate() {
            assert_eq!(a.window_id, pinned_order[idx]);
            assert_eq!(a.slot_index, idx);
            assert_eq!(a.desktop_id.as_deref(), Some("space:2"));
            assert_eq!(a.target, expected_q_d2[idx]);
            assert_eq!(
                a.previous,
                UndoSnapshot {
                    desktop_id: "space:1".to_owned(),
                    bounds: SavedBounds::Rect(q_rects_d1[idx]),
                }
            );
        }

        // Verify gaps are applied pixel-exact when re-planning pinned Quarters on Display 2.
        let gaps = WindowGaps { outer: 12, inner: 8 };
        let plan_q_gaps = plan_move_tiled_windows_to_display(
            &q_windows,
            &desktops,
            Some(&pinned_q),
            None,
            Some(DisplayMoveDirection::Next),
            None,
            gaps,
        )
        .unwrap();
        assert_eq!(plan_q_gaps.assignments[0].target.x, -2560.0 + 12.0);
        assert_eq!(plan_q_gaps.assignments[0].target.y, 12.0);
        assert_eq!(
            plan_q_gaps.assignments[1].target.x
                - (plan_q_gaps.assignments[0].target.x + plan_q_gaps.assignments[0].target.width),
            8.0
        );
        assert_eq!(
            plan_q_gaps.assignments[2].target.y
                - (plan_q_gaps.assignments[0].target.y + plan_q_gaps.assignments[0].target.height),
            8.0
        );

        // Pinned Eighths (8 windows, 4×2) moving Display 1 -> Display 2 yields exact 640×720 cells.
        let mut e_windows = Vec::with_capacity(8);
        let mut e_entries = Vec::with_capacity(8);
        for i in 0..8usize {
            let col = (i % 4) as f64;
            let row = (i / 4) as f64;
            let rect = WindowRect {
                x: col * 450.0,
                y: 39.0 + row * 542.0,
                width: 450.0,
                height: 542.0,
            };
            let id = format!("20:{}", 8 - i);
            e_windows.push(app_window(&id, "Code", "com.microsoft.VSCode", "space:1", i == 5, rect));
            e_entries.push(PinnedTileWindow {
                window_id: id,
                locked_rect: rect,
                desktop_id: "space:1".to_owned(),
                app_name: "Code".to_owned(),
            });
        }
        let mut pinned_e = PinnedTileState::default();
        pinned_e.set_session_with_layout(
            "Code · Eighths (4×2)",
            Some(AppTileLayout::Eighths),
            None, // verifies fallback to first live pinned window's active display
            e_entries.clone(),
        );
        let plan_e = plan_move_tiled_windows_to_display(
            &e_windows,
            &desktops,
            Some(&pinned_e),
            None,
            None,
            None,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(plan_e.source_desktop_id, "space:1");
        assert_eq!(plan_e.target_desktop_id, "space:2");
        assert!(plan_e.preserve_lock);
        assert_eq!(plan_e.layout, Some(AppTileLayout::Eighths));
        assert_eq!(plan_e.assignments.len(), 8);
        for (i, a) in plan_e.assignments.iter().enumerate() {
            let col = (i % 4) as f64;
            let row = (i / 4) as f64;
            assert_eq!(a.window_id, e_entries[i].window_id);
            assert_eq!(a.desktop_id.as_deref(), Some("space:2"));
            assert_eq!(
                a.target,
                WindowRect {
                    x: -2560.0 + col * 640.0,
                    y: row * 720.0,
                    width: 640.0,
                    height: 720.0,
                }
            );
            assert_eq!(a.previous.desktop_id, "space:1");
            assert_eq!(a.previous.bounds, SavedBounds::Rect(e_entries[i].locked_rect));
        }

        // Legacy pinned session (layout == None via set_session) maps proportionally and keeps lock.
        let mut pinned_legacy = PinnedTileState::default();
        pinned_legacy.set_session(
            "Google Chrome · Quarters",
            pinned_order
                .iter()
                .enumerate()
                .map(|(i, id)| PinnedTileWindow {
                    window_id: (*id).to_owned(),
                    locked_rect: q_rects_d1[i],
                    desktop_id: "space:1".to_owned(),
                    app_name: "Google Chrome".to_owned(),
                })
                .collect(),
        );
        let plan_legacy = plan_move_tiled_windows_to_display(
            &q_windows,
            &desktops,
            Some(&pinned_legacy),
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();
        assert!(plan_legacy.preserve_lock);
        assert_eq!(plan_legacy.layout, None);
        assert_eq!(
            plan_legacy.source_mode,
            MoveTiledSourceMode::PinnedLayout {
                layout: None,
                layout_title: "Google Chrome · Quarters".to_owned(),
            }
        );
        for (idx, a) in plan_legacy.assignments.iter().enumerate() {
            assert_eq!(a.window_id, pinned_order[idx]);
            assert_eq!(a.desktop_id.as_deref(), Some("space:2"));
            assert_eq!(a.target, expected_q_d2[idx]);
        }
    }

    #[test]
    fn move_tiled_unlocked_quarters_odd_thirds_and_non_resizable_clamping() {
        let frame_d1 = WindowRect {
            x: 0.0,
            y: 39.0,
            width: 1800.0,
            height: 1084.0,
        };
        let frame_d2 = WindowRect {
            x: -2560.0,
            y: 0.0,
            width: 2560.0,
            height: 1440.0,
        };
        let desktops = vec![
            desktop("space:1", "disp-1", true, "user", frame_d1),
            desktop("space:2", "disp-2", true, "user", frame_d2),
        ];

        // 4 unlocked windows tiled in Quarters on Display 1.
        let tl = WindowRect { x: 0.0, y: 39.0, width: 900.0, height: 542.0 };
        let tr = WindowRect { x: 900.0, y: 39.0, width: 900.0, height: 542.0 };
        let bl = WindowRect { x: 0.0, y: 581.0, width: 900.0, height: 542.0 };
        let br = WindowRect { x: 900.0, y: 581.0, width: 900.0, height: 542.0 };
        let windows = vec![
            app_window("1:tl", "Chrome", "com.google.Chrome", "space:1", true, tl),
            app_window("1:tr", "Chrome", "com.google.Chrome", "space:1", false, tr),
            app_window("1:bl", "Terminal", "com.apple.Terminal", "space:1", false, bl),
            app_window("1:br", "Notes", "com.apple.Notes", "space:1", false, br),
        ];

        let plan = plan_move_tiled_windows_to_display(
            &windows,
            &desktops,
            None,
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();

        assert_eq!(plan.source_desktop_id, "space:1");
        assert_eq!(plan.target_desktop_id, "space:2");
        assert_eq!(plan.source_mode, MoveTiledSourceMode::DisplayProportional);
        assert_eq!(plan.layout, None);
        assert!(!plan.preserve_lock);
        assert_eq!(plan.assignments.len(), 4);

        let by_id: HashMap<&str, &AppTileAssignment> = plan
            .assignments
            .iter()
            .map(|a| (a.window_id.as_str(), a))
            .collect();
        let r_tl = by_id["1:tl"].target;
        let r_tr = by_id["1:tr"].target;
        let r_bl = by_id["1:bl"].target;
        let r_br = by_id["1:br"].target;

        assert_eq!(r_tl, WindowRect { x: -2560.0, y: 0.0, width: 1280.0, height: 720.0 });
        assert_eq!(r_tr, WindowRect { x: -1280.0, y: 0.0, width: 1280.0, height: 720.0 });
        assert_eq!(r_bl, WindowRect { x: -2560.0, y: 720.0, width: 1280.0, height: 720.0 });
        assert_eq!(r_br, WindowRect { x: -1280.0, y: 720.0, width: 1280.0, height: 720.0 });

        // Exact 0px seams & 0px² overlap across every pair.
        assert_eq!(r_tr.x - (r_tl.x + r_tl.width), 0.0);
        assert_eq!(r_br.x - (r_bl.x + r_bl.width), 0.0);
        assert_eq!(r_bl.y - (r_tl.y + r_tl.height), 0.0);
        assert_eq!(r_br.y - (r_tr.y + r_tr.height), 0.0);
        for i in 0..plan.assignments.len() {
            let a = &plan.assignments[i];
            assert_eq!(a.desktop_id.as_deref(), Some("space:2"));
            assert_eq!(a.previous.desktop_id, "space:1");
            for b in plan.assignments.iter().skip(i + 1) {
                assert_eq!(a.target.overlap_area(&b.target), 0.0);
            }
        }

        // Odd-resolution 3 columns on 1730×1091 -> 2560×1440 still have 0px seams & 0px² overlap.
        let odd_d1 = WindowRect { x: 0.0, y: 25.0, width: 1730.0, height: 1091.0 };
        let odd_desktops = vec![
            desktop("space:a", "disp-a", true, "user", odd_d1),
            desktop("space:b", "disp-b", true, "user", frame_d2),
        ];
        let c0 = compute_grid_cell_rect(odd_d1, WindowGaps::default(), 3, 1, 0, 0, 1, 1).unwrap();
        let c1 = compute_grid_cell_rect(odd_d1, WindowGaps::default(), 3, 1, 1, 0, 1, 1).unwrap();
        let c2 = compute_grid_cell_rect(odd_d1, WindowGaps::default(), 3, 1, 2, 0, 1, 1).unwrap();
        let odd_wins = vec![
            app_window("3:1", "App", "com.example.App", "space:a", true, c0),
            app_window("3:2", "App", "com.example.App", "space:a", false, c1),
            app_window("3:3", "App", "com.example.App", "space:a", false, c2),
        ];
        let odd_plan = plan_move_tiled_windows_to_display(
            &odd_wins,
            &odd_desktops,
            None,
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();
        let m0 = odd_plan.assignments[0].target;
        let m1 = odd_plan.assignments[1].target;
        let m2 = odd_plan.assignments[2].target;
        assert_eq!(m0.x, -2560.0);
        assert_eq!(m1.x - (m0.x + m0.width), 0.0);
        assert_eq!(m2.x - (m1.x + m1.width), 0.0);
        assert_eq!(m2.x + m2.width, 0.0);
        assert_eq!(m0.overlap_area(&m1), 0.0);
        assert_eq!(m1.overlap_area(&m2), 0.0);

        // Non-resizable window near bottom-right corner preserves exact size & clamps inside Display 2.
        let small_d2 = WindowRect {
            x: -1280.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0,
        };
        let nr_desktops = vec![
            desktop("space:1", "disp-1", true, "user", frame_d1),
            desktop("space:small", "disp-small", true, "user", small_d2),
        ];
        let mut fixed_win = app_window(
            "9:1",
            "Calculator",
            "com.apple.calculator",
            "space:1",
            true,
            WindowRect {
                x: 1650.0,
                y: 950.0,
                width: 420.0,
                height: 310.0,
            },
        );
        fixed_win.resizable = false;
        let nr_plan = plan_move_tiled_windows_to_display(
            &[fixed_win],
            &nr_desktops,
            None,
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(nr_plan.assignments.len(), 1);
        let nr = &nr_plan.assignments[0];
        assert!(!nr.resizable);
        assert_eq!(nr.desktop_id.as_deref(), Some("space:small"));
        assert_eq!(nr.target.width, 420.0);
        assert_eq!(nr.target.height, 310.0);
        assert!(nr.target.x >= small_d2.x);
        assert!(nr.target.y >= small_d2.y);
        assert!(nr.target.x + nr.target.width <= small_d2.x + small_d2.width);
        assert!(nr.target.y + nr.target.height <= small_d2.y + small_d2.height);
    }

    #[test]
    fn display_cycling_three_displays_explicit_target_and_error_handling() {
        let f_left = WindowRect { x: -2560.0, y: 0.0, width: 2560.0, height: 1440.0 };
        let f_mid = WindowRect { x: 0.0, y: 39.0, width: 1800.0, height: 1084.0 };
        let f_right = WindowRect { x: 1800.0, y: 0.0, width: 1920.0, height: 1080.0 };
        let desktops = vec![
            desktop("space:mid", "disp-mid", true, "user", f_mid),
            desktop("space:mid-2", "disp-mid", false, "user", f_mid),
            desktop("space:mid-fs", "disp-mid", false, "fullscreen", f_mid),
            desktop("space:right", "disp-right", true, "user", f_right),
            desktop("space:left", "disp-left", true, "user", f_left),
            desktop("space:left-2", "disp-left", false, "user", f_left),
        ];

        let active = list_active_displays(&desktops);
        let ids: Vec<&str> = active.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, vec!["space:left", "space:mid", "space:right"]);

        // Next cycling: left -> mid -> right -> left.
        assert_eq!(
            resolve_move_target_display("space:left", &desktops, Some(DisplayMoveDirection::Next), None)
                .unwrap()
                .id,
            "space:mid"
        );
        assert_eq!(
            resolve_move_target_display("space:mid", &desktops, Some(DisplayMoveDirection::Next), None)
                .unwrap()
                .id,
            "space:right"
        );
        assert_eq!(
            resolve_move_target_display("space:right", &desktops, Some(DisplayMoveDirection::Next), None)
                .unwrap()
                .id,
            "space:left"
        );

        // Previous cycling: left -> right -> mid -> left.
        assert_eq!(
            resolve_move_target_display("space:left", &desktops, Some(DisplayMoveDirection::Previous), None)
                .unwrap()
                .id,
            "space:right"
        );
        assert_eq!(
            resolve_move_target_display("space:right", &desktops, Some(DisplayMoveDirection::Previous), None)
                .unwrap()
                .id,
            "space:mid"
        );
        assert_eq!(
            resolve_move_target_display("space:mid", &desktops, Some(DisplayMoveDirection::Previous), None)
                .unwrap()
                .id,
            "space:left"
        );

        // Explicit target display selection.
        assert_eq!(
            resolve_move_target_display("space:left", &desktops, None, Some("space:right"))
                .unwrap()
                .id,
            "space:right"
        );
        assert_eq!(
            resolve_move_target_display("space:right", &desktops, None, Some("space:left"))
                .unwrap()
                .id,
            "space:left"
        );

        // Same-display, inactive Space, fullscreen Space, and unknown target rejections.
        assert!(resolve_move_target_display("space:mid", &desktops, None, Some("space:mid")).is_err());
        assert!(resolve_move_target_display("space:mid", &desktops, None, Some("space:mid-2")).is_err());
        assert!(resolve_move_target_display("space:mid", &desktops, None, Some("space:mid-fs")).is_err());
        assert!(resolve_move_target_display("space:mid", &desktops, None, Some("space:left-2")).is_err());
        assert!(resolve_move_target_display("space:mid", &desktops, None, Some("space:missing")).is_err());

        // Single-display error.
        let single_display = vec![
            desktop("space:mid", "disp-mid", true, "user", f_mid),
            desktop("space:mid-2", "disp-mid", false, "user", f_mid),
        ];
        let err = resolve_move_target_display(
            "space:mid",
            &single_display,
            Some(DisplayMoveDirection::Next),
            None,
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "Only one active display is available");

        let win = app_window("1:1", "Chrome", "com.google.Chrome", "space:mid", true, WindowRect {
            x: 0.0,
            y: 39.0,
            width: 900.0,
            height: 542.0,
        });
        let plan_err = plan_move_tiled_windows_to_display(
            &[win],
            &single_display,
            None,
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap_err();
        assert_eq!(plan_err.to_string(), "Only one active display is available");
    }

    #[test]
    fn move_tiled_skips_fullscreen_xcast_unpositionable_and_respects_explicit_source() {
        let frame_d1 = WindowRect { x: 0.0, y: 39.0, width: 1800.0, height: 1084.0 };
        let frame_d2 = WindowRect { x: -2560.0, y: 0.0, width: 2560.0, height: 1440.0 };
        let desktops = vec![
            desktop("space:1", "disp-1", true, "user", frame_d1),
            desktop("space:1-off", "disp-1", false, "user", frame_d1),
            desktop("space:1-fs", "disp-1", false, "fullscreen", frame_d1),
            desktop("space:2", "disp-2", true, "user", frame_d2),
        ];

        let xcast_win = app_window(
            "1:xcast",
            "XCast",
            "dev.xcast.desktop",
            "space:1",
            true,
            WindowRect { x: 500.0, y: 200.0, width: 750.0, height: 480.0 },
        );
        let chrome_left = app_window(
            "10:1",
            "Google Chrome",
            "com.google.Chrome",
            "space:1",
            false,
            WindowRect { x: 0.0, y: 39.0, width: 900.0, height: 1084.0 },
        );
        let chrome_right = app_window(
            "10:2",
            "Google Chrome",
            "com.google.Chrome",
            "space:1",
            false,
            WindowRect { x: 900.0, y: 39.0, width: 900.0, height: 1084.0 },
        );
        let mut fs_win = app_window(
            "10:fs",
            "Safari",
            "com.apple.Safari",
            "space:1-fs",
            false,
            WindowRect { x: 0.0, y: 0.0, width: 1800.0, height: 1169.0 },
        );
        fs_win.fullscreen = true;
        fs_win.bounds = None;
        let mut unpos_win = app_window(
            "10:unpos",
            "Dialog",
            "com.example.Dialog",
            "space:1",
            false,
            WindowRect { x: 400.0, y: 400.0, width: 300.0, height: 200.0 },
        );
        unpos_win.positionable = false;
        let inactive_space_win = app_window(
            "10:off",
            "Notes",
            "com.apple.Notes",
            "space:1-off",
            false,
            WindowRect { x: 100.0, y: 100.0, width: 600.0, height: 400.0 },
        );
        let d2_win = app_window(
            "20:1",
            "Terminal",
            "com.apple.Terminal",
            "space:2",
            false,
            WindowRect { x: -2560.0, y: 0.0, width: 1280.0, height: 1440.0 },
        );

        let windows = vec![
            xcast_win,
            chrome_left,
            chrome_right,
            fs_win.clone(),
            unpos_win.clone(),
            inactive_space_win,
            d2_win,
        ];

        // Explicit source space:1 moves only 10:1 and 10:2, skipping XCast, fullscreen, unpositionable, and inactive-Space windows.
        let plan = plan_move_tiled_windows_to_display(
            &windows,
            &desktops,
            None,
            Some("space:1"),
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(plan.source_desktop_id, "space:1");
        assert_eq!(plan.target_desktop_id, "space:2");
        assert_eq!(plan.skipped_fullscreen, 1);
        assert_eq!(plan.skipped_unpositionable, 1);
        let moved_ids: Vec<&str> = plan.assignments.iter().map(|a| a.window_id.as_str()).collect();
        assert_eq!(moved_ids, vec!["10:1", "10:2"]);
        assert_eq!(
            plan.assignments[0].target,
            WindowRect { x: -2560.0, y: 0.0, width: 1280.0, height: 1440.0 }
        );
        assert_eq!(
            plan.assignments[1].target,
            WindowRect { x: -1280.0, y: 0.0, width: 1280.0, height: 1440.0 }
        );

        // If a pinned session lives on space:1 but user explicitly asks to move space:2,
        // Case A does not hijack space:1 and Case B moves space:2 cleanly.
        let mut pinned_on_d1 = PinnedTileState::default();
        pinned_on_d1.set_session_with_layout(
            "Chrome · Halves",
            Some(AppTileLayout::HalvesHorizontal),
            Some("space:1".to_owned()),
            vec![PinnedTileWindow {
                window_id: "10:1".to_owned(),
                locked_rect: WindowRect { x: 0.0, y: 39.0, width: 900.0, height: 1084.0 },
                desktop_id: "space:1".to_owned(),
                app_name: "Google Chrome".to_owned(),
            }],
        );
        let d2_plan = plan_move_tiled_windows_to_display(
            &windows,
            &desktops,
            Some(&pinned_on_d1),
            Some("space:2"),
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(d2_plan.source_desktop_id, "space:2");
        assert_eq!(d2_plan.target_desktop_id, "space:1");
        assert!(!d2_plan.preserve_lock);
        assert_eq!(d2_plan.assignments.len(), 1);
        assert_eq!(d2_plan.assignments[0].window_id, "20:1");
        assert_eq!(
            d2_plan.assignments[0].target,
            WindowRect { x: 0.0, y: 39.0, width: 900.0, height: 1084.0 }
        );

        // Explicit same-display target fails cleanly.
        assert!(plan_move_tiled_windows_to_display(
            &windows,
            &desktops,
            Some(&pinned_on_d1),
            Some("space:1"),
            None,
            Some("space:1"),
            WindowGaps::default(),
        )
        .is_err());

        // Source display with only fullscreen/unpositionable windows returns clean error.
        let unmovable_only = vec![fs_win, unpos_win];
        assert!(plan_move_tiled_windows_to_display(
            &unmovable_only,
            &desktops,
            None,
            Some("space:1"),
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .is_err());
    }

    #[test]
    fn parse_display_move_query_supports_direction_index_resolution_and_substrings() {
        let f_left = WindowRect { x: -2560.0, y: 0.0, width: 2560.0, height: 1440.0 };
        let f_mid = WindowRect { x: 0.0, y: 39.0, width: 1800.0, height: 1084.0 };
        let f_right = WindowRect { x: 1800.0, y: 0.0, width: 1920.0, height: 1080.0 };
        let desktops = vec![
            desktop("space:mid", "disp-builtin", true, "user", f_mid),
            desktop("space:left", "disp-dell", true, "user", f_left),
            desktop("space:right", "disp-lg", true, "user", f_right),
        ];

        // Sorted active displays: [1: space:left (2560x1440), 2: space:mid (1800x1084), 3: space:right (1920x1080)].
        assert_eq!(
            parse_display_move_query("next", &desktops, "space:mid").as_deref(),
            Some("space:right")
        );
        assert_eq!(
            parse_display_move_query("Next Display", &desktops, "space:mid").as_deref(),
            Some("space:right")
        );
        assert_eq!(
            parse_display_move_query("prev", &desktops, "space:mid").as_deref(),
            Some("space:left")
        );
        assert_eq!(
            parse_display_move_query("previous", &desktops, "space:mid").as_deref(),
            Some("space:left")
        );
        assert_eq!(
            parse_display_move_query("1", &desktops, "space:mid").as_deref(),
            Some("space:left")
        );
        assert_eq!(
            parse_display_move_query("display 1", &desktops, "space:mid").as_deref(),
            Some("space:left")
        );
        assert_eq!(
            parse_display_move_query("3", &desktops, "space:mid").as_deref(),
            Some("space:right")
        );
        assert_eq!(
            parse_display_move_query("2560×1440", &desktops, "space:mid").as_deref(),
            Some("space:left")
        );
        assert_eq!(
            parse_display_move_query("2560x1440", &desktops, "space:mid").as_deref(),
            Some("space:left")
        );
        assert_eq!(
            parse_display_move_query("1920", &desktops, "space:mid").as_deref(),
            Some("space:right")
        );
        assert_eq!(
            parse_display_move_query("dell", &desktops, "space:mid").as_deref(),
            Some("space:left")
        );
        assert_eq!(
            parse_display_move_query("disp-lg", &desktops, "space:mid").as_deref(),
            Some("space:right")
        );
        assert_eq!(
            parse_display_move_query("display 3 1920x1080", &desktops, "space:mid").as_deref(),
            Some("space:right")
        );
        assert_eq!(
            parse_display_move_query("Display 1 (2560×1440)", &desktops, "space:mid").as_deref(),
            Some("space:left")
        );
        assert_eq!(
            parse_display_move_query("Display 3 · 1920×1080", &desktops, "space:mid").as_deref(),
            Some("space:right")
        );

        // Same display, invalid indices, empty/unknown queries, and single display all return None.
        assert_eq!(parse_display_move_query("2", &desktops, "space:mid"), None);
        assert_eq!(parse_display_move_query("space:mid", &desktops, "space:mid"), None);
        assert_eq!(parse_display_move_query("1800x1084", &desktops, "space:mid"), None);
        assert_eq!(parse_display_move_query("0", &desktops, "space:mid"), None);
        assert_eq!(parse_display_move_query("4", &desktops, "space:mid"), None);
        assert_eq!(parse_display_move_query("", &desktops, "space:mid"), None);
        assert_eq!(parse_display_move_query("   ", &desktops, "space:mid"), None);
        assert_eq!(parse_display_move_query("nonexistent", &desktops, "space:mid"), None);

        let single = vec![desktop("space:mid", "disp-builtin", true, "user", f_mid)];
        assert_eq!(parse_display_move_query("next", &single, "space:mid"), None);
    }

    #[test]
    fn resolve_tile_scope_after_display_switch_upgrades_only_when_target_empty() {
        let d1 = desktop(
            "space:1",
            "disp-1",
            true,
            "user",
            WindowRect {
                x: 0.0,
                y: 39.0,
                width: 1800.0,
                height: 1084.0,
            },
        );
        let d2 = desktop(
            "space:2",
            "disp-2",
            true,
            "user",
            WindowRect {
                x: -2560.0,
                y: 30.0,
                width: 2560.0,
                height: 1410.0,
            },
        );
        let desktops = vec![d1, d2];
        let mut w1 = test_window(
            "10:1",
            "space:1",
            WindowRect {
                x: 0.0,
                y: 39.0,
                width: 900.0,
                height: 1084.0,
            },
        );
        w1.bundle_id = "com.example.app".into();
        let mut w2 = test_window(
            "10:2",
            "space:1",
            WindowRect {
                x: 900.0,
                y: 39.0,
                width: 900.0,
                height: 1084.0,
            },
        );
        w2.active = false;
        w2.bundle_id = "com.example.app".into();
        let app = AppMatch::BundleOrName {
            bundle_id: "com.example.app".into(),
            app_name: "TestApp".into(),
        };

        // 2 windows on Display 1, 0 on Display 2 -> switching target to Display 2 upgrades scope.
        assert_eq!(
            resolve_tile_scope_after_display_switch(
                &[w1.clone(), w2.clone()],
                &desktops,
                Some(&app),
                "space:2",
                TileScope::ActiveDisplay
            ),
            TileScope::AllDisplays
        );
        // App has windows on both displays -> keeps ActiveDisplay.
        let mut w2_on_d2 = w2.clone();
        w2_on_d2.desktop_id = "space:2".into();
        w2_on_d2.bounds = Some(WindowRect {
            x: -2560.0,
            y: 30.0,
            width: 1200.0,
            height: 1000.0,
        });
        assert_eq!(
            resolve_tile_scope_after_display_switch(
                &[w1.clone(), w2_on_d2],
                &desktops,
                Some(&app),
                "space:2",
                TileScope::ActiveDisplay
            ),
            TileScope::ActiveDisplay
        );
        // Already AllDisplays -> stays AllDisplays.
        assert_eq!(
            resolve_tile_scope_after_display_switch(
                &[w1, w2],
                &desktops,
                Some(&app),
                "space:1",
                TileScope::AllDisplays
            ),
            TileScope::AllDisplays
        );
    }
}
