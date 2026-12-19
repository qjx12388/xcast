//! Pure-Rust Root Search widget configuration, layout packing, and snapshot model.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

pub const MAX_WIDGET_SLOTS: usize = 4;
pub const MAX_SAVED_WIDGETS: usize = 16;
pub const MAX_WIDGET_SPAN: u8 = 4;
pub const MAX_WIDGET_CONFIG_BYTES: u64 = 256 * 1024;
const MAX_CONFIG_VALUE_CHARS: usize = 128;
const MAX_CHART_POINTS: usize = 120;
const MAX_COLLECTION_ITEMS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetWidth {
    Quarter,
    Half,
    ThreeQuarters,
    Full,
}

impl WidgetWidth {
    pub fn span(self) -> u8 {
        match self {
            Self::Quarter => 1,
            Self::Half => 2,
            Self::ThreeQuarters => 3,
            Self::Full => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Quarter => "1/4",
            Self::Half => "1/2",
            Self::ThreeQuarters => "3/4",
            Self::Full => "Full",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Quarter => Self::Half,
            Self::Half => Self::ThreeQuarters,
            Self::ThreeQuarters => Self::Full,
            Self::Full => Self::Quarter,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinWidgetKind {
    NextMeeting,
    Weather,
    MediaPlaying,
    FlightTracking,
    AiUsage,
    LatestNotes,
}

impl BuiltinWidgetKind {
    pub fn all() -> &'static [Self] {
        &[
            Self::NextMeeting,
            Self::Weather,
            Self::MediaPlaying,
            Self::FlightTracking,
            Self::AiUsage,
            Self::LatestNotes,
        ]
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::NextMeeting => "next_meeting",
            Self::Weather => "weather",
            Self::MediaPlaying => "media_playing",
            Self::FlightTracking => "flight_tracking",
            Self::AiUsage => "ai_usage",
            Self::LatestNotes => "latest_notes",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().iter().copied().find(|kind| kind.id() == id)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::NextMeeting => "Next Meeting",
            Self::Weather => "Weather",
            Self::MediaPlaying => "Media Playing",
            Self::FlightTracking => "Flight Tracking",
            Self::AiUsage => "AI Usage",
            Self::LatestNotes => "Latest Notes",
        }
    }

    pub fn default_width(self) -> WidgetWidth {
        match self {
            Self::NextMeeting | Self::AiUsage | Self::LatestNotes | Self::MediaPlaying => {
                WidgetWidth::Half
            }
            Self::Weather | Self::FlightTracking => WidgetWidth::Quarter,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::NextMeeting => "calendar-16",
            Self::Weather => "cloud-sun-16",
            Self::MediaPlaying => "music-16",
            Self::FlightTracking => "airplane-16",
            Self::AiUsage => "stars-16",
            Self::LatestNotes => "blank-document-16",
        }
    }

    pub fn default_interval_seconds(self) -> u64 {
        match self {
            Self::MediaPlaying => 5,
            Self::NextMeeting | Self::LatestNotes | Self::AiUsage => 60,
            Self::Weather | Self::FlightTracking => 600,
        }
    }

    pub fn is_configurable(self) -> bool {
        matches!(
            self,
            Self::NextMeeting | Self::Weather | Self::FlightTracking | Self::LatestNotes
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WidgetSource {
    Builtin {
        kind: BuiltinWidgetKind,
    },
    Extension {
        directory: String,
        widget_name: String,
        extension_title: String,
        widget_title: String,
        interval_seconds: u64,
    },
}

impl WidgetSource {
    pub fn display_title(&self) -> &str {
        match self {
            Self::Builtin { kind } => kind.title(),
            Self::Extension { widget_title, .. } => widget_title,
        }
    }

    pub fn interval_seconds(&self) -> u64 {
        match self {
            Self::Builtin { kind } => kind.default_interval_seconds(),
            Self::Extension {
                interval_seconds, ..
            } => (*interval_seconds).max(60),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetSlot {
    pub id: String,
    pub source: WidgetSource,
    pub width: WidgetWidth,
    pub enabled: bool,
    #[serde(default)]
    pub config: HashMap<String, String>,
}

impl WidgetSlot {
    pub fn builtin(kind: BuiltinWidgetKind, width: WidgetWidth, enabled: bool) -> Self {
        Self {
            id: format!("builtin:{}", kind.id()),
            source: WidgetSource::Builtin { kind },
            width,
            enabled,
            config: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetsConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_true")]
    pub show_in_root_search: bool,
    #[serde(default)]
    pub slots: Vec<WidgetSlot>,
}

fn default_version() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

impl Default for WidgetsConfig {
    fn default() -> Self {
        Self {
            version: 1,
            show_in_root_search: true,
            slots: Vec::new(),
        }
    }
}

fn is_safe_widget_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.starts_with('.')
        && !value.ends_with('.')
        && !value.contains("..")
        && !value.contains('/')
        && !value.contains('\\')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

fn validate_slot(slot: &WidgetSlot) -> Result<()> {
    if !is_safe_widget_token(&slot.id) {
        bail!("invalid widget slot id");
    }
    if let WidgetSource::Extension { widget_name, .. } = &slot.source {
        if !is_safe_widget_token(widget_name) || widget_name.contains(':') {
            bail!("invalid extension widget name");
        }
    }
    for (k, v) in &slot.config {
        if k.trim().is_empty() || k.len() > 64 {
            bail!("invalid widget config key");
        }
        if v.chars().count() > MAX_CONFIG_VALUE_CHARS {
            bail!("widget config value exceeds {MAX_CONFIG_VALUE_CHARS} characters");
        }
    }
    Ok(())
}

impl WidgetsConfig {
    /// Account-free, network-free starter layout using only local data.
    pub fn starter_slots() -> Vec<WidgetSlot> {
        vec![
            WidgetSlot::builtin(BuiltinWidgetKind::LatestNotes, WidgetWidth::Half, true),
            WidgetSlot::builtin(BuiltinWidgetKind::AiUsage, WidgetWidth::Half, true),
        ]
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(err).with_context(|| format!("stat {}", path.display())),
        };
        if meta.file_type().is_symlink() {
            bail!("refusing to load symlinked widgets config: {}", path.display());
        }
        if !meta.file_type().is_file() {
            bail!("widgets config is not a regular file: {}", path.display());
        }
        if meta.len() > MAX_WIDGET_CONFIG_BYTES {
            bail!("widgets config exceeds {} bytes", MAX_WIDGET_CONFIG_BYTES);
        }
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let mut config: Self =
            serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
        if config.slots.len() > MAX_SAVED_WIDGETS {
            config.slots.truncate(MAX_SAVED_WIDGETS);
        }
        let mut seen = HashSet::new();
        let mut enabled_count = 0usize;
        config.slots.retain(|slot| {
            if validate_slot(slot).is_err() || !seen.insert(slot.id.clone()) {
                return false;
            }
            true
        });
        for slot in &mut config.slots {
            if slot.enabled {
                if enabled_count < MAX_WIDGET_SLOTS {
                    enabled_count += 1;
                } else {
                    slot.enabled = false;
                }
            }
        }
        Ok(config)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        let parent = path.parent().context("widgets config parent directory")?;
        fs::create_dir_all(parent)?;
        let temp = parent.join(format!("widgets-{}.tmp", std::process::id()));
        let payload = serde_json::to_vec_pretty(self)?;
        if payload.len() as u64 > MAX_WIDGET_CONFIG_BYTES {
            bail!("widgets config exceeds {} bytes", MAX_WIDGET_CONFIG_BYTES);
        }
        fs::write(&temp, payload)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
        }
        fs::rename(&temp, path)?;
        Ok(())
    }

    pub fn enabled_count(&self) -> usize {
        self.slots.iter().filter(|slot| slot.enabled).count()
    }

    pub fn add_slot(&mut self, slot: WidgetSlot) -> Result<()> {
        validate_slot(&slot)?;
        if self.slots.iter().any(|existing| existing.id == slot.id) {
            bail!("widget is already added");
        }
        if self.slots.len() >= MAX_SAVED_WIDGETS {
            bail!("maximum of {MAX_SAVED_WIDGETS} saved widgets reached");
        }
        if slot.enabled && self.enabled_count() >= MAX_WIDGET_SLOTS {
            bail!("maximum of {MAX_WIDGET_SLOTS} enabled widgets reached");
        }
        self.slots.push(slot);
        Ok(())
    }

    pub fn remove_slot(&mut self, id: &str) -> bool {
        let before = self.slots.len();
        self.slots.retain(|slot| slot.id != id);
        self.slots.len() != before
    }

    pub fn reorder_slot(&mut self, id: &str, move_up: bool) -> bool {
        let Some(index) = self.slots.iter().position(|slot| slot.id == id) else {
            return false;
        };
        if move_up {
            if index == 0 {
                return false;
            }
            self.slots.swap(index - 1, index);
            true
        } else {
            if index + 1 >= self.slots.len() {
                return false;
            }
            self.slots.swap(index, index + 1);
            true
        }
    }

    pub fn cycle_width(&mut self, id: &str) -> Option<WidgetWidth> {
        let slot = self.slots.iter_mut().find(|slot| slot.id == id)?;
        slot.width = slot.width.next();
        Some(slot.width)
    }

    pub fn toggle_enabled(&mut self, id: &str) -> Result<bool> {
        let enabled_count = self.enabled_count();
        let slot = self
            .slots
            .iter_mut()
            .find(|slot| slot.id == id)
            .context("widget slot not found")?;
        if !slot.enabled && enabled_count >= MAX_WIDGET_SLOTS {
            bail!("maximum of {MAX_WIDGET_SLOTS} enabled widgets reached");
        }
        slot.enabled = !slot.enabled;
        Ok(slot.enabled)
    }

    pub fn update_config(&mut self, id: &str, key: &str, value: &str) -> Result<()> {
        let key = key.trim();
        let value = value.trim();
        if key.is_empty() || key.len() > 64 {
            bail!("invalid widget config key");
        }
        if value.chars().count() > MAX_CONFIG_VALUE_CHARS {
            bail!("widget config value exceeds {MAX_CONFIG_VALUE_CHARS} characters");
        }
        let slot = self
            .slots
            .iter_mut()
            .find(|slot| slot.id == id)
            .context("widget slot not found")?;
        if value.is_empty() {
            slot.config.remove(key);
        } else {
            slot.config.insert(key.to_owned(), value.to_owned());
        }
        Ok(())
    }

    pub fn visible_rows(&self) -> Vec<Vec<&WidgetSlot>> {
        let mut rows: Vec<Vec<&WidgetSlot>> = Vec::new();
        let mut current_row: Vec<&WidgetSlot> = Vec::new();
        let mut used_span: u8 = 0;
        for slot in self.slots.iter().filter(|slot| slot.enabled).take(MAX_WIDGET_SLOTS) {
            let span = slot.width.span().min(MAX_WIDGET_SPAN);
            if !current_row.is_empty() && used_span + span > MAX_WIDGET_SPAN {
                rows.push(current_row);
                current_row = Vec::new();
                used_span = 0;
            }
            current_row.push(slot);
            used_span += span;
        }
        if !current_row.is_empty() {
            rows.push(current_row);
        }
        rows
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetActionRef {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetListItem {
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub accessory: Option<String>,
    #[serde(default)]
    pub action: Option<WidgetActionRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetStatItem {
    pub title: String,
    pub value: String,
    #[serde(default)]
    pub fraction: Option<f64>,
    #[serde(default)]
    pub is_stale: bool,
    #[serde(default)]
    pub action: Option<WidgetActionRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetGaugeItem {
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub fraction: Option<f64>,
    #[serde(default)]
    pub is_stale: bool,
    #[serde(default)]
    pub action: Option<WidgetActionRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetChartItem {
    pub title: String,
    #[serde(default)]
    pub value_label: Option<String>,
    #[serde(default)]
    pub points: Vec<Option<f64>>,
    #[serde(default)]
    pub action: Option<WidgetActionRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WidgetContent {
    Status {
        title: String,
        #[serde(default)]
        subtitle: Option<String>,
    },
    List {
        layout: String,
        items: Vec<WidgetListItem>,
    },
    Stats {
        items: Vec<WidgetStatItem>,
    },
    Gauges {
        variant: String,
        items: Vec<WidgetGaugeItem>,
    },
    Charts {
        items: Vec<WidgetChartItem>,
    },
    Timer {
        title: String,
        #[serde(default)]
        subtitle: Option<String>,
        #[serde(default)]
        ends_at: Option<i64>,
        #[serde(default)]
        started_at: Option<i64>,
        #[serde(default)]
        paused_at: Option<i64>,
        #[serde(default)]
        duration: Option<u64>,
    },
    Media {
        title: String,
        #[serde(default)]
        artist: Option<String>,
        is_playing: bool,
        position: f64,
        #[serde(default)]
        duration: Option<f64>,
        #[serde(default)]
        toggle_action_id: Option<String>,
        #[serde(default)]
        next_action_id: Option<String>,
        #[serde(default)]
        prev_action_id: Option<String>,
    },
    Empty {
        title: String,
        #[serde(default)]
        subtitle: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetSnapshot {
    pub slot_id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    pub content: WidgetContent,
    #[serde(default)]
    pub primary_action: Option<WidgetActionRef>,
    #[serde(default)]
    pub is_loading: bool,
    #[serde(default)]
    pub is_stale: bool,
    #[serde(default)]
    pub error: Option<String>,
    pub updated_at_epoch: u64,
}

fn first_action(value: &Value) -> Option<WidgetActionRef> {
    let first = value.as_array()?.first()?;
    let id = first["id"].as_str()?;
    let title = first["title"].as_str().unwrap_or("Open");
    Some(WidgetActionRef {
        id: id.to_owned(),
        title: title.to_owned(),
    })
}

fn widget_text_string(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value["value"].as_str().map(str::to_owned))
}

fn empty_content(view: &Value, fallback_title: &str) -> WidgetContent {
    if let Some(empty) = view.get("emptyState") {
        let title = empty["title"].as_str().unwrap_or(fallback_title).to_owned();
        let subtitle = empty["subtitle"].as_str().map(str::to_owned);
        WidgetContent::Empty { title, subtitle }
    } else {
        WidgetContent::Empty {
            title: fallback_title.to_owned(),
            subtitle: Some("Nothing here yet".to_owned()),
        }
    }
}

impl WidgetSnapshot {
    pub fn from_extension_view(
        slot_id: &str,
        fallback_title: &str,
        icon: Option<String>,
        view: &Value,
        updated_at_epoch: u64,
    ) -> Option<Self> {
        if view["kind"] != "widget" {
            return None;
        }
        let template = view["template"].as_str()?;
        let is_loading = view["isLoading"].as_bool().unwrap_or(false);
        let primary_action = first_action(&view["actions"]);
        let content = match template {
            "status" => WidgetContent::Status {
                title: view["title"].as_str().unwrap_or(fallback_title).to_owned(),
                subtitle: view["subtitle"].as_str().map(str::to_owned),
            },
            "list" => {
                let items: Vec<WidgetListItem> = view["items"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .take(MAX_COLLECTION_ITEMS)
                            .map(|item| WidgetListItem {
                                title: item["title"].as_str().unwrap_or_default().to_owned(),
                                subtitle: widget_text_string(&item["subtitle"]),
                                accessory: item["accessories"]
                                    .as_array()
                                    .and_then(|acc| acc.first())
                                    .and_then(|acc| widget_text_string(&acc["text"])),
                                action: first_action(&item["actions"]),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if items.is_empty() {
                    empty_content(view, fallback_title)
                } else {
                    WidgetContent::List {
                        layout: view["layout"].as_str().unwrap_or("tiles").to_owned(),
                        items,
                    }
                }
            }
            "stats" => {
                let items: Vec<WidgetStatItem> = view["items"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .take(MAX_COLLECTION_ITEMS)
                            .map(|item| WidgetStatItem {
                                title: item["title"].as_str().unwrap_or_default().to_owned(),
                                value: item["value"].as_str().unwrap_or_default().to_owned(),
                                fraction: item["fraction"].as_f64().map(|f| f.clamp(0.0, 1.0)),
                                is_stale: item["isStale"].as_bool().unwrap_or(false),
                                action: first_action(&item["actions"]),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if items.is_empty() {
                    empty_content(view, fallback_title)
                } else {
                    WidgetContent::Stats { items }
                }
            }
            "gauges" => {
                let items: Vec<WidgetGaugeItem> = view["items"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .take(MAX_COLLECTION_ITEMS)
                            .map(|item| WidgetGaugeItem {
                                title: item["title"].as_str().unwrap_or_default().to_owned(),
                                subtitle: item["subtitle"].as_str().map(str::to_owned),
                                value: item["value"].as_str().map(str::to_owned),
                                fraction: item["fraction"].as_f64().map(|f| f.clamp(0.0, 1.0)),
                                is_stale: item["isStale"].as_bool().unwrap_or(false),
                                action: first_action(&item["actions"]),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if items.is_empty() {
                    empty_content(view, fallback_title)
                } else {
                    WidgetContent::Gauges {
                        variant: view["variant"].as_str().unwrap_or("ring").to_owned(),
                        items,
                    }
                }
            }
            "charts" => {
                let items: Vec<WidgetChartItem> = view["items"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .take(MAX_COLLECTION_ITEMS)
                            .map(|item| {
                                let points = item["points"]
                                    .as_array()
                                    .map(|pts| {
                                        pts.iter()
                                            .take(MAX_CHART_POINTS)
                                            .map(|pt| {
                                                if pt.is_null() {
                                                    None
                                                } else if pt.is_number() {
                                                    pt.as_f64()
                                                } else {
                                                    pt["value"].as_f64()
                                                }
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                WidgetChartItem {
                                    title: item["title"].as_str().unwrap_or_default().to_owned(),
                                    value_label: item["accessories"]
                                        .as_array()
                                        .and_then(|acc| acc.first())
                                        .and_then(|acc| widget_text_string(&acc["text"])),
                                    points,
                                    action: first_action(&item["actions"]),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if items.is_empty() {
                    empty_content(view, fallback_title)
                } else {
                    WidgetContent::Charts { items }
                }
            }
            "timer" => {
                let ends_at = view["endsAt"].as_f64().map(|v| v as i64);
                let started_at = view["startedAt"].as_f64().map(|v| v as i64);
                if ends_at.is_none() && started_at.is_none() {
                    empty_content(view, fallback_title)
                } else {
                    WidgetContent::Timer {
                        title: view["title"].as_str().unwrap_or(fallback_title).to_owned(),
                        subtitle: view["subtitle"].as_str().map(str::to_owned),
                        ends_at,
                        started_at,
                        paused_at: view["pausedAt"].as_f64().map(|v| v as i64),
                        duration: view["duration"].as_f64().map(|v| v.max(0.0) as u64),
                    }
                }
            }
            "media" => {
                if let Some(m) = view.get("media").filter(|v| v.is_object()) {
                    WidgetContent::Media {
                        title: m["title"].as_str().unwrap_or(fallback_title).to_owned(),
                        artist: m["artist"].as_str().map(str::to_owned),
                        is_playing: m["isPlaying"].as_bool().unwrap_or(false),
                        position: m["position"].as_f64().unwrap_or(0.0).max(0.0),
                        duration: m["duration"].as_f64().filter(|d| d.is_finite() && *d >= 0.0),
                        toggle_action_id: view["mediaActions"]["togglePlayback"]
                            .as_str()
                            .map(str::to_owned),
                        next_action_id: view["mediaActions"]["next"].as_str().map(str::to_owned),
                        prev_action_id: view["mediaActions"]["previous"]
                            .as_str()
                            .map(str::to_owned),
                    }
                } else {
                    empty_content(view, fallback_title)
                }
            }
            _ => return None,
        };
        Some(Self {
            slot_id: slot_id.to_owned(),
            title: fallback_title.to_owned(),
            icon,
            content,
            primary_action,
            is_loading,
            is_stale: false,
            error: None,
            updated_at_epoch,
        })
    }
}

pub fn format_timer_display(
    ends_at: Option<i64>,
    started_at: Option<i64>,
    paused_at: Option<i64>,
    now_ms: i64,
) -> Option<String> {
    let reference = paused_at.unwrap_or(now_ms);
    let secs = if let Some(end) = ends_at {
        ((end - reference).max(0) / 1000) as u64
    } else {
        let start = started_at?;
        ((reference - start).max(0) / 1000) as u64
    };
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    if hours > 0 {
        Some(format!("{hours}:{minutes:02}:{seconds:02}"))
    } else {
        Some(format!("{minutes:02}:{seconds:02}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn widgets_config_persists_with_0600_and_rejects_symlinks() {
        let dir = std::env::temp_dir().join(format!("xcast-widgets-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("widgets.json");
        let mut cfg = WidgetsConfig::default();
        assert!(cfg.slots.is_empty());
        for slot in WidgetsConfig::starter_slots() {
            cfg.add_slot(slot).unwrap();
        }
        cfg.save_to(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let loaded = WidgetsConfig::load_from(&path).unwrap();
        assert_eq!(loaded, cfg);

        #[cfg(unix)]
        {
            let link = dir.join("widgets-link.json");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(WidgetsConfig::load_from(&link).is_err());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn widgets_config_enforces_cap_widths_rows_reorder_and_config() {
        let mut cfg = WidgetsConfig::default();
        cfg.add_slot(WidgetSlot::builtin(BuiltinWidgetKind::Weather, WidgetWidth::Quarter, true)).unwrap();
        cfg.add_slot(WidgetSlot::builtin(BuiltinWidgetKind::LatestNotes, WidgetWidth::ThreeQuarters, true)).unwrap();
        cfg.add_slot(WidgetSlot::builtin(BuiltinWidgetKind::AiUsage, WidgetWidth::Half, true)).unwrap();
        cfg.add_slot(WidgetSlot::builtin(BuiltinWidgetKind::NextMeeting, WidgetWidth::Half, true)).unwrap();
        assert!(cfg.add_slot(WidgetSlot::builtin(BuiltinWidgetKind::MediaPlaying, WidgetWidth::Half, true)).is_err());

        // Disabled 5th slot is allowed
        cfg.add_slot(WidgetSlot::builtin(BuiltinWidgetKind::MediaPlaying, WidgetWidth::Half, false)).unwrap();
        assert!(cfg.toggle_enabled("builtin:media_playing").is_err());

        let rows = cfg.visible_rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 2);
        assert_eq!(rows[1].len(), 2);

        assert_eq!(cfg.cycle_width("builtin:weather"), Some(WidgetWidth::Half));
        assert!(cfg.reorder_slot("builtin:latest_notes", true));
        assert_eq!(cfg.slots[0].id, "builtin:latest_notes");

        cfg.update_config("builtin:weather", "location", "Tokyo").unwrap();
        assert_eq!(cfg.slots[1].config.get("location").map(String::as_str), Some("Tokyo"));
        cfg.update_config("builtin:weather", "location", "").unwrap();
        assert!(!cfg.slots[1].config.contains_key("location"));
        assert!(cfg.remove_slot("builtin:media_playing"));
    }

    #[test]
    fn from_extension_view_parses_all_templates_and_empty_state() {
        let status = WidgetSnapshot::from_extension_view(
            "s",
            "Status",
            None,
            &json!({"kind":"widget","template":"status","isLoading":false,"title":"OK","subtitle":"Up"}),
            1,
        )
        .unwrap();
        assert!(matches!(status.content, WidgetContent::Status { title, .. } if title == "OK"));

        let list = WidgetSnapshot::from_extension_view(
            "l",
            "List",
            None,
            &json!({"kind":"widget","template":"list","layout":"rows","items":[{"title":"A","subtitle":{"value":"B"},"accessories":[{"text":"1m"}],"actions":[{"id":"1","title":"Open"}]}]}),
            1,
        )
        .unwrap();
        assert!(matches!(list.content, WidgetContent::List { items, .. } if items.len() == 1 && items[0].accessory.as_deref() == Some("1m")));

        let empty_list = WidgetSnapshot::from_extension_view(
            "le",
            "List",
            None,
            &json!({"kind":"widget","template":"list","items":[],"emptyState":{"title":"None","subtitle":"Wait"}}),
            1,
        )
        .unwrap();
        assert!(matches!(empty_list.content, WidgetContent::Empty { title, .. } if title == "None"));

        let stats = WidgetSnapshot::from_extension_view(
            "st",
            "Stats",
            None,
            &json!({"kind":"widget","template":"stats","items":[{"title":"Hits","value":"99","fraction":1.4}]}),
            1,
        )
        .unwrap();
        assert!(matches!(stats.content, WidgetContent::Stats { items } if items[0].fraction == Some(1.0)));

        let gauges = WidgetSnapshot::from_extension_view(
            "g",
            "Gauges",
            None,
            &json!({"kind":"widget","template":"gauges","variant":"dial","items":[{"title":"CPU","fraction":0.5,"value":"50%"}]}),
            1,
        )
        .unwrap();
        assert!(matches!(gauges.content, WidgetContent::Gauges { variant, .. } if variant == "dial"));

        let charts = WidgetSnapshot::from_extension_view(
            "c",
            "Charts",
            None,
            &json!({"kind":"widget","template":"charts","items":[{"title":"Load","points":[1.0, null, {"time":2,"value":3.0}]}]}),
            1,
        )
        .unwrap();
        assert!(matches!(charts.content, WidgetContent::Charts { items } if items[0].points == vec![Some(1.0), None, Some(3.0)]));

        let timer = WidgetSnapshot::from_extension_view(
            "t",
            "Timer",
            None,
            &json!({"kind":"widget","template":"timer","title":"Focus","endsAt":120000}),
            1,
        )
        .unwrap();
        assert!(matches!(timer.content, WidgetContent::Timer { ends_at: Some(120000), .. }));

        let media = WidgetSnapshot::from_extension_view(
            "m",
            "Media",
            None,
            &json!({"kind":"widget","template":"media","media":{"title":"Song","position":10,"isPlaying":true},"mediaActions":{"togglePlayback":"1"}}),
            1,
        )
        .unwrap();
        assert!(matches!(media.content, WidgetContent::Media { toggle_action_id: Some(ref id), .. } if id == "1"));
    }

    #[test]
    fn format_timer_display_handles_countdown_stopwatch_and_pause() {
        assert_eq!(format_timer_display(Some(65_000), None, None, 0).as_deref(), Some("01:05"));
        assert_eq!(format_timer_display(Some(10_000), None, None, 20_000).as_deref(), Some("00:00"));
        assert_eq!(format_timer_display(None, Some(10_000), Some(75_000), 999_000).as_deref(), Some("01:05"));
        assert_eq!(format_timer_display(None, Some(0), None, 3_661_000).as_deref(), Some("1:01:01"));
        assert_eq!(format_timer_display(None, None, None, 0), None);
    }
}
