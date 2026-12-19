use anyhow::Result;
use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context, Entity, Focusable,
    KeyDownEvent, PathPromptOptions, ScrollHandle, WeakEntity, Window, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use xcast_core::{
    ai as core_ai, ai_cli_providers, auto_quit::AutoQuitConfig,
    calculator_online::OnlineCalculatorSettings,
    dictation::{self as core_dictation, DictationSettings},
    enterprise_policy,
    fallback_commands::FallbackCommand,
    mcp_server::{self as core_mcp_server, IssuedClientToken, McpClientTarget, McpServerConfig},
    sync_config::{SyncCategory, SyncCategorySettings},
    window_layouts::WindowGaps, Entry, EntryKind, GeneralSettings, LauncherPreference, Store,
    SUPPORTED_REGIONS,
};

use crate::{
    browser_bridge, cloud, extension, file_search, i18n, input::TextInput, launcher_hotkey,
    native_apple, saas, session, system_settings, theme, updater, Launcher, PopToRootPolicy,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Extensions,
    Ai,
    CloudSync,
    Account,
    Advanced,
    About,
}

impl SettingsTab {
    const ALL: [Self; 7] = [
        Self::General,
        Self::Extensions,
        Self::Ai,
        Self::CloudSync,
        Self::Account,
        Self::Advanced,
        Self::About,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Extensions => "Extensions",
            Self::Ai => "AI",
            Self::CloudSync => "Cloud Sync",
            Self::Account => "Account",
            Self::Advanced => "Advanced",
            Self::About => "About",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::General => "cog-16.svg",
            Self::Extensions => "box-16.svg",
            Self::Ai => "stars-16.svg",
            Self::CloudSync => "cloud-16.svg",
            Self::Account => "person-circle-16.svg",
            Self::Advanced => "command-symbol-16.svg",
            Self::About => "info-01-16.svg",
        }
    }

    pub fn from_shortcut_digit(key: &str) -> Option<Self> {
        match key {
            "1" => Some(Self::General),
            "2" => Some(Self::Extensions),
            "3" => Some(Self::Ai),
            "4" => Some(Self::CloudSync),
            "5" => Some(Self::Account),
            "6" => Some(Self::Advanced),
            "7" => Some(Self::About),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtensionFilter {
    #[default]
    All,
    Commands,
    Applications,
    Extensions,
    Scripts,
    Fallbacks,
}

impl ExtensionFilter {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Commands,
        Self::Applications,
        Self::Extensions,
        Self::Scripts,
        Self::Fallbacks,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Commands => "Commands",
            Self::Applications => "Applications",
            Self::Extensions => "Extensions",
            Self::Scripts => "Scripts",
            Self::Fallbacks => "Fallbacks",
        }
    }

    fn matches(self, kind: EntryKind) -> bool {
        match self {
            Self::All => true,
            Self::Commands => matches!(kind, EntryKind::Command),
            Self::Applications => matches!(kind, EntryKind::Application),
            Self::Extensions => matches!(kind, EntryKind::Extension),
            Self::Scripts => matches!(kind, EntryKind::ScriptCommand),
            Self::Fallbacks => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordingTarget {
    Launcher,
    Command(String),
}

pub struct SettingsInit {
    pub hotkey_text: String,
    pub launch_at_login: bool,
    pub show_in_dock: bool,
    pub compact_mode: bool,
    pub pop_to_root_policy: PopToRootPolicy,
    pub ai_usage_menubar_enabled: bool,
    pub schedule_menubar_enabled: bool,
    pub clipboard_enabled: bool,
    pub clipboard_max_age_days: u32,
    pub clipboard_max_count: u32,
    pub window_gaps: WindowGaps,
    pub file_search_scope: file_search::SearchScope,
    pub text_expansion_enabled: bool,
    pub online_calc_enabled: bool,
    pub fallback_enabled: bool,
    pub fallback_commands: Vec<FallbackCommand>,
    pub commands: Vec<(Entry, LauncherPreference)>,
}

fn default_base_url_for_protocol(protocol: &str) -> &'static str {
    match protocol {
        "anthropic" => "https://api.anthropic.com/v1",
        "claude-cli" => "cli://claude",
        "codex-cli" => "cli://codex",
        _ => "https://api.openai.com/v1",
    }
}

fn default_model_for_protocol(protocol: &str) -> &'static str {
    match protocol {
        "anthropic" | "claude-cli" => "claude-sonnet-4-20250514",
        "codex-cli" => "codex-default",
        _ => "gpt-4o",
    }
}

fn is_cli_protocol(protocol: &str) -> bool {
    matches!(protocol, "claude-cli" | "codex-cli")
}

pub(crate) fn slugify_profile_id(name: &str, protocol: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if (ch == '-' || ch.is_whitespace()) && !slug.is_empty() && !last_dash {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    match protocol {
        "anthropic" => "anthropic".to_owned(),
        "claude-cli" => "claude-cli".to_owned(),
        "codex-cli" => "codex-cli".to_owned(),
        _ => "openai-custom".to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_provider_profile(
    editing_id: Option<&str>,
    name: &str,
    protocol: &str,
    base_url: &str,
    model: &str,
    entered_key: &str,
    clear_saved_key: bool,
    reasoning: core_ai::ReasoningEffort,
    catalog: Option<&core_ai::ProviderCatalog>,
) -> core_ai::ProviderProfile {
    let protocol_norm = match protocol.trim() {
        "anthropic" | "claude-cli" | "codex-cli" => protocol.trim(),
        _ => "openai",
    };
    let id = editing_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| slugify_profile_id(name, protocol_norm));
    let resolved_url = if is_cli_protocol(protocol_norm) || base_url.trim().is_empty() {
        default_base_url_for_protocol(protocol_norm).to_owned()
    } else {
        base_url.trim().to_owned()
    };
    let resolved_key = if is_cli_protocol(protocol_norm) || clear_saved_key && entered_key.trim().is_empty() {
        String::new()
    } else if !entered_key.trim().is_empty() {
        entered_key.trim().to_owned()
    } else {
        catalog
            .and_then(|cat| cat.profiles.iter().find(|p| p.id == id))
            .map(|p| p.api_key.clone())
            .unwrap_or_default()
    };
    let existing = catalog.and_then(|cat| cat.profiles.iter().find(|p| p.id == id));
    core_ai::ProviderProfile {
        id,
        name: name.trim().to_owned(),
        protocol: protocol_norm.to_owned(),
        base_url: resolved_url,
        model: model.trim().to_owned(),
        api_key: resolved_key,
        fast_model: existing.map(|p| p.fast_model.clone()).unwrap_or_default(),
        reasoning_model: existing.map(|p| p.reasoning_model.clone()).unwrap_or_default(),
        default_reasoning: reasoning,
        context_window: existing.and_then(|p| p.context_window),
    }
}

pub(crate) fn merge_unique_search_roots(existing: &[PathBuf], added: &[PathBuf]) -> Vec<PathBuf> {
    let mut merged = existing.to_vec();
    for path in added {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !merged.iter().any(|p| p == &canonical || p == path) {
            merged.push(canonical);
        }
        if merged.len() >= 16 {
            break;
        }
    }
    merged
}

pub fn keystroke_to_hotkey_string(key: &gpui::Keystroke) -> Option<String> {
    if !(key.modifiers.control || key.modifiers.alt || key.modifiers.shift || key.modifiers.platform) {
        return None;
    }
    let raw_key = key.key.trim();
    if raw_key.is_empty()
        || matches!(
            raw_key.to_ascii_lowercase().as_str(),
            "control" | "ctrl" | "alt" | "option" | "shift" | "platform" | "cmd" | "command" | "super" | "meta" | "capslock" | "fn"
        )
    {
        return None;
    }
    let key_token = map_keystroke_token(raw_key)?;
    let mut parts = Vec::new();
    if key.modifiers.control {
        parts.push("Control");
    }
    if key.modifiers.alt {
        parts.push("Alt");
    }
    if key.modifiers.shift {
        parts.push("Shift");
    }
    if key.modifiers.platform {
        parts.push("Command");
    }
    parts.push(&key_token);
    let candidate = parts.join("+");
    launcher_hotkey::parse(&candidate).ok()?;
    Some(candidate)
}

fn map_keystroke_token(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "space" | " " => "Space".into(),
        "enter" | "return" => "Enter".into(),
        "tab" => "Tab".into(),
        "backspace" => "Backspace".into(),
        "delete" => "Delete".into(),
        "up" | "arrowup" => "ArrowUp".into(),
        "down" | "arrowdown" => "ArrowDown".into(),
        "left" | "arrowleft" => "ArrowLeft".into(),
        "right" | "arrowright" => "ArrowRight".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "`" | "backquote" => "`".into(),
        "\\" | "backslash" => "\\".into(),
        "[" | "bracketleft" => "[".into(),
        "]" | "bracketright" => "]".into(),
        "," | "comma" => ",".into(),
        "=" | "equal" => "=".into(),
        "-" | "minus" => "-".into(),
        "." | "period" => ".".into(),
        "'" | "quote" => "'".into(),
        ";" | "semicolon" => ";".into(),
        "/" | "slash" => "/".into(),
        _ => {
            if let Some(rest) = lower.strip_prefix('f') {
                if let Ok(num) = rest.parse::<u8>() {
                    if (1..=20).contains(&num) {
                        return Some(format!("F{num}"));
                    }
                }
            }
            let chars: Vec<char> = raw.chars().collect();
            if chars.len() == 1 && (chars[0].is_ascii_alphabetic() || chars[0].is_ascii_digit()) {
                chars[0].to_ascii_uppercase().to_string()
            } else {
                return None;
            }
        }
    };
    Some(mapped)
}

pub fn format_hotkey_display(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return i18n::text("Record Hotkey");
    }
    let mut parts = Vec::new();
    for token in trimmed.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = token.to_ascii_lowercase();
        let pretty = match lower.as_str() {
            "control" | "ctrl" => "⌃".to_owned(),
            "alt" | "option" => "⌥".to_owned(),
            "shift" => "⇧".to_owned(),
            "command" | "cmd" | "super" | "meta" | "commandorcontrol" | "cmdorctrl" => "⌘".to_owned(),
            "space" => "Space".to_owned(),
            "enter" | "return" => "↩".to_owned(),
            "tab" => "⇥".to_owned(),
            "backspace" => "⌫".to_owned(),
            "delete" => "⌦".to_owned(),
            "arrowup" | "up" => "↑".to_owned(),
            "arrowdown" | "down" => "↓".to_owned(),
            "arrowleft" | "left" => "←".to_owned(),
            "arrowright" | "right" => "→".to_owned(),
            "escape" | "esc" => "⎋".to_owned(),
            _ => {
                if let Some(ch) = token.strip_prefix("Key").or_else(|| token.strip_prefix("key")) {
                    ch.to_ascii_uppercase()
                } else if let Some(d) = token.strip_prefix("Digit").or_else(|| token.strip_prefix("digit")) {
                    d.to_owned()
                } else if token.len() == 1 {
                    token.to_ascii_uppercase()
                } else {
                    token.to_owned()
                }
            }
        };
        parts.push(pretty);
    }
    parts.join(" ")
}

fn entry_kind_label(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Command => "Command",
        EntryKind::Application => "Application",
        EntryKind::Extension => "Extension",
        EntryKind::ScriptCommand => "Script",
        EntryKind::Quicklink => "Quicklink",
        EntryKind::Snippet => "Snippet",
        EntryKind::Note => "Note",
        EntryKind::Calculator => "Calculator",
        EntryKind::File => "File",
    }
}

pub fn filter_extension_rows(
    entries: &[(Entry, LauncherPreference)],
    filter: ExtensionFilter,
    query: &str,
) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    entries
        .iter()
        .enumerate()
        .filter(|(_, (entry, pref))| {
            filter.matches(entry.kind)
                && (needle.is_empty()
                    || entry.title.to_lowercase().contains(&needle)
                    || i18n::entry_title(entry).to_lowercase().contains(&needle)
                    || entry.id.to_lowercase().contains(&needle)
                    || pref.alias.to_lowercase().contains(&needle)
                    || pref.hotkey.to_lowercase().contains(&needle))
        })
        .map(|(index, _)| index)
        .collect()
}

pub(crate) const SUGGESTED_HOTKEY_CHIPS: [(&str, &str); 6] = [
    ("⌃⌥←", "Control+Alt+ArrowLeft"),
    ("⌃⌥→", "Control+Alt+ArrowRight"),
    ("⌃⌥↩", "Control+Alt+Enter"),
    ("⌃⌥C", "Control+Alt+C"),
    ("⌃⌥N", "Control+Alt+N"),
    ("⌃⌥S", "Control+Alt+S"),
];

pub(crate) fn hotkey_matches_chip(current_hotkey: &str, chip_hotkey: &str) -> bool {
    let cur = current_hotkey.trim();
    if cur.is_empty() {
        return false;
    }
    match (launcher_hotkey::parse(cur), launcher_hotkey::parse(chip_hotkey)) {
        (Ok(a), Ok(b)) => a == b,
        _ => cur.eq_ignore_ascii_case(chip_hotkey),
    }
}

pub(crate) fn format_region_defaults_summary(settings: &GeneralSettings) -> String {
    let defaults = settings.region_defaults();
    let date_order = if defaults.day_first {
        "DD/MM/YYYY"
    } else {
        "MM/DD/YYYY"
    };
    let units = if defaults.metric { "Metric" } else { "Imperial" };
    match settings.region.as_deref() {
        Some(code) => {
            let name = SUPPORTED_REGIONS
                .iter()
                .find(|r| r.code == code)
                .map(|r| r.name)
                .unwrap_or(code);
            format!(
                "{code} — {name} · Date: {date_order} · Units: {units} · Currency: {}",
                defaults.currency
            )
        }
        None => format!(
            "{} · Date: {date_order} · Units: {units} · Currency: {}",
            i18n::text("Auto (System)"),
            defaults.currency
        ),
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn data_dir_path() -> Option<PathBuf> {
    xcast_core::default_db_path().parent().map(Path::to_path_buf)
}

pub(crate) fn format_pairing_countdown(expires_at_unix: i64, now_unix: i64) -> Option<String> {
    let remaining = expires_at_unix - now_unix;
    if remaining <= 0 {
        return None;
    }
    let mins = remaining / 60;
    let secs = remaining % 60;
    if mins > 0 {
        Some(format!("{mins}:{secs:02}"))
    } else {
        Some(format!("{secs}s"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExtensionBrowserConsentItem {
    pub name: String,
    pub directory: PathBuf,
    pub allowed: bool,
}

pub(crate) fn collect_extension_browser_consents(
    data_dir: &Path,
    commands: &[(Entry, LauncherPreference)],
    store: Option<&Store>,
) -> Vec<ExtensionBrowserConsentItem> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();

    let mut push_dir = |candidate: PathBuf| {
        let canonical = candidate.canonicalize().unwrap_or(candidate);
        if seen.insert(canonical.clone()) {
            dirs.push(canonical);
        }
    };

    for (entry, _) in commands {
        if entry.kind == EntryKind::Extension && !entry.id.starts_with("remote-extension:") {
            if let Ok(target) = serde_json::from_str::<extension::ExtensionTarget>(&entry.target) {
                push_dir(target.directory);
            }
        }
    }

    if let Some(store) = store {
        for dir in extension::discover_installed_extension_directories(store, data_dir) {
            push_dir(dir);
        }
    }

    let mut items = Vec::new();
    for dir in dirs {
        if let Ok(Some(allowed)) = extension::browser_extension_consent(data_dir, &dir) {
            let name = extension::load_extension_manifest(&dir)
                .ok()
                .map(|m| {
                    if !m.title.trim().is_empty() {
                        m.title
                    } else {
                        m.name
                    }
                })
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    dir.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| dir.display().to_string())
                });
            items.push(ExtensionBrowserConsentItem {
                name,
                directory: dir,
                allowed,
            });
        }
    }
    items.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.directory.cmp(&b.directory))
    });
    items
}

fn load_enterprise_blocked_websites() -> (Vec<String>, bool) {
    let Ok(Some(envelope)) = enterprise_policy::load_effective_managed_policy() else {
        return (Vec::new(), false);
    };
    let stale = envelope.is_stale(unix_now());
    let mut domains = Vec::new();
    for raw in &envelope.policy.blocked_websites {
        let normalized = enterprise_policy::normalize_blocked_website(raw)
            .unwrap_or_else(|_| raw.trim().to_ascii_lowercase());
        if !normalized.is_empty() && !domains.contains(&normalized) {
            domains.push(normalized);
        }
    }
    (domains, stale)
}

pub(crate) fn update_dictation_always_start_new_chat(
    existing: &DictationSettings,
    always_start_new_chat: bool,
) -> DictationSettings {
    let mut next = existing.clone();
    next.always_start_new_chat = always_start_new_chat;
    next.vocabulary = core_dictation::normalize_vocabulary(&next.vocabulary);
    next
}

pub(crate) fn add_dictation_vocabulary_terms(
    existing: &DictationSettings,
    raw_input: &str,
) -> DictationSettings {
    let mut combined = existing.vocabulary.clone();
    combined.extend(
        raw_input
            .split(['\n', '\r', ',', ';', '，', '、'])
            .map(str::to_owned),
    );
    let mut next = existing.clone();
    next.vocabulary = core_dictation::normalize_vocabulary(combined);
    next
}

pub(crate) fn remove_dictation_vocabulary_term(
    existing: &DictationSettings,
    term_to_remove: &str,
) -> DictationSettings {
    let target = term_to_remove.trim().to_lowercase();
    let mut next = existing.clone();
    next.vocabulary = core_dictation::normalize_vocabulary(
        existing
            .vocabulary
            .iter()
            .filter(|t| t.trim().to_lowercase() != target),
    );
    next
}

pub(crate) fn build_online_calculator_stock_settings(
    existing: &OnlineCalculatorSettings,
    enable_stock_quotes: bool,
    raw_stock_url: &str,
    entered_stock_key: &str,
    clear_saved_key: bool,
) -> OnlineCalculatorSettings {
    let trimmed_url = raw_stock_url.trim();
    let trimmed_key = entered_stock_key.trim();
    let stock_api_key = if clear_saved_key && trimmed_key.is_empty() {
        None
    } else if !trimmed_key.is_empty() {
        Some(trimmed_key.to_owned())
    } else {
        existing.stock_api_key.clone()
    };
    OnlineCalculatorSettings {
        enabled: existing.enabled,
        metric: existing.metric,
        flight_api_url: existing.flight_api_url.clone(),
        enable_stock_quotes,
        stock_api_url: (!trimmed_url.is_empty()).then(|| trimmed_url.to_owned()),
        stock_api_key,
    }
}

pub(crate) fn extension_group_key(entry: &Entry) -> Option<String> {
    if entry.kind != EntryKind::Extension {
        return None;
    }
    if entry.id.starts_with("remote-extension:") {
        let parts: Vec<&str> = entry.id.split(':').collect();
        if parts.len() >= 3 {
            return Some(format!("{}:{}:{}", parts[0], parts[1], parts[2]));
        }
        return Some(entry.id.clone());
    }
    if let Ok(target) = serde_json::from_str::<extension::ExtensionTarget>(&entry.target) {
        return Some(format!("local:{}", target.directory.display()));
    }
    if entry.id.starts_with("extension:") {
        let parts: Vec<&str> = entry.id.split(':').collect();
        if parts.len() >= 2 {
            return Some(format!("{}:{}", parts[0], parts[1]));
        }
    }
    if let Some((prefix, _)) = entry.id.rsplit_once('/') {
        return Some(prefix.to_owned());
    }
    Some(entry.id.clone())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExtensionGroupSummary {
    pub group_key: String,
    pub total_commands: usize,
    pub enabled_commands: usize,
    pub disabled_commands: usize,
}

pub(crate) fn summarize_extension_group(
    commands: &[(Entry, LauncherPreference)],
    selected: &Entry,
) -> Option<ExtensionGroupSummary> {
    let group_key = extension_group_key(selected)?;
    let mut total_commands = 0usize;
    let mut enabled_commands = 0usize;
    let mut disabled_commands = 0usize;
    for (entry, pref) in commands {
        if extension_group_key(entry).as_deref() == Some(group_key.as_str()) {
            total_commands += 1;
            if pref.disabled {
                disabled_commands += 1;
            } else {
                enabled_commands += 1;
            }
        }
    }
    (total_commands > 0).then_some(ExtensionGroupSummary {
        group_key,
        total_commands,
        enabled_commands,
        disabled_commands,
    })
}

pub(crate) fn plan_extension_bulk_toggle(
    commands: &[(Entry, LauncherPreference)],
    group_key: &str,
    disable: bool,
) -> Vec<(String, LauncherPreference)> {
    let mut updates = Vec::new();
    for (entry, pref) in commands {
        if entry.id == "xcast:settings" {
            continue;
        }
        if extension_group_key(entry).as_deref() != Some(group_key) {
            continue;
        }
        if pref.disabled == disable {
            continue;
        }
        let mut next = pref.clone();
        next.disabled = disable;
        updates.push((entry.id.clone(), next));
    }
    updates
}

pub(crate) const LOCAL_MCP_SNIPPET_TOKEN_PLACEHOLDER: &str = "YOUR_XCAST_MCP_TOKEN";

pub(crate) fn parse_local_mcp_port(raw: &str) -> Result<u16> {
    let trimmed = raw.trim();
    let port: u16 = trimmed
        .parse()
        .map_err(|_| anyhow::anyhow!("Port must be a number between 1024 and 65535"))?;
    anyhow::ensure!(
        port >= 1024,
        "Port must be between 1024 and 65535 (loopback unprivileged port)"
    );
    Ok(port)
}

pub(crate) fn local_mcp_snippet_token(newly_issued: Option<&IssuedClientToken>) -> &str {
    newly_issued
        .map(|issued| issued.plaintext_token.as_str())
        .unwrap_or(LOCAL_MCP_SNIPPET_TOKEN_PLACEHOLDER)
}

fn local_mcp_target_label(target: McpClientTarget) -> &'static str {
    match target {
        McpClientTarget::ClaudeCode => "Claude Code",
        McpClientTarget::Codex => "Codex",
        McpClientTarget::Cursor => "Cursor",
        McpClientTarget::GeminiCli => "Gemini CLI",
    }
}

pub struct SettingsWindow {
    launcher: WeakEntity<Launcher>,
    main_window: Option<WindowHandle<Launcher>>,
    active_tab: SettingsTab,
    focus: gpui::FocusHandle,
    body_scroll: ScrollHandle,
    extensions_scroll: ScrollHandle,
    inspector_scroll: ScrollHandle,
    fallbacks_scroll: ScrollHandle,
    extensions_query_input: Entity<TextInput>,
    alias_input: Entity<TextInput>,
    cloud_url_input: Entity<TextInput>,
    cloud_key_input: Entity<TextInput>,
    ai_name_input: Entity<TextInput>,
    ai_base_url_input: Entity<TextInput>,
    ai_model_input: Entity<TextInput>,
    ai_key_input: Entity<TextInput>,
    browser_blocked_input: Entity<TextInput>,
    browser_rename_input: Entity<TextInput>,
    dictation_vocab_input: Entity<TextInput>,
    stock_api_url_input: Entity<TextInput>,
    stock_api_key_input: Entity<TextInput>,
    local_mcp_port_input: Entity<TextInput>,
    local_mcp_token_label_input: Entity<TextInput>,
    extension_filter: ExtensionFilter,
    selected_ext_row: usize,
    selected_command_id: Option<String>,
    recording: Option<RecordingTarget>,
    status: Option<(String, bool)>,
    // Cached state synchronized with Launcher and disk outside render().
    hotkey_text: String,
    launch_at_login: bool,
    show_in_dock: bool,
    compact_mode: bool,
    pop_to_root_policy: PopToRootPolicy,
    layout: theme::Layout,
    general_settings: GeneralSettings,
    ai_usage_menubar_enabled: bool,
    schedule_menubar_enabled: bool,
    ai_active_summary: String,
    ai_profiles: Option<core_ai::ProviderCatalog>,
    ai_editing_id: Option<String>,
    ai_editing_has_key: bool,
    ai_clear_saved_key: bool,
    ai_protocol: String,
    ai_reasoning: core_ai::ReasoningEffort,
    ai_testing: bool,
    ai_discovered_models: Vec<String>,
    ai_cli_statuses: Option<Vec<ai_cli_providers::CliProviderStatus>>,
    ai_cli_scanning: bool,
    cloud_url: String,
    cloud_signed_in: bool,
    clipboard_enabled: bool,
    clipboard_max_age_days: u32,
    clipboard_max_count: u32,
    window_gaps: WindowGaps,
    text_expansion_enabled: bool,
    online_calc_enabled: bool,
    online_calc_settings: OnlineCalculatorSettings,
    stock_clear_saved_key: bool,
    dictation_settings: DictationSettings,
    browser_pairing: Option<browser_bridge::PairingChallenge>,
    browser_pairing_poll_active: bool,
    browser_paired_clients: Vec<browser_bridge::PairedClientInfo>,
    browser_rename_client_id: Option<String>,
    browser_personal_blocked: Vec<String>,
    browser_enterprise_blocked: Vec<String>,
    browser_enterprise_policy_stale: bool,
    browser_extension_consents: Vec<ExtensionBrowserConsentItem>,
    local_mcp_config: McpServerConfig,
    local_mcp_newly_issued: Option<IssuedClientToken>,
    local_mcp_snippet_target: McpClientTarget,
    fallback_enabled: bool,
    fallback_commands: Vec<FallbackCommand>,
    commands: Vec<(Entry, LauncherPreference)>,
    sync_categories: SyncCategorySettings,
    file_search_roots: Vec<PathBuf>,
    file_search_scope: file_search::SearchScope,
    auto_quit_rules_count: usize,
    macos_permissions: Option<native_apple::MacOsPermissionsStatus>,
    macos_permissions_loading: bool,
    sign_out_pending: bool,
    confirm_disable_ext: Option<String>,
    confirm_uninstall_ext: Option<(String, PathBuf)>,
    ext_uninstall_pending: bool,
    selected_ext_dir: Option<PathBuf>,
    selected_ext_help_md: Option<String>,
    selected_ext_help_expanded: bool,
    selected_ext_mcp_reviews: Vec<extension::DeclaredMcpReview>,
    selected_ext_mcp_error: Option<String>,
    commands_revision: u64,
    cached_filtered_key: Option<(
        u64,
        ExtensionFilter,
        String,
        xcast_core::emoji_symbols::EmojiLocale,
    )>,
    cached_filtered_indices: Vec<usize>,
    cached_ext_group_key: Option<(u64, String)>,
    cached_ext_group: Option<ExtensionGroupSummary>,
}

impl SettingsWindow {
    pub fn open(
        cx: &mut App,
        launcher: WeakEntity<Launcher>,
        main_window: Option<WindowHandle<Launcher>>,
        tab: SettingsTab,
        init: SettingsInit,
    ) -> Result<WindowHandle<Self>> {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(920.), px(640.)),
                    cx,
                ))),
                window_min_size: Some(size(px(760.), px(520.))),
                window_background: gpui::WindowBackgroundAppearance::Blurred,
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(i18n::text("XCast Settings").into()),
                    ..Default::default()
                }),
                focus: true,
                kind: WindowKind::Normal,
                is_movable: true,
                is_resizable: true,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    window.set_window_title(&i18n::text("XCast Settings"));
                    Self::new(launcher, main_window, tab, init, window, cx)
                })
            },
        )
    }

    fn new(
        launcher: WeakEntity<Launcher>,
        main_window: Option<WindowHandle<Launcher>>,
        tab: SettingsTab,
        init: SettingsInit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let extensions_query_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Search commands, extensions, and apps..."), cx);
            input
        });
        let alias_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Add alias…"), cx);
            input
        });
        let cloud_cfg = cloud::load();
        let cloud_url_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder("http://127.0.0.1:8787", cx);
            if !cloud_cfg.url.is_empty() {
                input.set_text(&cloud_cfg.url, cx);
            }
            input
        });
        let cloud_key_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("64-character hex public key (optional)"), cx);
            if !cloud_cfg.store_public_key.is_empty() {
                input.set_text(&cloud_cfg.store_public_key, cx);
            }
            input
        });
        let ai_name_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("e.g. Ollama (Local) or OpenAI"), cx);
            input
        });
        let ai_base_url_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder("https://api.openai.com/v1", cx);
            input.set_text("https://api.openai.com/v1", cx);
            input
        });
        let ai_model_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder("gpt-4o / claude-sonnet-4-20250514 / llama3.2", cx);
            input
        });
        let ai_key_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_masked(true, cx);
            input.set_placeholder(&i18n::text("API Key (leave empty for local Ollama)"), cx);
            input
        });
        let initial_online_calc =
            OnlineCalculatorSettings::load_from(&OnlineCalculatorSettings::default_path())
                .unwrap_or(OnlineCalculatorSettings {
                    enabled: init.online_calc_enabled,
                    ..OnlineCalculatorSettings::default()
                });
        let initial_local_mcp = core_mcp_server::load_config().unwrap_or_default();
        let browser_blocked_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("e.g. bank.com or *.internal.corp"), cx);
            input
        });
        let browser_rename_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Nickname (blank clears)"), cx);
            input
        });
        let dictation_vocab_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(
                &i18n::text("Add terms separated by commas (max 50 terms, 20 chars each)"),
                cx,
            );
            input
        });
        let stock_api_url_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder("https://quotes.example.com/quote", cx);
            if let Some(url) = initial_online_calc.stock_api_url.as_deref() {
                if !url.trim().is_empty() {
                    input.set_text(url, cx);
                }
            }
            input
        });
        let stock_api_key_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_masked(true, cx);
            input.set_placeholder(
                &i18n::text("Optional API key (leave empty to keep saved key)"),
                cx,
            );
            input
        });
        let local_mcp_port_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder("8268", cx);
            input.set_text(&initial_local_mcp.port.to_string(), cx);
            input
        });
        let local_mcp_token_label_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Client name (e.g. Claude Code, Cursor)"), cx);
            input
        });

        cx.observe(&extensions_query_input, |this, _, cx| {
            this.selected_ext_row = 0;
            this.sync_selected_alias(cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_appearance(window, |_, window, cx| {
            cx.global_mut::<theme::Theme>().system = window.appearance();
            cx.refresh_windows();
        })
        .detach();

        let focus = cx.focus_handle();
        let mut this = Self {
            launcher,
            main_window,
            active_tab: tab,
            focus: focus.clone(),
            body_scroll: ScrollHandle::new(),
            extensions_scroll: ScrollHandle::new(),
            inspector_scroll: ScrollHandle::new(),
            fallbacks_scroll: ScrollHandle::new(),
            extensions_query_input,
            alias_input,
            cloud_url_input,
            cloud_key_input,
            ai_name_input,
            ai_base_url_input,
            ai_model_input,
            ai_key_input,
            browser_blocked_input,
            browser_rename_input,
            dictation_vocab_input,
            stock_api_url_input,
            stock_api_key_input,
            local_mcp_port_input,
            local_mcp_token_label_input,
            extension_filter: ExtensionFilter::All,
            selected_ext_row: 0,
            selected_command_id: None,
            recording: None,
            status: None,
            hotkey_text: init.hotkey_text,
            launch_at_login: init.launch_at_login,
            show_in_dock: init.show_in_dock,
            compact_mode: init.compact_mode,
            pop_to_root_policy: init.pop_to_root_policy,
            layout: theme::Layout::Standard,
            general_settings: GeneralSettings::default(),
            ai_usage_menubar_enabled: init.ai_usage_menubar_enabled,
            schedule_menubar_enabled: init.schedule_menubar_enabled,
            ai_active_summary: String::new(),
            ai_profiles: None,
            ai_editing_id: None,
            ai_editing_has_key: false,
            ai_clear_saved_key: false,
            ai_protocol: "openai".to_owned(),
            ai_reasoning: core_ai::ReasoningEffort::Off,
            ai_testing: false,
            ai_discovered_models: Vec::new(),
            ai_cli_statuses: None,
            ai_cli_scanning: false,
            cloud_url: String::new(),
            cloud_signed_in: false,
            clipboard_enabled: init.clipboard_enabled,
            clipboard_max_age_days: init.clipboard_max_age_days,
            clipboard_max_count: init.clipboard_max_count,
            window_gaps: init.window_gaps,
            text_expansion_enabled: init.text_expansion_enabled,
            online_calc_enabled: init.online_calc_enabled,
            online_calc_settings: initial_online_calc,
            stock_clear_saved_key: false,
            dictation_settings: DictationSettings::default(),
            browser_pairing: None,
            browser_pairing_poll_active: false,
            browser_paired_clients: Vec::new(),
            browser_rename_client_id: None,
            browser_personal_blocked: Vec::new(),
            browser_enterprise_blocked: Vec::new(),
            browser_enterprise_policy_stale: false,
            browser_extension_consents: Vec::new(),
            local_mcp_config: initial_local_mcp,
            local_mcp_newly_issued: None,
            local_mcp_snippet_target: McpClientTarget::ClaudeCode,
            fallback_enabled: init.fallback_enabled,
            fallback_commands: init.fallback_commands,
            commands: init.commands,
            sync_categories: SyncCategorySettings::default(),
            file_search_roots: Vec::new(),
            file_search_scope: init.file_search_scope,
            auto_quit_rules_count: 0,
            macos_permissions: None,
            macos_permissions_loading: false,
            sign_out_pending: false,
            confirm_disable_ext: None,
            confirm_uninstall_ext: None,
            ext_uninstall_pending: false,
            selected_ext_dir: None,
            selected_ext_help_md: None,
            selected_ext_help_expanded: false,
            selected_ext_mcp_reviews: Vec::new(),
            selected_ext_mcp_error: None,
            commands_revision: 0,
            cached_filtered_key: None,
            cached_filtered_indices: Vec::new(),
            cached_ext_group_key: None,
            cached_ext_group: None,
        };
        this.refresh_disk_state();
        this.prefill_active_ai_profile_if_blank(cx);
        this.sync_selected_alias(cx);
        if this.browser_pairing.is_some() {
            this.ensure_pairing_timer(cx);
        }
        if tab == SettingsTab::Ai {
            this.start_cli_scan(cx);
        } else if tab == SettingsTab::Advanced {
            this.refresh_macos_permissions(cx);
        }
        window.focus(&focus);
        cx.notify();
        this
    }

    pub fn select_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.set_tab(tab, true, cx);
    }

    pub fn sync_and_focus(
        &mut self,
        init: SettingsInit,
        tab: Option<SettingsTab>,
        cx: &mut Context<Self>,
    ) {
        self.apply_init(init);
        if let Some(target_tab) = tab {
            self.set_tab(target_tab, false, cx);
        } else {
            self.refresh_disk_state();
            self.sync_selected_alias(cx);
            cx.notify();
        }
    }

    fn apply_init(&mut self, init: SettingsInit) {
        self.hotkey_text = init.hotkey_text;
        self.launch_at_login = init.launch_at_login;
        self.show_in_dock = init.show_in_dock;
        self.compact_mode = init.compact_mode;
        self.pop_to_root_policy = init.pop_to_root_policy;
        self.ai_usage_menubar_enabled = init.ai_usage_menubar_enabled;
        self.schedule_menubar_enabled = init.schedule_menubar_enabled;
        self.clipboard_enabled = init.clipboard_enabled;
        self.clipboard_max_age_days = init.clipboard_max_age_days;
        self.clipboard_max_count = init.clipboard_max_count;
        self.window_gaps = init.window_gaps;
        self.file_search_scope = init.file_search_scope;
        self.text_expansion_enabled = init.text_expansion_enabled;
        self.online_calc_enabled = init.online_calc_enabled;
        self.fallback_enabled = init.fallback_enabled;
        self.fallback_commands = init.fallback_commands;
        self.commands = init.commands;
        self.commands_revision = self.commands_revision.wrapping_add(1);
    }

    fn set_tab(&mut self, tab: SettingsTab, refresh_launcher: bool, cx: &mut Context<Self>) {
        self.active_tab = tab;
        self.recording = None;
        self.confirm_disable_ext = None;
        self.confirm_uninstall_ext = None;
        self.local_mcp_newly_issued = None;
        self.status = None;
        if refresh_launcher {
            self.refresh_all(cx);
        } else {
            self.refresh_disk_state();
            if tab == SettingsTab::Extensions {
                self.sync_selected_alias(cx);
            }
            cx.notify();
        }
        if tab == SettingsTab::Ai {
            self.prefill_active_ai_profile_if_blank(cx);
            if self.ai_cli_statuses.is_none() && !self.ai_cli_scanning {
                self.start_cli_scan(cx);
            }
        } else if tab == SettingsTab::Advanced {
            self.refresh_macos_permissions(cx);
            if self.browser_pairing.is_some() {
                self.ensure_pairing_timer(cx);
            }
        }
    }

    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.refresh_from_launcher(cx);
        self.refresh_disk_state();
        self.sync_selected_alias(cx);
        cx.notify();
    }

    fn refresh_disk_state(&mut self) {
        self.layout = theme::Layout::load();
        self.general_settings =
            GeneralSettings::load_from(&GeneralSettings::default_path()).unwrap_or_default();
        self.ai_active_summary = match core_ai::resolve_active_settings() {
            Ok((settings, profile)) => {
                let provider = profile
                    .map(|p| p.name)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| settings.protocol.clone());
                let model = if settings.model.trim().is_empty() {
                    i18n::text("No model selected")
                } else {
                    settings.model
                };
                format!("{provider} · {model}")
            }
            Err(_) => i18n::text("Not configured — local AI requires no account"),
        };
        self.ai_profiles = core_ai::load_profiles().ok();
        let cfg = cloud::load();
        self.cloud_signed_in = !cfg.url.is_empty()
            && reqwest::Url::parse(&cfg.url)
                .ok()
                .and_then(|url| session::load(&url).ok())
                .is_some();
        self.cloud_url = cfg.url;
        self.sync_categories = SyncCategorySettings::load();
        self.file_search_roots = file_search::roots().unwrap_or_default();
        self.file_search_scope = file_search::load_scope();
        self.window_gaps = WindowGaps::load_from(&WindowGaps::path()).unwrap_or(self.window_gaps);
        self.auto_quit_rules_count = AutoQuitConfig::load_from(&AutoQuitConfig::default_path())
            .map(|c| c.rules.len())
            .unwrap_or(0);
        if let Ok(online) =
            OnlineCalculatorSettings::load_from(&OnlineCalculatorSettings::default_path())
        {
            self.online_calc_enabled = online.enabled;
            self.online_calc_settings = online;
        }
        self.dictation_settings = core_dictation::load_dictation_settings().unwrap_or_default();
        self.browser_pairing = browser_bridge::current_pairing();
        self.browser_paired_clients = browser_bridge::paired_clients().unwrap_or_default();
        self.browser_personal_blocked =
            browser_bridge::personal_blocked_websites().unwrap_or_default();
        let (enterprise_blocked, enterprise_stale) = load_enterprise_blocked_websites();
        self.browser_enterprise_blocked = enterprise_blocked;
        self.browser_enterprise_policy_stale = enterprise_stale;
        self.browser_extension_consents = if let Some(data_dir) = data_dir_path() {
            let store = Store::open(&xcast_core::default_db_path()).ok();
            collect_extension_browser_consents(&data_dir, &self.commands, store.as_ref())
        } else {
            Vec::new()
        };
        self.local_mcp_config = core_mcp_server::load_config().unwrap_or_default();
        self.sync_selected_extension_details();
    }

    fn set_ok(&mut self, message: &str) {
        self.status = Some((i18n::text(message), false));
    }

    fn set_err(&mut self, error: impl std::fmt::Display) {
        self.status = Some((error.to_string(), true));
    }

    fn refresh_from_launcher(&mut self, cx: &App) {
        let Some(entity) = self.launcher.upgrade() else {
            return;
        };
        let launcher = entity.read(cx);
        self.launch_at_login = launcher.launch_at_login;
        self.show_in_dock = launcher.show_in_dock;
        self.compact_mode = launcher.compact_mode;
        self.pop_to_root_policy = launcher.pop_to_root_policy;
        self.ai_usage_menubar_enabled = launcher.ai_usage_menubar_enabled;
        self.schedule_menubar_enabled = launcher.schedule_menubar_enabled;
        self.clipboard_enabled = launcher.clipboard_settings.enabled;
        self.clipboard_max_age_days = launcher.clipboard_settings.max_age_days;
        self.clipboard_max_count = launcher.clipboard_settings.max_count;
        self.window_gaps = launcher.window_gaps;
        self.file_search_scope = launcher.file_search_scope;
        self.text_expansion_enabled = launcher
            .store
            .text_expansion_settings()
            .map(|settings| settings.enabled)
            .unwrap_or(self.text_expansion_enabled);
        self.online_calc_enabled = launcher.online_calc_settings.enabled;
        self.online_calc_settings = launcher.online_calc_settings.clone();
        self.fallback_enabled = launcher.fallback_config.enabled;
        self.fallback_commands = launcher.fallback_config.commands.clone();
        self.commands = launcher.settings_command_entries();
        self.commands_revision = self.commands_revision.wrapping_add(1);
        if let Ok(text) = launcher_hotkey::settings_text() {
            self.hotkey_text = text;
        }
    }

    fn ensure_filtered_extension_indices(&mut self, query: &str) {
        let locale = i18n::emoji_locale();
        let cache_hit = self
            .cached_filtered_key
            .as_ref()
            .is_some_and(|(rev, filter, q, loc)| {
                *rev == self.commands_revision
                    && *filter == self.extension_filter
                    && q == query
                    && *loc == locale
            });
        if !cache_hit {
            self.cached_filtered_indices =
                filter_extension_rows(&self.commands, self.extension_filter, query);
            self.cached_filtered_key = Some((
                self.commands_revision,
                self.extension_filter,
                query.to_owned(),
                locale,
            ));
        }
    }

    fn cached_extension_group_summary(&mut self, entry: &Entry) -> Option<ExtensionGroupSummary> {
        let cache_hit = self
            .cached_ext_group_key
            .as_ref()
            .is_some_and(|(rev, id)| *rev == self.commands_revision && id == &entry.id);
        if !cache_hit {
            self.cached_ext_group = summarize_extension_group(&self.commands, entry);
            self.cached_ext_group_key = Some((self.commands_revision, entry.id.clone()));
        }
        self.cached_ext_group.clone()
    }

    fn sync_selected_alias(&mut self, cx: &mut Context<Self>) {
        let query = self.extensions_query_input.read(cx).text().to_owned();
        self.ensure_filtered_extension_indices(&query);
        if self.cached_filtered_indices.is_empty() {
            self.selected_ext_row = 0;
            if self.selected_command_id.take().is_some() {
                self.alias_input.update(cx, |input, cx| input.set_text("", cx));
                self.confirm_disable_ext = None;
                self.confirm_uninstall_ext = None;
            }
            self.sync_selected_extension_details();
            return;
        }
        if self.selected_ext_row >= self.cached_filtered_indices.len() {
            self.selected_ext_row = self.cached_filtered_indices.len() - 1;
        }
        let (entry, pref) = &self.commands[self.cached_filtered_indices[self.selected_ext_row]];
        if self.selected_command_id.as_deref() != Some(&entry.id) {
            self.selected_command_id = Some(entry.id.clone());
            self.confirm_disable_ext = None;
            self.confirm_uninstall_ext = None;
            self.selected_ext_help_expanded = false;
            let alias = pref.alias.clone();
            self.alias_input.update(cx, |input, cx| input.set_text(&alias, cx));
        }
        self.sync_selected_extension_details();
    }

    fn sync_selected_extension_details(&mut self) {
        let ext_dir = self
            .selected_command_id
            .as_deref()
            .and_then(|id| self.commands.iter().find(|(entry, _)| entry.id == id))
            .and_then(|(entry, _)| {
                if entry.kind == EntryKind::Extension && !entry.id.starts_with("remote-extension:")
                {
                    serde_json::from_str::<extension::ExtensionTarget>(&entry.target)
                        .ok()
                        .map(|t| t.directory)
                } else {
                    None
                }
            });
        self.selected_ext_dir = ext_dir.clone();
        self.selected_ext_help_md = ext_dir
            .as_deref()
            .and_then(extension::load_extension_help_markdown);
        self.selected_ext_mcp_reviews.clear();
        self.selected_ext_mcp_error = None;
        if let (Some(dir), Some(data_dir)) = (ext_dir.as_deref(), data_dir_path()) {
            match extension::review_declared_mcp_servers(&data_dir, dir) {
                Ok(reviews) => self.selected_ext_mcp_reviews = reviews,
                Err(err) => self.selected_ext_mcp_error = Some(err.to_string()),
            }
        }
    }

    fn notify_launcher_refresh(&mut self, cx: &mut Context<Self>) {
        if self.launcher.upgrade().is_some() {
            let _ = self.update_launcher(cx, |launcher, _| {
                launcher.refresh();
                Ok(())
            });
        }
    }

    fn update_launcher<F>(&mut self, cx: &mut Context<Self>, op: F) -> bool
    where
        F: FnOnce(&mut Launcher, &mut Context<Launcher>) -> Result<()>,
    {
        let Some(entity) = self.launcher.upgrade() else {
            self.set_err(i18n::text("Main launcher window is unavailable"));
            return false;
        };
        let result = entity.update(cx, |launcher, cx| {
            let res = op(launcher, cx);
            cx.notify();
            res
        });
        match result {
            Ok(()) => {
                self.refresh_from_launcher(cx);
                true
            }
            Err(error) => {
                self.set_err(error);
                false
            }
        }
    }

    fn open_in_xcast(&mut self, id: &str, cx: &mut Context<Self>) {
        let target_id = id.to_owned();
        let ok = self.update_launcher(cx, |launcher, cx| launcher.open_from_settings(&target_id, cx));
        if ok && !matches!(id, "xcast:notes" | "xcast:ai-chat") {
            if let Some(main_win) = self.main_window {
                crate::window_lifecycle::show(main_win, cx);
            }
        }
        cx.notify();
    }

    fn reveal_data_folder(&mut self) {
        let Some(dir) = xcast_core::default_db_path().parent().map(|p| p.to_path_buf()) else {
            self.set_err("Data folder unavailable");
            return;
        };
        if let Err(error) = Command::new("/usr/bin/open").arg(&dir).spawn() {
            self.set_err(error);
        }
    }

    fn reveal_ai_provider_file(&mut self) {
        let profiles = core_ai::profiles_path();
        let target = if profiles.is_file() {
            profiles
        } else {
            let _ = core_ai::init();
            core_ai::settings_path()
        };
        if let Err(error) = Command::new("/usr/bin/open").args(["-R"]).arg(&target).spawn() {
            self.set_err(error);
        }
    }

    fn apply_command_hotkey(&mut self, id: &str, raw: String, cx: &mut Context<Self>) {
        self.recording = None;
        let alias = self.alias_input.read(cx).text().to_owned();
        let disabled = self
            .commands
            .iter()
            .find(|(entry, _)| entry.id == id)
            .is_some_and(|(_, pref)| pref.disabled);
        let cmd_id = id.to_owned();
        if self.update_launcher(cx, move |launcher, _| {
            launcher.set_command_preference(&cmd_id, alias, raw, disabled)
        }) {
            self.set_ok("Command settings saved on this Mac");
        }
        cx.notify();
    }

    fn apply_recorded_hotkey(&mut self, raw: String, cx: &mut Context<Self>) {
        let Some(target) = self.recording.take() else {
            return;
        };
        match target {
            RecordingTarget::Launcher => {
                let raw_clone = raw.clone();
                if self.update_launcher(cx, move |launcher, _| launcher.set_launcher_hotkey(&raw_clone)) {
                    self.hotkey_text = raw;
                    self.set_ok("Launcher shortcut saved on this Mac");
                }
            }
            RecordingTarget::Command(id) => {
                self.apply_command_hotkey(&id, raw, cx);
                return;
            }
        }
        cx.notify();
    }

    fn apply_extension_bulk_toggle(
        &mut self,
        group_key: &str,
        disable: bool,
        cx: &mut Context<Self>,
    ) {
        let plan = plan_extension_bulk_toggle(&self.commands, group_key, disable);
        self.confirm_disable_ext = None;
        if plan.is_empty() {
            self.set_ok(if disable {
                "Extension commands already disabled"
            } else {
                "Extension commands already enabled"
            });
            cx.notify();
            return;
        }
        let count = plan.len();
        let mut errors = Vec::new();
        let applied = self.update_launcher(cx, |launcher, _| {
            for (id, pref) in plan {
                if let Err(err) =
                    launcher.set_command_preference(&id, pref.alias, pref.hotkey, pref.disabled)
                {
                    errors.push(format!("{id}: {err}"));
                }
            }
            if errors.is_empty() {
                Ok(())
            } else {
                anyhow::bail!("{}", errors.join("; "))
            }
        });
        if applied {
            self.status = Some((
                format!(
                    "{} ({count})",
                    i18n::text(if disable {
                        "Extension disabled"
                    } else {
                        "Extension enabled"
                    })
                ),
                false,
            ));
        }
        cx.notify();
    }

    fn approve_declared_mcp_inline(
        &mut self,
        ext_dir: PathBuf,
        server_name: String,
        expected_fingerprint: String,
        cx: &mut Context<Self>,
    ) {
        let Some(data_dir) = data_dir_path() else {
            self.set_err("Data folder unavailable");
            cx.notify();
            return;
        };
        match extension::approve_declared_mcp_server_pinned(
            &data_dir,
            &ext_dir,
            &server_name,
            &expected_fingerprint,
        ) {
            Ok(_) => {
                self.sync_selected_extension_details();
                self.notify_launcher_refresh(cx);
                self.set_ok("Declared MCP server approved and registered (not auto-started)");
            }
            Err(error) => {
                self.sync_selected_extension_details();
                self.set_err(error);
            }
        }
        cx.notify();
    }

    fn deny_declared_mcp_inline(
        &mut self,
        ext_dir: PathBuf,
        server_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(data_dir) = data_dir_path() else {
            self.set_err("Data folder unavailable");
            cx.notify();
            return;
        };
        match extension::deny_declared_mcp_server(&data_dir, &ext_dir, &server_name) {
            Ok(()) => {
                self.sync_selected_extension_details();
                self.notify_launcher_refresh(cx);
                self.set_ok("Declared MCP server denied");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn revoke_declared_mcp_inline(
        &mut self,
        ext_dir: PathBuf,
        server_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(data_dir) = data_dir_path() else {
            self.set_err("Data folder unavailable");
            cx.notify();
            return;
        };
        match extension::revoke_declared_mcp_server(&data_dir, &ext_dir, &server_name) {
            Ok(_) => {
                self.sync_selected_extension_details();
                self.notify_launcher_refresh(cx);
                self.set_ok("Declared MCP server approval revoked");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn save_region_setting(&mut self, region: Option<String>, cx: &mut Context<Self>) {
        let next = GeneralSettings { region };
        match next.save_to(&GeneralSettings::default_path()) {
            Ok(()) => {
                self.general_settings =
                    GeneralSettings::load_from(&GeneralSettings::default_path()).unwrap_or(next);
                self.notify_launcher_refresh(cx);
                self.set_ok("Region updated");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn ensure_pairing_timer(&mut self, cx: &mut Context<Self>) {
        if self.browser_pairing_poll_active || self.browser_pairing.is_none() {
            return;
        }
        self.browser_pairing_poll_active = true;
        cx.spawn(async move |this, cx| {
            loop {
                gpui::Timer::after(Duration::from_secs(1)).await;
                let keep_going = this.update(cx, |win, cx| {
                    let active = browser_bridge::current_pairing();
                    win.browser_paired_clients =
                        browser_bridge::paired_clients().unwrap_or_default();
                    if active.is_none() {
                        win.browser_pairing = None;
                        win.browser_pairing_poll_active = false;
                        cx.notify();
                        false
                    } else {
                        win.browser_pairing = active;
                        cx.notify();
                        true
                    }
                });
                match keep_going {
                    Ok(true) => continue,
                    _ => break,
                }
            }
        })
        .detach();
    }

    fn start_browser_pairing(&mut self, cx: &mut Context<Self>) {
        match browser_bridge::begin_pairing() {
            Ok(challenge) => {
                self.browser_pairing = Some(challenge);
                self.ensure_pairing_timer(cx);
                self.set_ok("Enter the 6-digit code in the XCast browser extension");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn cancel_browser_pairing(&mut self, cx: &mut Context<Self>) {
        browser_bridge::cancel_pairing();
        self.browser_pairing = None;
        self.set_ok("Browser pairing cancelled");
        cx.notify();
    }

    fn revoke_browser_client(&mut self, client_id: &str, cx: &mut Context<Self>) {
        match browser_bridge::revoke_paired_client(client_id) {
            Ok(_) => {
                if self.browser_rename_client_id.as_deref() == Some(client_id) {
                    self.browser_rename_client_id = None;
                }
                self.browser_paired_clients = browser_bridge::paired_clients().unwrap_or_default();
                self.set_ok("Paired browser client revoked");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn begin_rename_browser_client(
        &mut self,
        client_id: &str,
        current_nickname: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.browser_rename_client_id = Some(client_id.to_owned());
        let seed = current_nickname.unwrap_or("");
        self.browser_rename_input.update(cx, |input, cx| {
            input.set_text(seed, cx);
        });
        cx.notify();
    }

    fn save_rename_browser_client(&mut self, client_id: &str, cx: &mut Context<Self>) {
        let raw = self.browser_rename_input.read(cx).text().trim().to_owned();
        let nickname = (!raw.is_empty()).then_some(raw.as_str());
        match browser_bridge::rename_paired_client(client_id, nickname) {
            Ok(_) => {
                self.browser_rename_client_id = None;
                self.browser_paired_clients = browser_bridge::paired_clients().unwrap_or_default();
                self.set_ok(if nickname.is_some() {
                    "Browser nickname saved"
                } else {
                    "Browser nickname cleared"
                });
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn cancel_rename_browser_client(&mut self, cx: &mut Context<Self>) {
        self.browser_rename_client_id = None;
        cx.notify();
    }

    fn add_blocked_website(&mut self, cx: &mut Context<Self>) {
        let raw = self.browser_blocked_input.read(cx).text().trim().to_owned();
        if raw.is_empty() {
            self.set_err("Enter a domain name to block (e.g. bank.com)");
            cx.notify();
            return;
        }
        match browser_bridge::add_personal_blocked_website(&raw) {
            Ok(updated) => {
                self.browser_personal_blocked = updated;
                self.browser_blocked_input
                    .update(cx, |input, cx| input.set_text("", cx));
                self.set_ok("Blocked website added");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn remove_blocked_website(&mut self, domain: &str, cx: &mut Context<Self>) {
        match browser_bridge::remove_personal_blocked_website(domain) {
            Ok(updated) => {
                self.browser_personal_blocked = updated;
                self.set_ok("Blocked website removed");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn revoke_extension_browser_consent(&mut self, directory: &Path, cx: &mut Context<Self>) {
        let Some(data_dir) = data_dir_path() else {
            self.set_err("Data folder unavailable");
            cx.notify();
            return;
        };
        match extension::clear_browser_extension_consent(&data_dir, directory) {
            Ok(()) => {
                self.refresh_disk_state();
                self.set_ok("Extension browser consent revoked");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn set_dictation_always_new_chat(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let existing = core_dictation::load_dictation_settings()
            .unwrap_or_else(|_| self.dictation_settings.clone());
        let next = update_dictation_always_start_new_chat(&existing, enabled);
        match core_dictation::save_dictation_settings(&next) {
            Ok(()) => {
                self.dictation_settings = next;
                self.notify_launcher_refresh(cx);
                self.set_ok(if enabled {
                    "Dictate to AI will always start a new chat"
                } else {
                    "Dictate to AI will continue active chat"
                });
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn add_dictation_vocab(&mut self, cx: &mut Context<Self>) {
        let raw = self.dictation_vocab_input.read(cx).text().to_owned();
        if raw.trim().is_empty() {
            self.set_err("Enter one or more vocabulary terms first");
            cx.notify();
            return;
        }
        let existing = core_dictation::load_dictation_settings()
            .unwrap_or_else(|_| self.dictation_settings.clone());
        let next = add_dictation_vocabulary_terms(&existing, &raw);
        match core_dictation::save_dictation_settings(&next) {
            Ok(()) => {
                self.dictation_settings = next;
                self.dictation_vocab_input
                    .update(cx, |input, cx| input.set_text("", cx));
                self.notify_launcher_refresh(cx);
                self.set_ok("Dictation custom vocabulary updated");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn remove_dictation_vocab(&mut self, term: &str, cx: &mut Context<Self>) {
        let existing = core_dictation::load_dictation_settings()
            .unwrap_or_else(|_| self.dictation_settings.clone());
        let next = remove_dictation_vocabulary_term(&existing, term);
        match core_dictation::save_dictation_settings(&next) {
            Ok(()) => {
                self.dictation_settings = next;
                self.notify_launcher_refresh(cx);
                self.set_ok("Vocabulary term removed");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn clear_dictation_vocab(&mut self, cx: &mut Context<Self>) {
        let existing = core_dictation::load_dictation_settings()
            .unwrap_or_else(|_| self.dictation_settings.clone());
        let mut next = existing;
        next.vocabulary.clear();
        match core_dictation::save_dictation_settings(&next) {
            Ok(()) => {
                self.dictation_settings = next;
                self.notify_launcher_refresh(cx);
                self.set_ok("Custom vocabulary cleared");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn current_online_calc_settings(&self) -> OnlineCalculatorSettings {
        let path = OnlineCalculatorSettings::default_path();
        if path.exists() {
            OnlineCalculatorSettings::load_from(&path)
                .unwrap_or_else(|_| self.online_calc_settings.clone())
        } else {
            self.online_calc_settings.clone()
        }
    }

    fn persist_online_calc_settings(
        &mut self,
        next: OnlineCalculatorSettings,
        clear_key_input: bool,
        ok_msg: &str,
        cx: &mut Context<Self>,
    ) {
        match next.save_to(&OnlineCalculatorSettings::default_path()) {
            Ok(()) => {
                self.online_calc_settings = next.clone();
                self.online_calc_enabled = next.enabled;
                if clear_key_input {
                    self.stock_clear_saved_key = false;
                    self.stock_api_key_input
                        .update(cx, |input, cx| input.set_text("", cx));
                }
                if self.launcher.upgrade().is_some() {
                    let next_for_launcher = next;
                    let _ = self.update_launcher(cx, move |launcher, _| {
                        launcher.online_calc_settings = next_for_launcher;
                        launcher.online_calc_cache.clear();
                        launcher.refresh();
                        Ok(())
                    });
                }
                self.set_ok(ok_msg);
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn disable_online_calc_stock_quotes(&mut self, cx: &mut Context<Self>) {
        let mut next = self.current_online_calc_settings();
        next.enable_stock_quotes = false;
        self.persist_online_calc_settings(next, false, "Stock Quotes disabled", cx);
    }

    fn save_online_calc_stock_settings(
        &mut self,
        enable_stock_quotes: bool,
        cx: &mut Context<Self>,
    ) {
        let existing = self.current_online_calc_settings();
        let raw_url = self.stock_api_url_input.read(cx).text().to_owned();
        let entered_key = self.stock_api_key_input.read(cx).text().to_owned();
        let next = build_online_calculator_stock_settings(
            &existing,
            enable_stock_quotes,
            &raw_url,
            &entered_key,
            self.stock_clear_saved_key,
        );
        self.persist_online_calc_settings(
            next,
            true,
            "Online Calculator stock quote settings saved",
            cx,
        );
    }

    fn save_local_mcp_config(
        &mut self,
        next: McpServerConfig,
        ok_msg: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        match core_mcp_server::save_config(&next) {
            Ok(()) => {
                self.local_mcp_config = next;
                self.notify_launcher_refresh(cx);
                self.set_ok(ok_msg);
                cx.notify();
                true
            }
            Err(error) => {
                self.set_err(error);
                cx.notify();
                false
            }
        }
    }

    fn save_local_mcp_port(&mut self, cx: &mut Context<Self>) {
        let raw = self.local_mcp_port_input.read(cx).text().to_owned();
        let port = match parse_local_mcp_port(&raw) {
            Ok(port) => port,
            Err(error) => {
                self.set_err(error);
                cx.notify();
                return;
            }
        };
        let mut next = core_mcp_server::load_config().unwrap_or_else(|_| self.local_mcp_config.clone());
        next.port = port;
        if self.save_local_mcp_config(next, "Local MCP Server port saved", cx) {
            self.local_mcp_port_input
                .update(cx, |input, cx| input.set_text(&port.to_string(), cx));
        }
    }

    fn create_local_mcp_token(&mut self, cx: &mut Context<Self>) {
        let label = self.local_mcp_token_label_input.read(cx).text().trim().to_owned();
        if label.is_empty() {
            self.set_err("Enter a client name before creating a token");
            cx.notify();
            return;
        }
        let mut next = core_mcp_server::load_config().unwrap_or_else(|_| self.local_mcp_config.clone());
        match next.create_client_token(&label) {
            Ok(issued) => {
                if self.save_local_mcp_config(
                    next,
                    "MCP client token created — copy it now; it will not be shown again",
                    cx,
                ) {
                    self.local_mcp_newly_issued = Some(issued);
                    self.local_mcp_token_label_input
                        .update(cx, |input, cx| input.set_text("", cx));
                }
            }
            Err(error) => {
                self.set_err(error);
            }
        }
        cx.notify();
    }

    fn revoke_local_mcp_token(&mut self, client_id: &str, cx: &mut Context<Self>) {
        let mut next = core_mcp_server::load_config().unwrap_or_else(|_| self.local_mcp_config.clone());
        if !next.revoke_client_token(client_id) {
            self.set_err("MCP client token not found");
            cx.notify();
            return;
        }
        if self
            .local_mcp_newly_issued
            .as_ref()
            .is_some_and(|t| t.record.id == client_id)
        {
            self.local_mcp_newly_issued = None;
        }
        self.save_local_mcp_config(next, "MCP client token revoked", cx);
    }

    fn remove_local_mcp_token(&mut self, client_id: &str, cx: &mut Context<Self>) {
        let mut next = core_mcp_server::load_config().unwrap_or_else(|_| self.local_mcp_config.clone());
        if !next.remove_client_token(client_id) {
            self.set_err("MCP client token not found");
            cx.notify();
            return;
        }
        if self
            .local_mcp_newly_issued
            .as_ref()
            .is_some_and(|t| t.record.id == client_id)
        {
            self.local_mcp_newly_issued = None;
        }
        self.save_local_mcp_config(next, "Revoked MCP client token removed", cx);
    }

    fn copy_local_mcp_snippet(
        &mut self,
        target: McpClientTarget,
        cli_only: bool,
        cx: &mut Context<Self>,
    ) {
        let token = local_mcp_snippet_token(self.local_mcp_newly_issued.as_ref());
        let port = self.local_mcp_config.port;
        match core_mcp_server::generate_client_config(target, port, token) {
            Ok(snippet) => {
                let text = if cli_only {
                    snippet.cli_command.unwrap_or(snippet.snippet)
                } else {
                    snippet.snippet
                };
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let suffix = if self.local_mcp_newly_issued.is_some() {
                    "with newly created token"
                } else {
                    "(replace YOUR_XCAST_MCP_TOKEN with your token)"
                };
                self.status = Some((
                    format!(
                        "{} {} {suffix}",
                        i18n::text("Copied MCP config for"),
                        snippet.display_name
                    ),
                    false,
                ));
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if self.recording.is_some() {
            if key.key == "escape" && !key.modifiers.platform && !key.modifiers.alt && !key.modifiers.control {
                self.recording = None;
                self.status = None;
                cx.notify();
                return;
            }
            if let Some(hotkey) = keystroke_to_hotkey_string(key) {
                self.apply_recorded_hotkey(hotkey, cx);
            } else if !matches!(
                key.key.to_ascii_lowercase().as_str(),
                "control" | "ctrl" | "alt" | "option" | "shift" | "platform" | "cmd" | "command" | "super" | "meta" | "capslock" | "fn"
            ) {
                self.set_err(i18n::text("Include at least one modifier key (⌘, ⌥, ⌃, or ⇧)"));
                cx.notify();
            }
            return;
        }
        if key.modifiers.platform && !key.modifiers.alt && !key.modifiers.control && !key.modifiers.shift {
            if let Some(tab) = SettingsTab::from_shortcut_digit(&key.key) {
                self.select_tab(tab, cx);
                return;
            }
        }
        if key.key == "escape" {
            self.confirm_disable_ext = None;
            self.confirm_uninstall_ext = None;
            self.status = None;
            cx.notify();
            return;
        }
        if self.active_tab == SettingsTab::Extensions
            && self.extension_filter != ExtensionFilter::Fallbacks
            && !self.alias_input.read(cx).focus_handle(cx).is_focused(window)
            && !self.extensions_query_input.read(cx).focus_handle(cx).is_focused(window)
        {
            let query = self.extensions_query_input.read(cx).text().to_owned();
            self.ensure_filtered_extension_indices(&query);
            let count = self.cached_filtered_indices.len();
            if count > 0 {
                if key.key == "down" {
                    self.selected_ext_row = (self.selected_ext_row + 1).min(count - 1);
                    self.extensions_scroll.scroll_to_item(self.selected_ext_row);
                    self.sync_selected_alias(cx);
                    cx.notify();
                } else if key.key == "up" {
                    self.selected_ext_row = self.selected_ext_row.saturating_sub(1);
                    self.extensions_scroll.scroll_to_item(self.selected_ext_row);
                    self.sync_selected_alias(cx);
                    cx.notify();
                }
            }
        }
    }

    fn save_cloud_connection(&mut self, cx: &mut Context<Self>) {
        let url = self.cloud_url_input.read(cx).text().trim().to_owned();
        let store_public_key = self.cloud_key_input.read(cx).text().trim().to_owned();
        match (cloud::Settings {
            url,
            store_public_key,
        })
        .save()
        {
            Ok(()) => {
                self.refresh_disk_state();
                self.set_ok("Cloud connection saved on this Mac");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn spawn_settings_task<T, F, C>(&mut self, cx: &mut Context<Self>, work: F, on_done: C)
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
        C: FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        cx.spawn(async move |this, cx| {
            let mut handler = Some(on_done);
            loop {
                match rx.try_recv() {
                    Ok(result) => {
                        let cb = handler.take();
                        let _ = this.update(cx, |win, cx| {
                            if let Some(cb) = cb {
                                cb(win, result, cx);
                            }
                            cx.notify();
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        gpui::Timer::after(Duration::from_millis(40)).await;
                    }
                    Err(_) => break,
                }
            }
        })
        .detach();
    }

    fn sign_out_cloud(&mut self, cx: &mut Context<Self>) {
        if self.sign_out_pending {
            return;
        }
        let _ = self.update_launcher(cx, |launcher, _| launcher.store.set_sync_enabled(false));
        self.sign_out_pending = true;
        self.set_ok("Signing out…");
        self.spawn_settings_task(
            cx,
            || Store::open(&xcast_core::default_db_path()).and_then(|store| saas::logout(&store)),
            |win, result, _cx| {
                win.sign_out_pending = false;
                win.refresh_disk_state();
                match result {
                    Ok(()) => win.set_ok("Signed out"),
                    Err(error) => win.set_err(error),
                }
            },
        );
        cx.notify();
    }

    fn prefill_active_ai_profile_if_blank(&mut self, cx: &mut Context<Self>) {
        if self.ai_editing_id.is_some()
            || !self.ai_name_input.read(cx).text().trim().is_empty()
            || !self.ai_model_input.read(cx).text().trim().is_empty()
        {
            return;
        }
        if let Some(profile) = self
            .ai_profiles
            .as_ref()
            .and_then(|cat| cat.active_profile().cloned())
        {
            self.load_profile_into_editor(&profile, cx);
        }
    }

    fn load_profile_into_editor(&mut self, profile: &core_ai::ProviderProfile, cx: &mut Context<Self>) {
        self.ai_editing_id = Some(profile.id.clone());
        self.ai_editing_has_key = !profile.api_key.is_empty();
        self.ai_clear_saved_key = false;
        self.ai_protocol = profile.protocol.clone();
        self.ai_reasoning = profile.default_reasoning;
        self.ai_discovered_models.clear();
        let name = profile.name.clone();
        let base_url = profile.base_url.clone();
        let model = profile.model.clone();
        self.ai_name_input.update(cx, |input, cx| input.set_text(&name, cx));
        self.ai_base_url_input.update(cx, |input, cx| input.set_text(&base_url, cx));
        self.ai_model_input.update(cx, |input, cx| input.set_text(&model, cx));
        self.ai_key_input.update(cx, |input, cx| input.set_text("", cx));
    }

    fn reset_ai_editor(&mut self, cx: &mut Context<Self>) {
        self.ai_editing_id = None;
        self.ai_editing_has_key = false;
        self.ai_clear_saved_key = false;
        self.ai_protocol = "openai".to_owned();
        self.ai_reasoning = core_ai::ReasoningEffort::Off;
        self.ai_discovered_models.clear();
        self.ai_name_input.update(cx, |input, cx| input.set_text("", cx));
        self.ai_base_url_input
            .update(cx, |input, cx| input.set_text(default_base_url_for_protocol("openai"), cx));
        self.ai_model_input.update(cx, |input, cx| input.set_text("", cx));
        self.ai_key_input.update(cx, |input, cx| input.set_text("", cx));
    }

    fn select_ai_preset(&mut self, preset: core_ai::ProviderProfile, cx: &mut Context<Self>) {
        let existing = self
            .ai_profiles
            .as_ref()
            .and_then(|cat| cat.profiles.iter().find(|p| p.id == preset.id).cloned());
        if let Some(saved) = existing {
            self.load_profile_into_editor(&saved, cx);
            self.set_ok("Loaded saved preset profile for editing");
        } else {
            self.load_profile_into_editor(&preset, cx);
            self.set_ok("Preset filled — click Save & Activate to apply");
        }
        cx.notify();
    }

    fn set_ai_protocol(&mut self, next: &str, cx: &mut Context<Self>) {
        let current_url = self.ai_base_url_input.read(cx).text().trim().to_owned();
        let current_model = self.ai_model_input.read(cx).text().trim().to_owned();
        self.ai_protocol = next.to_owned();
        self.ai_discovered_models.clear();
        if is_cli_protocol(next)
            || current_url.is_empty()
            || current_url.starts_with("cli://")
            || current_url == "https://api.openai.com/v1"
            || current_url == "https://api.anthropic.com/v1"
        {
            let target_url = default_base_url_for_protocol(next);
            self.ai_base_url_input.update(cx, |input, cx| input.set_text(target_url, cx));
        }
        if current_model.is_empty()
            || current_model == "gpt-4o"
            || current_model == "claude-sonnet-4-20250514"
            || current_model == "codex-default"
        {
            let target_model = default_model_for_protocol(next);
            self.ai_model_input.update(cx, |input, cx| input.set_text(target_model, cx));
        }
        if self.ai_name_input.read(cx).text().trim().is_empty() {
            let suggested_name = match next {
                "anthropic" => "Anthropic",
                "claude-cli" => "Claude Code CLI (Local Subscription)",
                "codex-cli" => "Codex CLI (Local Subscription)",
                _ => "OpenAI",
            };
            self.ai_name_input.update(cx, |input, cx| input.set_text(suggested_name, cx));
        }
    }

    fn current_editor_profile(&self, cx: &App) -> core_ai::ProviderProfile {
        build_provider_profile(
            self.ai_editing_id.as_deref(),
            self.ai_name_input.read(cx).text(),
            &self.ai_protocol,
            self.ai_base_url_input.read(cx).text(),
            self.ai_model_input.read(cx).text(),
            self.ai_key_input.read(cx).text(),
            self.ai_clear_saved_key,
            self.ai_reasoning,
            self.ai_profiles.as_ref(),
        )
    }

    fn sync_launcher_ai_state(&mut self, cx: &mut Context<Self>) {
        let _ = self.update_launcher(cx, |launcher, _| {
            launcher.sync_ai_usage_menubar();
            launcher.refresh();
            Ok(())
        });
    }

    fn save_ai_profile_inline(&mut self, cx: &mut Context<Self>) {
        let profile = self.current_editor_profile(cx);
        let saved_id = profile.id.clone();
        match core_ai::upsert_profile(profile, true) {
            Ok(catalog) => {
                self.ai_profiles = Some(catalog.clone());
                self.refresh_disk_state();
                self.sync_launcher_ai_state(cx);
                if let Some(saved) = catalog.profiles.iter().find(|p| p.id == saved_id) {
                    self.load_profile_into_editor(saved, cx);
                }
                self.set_ok("AI provider profile saved");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn delete_ai_profile_inline(&mut self, id: &str, cx: &mut Context<Self>) {
        match core_ai::delete_profile(id) {
            Ok(_) => {
                if self.ai_editing_id.as_deref() == Some(id) {
                    self.reset_ai_editor(cx);
                }
                self.refresh_disk_state();
                self.sync_launcher_ai_state(cx);
                self.set_ok("AI provider profile deleted");
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn test_ai_profile_inline(&mut self, cx: &mut Context<Self>) {
        if self.ai_testing {
            return;
        }
        let mut settings = self.current_editor_profile(cx).to_settings();
        if settings.model.trim().is_empty() {
            settings.model = default_model_for_protocol(&settings.protocol).to_owned();
        }
        if let Err(error) = core_ai::validate(&settings) {
            self.set_err(error);
            cx.notify();
            return;
        }
        self.ai_testing = true;
        self.set_ok("Testing connection & fetching models…");
        self.spawn_settings_task(
            cx,
            move || core_ai::models(&settings),
            |win, result, cx| {
                win.ai_testing = false;
                match result {
                    Ok(models) => {
                        let count = models.len();
                        win.ai_discovered_models = models.iter().take(12).cloned().collect();
                        if win.ai_model_input.read(cx).text().trim().is_empty() {
                            if let Some(first) = win.ai_discovered_models.first().cloned() {
                                win.ai_model_input.update(cx, |input, cx| input.set_text(&first, cx));
                            }
                        }
                        win.status = Some((
                            format!("{}: {count}", i18n::text("Connected — available models")),
                            false,
                        ));
                    }
                    Err(error) => win.set_err(error),
                }
            },
        );
        cx.notify();
    }

    fn start_cli_scan(&mut self, cx: &mut Context<Self>) {
        if self.ai_cli_scanning {
            return;
        }
        self.ai_cli_scanning = true;
        self.spawn_settings_task(
            cx,
            ai_cli_providers::detect_cli_providers,
            |win, statuses, _| {
                win.ai_cli_scanning = false;
                win.ai_cli_statuses = Some(statuses);
            },
        );
        cx.notify();
    }

    fn refresh_macos_permissions(&mut self, cx: &mut Context<Self>) {
        if self.macos_permissions_loading {
            return;
        }
        self.macos_permissions_loading = true;
        self.spawn_settings_task(
            cx,
            native_apple::permissions_status,
            |win, res, _| {
                win.macos_permissions_loading = false;
                match res {
                    Ok(status) => win.macos_permissions = Some(status),
                    Err(err) => win.set_err(err),
                }
            },
        );
        cx.notify();
    }

    fn activate_cli_preset_inline(&mut self, preset_id: &str, cx: &mut Context<Self>) {
        let Some(preset) = core_ai::starter_presets()
            .into_iter()
            .find(|p| p.id == preset_id)
        else {
            self.set_err("CLI provider preset not found");
            return;
        };
        let name = preset.name.clone();
        match core_ai::upsert_profile(preset.clone(), true) {
            Ok(_) => {
                self.refresh_disk_state();
                self.sync_launcher_ai_state(cx);
                self.load_profile_into_editor(&preset, cx);
                self.status = Some((format!("{}: {name}", i18n::text("Activated AI profile")), false));
            }
            Err(error) => self.set_err(error),
        }
        cx.notify();
    }

    fn add_file_search_roots(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(i18n::text("Choose Search Directories…").into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                _ => {
                    let _ = this.update(cx, |win, cx| {
                        win.set_err("Could not open folder picker");
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |win, cx| {
                let updated = merge_unique_search_roots(&win.file_search_roots, &paths);
                match file_search::save_roots(updated) {
                    Ok(()) => {
                        win.refresh_disk_state();
                        win.set_ok("Search directories updated");
                    }
                    Err(error) => win.set_err(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn uninstall_extension_inline(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if self.ext_uninstall_pending {
            return;
        }
        self.ext_uninstall_pending = true;
        self.confirm_uninstall_ext = None;
        self.set_ok("Uninstalling extension…");
        self.spawn_settings_task(
            cx,
            move || Store::open(&xcast_core::default_db_path()).and_then(|s| crate::extension_store::remove_with_data(&s, &dir)),
            |win, result, cx| {
                win.ext_uninstall_pending = false;
                match result {
                    Ok(()) => {
                        let _ = win.update_launcher(cx, |launcher, _| {
                            launcher.refresh();
                            Ok(())
                        });
                        win.refresh_all(cx);
                        win.set_ok("Extension and saved data deleted");
                    }
                    Err(error) => win.set_err(error),
                }
            },
        );
        cx.notify();
    }

    fn export_rayconfig_inline(&mut self, cx: &mut Context<Self>) {
        let directory = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&directory, Some("xcast.rayconfig"));
        cx.spawn(async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => return,
                _ => {
                    let _ = this.update(cx, |win, cx| {
                        win.set_err("Could not open save picker");
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |win, cx| {
                win.set_ok("Exporting .rayconfig bundle…");
                win.spawn_settings_task(
                    cx,
                    move || -> Result<usize> {
                        let store = Store::open(&xcast_core::default_db_path())?;
                        let bundle = crate::export_rayconfig_bundle_full(&store)?;
                        let count = bundle.snippets.len()
                            + bundle.quicklinks.len()
                            + bundle.notes.len()
                            + bundle.preferences.len();
                        xcast_core::rayconfig::write_rayconfig_file(&bundle, &path)?;
                        Ok(count)
                    },
                    |win, result, _cx| match result {
                        Ok(count) => {
                            win.status = Some((
                                format!("{} ({count})", i18n::text("Exported .rayconfig bundle")),
                                false,
                            ));
                        }
                        Err(error) => win.set_err(format!("{}: {error:#}", i18n::text("Export failed"))),
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    fn import_rayconfig_inline(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(i18n::text("Choose .rayconfig or JSON file").into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                _ => {
                    let _ = this.update(cx, |win, cx| {
                        win.set_err("Could not open file picker");
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = path else {
                return;
            };
            let _ = this.update(cx, |win, cx| {
                win.set_ok("Importing .rayconfig…");
                win.spawn_settings_task(
                    cx,
                    move || -> Result<xcast_core::rayconfig::RayconfigImportReport> {
                        let (bundle, fmt) = xcast_core::rayconfig::read_rayconfig_file(&path)?;
                        let report = Store::open(&xcast_core::default_db_path())?
                            .import_rayconfig(&bundle, &fmt)?;
                        crate::import_rayconfig_desktop_extras(&bundle)?;
                        Ok(report)
                    },
                    |win, result, cx| match result {
                        Ok(report) => {
                            let _ = win.update_launcher(cx, |launcher, cx| {
                                launcher.sync_after_rayconfig_import(cx);
                                Ok(())
                            });
                            win.refresh_disk_state();
                            win.refresh_from_launcher(cx);
                            win.status = Some((
                                format!("{}: {}", i18n::text("Imported .rayconfig"), report.summary()),
                                false,
                            ));
                        }
                        Err(error) => win.set_err(format!("{}: {error:#}", i18n::text("Import failed"))),
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    fn render_toolbar(&self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let mut strip = div().flex().items_center().justify_center().gap_1p5();
        for tab in SettingsTab::ALL {
            let active = self.active_tab == tab;
            let icon_color = if active { colors.focus } else { colors.muted };
            strip = strip.child(
                div()
                    .id(("settings-tab", tab as usize))
                    .min_w(px(78.))
                    .h(px(52.))
                    .px_2p5()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(if active { colors.border } else { gpui::rgba(0x00000000) })
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .when(active, |el| el.bg(colors.selected).text_color(colors.text))
                    .when(!active, |el| {
                        el.text_color(colors.muted)
                            .hover(|h| h.bg(colors.hover).text_color(colors.text))
                    })
                    .child(gpui::svg().path(tab.icon()).size(px(18.)).text_color(icon_color))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .child(i18n::text(tab.label())),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)),
                    ),
            );
        }
        div()
            .h(px(70.))
            .w_full()
            .px_4()
            .bg(colors.wash)
            .border_b_1()
            .border_color(colors.divider)
            .flex()
            .items_center()
            .justify_center()
            .child(strip)
    }

    fn render_general_tab(&mut self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let appearance = cx.global::<theme::Theme>().appearance;
        let active_custom = cx
            .global::<theme::Theme>()
            .custom
            .as_ref()
            .map(|c| c.name.clone());
        let layout = self.layout;
        let language = i18n::preference();
        let recording_launcher = matches!(self.recording, Some(RecordingTarget::Launcher));
        let hotkey_label = if recording_launcher {
            i18n::text("Press shortcut… (Esc to cancel)")
        } else {
            format_hotkey_display(&self.hotkey_text)
        };

        let startup_card = section_card(
            &i18n::text("Startup"),
            vec![
                setting_row(
                    &i18n::text("Launch at Login"),
                    toggle_switch("toggle-login", self.launch_at_login, colors, {
                        let next = !self.launch_at_login;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, _| launcher.set_launch_at_login(next)) {
                                this.set_ok(if next {
                                    "Start at Login enabled"
                                } else {
                                    "Start at Login disabled"
                                });
                            }
                            cx.notify();
                        })
                    }),
                    Some(i18n::text("Automatically open XCast when you log in to macOS")),
                    colors,
                ),
                setting_row(
                    &i18n::text("Show XCast in Dock"),
                    toggle_switch("toggle-dock", self.show_in_dock, colors, {
                        let next = !self.show_in_dock;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, cx| launcher.set_dock_visibility(next, cx)) {
                                this.set_ok(if next {
                                    "XCast shown in Dock"
                                } else {
                                    "XCast hidden from Dock"
                                });
                            }
                            cx.notify();
                        })
                    }),
                    Some(i18n::text("When disabled, XCast runs in the background without appearing in the Dock")),
                    colors,
                ),
                setting_row(
                    &i18n::text("My Schedule Menu Bar"),
                    toggle_switch("toggle-schedule-menubar", self.schedule_menubar_enabled, colors, {
                        let next = !self.schedule_menubar_enabled;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, cx| launcher.set_schedule_menubar(next, cx)) {
                                this.set_ok(if next {
                                    "My Schedule Menu Bar enabled"
                                } else {
                                    "My Schedule Menu Bar hidden"
                                });
                            }
                            cx.notify();
                        })
                    }),
                    Some(i18n::text("Show upcoming calendar meeting countdown and 1-click Join in the macOS menu bar")),
                    colors,
                ),
                setting_row(
                    &i18n::text("Compact Mode"),
                    toggle_switch("toggle-compact-mode", self.compact_mode, colors, {
                        let next = !self.compact_mode;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, cx| launcher.set_compact_mode(next, cx)) {
                                this.set_ok(if next {
                                    "Compact Mode enabled"
                                } else {
                                    "Compact Mode disabled"
                                });
                            }
                            cx.notify();
                        })
                    }),
                    Some(i18n::text("Collapse empty Root Search to a single bar until you start typing or press ↓")),
                    colors,
                ),
            ],
            colors,
        );

        let hotkey_control = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("record-launcher-hotkey")
                    .px_3()
                    .h(px(28.))
                    .rounded(px(6.))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(if recording_launcher {
                        colors.focus
                    } else {
                        colors.border
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if recording_launcher { colors.link } else { colors.text })
                    .child(hotkey_label)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.recording = if matches!(this.recording, Some(RecordingTarget::Launcher)) {
                                None
                            } else {
                                Some(RecordingTarget::Launcher)
                            };
                            if this.recording.is_some() {
                                window.focus(&this.focus);
                            }
                            cx.notify();
                        }),
                    ),
            )
            .child(action_button("reset-launcher-hotkey", &i18n::text("Reset"), colors, cx.listener(|this, _, _, cx| {
                if this.update_launcher(cx, |launcher, _| launcher.set_launcher_hotkey("Alt+Space")) {
                    this.hotkey_text = "Alt+Space".into();
                    this.recording = None;
                    this.set_ok("Reset hotkey to Option+Space");
                }
                cx.notify();
            })));

        let hotkey_card = section_card(
            &i18n::text("XCast Hotkey"),
            vec![setting_row(
                &i18n::text("Launcher Shortcut"),
                hotkey_control,
                Some(i18n::text("Click the shortcut field and press a new key combination")),
                colors,
            )],
            colors,
        );

        let appearance_seg = segmented_control(
            "appearance",
            vec![
                ("system", i18n::text("System"), appearance == theme::Appearance::System),
                ("dark", i18n::text("Dark"), appearance == theme::Appearance::Dark),
                ("light", i18n::text("Light"), appearance == theme::Appearance::Light),
            ],
            colors,
            cx,
            |this, id, cx| {
                let next = match id {
                    "dark" => theme::Appearance::Dark,
                    "light" => theme::Appearance::Light,
                    _ => theme::Appearance::System,
                };
                match next.save(&crate::appearance_settings_path()) {
                    Ok(()) => {
                        cx.global_mut::<theme::Theme>().appearance = next;
                        cx.refresh_windows();
                        this.set_ok("Appearance updated");
                    }
                    Err(error) => this.set_err(error),
                }
                cx.notify();
            },
        );

        let mut swatches = div().flex().flex_wrap().gap_2();
        let default_active = active_custom.is_none();
        swatches = swatches.child(
            div()
                .id("theme-default")
                .px_2p5()
                .h(px(28.))
                .rounded(px(6.))
                .cursor_pointer()
                .border_1()
                .border_color(if default_active { colors.focus } else { colors.border })
                .bg(if default_active { colors.selected } else { colors.surface })
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(12.))
                .text_color(colors.text)
                .child(i18n::text("Default"))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        match theme::CustomTheme::save_active(None) {
                            Ok(()) => {
                                cx.global_mut::<theme::Theme>().custom = None;
                                cx.refresh_windows();
                                this.set_ok("Theme reset to Default");
                            }
                            Err(error) => this.set_err(error),
                        }
                        cx.notify();
                    }),
                ),
        );
        for (idx, (preset, palette_preview)) in theme::CustomTheme::preset_palettes().iter().enumerate() {
            let is_active = active_custom.as_deref() == Some(preset.name.as_str());
            let preset_name = preset.name.clone();
            let preset_for_click = preset.clone();
            let pill = div()
                .id(("theme-preset", idx))
                .px_2p5()
                .h(px(28.))
                .rounded(px(6.))
                .cursor_pointer()
                .border_1()
                .border_color(if is_active { colors.focus } else { colors.border })
                .bg(if is_active { colors.selected } else { colors.surface })
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(12.))
                .text_color(colors.text)
                .child(div().size(px(8.)).rounded_full().bg(palette_preview.background))
                .child(div().size(px(8.)).rounded_full().bg(palette_preview.focus))
                .child(preset_name)
                .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    match theme::CustomTheme::save_active(Some(&preset_for_click)) {
                        Ok(()) => {
                            cx.global_mut::<theme::Theme>().custom = Some(preset_for_click.clone());
                            cx.refresh_windows();
                            this.set_ok("Theme applied");
                        }
                        Err(error) => this.set_err(error),
                    }
                    cx.notify();
                }),
            );
            swatches = swatches.child(pill);
        }
        swatches = swatches.child(action_button("open-custom-themes", &i18n::text("Customize…"), colors, cx.listener(|this, _, _, cx| {
            this.open_in_xcast("xcast:themes", cx);
        })));

        let appearance_card = section_card(
            &i18n::text("Appearance"),
            vec![
                setting_row(&i18n::text("Appearance"), appearance_seg, None, colors),
                setting_row(&i18n::text("Theme"), swatches, None, colors),
            ],
            colors,
        );

        let size_seg = segmented_control(
            "layout-size",
            vec![
                ("compact", i18n::text("Compact"), layout == theme::Layout::Compact),
                ("standard", i18n::text("Standard"), layout == theme::Layout::Standard),
                ("spacious", i18n::text("Spacious"), layout == theme::Layout::Spacious),
            ],
            colors,
            cx,
            |this, id, cx| {
                let next = match id {
                    "compact" => theme::Layout::Compact,
                    "spacious" => theme::Layout::Spacious,
                    _ => theme::Layout::Standard,
                };
                match next.save() {
                    Ok(()) => {
                        this.layout = next;
                        let _ = this.update_launcher(cx, |launcher, _| {
                            launcher.pending_layout = Some(next);
                            Ok(())
                        });
                        this.set_ok("Window size updated");
                    }
                    Err(error) => this.set_err(error),
                }
                cx.notify();
            },
        );

        let pop_seg = segmented_control(
            "pop-to-root",
            vec![
                ("immediate", i18n::text("Immediately"), self.pop_to_root_policy == PopToRootPolicy::Immediate),
                ("after_30s", i18n::text("30s"), self.pop_to_root_policy == PopToRootPolicy::After30Seconds),
                ("after_1m", i18n::text("1m"), self.pop_to_root_policy == PopToRootPolicy::After1Minute),
                ("after_5m", i18n::text("5m"), self.pop_to_root_policy == PopToRootPolicy::After5Minutes),
                ("suspended", i18n::text("Never"), self.pop_to_root_policy == PopToRootPolicy::Never),
            ],
            colors,
            cx,
            |this, id, cx| {
                let policy = PopToRootPolicy::from_str_value(id);
                if this.update_launcher(cx, |launcher, _| launcher.set_pop_to_root_policy(policy)) {
                    this.pop_to_root_policy = policy;
                    this.set_ok("Window behavior updated");
                }
                cx.notify();
            },
        );

        let lang_seg = segmented_control(
            "language",
            vec![
                ("system", i18n::text("Follow System"), language == "system"),
                ("en", i18n::text("English"), language == "en"),
                ("zh-CN", "简体中文".into(), language == "zh-CN"),
                ("zh-TW", "繁體中文".into(), language == "zh-TW"),
                ("ja", "日本語".into(), language == "ja"),
            ],
            colors,
            cx,
            |this, id, cx| {
                match i18n::save(id) {
                    Ok(()) => {
                        crate::window_lifecycle::menus(cx);
                        this.refresh_disk_state();
                        cx.refresh_windows();
                        this.set_ok("Language updated");
                    }
                    Err(error) => this.set_err(error),
                }
                cx.notify();
            },
        );

        let window_card = section_card(
            &i18n::text("Window & Search"),
            vec![
                setting_row(&i18n::text("Window Size"), size_seg, None, colors),
                setting_row(
                    &i18n::text("Pop to Root Search"),
                    pop_seg,
                    Some(i18n::text("When XCast returns to the main search screen after closing")),
                    colors,
                ),
                setting_row(&i18n::text("Language"), lang_seg, None, colors),
                setting_row(
                    &i18n::text("Region"),
                    {
                        let active_region = self.general_settings.region.clone();
                        let mut region_pills = div().flex().flex_wrap().gap_1();
                        let auto_active = active_region.is_none();
                        region_pills = region_pills.child(
                            div()
                                .id("region-opt-auto")
                                .px_2()
                                .h(px(24.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .border_1()
                                .border_color(if auto_active { colors.focus } else { colors.border })
                                .bg(if auto_active { colors.selected } else { colors.surface })
                                .flex()
                                .items_center()
                                .text_size(px(11.))
                                .font_weight(if auto_active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::MEDIUM
                                })
                                .text_color(if auto_active { colors.text } else { colors.secondary })
                                .when(!auto_active, |el| {
                                    el.hover(|h| h.bg(colors.hover).text_color(colors.text))
                                })
                                .child(i18n::text("Auto (System)"))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.save_region_setting(None, cx);
                                    }),
                                ),
                        );
                        for (idx, opt) in SUPPORTED_REGIONS.iter().enumerate() {
                            let is_active = active_region.as_deref() == Some(opt.code);
                            let code = opt.code.to_owned();
                            region_pills = region_pills.child(
                                div()
                                    .id(("region-opt", idx))
                                    .px_2()
                                    .h(px(24.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(if is_active { colors.focus } else { colors.border })
                                    .bg(if is_active { colors.selected } else { colors.surface })
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.))
                                    .font_weight(if is_active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(if is_active { colors.text } else { colors.secondary })
                                    .when(!is_active, |el| {
                                        el.hover(|h| h.bg(colors.hover).text_color(colors.text))
                                    })
                                    .child(format!("{} · {}", opt.code, opt.name))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.save_region_setting(Some(code.clone()), cx);
                                        }),
                                    ),
                            );
                        }
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(colors.text)
                                    .child(format_region_defaults_summary(&self.general_settings)),
                            )
                            .child(region_pills)
                    },
                    Some(i18n::text(
                        "Sets calculator date order (DD/MM vs MM/DD), default units, and currency hint",
                    )),
                    colors,
                ),
            ],
            colors,
        );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(startup_card)
            .child(hotkey_card)
            .child(appearance_card)
            .child(window_card)
    }

    fn render_extensions_tab(&mut self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let mut filter_bar = div().flex().items_center().justify_between().gap_2();
        let mut chips = div().flex().items_center().gap_1().flex_wrap();
        for (idx, filter) in ExtensionFilter::ALL.into_iter().enumerate() {
            let active = self.extension_filter == filter;
            chips = chips.child(
                div()
                    .id(("ext-filter", idx))
                    .px_2p5()
                    .h(px(26.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .bg(if active { colors.selected } else { colors.surface })
                    .border_1()
                    .border_color(if active { colors.focus } else { colors.border })
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(if active { gpui::FontWeight::SEMIBOLD } else { gpui::FontWeight::MEDIUM })
                    .text_color(if active { colors.text } else { colors.muted })
                    .when(!active, |el| el.hover(|h| h.bg(colors.hover).text_color(colors.text)))
                    .child(i18n::text(filter.label()))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.extension_filter = filter;
                            this.selected_ext_row = 0;
                            this.sync_selected_alias(cx);
                            cx.notify();
                        }),
                    ),
            );
        }
        filter_bar = filter_bar
            .child(chips)
            .child(action_button("open-ext-store", &i18n::text("Extension Store"), colors, cx.listener(|this, _, _, cx| {
                this.open_in_xcast("xcast:extension-store", cx);
            })));

        let search_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(7.))
                    .bg(colors.input)
                    .border_1()
                    .border_color(colors.border)
                    .child(self.extensions_query_input.clone()),
            );

        if self.extension_filter == ExtensionFilter::Fallbacks {
            let mut rows = vec![setting_row(
                &i18n::text("Enable Fallback Commands"),
                toggle_switch("toggle-fallback-global", self.fallback_enabled, colors, {
                    let next = !self.fallback_enabled;
                    cx.listener(move |this, _, _, cx| {
                        if this.update_launcher(cx, |launcher, _| launcher.set_fallback_enabled(next)) {
                            this.set_ok(if next {
                                "Fallback Commands enabled"
                            } else {
                                "Fallback Commands disabled"
                            });
                        }
                        cx.notify();
                    })
                }),
                Some(i18n::text("Show fallback web search engines when typing unmatched queries in Root Search")),
                colors,
            )];
            for (idx, cmd) in self.fallback_commands.iter().enumerate() {
                let cmd_id = cmd.id.clone();
                let next_enabled = !cmd.enabled;
                rows.push(setting_row(
                    &i18n::text(&cmd.title),
                    toggle_switch(("toggle-fallback-item", idx), cmd.enabled, colors, cx.listener(move |this, _, _, cx| {
                        if this.update_launcher(cx, |launcher, _| launcher.toggle_fallback_command(&cmd_id)) {
                            this.set_ok(if next_enabled { "Fallback enabled" } else { "Fallback disabled" });
                        }
                        cx.notify();
                    })),
                    Some(cmd.url_template.clone()),
                    colors,
                ));
            }
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(filter_bar)
                .child(
                    div()
                        .id("settings-fallbacks-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .overflow_x_hidden()
                        .track_scroll(&self.fallbacks_scroll)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(section_card(&i18n::text("Fallback Commands"), rows, colors))
                                .child(div().flex().justify_end().child(action_button(
                                    "manage-fallbacks",
                                    &i18n::text("Add / Manage Custom Fallbacks…"),
                                    colors,
                                    cx.listener(|this, _, _, cx| this.open_in_xcast("xcast:fallback-commands", cx)),
                                ))),
                        ),
                );
        }

        let query = self.extensions_query_input.read(cx).text().to_owned();
        self.ensure_filtered_extension_indices(&query);
        let selected_idx = self.cached_filtered_indices.get(self.selected_ext_row).copied();

        let header = div()
            .h(px(32.))
            .px_3()
            .bg(colors.wash)
            .border_b_1()
            .border_color(colors.divider)
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(11.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(colors.muted)
            .child(div().flex_1().child(i18n::text("Name")))
            .child(div().w(px(88.)).child(i18n::text("Type")))
            .child(div().w(px(82.)).child(i18n::text("Alias")))
            .child(div().w(px(108.)).child(i18n::text("Hotkey")));

        let mut list = div().flex().flex_col();
        if self.cached_filtered_indices.is_empty() {
            list = list.child(
                div()
                    .p_6()
                    .text_size(px(13.))
                    .text_color(colors.muted)
                    .child(i18n::text("No matching commands")),
            );
        } else {
            for (row_pos, &idx) in self.cached_filtered_indices.iter().take(200).enumerate() {
                let (entry, pref) = &self.commands[idx];
                let selected = row_pos == self.selected_ext_row;
                let disabled = pref.disabled;
                let has_alias = !pref.alias.trim().is_empty();
                let alias_text = if has_alias {
                    pref.alias.clone()
                } else {
                    "—".to_owned()
                };
                let has_hotkey = !pref.hotkey.trim().is_empty();
                let hotkey_text = if has_hotkey {
                    format_hotkey_display(&pref.hotkey)
                } else {
                    "—".to_owned()
                };
                list = list.child(
                    div()
                        .id(("ext-row", row_pos))
                        .h(px(36.))
                        .px_3()
                        .cursor_pointer()
                        .when(selected, |el| el.bg(colors.selected))
                        .border_b_1()
                        .border_color(colors.subtle_divider)
                        .when(!selected, |el| el.hover(|h| h.bg(colors.hover)))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .font_weight(if selected && !disabled { gpui::FontWeight::MEDIUM } else { gpui::FontWeight::NORMAL })
                                        .text_color(if disabled { colors.muted } else { colors.text })
                                        .child(i18n::entry_title(entry)),
                                )
                                .when(disabled, |el| {
                                    el.child(
                                        div()
                                            .flex_shrink_0()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(px(4.))
                                            .bg(colors.badge)
                                            .text_size(px(10.))
                                            .text_color(colors.muted)
                                            .child(i18n::text("Disabled")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w(px(88.))
                                .text_color(colors.muted)
                                .child(i18n::text(entry_kind_label(entry.kind))),
                        )
                        .child(
                            div()
                                .w(px(82.))
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .max_w_full()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .when(has_alias, |el| {
                                            el.px_1p5()
                                                .py_0p5()
                                                .rounded(px(4.))
                                                .bg(colors.badge)
                                                .text_size(px(11.))
                                        })
                                        .text_color(if has_alias { colors.secondary } else { colors.muted })
                                        .child(alias_text),
                                ),
                        )
                        .child(
                            div()
                                .w(px(108.))
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .max_w_full()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .when(has_hotkey, |el| {
                                            el.px_1p5()
                                                .py_0p5()
                                                .rounded(px(5.))
                                                .bg(colors.badge)
                                                .border_1()
                                                .border_color(colors.keycap)
                                                .text_size(px(11.))
                                        })
                                        .text_color(if has_hotkey { colors.secondary } else { colors.muted })
                                        .child(hotkey_text),
                                ),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.selected_ext_row = row_pos;
                                this.recording = None;
                                this.sync_selected_alias(cx);
                                cx.notify();
                            }),
                        ),
                );
            }
        }

        let table_pane = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .rounded(px(12.))
            .border_1()
            .border_color(colors.divider)
            .bg(colors.card)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("settings-ext-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .track_scroll(&self.extensions_scroll)
                    .child(list),
            );

        let inspector = if let Some(idx) = selected_idx {
            let (entry, pref) = self.commands[idx].clone();
            let cmd_id = entry.id.clone();
            let recording_cmd = matches!(&self.recording, Some(RecordingTarget::Command(id)) if id == &cmd_id);
            let hotkey_pill_label = if recording_cmd {
                i18n::text("Press shortcut…")
            } else {
                format_hotkey_display(&pref.hotkey)
            };
            let current_hotkey_for_alias = pref.hotkey.clone();
            let current_hotkey_for_clear = pref.hotkey.clone();
            let current_alias_for_clear = pref.alias.clone();
            let current_alias_for_toggle = pref.alias.clone();
            let current_hotkey_for_toggle = pref.hotkey.clone();
            let cmd_disabled = pref.disabled;
            let is_settings_cmd = cmd_id == "xcast:settings";
            let cmd_id_toggle = cmd_id.clone();
            let cmd_id_apply = cmd_id.clone();
            let cmd_id_clear_alias = cmd_id.clone();
            let cmd_id_record = cmd_id.clone();
            let cmd_id_clear_hotkey = cmd_id.clone();
            let cmd_id_open = cmd_id.clone();
            let ext_dir = if self.selected_command_id.as_deref() == Some(entry.id.as_str()) {
                self.selected_ext_dir.clone()
            } else if entry.kind == EntryKind::Extension
                && !entry.id.starts_with("remote-extension:")
            {
                serde_json::from_str::<crate::extension::ExtensionTarget>(&entry.target)
                    .ok()
                    .map(|t| t.directory)
            } else {
                None
            };
            let ext_group = self.cached_extension_group_summary(&entry);
            let ext_disable_confirming = ext_group.as_ref().is_some_and(|g| {
                self.confirm_disable_ext.as_deref() == Some(g.group_key.as_str())
            });
            let uninstall_confirming = self
                .confirm_uninstall_ext
                .as_ref()
                .is_some_and(|(id, _)| id == &cmd_id);
            let cmd_id_uninstall = cmd_id.clone();

            let mut suggested_chips = div().flex().flex_wrap().gap_1();
            for (chip_idx, (chip_label, chip_raw)) in SUGGESTED_HOTKEY_CHIPS.iter().enumerate() {
                let active_chip = hotkey_matches_chip(&pref.hotkey, chip_raw);
                let cmd_id_chip = cmd_id.clone();
                let raw_hotkey = (*chip_raw).to_owned();
                suggested_chips = suggested_chips.child(
                    div()
                        .id(("suggested-hotkey-chip", chip_idx))
                        .px_2()
                        .h(px(22.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .bg(if active_chip { colors.selected } else { colors.badge })
                        .border_1()
                        .border_color(if active_chip { colors.focus } else { colors.keycap })
                        .hover(|h| h.bg(colors.selected))
                        .flex()
                        .items_center()
                        .text_size(px(11.))
                        .font_weight(if active_chip {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .text_color(if active_chip { colors.text } else { colors.secondary })
                        .child(*chip_label)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.apply_command_hotkey(&cmd_id_chip, raw_hotkey.clone(), cx);
                            }),
                        ),
                );
            }

            let mut inspector_body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(colors.text)
                                .child(i18n::entry_title(&entry)),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(colors.muted)
                                .child(format!(
                                    "{} · {}",
                                    i18n::text(entry_kind_label(entry.kind)),
                                    entry.id
                                )),
                        ),
                )
                .when(!entry.subtitle.trim().is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(px(12.))
                            .text_color(colors.secondary)
                            .child(i18n::entry_subtitle(&entry)),
                    )
                })
                .child(
                    div()
                        .py_1p5()
                        .border_t_1()
                        .border_b_1()
                        .border_color(colors.subtle_divider)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(colors.text)
                                        .child(i18n::text("Enabled")),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(colors.muted)
                                        .child(i18n::text("Show this command in XCast launcher")),
                                ),
                        )
                        .child(if is_settings_cmd {
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(px(5.))
                                .bg(colors.badge)
                                .text_size(px(11.))
                                .text_color(colors.muted)
                                .child(i18n::text("Always enabled"))
                                .into_any_element()
                        } else {
                            let next_disabled = !cmd_disabled;
                            toggle_switch("toggle-cmd-enabled", !cmd_disabled, colors, cx.listener(move |this, _, _, cx| {
                                let id = cmd_id_toggle.clone();
                                let alias = current_alias_for_toggle.clone();
                                let hk = current_hotkey_for_toggle.clone();
                                if this.update_launcher(cx, move |launcher, _| {
                                    launcher.set_command_preference(&id, alias, hk, next_disabled)
                                }) {
                                    this.set_ok(if next_disabled { "Command disabled" } else { "Command enabled" });
                                }
                                cx.notify();
                            }))
                            .into_any_element()
                        }),
                )
                .when_some(ext_group, |el, group| {
                    let ext_enabled = group.enabled_commands > 0;
                    let group_key_toggle = group.group_key.clone();
                    let group_key_confirm = group.group_key.clone();
                    let status_sub = format!(
                        "{}/{} {}",
                        group.enabled_commands,
                        group.total_commands,
                        i18n::text("commands enabled")
                    );
                    el.child(
                        div()
                            .pb_2()
                            .border_b_1()
                            .border_color(colors.subtle_divider)
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(colors.text)
                                                    .child(i18n::text("Enable / Disable Extension")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(colors.muted)
                                                    .child(status_sub),
                                            ),
                                    )
                                    .child(toggle_switch(
                                        "toggle-ext-group-enabled",
                                        ext_enabled,
                                        colors,
                                        cx.listener(move |this, _, _, cx| {
                                            if ext_enabled {
                                                this.confirm_disable_ext =
                                                    Some(group_key_toggle.clone());
                                                this.set_ok(
                                                    "Confirm disabling all commands of this extension",
                                                );
                                                cx.notify();
                                            } else {
                                                this.apply_extension_bulk_toggle(
                                                    &group_key_toggle,
                                                    false,
                                                    cx,
                                                );
                                            }
                                        }),
                                    )),
                            )
                            .when(ext_disable_confirming, |box_el| {
                                box_el.child(
                                    div()
                                        .p_2()
                                        .rounded(px(7.))
                                        .bg(colors.surface)
                                        .border_1()
                                        .border_color(colors.danger)
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(colors.text)
                                                .child(format!(
                                                    "{} ({} {})",
                                                    i18n::text("Disable all commands in this extension? Aliases and hotkeys will be preserved."),
                                                    group.enabled_commands,
                                                    i18n::text("active")
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .id("confirm-ext-disable-btn")
                                                        .px_2p5()
                                                        .h(px(26.))
                                                        .rounded(px(6.))
                                                        .cursor_pointer()
                                                        .bg(colors.surface)
                                                        .border_1()
                                                        .border_color(colors.danger)
                                                        .hover(|h| h.bg(colors.selected))
                                                        .flex()
                                                        .items_center()
                                                        .text_size(px(11.))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(colors.danger)
                                                        .child(i18n::text("Confirm Disable"))
                                                        .on_mouse_down(
                                                            gpui::MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.apply_extension_bulk_toggle(
                                                                    &group_key_confirm,
                                                                    true,
                                                                    cx,
                                                                );
                                                            }),
                                                        ),
                                                )
                                                .child(action_button(
                                                    "cancel-ext-disable-btn",
                                                    &i18n::text("Cancel"),
                                                    colors,
                                                    cx.listener(|this, _, _, cx| {
                                                        this.confirm_disable_ext = None;
                                                        this.status = None;
                                                        cx.notify();
                                                    }),
                                                )),
                                        ),
                                )
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_size(px(11.)).font_weight(gpui::FontWeight::MEDIUM).text_color(colors.muted).child(i18n::text("Alias")))
                        .child(
                            div()
                                .px_2()
                                .py_1p5()
                                .rounded(px(6.))
                                .bg(colors.input)
                                .border_1()
                                .border_color(colors.border)
                                .child(self.alias_input.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(action_button("apply-cmd-alias", &i18n::text("Save Alias"), colors, cx.listener(move |this, _, _, cx| {
                                    let alias = this.alias_input.read(cx).text().to_owned();
                                    let hk = current_hotkey_for_alias.clone();
                                    if this.update_launcher(cx, |launcher, _| {
                                        launcher.set_command_preference(&cmd_id_apply, alias, hk, cmd_disabled)
                                    }) {
                                        this.set_ok("Command settings saved on this Mac");
                                    }
                                    cx.notify();
                                })))
                                .when(!pref.alias.is_empty(), |el| {
                                    el.child(action_button("clear-cmd-alias", &i18n::text("Clear"), colors, cx.listener(move |this, _, _, cx| {
                                        this.alias_input.update(cx, |input, cx| input.set_text("", cx));
                                        let hk = current_hotkey_for_clear.clone();
                                        if this.update_launcher(cx, |launcher, _| {
                                            launcher.set_command_preference(&cmd_id_clear_alias, String::new(), hk, cmd_disabled)
                                        }) {
                                            this.set_ok("Command settings saved on this Mac");
                                        }
                                        cx.notify();
                                    })))
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_size(px(11.)).font_weight(gpui::FontWeight::MEDIUM).text_color(colors.muted).child(i18n::text("Global Shortcut")))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .id("record-cmd-hotkey")
                                        .flex_1()
                                        .h(px(28.))
                                        .px_2p5()
                                        .rounded(px(6.))
                                        .bg(colors.surface)
                                        .border_1()
                                        .border_color(if recording_cmd { colors.focus } else { colors.border })
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .text_size(px(12.))
                                        .text_color(if recording_cmd { colors.link } else { colors.text })
                                        .child(hotkey_pill_label)
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, window, cx| {
                                                this.recording = if matches!(&this.recording, Some(RecordingTarget::Command(id)) if id == &cmd_id_record) {
                                                    None
                                                } else {
                                                    Some(RecordingTarget::Command(cmd_id_record.clone()))
                                                };
                                                if this.recording.is_some() {
                                                    window.focus(&this.focus);
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .when(!pref.hotkey.is_empty(), |el| {
                                    el.child(action_button("clear-cmd-hotkey", &i18n::text("Clear"), colors, cx.listener(move |this, _, _, cx| {
                                        let alias = current_alias_for_clear.clone();
                                        if this.update_launcher(cx, |launcher, _| {
                                            launcher.set_command_preference(&cmd_id_clear_hotkey, alias, String::new(), cmd_disabled)
                                        }) {
                                            this.recording = None;
                                            this.set_ok("Command settings saved on this Mac");
                                        }
                                        cx.notify();
                                    })))
                                }),
                        )
                        .child(
                            div()
                                .pt_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(colors.muted)
                                        .child(i18n::text("Suggested Shortcuts")),
                                )
                                .child(suggested_chips),
                        ),
                )
                .when(cmd_id_open.starts_with("xcast:"), |el| {
                    el.child(action_button(
                        "open-cmd-in-xcast",
                        &i18n::text("Open in XCast"),
                        colors,
                        cx.listener(move |this, _, _, cx| this.open_in_xcast(&cmd_id_open, cx)),
                    ))
                });

            if let Some(help_md) = self.selected_ext_help_md.as_deref() {
                let needs_truncation = help_md.chars().count() > 600;
                let shown_md: String = if needs_truncation && !self.selected_ext_help_expanded {
                    format!("{}…", help_md.chars().take(600).collect::<String>())
                } else {
                    help_md.chars().take(6000).collect()
                };
                let mut help_box = div()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.subtle_divider)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(colors.muted)
                                    .child(i18n::text("Setup Guide (help.md)")),
                            )
                            .when(needs_truncation, |hdr| {
                                let label = if self.selected_ext_help_expanded {
                                    i18n::text("Show Less")
                                } else {
                                    i18n::text("Show More")
                                };
                                hdr.child(
                                    div()
                                        .id("toggle-ext-help-expand")
                                        .cursor_pointer()
                                        .text_size(px(10.))
                                        .text_color(colors.link)
                                        .child(label)
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.selected_ext_help_expanded =
                                                    !this.selected_ext_help_expanded;
                                                cx.notify();
                                            }),
                                        ),
                                )
                            }),
                    );
                let mut lines_col = div()
                    .p_2()
                    .rounded(px(6.))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.divider)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_size(px(11.))
                    .text_color(colors.secondary);
                for line in shown_md.lines().take(120) {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    lines_col = lines_col.child(div().child(trimmed.to_owned()));
                }
                help_box = help_box.child(lines_col);
                inspector_body = inspector_body.child(help_box);
            }

            if !self.selected_ext_mcp_reviews.is_empty() || self.selected_ext_mcp_error.is_some() {
                let mut mcp_section = div()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.subtle_divider)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(colors.muted)
                                    .child(i18n::text("Declared MCP Servers (ai.mcp)")),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(colors.muted)
                                    .child(i18n::text(
                                        "Untrusted extension declaration — review exact command/URL before approving. Never auto-started.",
                                    )),
                            ),
                    );
                if let Some(err_msg) = &self.selected_ext_mcp_error {
                    mcp_section = mcp_section.child(
                        div()
                            .text_size(px(11.))
                            .text_color(colors.danger)
                            .child(err_msg.clone()),
                    );
                }
                for (mcp_idx, review) in self.selected_ext_mcp_reviews.iter().cloned().enumerate() {
                    let (status_label, status_color, status_bg) = match review.status {
                        extension::DeclaredMcpApprovalStatus::Approved => (
                            i18n::text("Approved"),
                            rgb(0x22c55e),
                            gpui::rgba(0x22c55e28),
                        ),
                        extension::DeclaredMcpApprovalStatus::PendingReview => (
                            i18n::text("Pending Review"),
                            rgb(0xf59e0b),
                            gpui::rgba(0xf59e0b28),
                        ),
                        extension::DeclaredMcpApprovalStatus::ChangedNeedsReapproval => (
                            i18n::text("Changed — Re-review"),
                            rgb(0xf59e0b),
                            gpui::rgba(0xf59e0b28),
                        ),
                        extension::DeclaredMcpApprovalStatus::Denied => (
                            i18n::text("Denied"),
                            colors.danger,
                            colors.badge,
                        ),
                    };
                    let mut detail_lines = vec![format!(
                        "{}: {}",
                        i18n::text("Transport"),
                        review.server.transport
                    )];
                    if review.server.transport == "stdio" {
                        if let Some(cmd) = &review.server.command {
                            detail_lines.push(format!("{}: {cmd}", i18n::text("Command")));
                        }
                        let args_str = serde_json::to_string(&review.server.args)
                            .unwrap_or_else(|_| "[]".to_owned());
                        detail_lines.push(format!("{}: {args_str}", i18n::text("Args")));
                        if !review.env_keys.is_empty() {
                            detail_lines.push(format!(
                                "{}: {}",
                                i18n::text("Env keys"),
                                review.env_keys.join(", ")
                            ));
                        }
                    } else {
                        if let Some(url) = &review.server.url {
                            detail_lines.push(format!("{}: {url}", i18n::text("URL")));
                        }
                        if !review.header_keys.is_empty() {
                            detail_lines.push(format!(
                                "{}: {}",
                                i18n::text("Header keys"),
                                review.header_keys.join(", ")
                            ));
                        }
                    }
                    let mut card = div()
                        .p_2()
                        .rounded(px(7.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(colors.text)
                                        .child(review.server.name.clone()),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(4.))
                                        .bg(status_bg)
                                        .text_size(px(10.))
                                        .text_color(status_color)
                                        .child(status_label),
                                ),
                        );
                    for line in detail_lines {
                        card = card.child(
                            div()
                                .text_size(px(10.))
                                .text_color(colors.secondary)
                                .child(line),
                        );
                    }
                    let mut btn_row = div().pt_1().flex().flex_wrap().gap_1p5();
                    if review.status != extension::DeclaredMcpApprovalStatus::Approved {
                        let dir_approve = review.extension_directory.clone();
                        let name_approve = review.server.name.clone();
                        let fp_approve = review.config_fingerprint.clone();
                        btn_row = btn_row.child(primary_action_button(
                            ("ext-mcp-approve", mcp_idx),
                            &i18n::text("Approve & Register"),
                            colors,
                            cx.listener(move |this, _, _, cx| {
                                this.approve_declared_mcp_inline(
                                    dir_approve.clone(),
                                    name_approve.clone(),
                                    fp_approve.clone(),
                                    cx,
                                );
                            }),
                        ));
                    }
                    if matches!(
                        review.status,
                        extension::DeclaredMcpApprovalStatus::PendingReview
                            | extension::DeclaredMcpApprovalStatus::ChangedNeedsReapproval
                    ) {
                        let dir_deny = review.extension_directory.clone();
                        let name_deny = review.server.name.clone();
                        btn_row = btn_row.child(action_button(
                            ("ext-mcp-deny", mcp_idx),
                            &i18n::text("Deny"),
                            colors,
                            cx.listener(move |this, _, _, cx| {
                                this.deny_declared_mcp_inline(
                                    dir_deny.clone(),
                                    name_deny.clone(),
                                    cx,
                                );
                            }),
                        ));
                    }
                    if review.status != extension::DeclaredMcpApprovalStatus::PendingReview {
                        let dir_revoke = review.extension_directory.clone();
                        let name_revoke = review.server.name.clone();
                        btn_row = btn_row.child(action_button(
                            ("ext-mcp-revoke", mcp_idx),
                            &i18n::text("Revoke"),
                            colors,
                            cx.listener(move |this, _, _, cx| {
                                this.revoke_declared_mcp_inline(
                                    dir_revoke.clone(),
                                    name_revoke.clone(),
                                    cx,
                                );
                            }),
                        ));
                    }
                    card = card.child(btn_row);
                    mcp_section = mcp_section.child(card);
                }
                inspector_body = inspector_body.child(mcp_section);
            }

            if let Some(dir) = ext_dir {
                let btn_label = if uninstall_confirming {
                    i18n::text("Confirm Uninstall & Delete Data")
                } else {
                    i18n::text("Uninstall Extension…")
                };
                inspector_body = inspector_body.child(
                    div()
                        .id("ext-uninstall-btn")
                        .px_2p5()
                        .h(px(28.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .bg(colors.surface)
                        .border_1()
                        .border_color(if uninstall_confirming {
                            colors.danger
                        } else {
                            colors.border
                        })
                        .hover(|h| h.bg(colors.selected))
                        .flex()
                        .items_center()
                        .text_size(px(12.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(colors.danger)
                        .child(btn_label)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if this
                                    .confirm_uninstall_ext
                                    .as_ref()
                                    .is_some_and(|(id, _)| id == &cmd_id_uninstall)
                                {
                                    this.uninstall_extension_inline(dir.clone(), cx);
                                } else {
                                    this.confirm_uninstall_ext =
                                        Some((cmd_id_uninstall.clone(), dir.clone()));
                                    this.set_ok("Click Confirm to uninstall this extension and delete its saved data");
                                    cx.notify();
                                }
                            }),
                        ),
                );
            }

            div()
                .w(px(340.))
                .flex_shrink_0()
                .min_h_0()
                .rounded(px(12.))
                .border_1()
                .border_color(colors.divider)
                .bg(colors.card)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("settings-ext-inspector-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .overflow_x_hidden()
                        .track_scroll(&self.inspector_scroll)
                        .p_3()
                        .child(inspector_body),
                )
        } else {
            div()
                .w(px(340.))
                .flex_shrink_0()
                .rounded(px(10.))
                .border_1()
                .border_color(colors.divider)
                .bg(colors.card)
                .p_4()
                .text_size(px(12.))
                .text_color(colors.muted)
                .child(i18n::text("Select a command or extension to set its alias and hotkey"))
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(filter_bar)
            .child(search_row)
            .child(div().flex().flex_1().min_h_0().gap_3().child(table_pane).child(inspector))
    }

    fn render_ai_tab(&mut self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let active_summary = self.ai_active_summary.clone();
        let catalog = self.ai_profiles.clone();
        let is_cli = is_cli_protocol(&self.ai_protocol);

        let mut preset_pills = div().flex().flex_wrap().gap_1p5();
        for (idx, preset) in core_ai::starter_presets().into_iter().enumerate() {
            let label = preset.name.clone();
            let active = self.ai_editing_id.as_deref() == Some(preset.id.as_str());
            preset_pills = preset_pills.child(
                div()
                    .id(("ai-preset-pill", idx))
                    .px_2p5()
                    .h(px(26.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .bg(if active { colors.selected } else { colors.surface })
                    .border_1()
                    .border_color(if active { colors.focus } else { colors.border })
                    .hover(|h| h.bg(colors.selected))
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(colors.text)
                    .child(label)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.select_ai_preset(preset.clone(), cx)),
                    ),
            );
        }

        let status_card = section_card(
            &i18n::text("Local AI Provider"),
            vec![
                setting_row(
                    &i18n::text("Active Configuration"),
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .flex_wrap()
                        .child(div().text_size(px(12.)).font_weight(gpui::FontWeight::MEDIUM).text_color(colors.text).child(active_summary))
                        .child(action_button("ai-json-btn", &i18n::text("Reveal Config File"), colors, cx.listener(|this, _, _, cx| {
                            this.reveal_ai_provider_file();
                            cx.notify();
                        }))),
                    Some(i18n::text("Configure local Ollama/LM Studio, OpenAI/Anthropic, or CLI subscriptions without an XCast account")),
                    colors,
                ),
                setting_row(
                    &i18n::text("AI Usage Menu Bar"),
                    toggle_switch("toggle-ai-menubar", self.ai_usage_menubar_enabled, colors, {
                        let next = !self.ai_usage_menubar_enabled;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, _| launcher.set_ai_usage_menubar(next)) {
                                this.set_ok(if next {
                                    "AI Usage Menu Bar shown"
                                } else {
                                    "AI Usage Menu Bar hidden"
                                });
                            }
                            cx.notify();
                        })
                    }),
                    None,
                    colors,
                ),
                setting_row(
                    &i18n::text("Quick Presets"),
                    preset_pills,
                    Some(i18n::text("Pick a starter template to prefill the provider form below")),
                    colors,
                ),
            ],
            colors,
        );

        let protocol_seg = segmented_control(
            "ai-protocol",
            vec![
                ("openai", i18n::text("OpenAI"), self.ai_protocol == "openai"),
                ("anthropic", i18n::text("Anthropic"), self.ai_protocol == "anthropic"),
                ("claude-cli", i18n::text("Claude CLI"), self.ai_protocol == "claude-cli"),
                ("codex-cli", i18n::text("Codex CLI"), self.ai_protocol == "codex-cli"),
            ],
            colors,
            cx,
            |this, id, cx| {
                this.set_ai_protocol(id, cx);
                cx.notify();
            },
        );

        let reasoning_seg = segmented_control(
            "ai-reasoning",
            vec![
                ("off", i18n::text("Off"), self.ai_reasoning == core_ai::ReasoningEffort::Off),
                ("low", i18n::text("Low"), self.ai_reasoning == core_ai::ReasoningEffort::Low),
                ("medium", i18n::text("Medium"), self.ai_reasoning == core_ai::ReasoningEffort::Medium),
                ("high", i18n::text("High"), self.ai_reasoning == core_ai::ReasoningEffort::High),
            ],
            colors,
            cx,
            |this, id, cx| {
                this.ai_reasoning = core_ai::ReasoningEffort::parse_str(id);
                cx.notify();
            },
        );

        let mut model_col = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(colors.input)
                    .border_1()
                    .border_color(colors.border)
                    .child(self.ai_model_input.clone()),
            );
        if !self.ai_discovered_models.is_empty() {
            let mut chips = div().flex().flex_wrap().gap_1();
            for (idx, m) in self.ai_discovered_models.iter().cloned().enumerate() {
                chips = chips.child(
                    div()
                        .id(("ai-model-chip", idx))
                        .px_2()
                        .py_0p5()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .bg(colors.badge)
                        .border_1()
                        .border_color(colors.border)
                        .hover(|h| h.bg(colors.selected))
                        .text_size(px(11.))
                        .text_color(colors.secondary)
                        .child(m.clone())
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.ai_model_input.update(cx, |input, cx| input.set_text(&m, cx));
                                cx.notify();
                            }),
                        ),
                );
            }
            model_col = model_col.child(chips);
        }

        let mut editor_rows = vec![
            setting_row(&i18n::text("Protocol"), protocol_seg, None, colors),
            setting_row(
                &i18n::text("Profile Name"),
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(colors.input)
                    .border_1()
                    .border_color(colors.border)
                    .child(self.ai_name_input.clone()),
                None,
                colors,
            ),
        ];

        if is_cli {
            editor_rows.push(setting_row(
                &i18n::text("Endpoint"),
                div()
                    .text_size(px(12.))
                    .text_color(colors.secondary)
                    .child(default_base_url_for_protocol(&self.ai_protocol)),
                Some(i18n::text("Uses the local CLI executable's active session; no API key needed")),
                colors,
            ));
        } else {
            editor_rows.push(setting_row(
                &i18n::text("Base URL"),
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(colors.input)
                    .border_1()
                    .border_color(colors.border)
                    .child(self.ai_base_url_input.clone()),
                Some(i18n::text("HTTPS or local loopback HTTP (Ollama 127.0.0.1:11434/v1)")),
                colors,
            ));
        }

        editor_rows.push(setting_row(&i18n::text("Model"), model_col, None, colors));

        if !is_cli {
            let key_desc = if self.ai_editing_has_key {
                if self.ai_clear_saved_key {
                    Some(i18n::text("Saved API key will be cleared on Save"))
                } else {
                    Some(i18n::text("Leave empty to keep saved API key"))
                }
            } else {
                None
            };
            let key_control = div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(colors.input)
                        .border_1()
                        .border_color(colors.border)
                        .child(self.ai_key_input.clone()),
                )
                .when(self.ai_editing_has_key, |el| {
                    let clear_label = if self.ai_clear_saved_key {
                        i18n::text("Keep Saved Key")
                    } else {
                        i18n::text("Clear Saved Key")
                    };
                    el.child(action_button("ai-clear-key-btn", &clear_label, colors, cx.listener(|this, _, _, cx| {
                        this.ai_clear_saved_key = !this.ai_clear_saved_key;
                        cx.notify();
                    })))
                });
            editor_rows.push(setting_row(&i18n::text("API Key"), key_control, key_desc, colors));
        }

        editor_rows.push(setting_row(&i18n::text("Default Reasoning"), reasoning_seg, None, colors));
        editor_rows.push(setting_row(
            &i18n::text("Actions"),
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(primary_action_button("ai-save-profile", &i18n::text("Save & Activate"), colors, cx.listener(|this, _, _, cx| {
                    this.save_ai_profile_inline(cx);
                })))
                .child(action_button(
                    "ai-test-profile",
                    &i18n::text(if self.ai_testing { "Testing…" } else { "Test & Fetch Models" }),
                    colors,
                    cx.listener(|this, _, _, cx| this.test_ai_profile_inline(cx)),
                ))
                .child(action_button("ai-new-profile", &i18n::text("New Profile"), colors, cx.listener(|this, _, _, cx| {
                    this.reset_ai_editor(cx);
                    this.set_ok("Ready to configure a new AI profile");
                    cx.notify();
                }))),
            None,
            colors,
        ));

        let editor_title = if self.ai_editing_id.is_some() {
            i18n::text("Configure Provider Profile (Editing)")
        } else {
            i18n::text("Configure Provider Profile (New Profile)")
        };

        let mut children = vec![status_card, section_card(&editor_title, editor_rows, colors)];

        if let Some(cat) = catalog {
            if !cat.profiles.is_empty() {
                let mut rows = Vec::new();
                for (idx, profile) in cat.profiles.iter().enumerate() {
                    let is_active = cat.active_id.as_deref() == Some(profile.id.as_str());
                    let id_use = profile.id.clone();
                    let id_del = profile.id.clone();
                    let profile_edit = profile.clone();
                    let label = format!("{} · {}", profile.protocol, profile.model);
                    let primary_ctl = if is_active {
                        div()
                            .px_2p5()
                            .h(px(26.))
                            .rounded(px(6.))
                            .bg(colors.selected)
                            .border_1()
                            .border_color(colors.focus)
                            .flex()
                            .items_center()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.text)
                            .child(i18n::text("Active"))
                            .into_any_element()
                    } else {
                        action_button(("activate-ai-profile", idx), &i18n::text("Use"), colors, cx.listener(move |this, _, _, cx| {
                            match core_ai::activate_profile(&id_use) {
                                Ok(_) => {
                                    this.refresh_disk_state();
                                    this.sync_launcher_ai_state(cx);
                                    this.set_ok("Active AI profile updated");
                                }
                                Err(error) => this.set_err(error),
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                    };
                    let row_controls = div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(primary_ctl)
                        .child(action_button(("edit-ai-profile", idx), &i18n::text("Edit"), colors, cx.listener(move |this, _, _, cx| {
                            this.load_profile_into_editor(&profile_edit, cx);
                            this.set_ok("Loaded profile into editor");
                            cx.notify();
                        })))
                        .child(action_button(("delete-ai-profile", idx), &i18n::text("Delete"), colors, cx.listener(move |this, _, _, cx| {
                            this.delete_ai_profile_inline(&id_del, cx);
                        })));
                    rows.push(setting_row(&profile.name, row_controls, Some(label), colors));
                }
                children.push(section_card(&i18n::text("Saved Provider Profiles"), rows, colors));
            }
        }

        let mut cli_rows = Vec::new();
        if let Some(statuses) = &self.ai_cli_statuses {
            for (idx, st) in statuses.iter().enumerate() {
                let preset_id = st.kind.protocol();
                let state_text = if st.installed {
                    format!(
                        "{} · {}",
                        i18n::text("Installed"),
                        st.version.as_deref().unwrap_or("")
                    )
                } else {
                    i18n::text("Not Installed")
                };
                cli_rows.push(setting_row(
                    st.kind.display_name(),
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(if st.installed { colors.focus } else { colors.muted })
                                .child(state_text),
                        )
                        .child(action_button(("activate-cli-preset", idx), &i18n::text("Enable & Activate"), colors, cx.listener(move |this, _, _, cx| {
                            this.activate_cli_preset_inline(preset_id, cx);
                        }))),
                    Some(st.note.clone()),
                    colors,
                ));
            }
        } else {
            cli_rows.push(setting_row(
                &i18n::text("CLI Detection"),
                div().text_size(px(12.)).text_color(colors.muted).child(i18n::text("Scanning…")),
                Some(i18n::text("Checking local Claude Code CLI and Codex CLI binaries")),
                colors,
            ));
        }
        cli_rows.push(setting_row(
            &i18n::text("Refresh"),
            action_button(
                "rescan-cli-btn",
                &i18n::text(if self.ai_cli_scanning { "Scanning…" } else { "Re-scan CLIs" }),
                colors,
                cx.listener(|this, _, _, cx| this.start_cli_scan(cx)),
            ),
            None,
            colors,
        ));
        children.push(section_card(&i18n::text("CLI AI Providers"), cli_rows, colors));
        children.push(self.render_dictation_card(colors, cx));
        children.push(self.render_local_mcp_server_card(colors, cx));

        let tool_rows = [
            ("xcast:ai-chat", "AI Chat", "Open floating AI Chat window"),
            ("xcast:ai-library", "Saved AI Commands", "Manage custom and preset AI commands"),
            ("xcast:ai-agents", "AI Agents", "Configure named agent personas and tool scopes"),
            ("xcast:mcp-servers", "MCP Servers", "Manage Model Context Protocol servers and approvals"),
            ("xcast:ai-memory", "AI Memory & Personalization", "Inspect and manage saved memory facts"),
            ("xcast:ai-skills", "AI Skills", "Manage local Markdown @skills"),
            ("xcast:ai-automations", "AI Automations", "Configure scheduled local AI prompts"),
            ("xcast:ai-conversations", "Conversations", "View encrypted local AI chat history"),
        ]
        .into_iter()
        .enumerate()
        .map(|(idx, (id, title, desc))| {
            setting_row(
                &i18n::text(title),
                action_button(("ai-tool-open", idx), &i18n::text("Open…"), colors, cx.listener(move |this, _, _, cx| {
                    this.open_in_xcast(id, cx);
                })),
                Some(i18n::text(desc)),
                colors,
            )
        })
        .collect();
        children.push(section_card(&i18n::text("AI Tools"), tool_rows, colors));

        let mut col = div().flex().flex_col().gap_4();
        for c in children {
            col = col.child(c);
        }
        col
    }

    fn render_dictation_card(&self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let always_new = self.dictation_settings.always_start_new_chat;
        let vocab = &self.dictation_settings.vocabulary;
        let vocab_count = vocab.len();
        let mut vocab_chips = div().flex().flex_wrap().gap_1p5();
        for (idx, term) in vocab.iter().enumerate() {
            let term_remove = term.clone();
            vocab_chips = vocab_chips.child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded(px(5.))
                    .bg(colors.badge)
                    .border_1()
                    .border_color(colors.border)
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(11.))
                    .text_color(colors.secondary)
                    .child(term.clone())
                    .child(
                        div()
                            .id(("dictation-vocab-remove", idx))
                            .cursor_pointer()
                            .text_color(colors.muted)
                            .hover(|h| h.text_color(colors.danger))
                            .child("×")
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.remove_dictation_vocab(&term_remove, cx);
                                }),
                            ),
                    ),
            );
        }

        let vocab_control = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(6.))
                            .bg(colors.input)
                            .border_1()
                            .border_color(colors.border)
                            .child(self.dictation_vocab_input.clone()),
                    )
                    .child(action_button(
                        "dictation-vocab-add",
                        &i18n::text("Add Terms"),
                        colors,
                        cx.listener(|this, _, _, cx| this.add_dictation_vocab(cx)),
                    ))
                    .when(vocab_count > 0, |el| {
                        el.child(action_button(
                            "dictation-vocab-clear",
                            &i18n::text("Clear All"),
                            colors,
                            cx.listener(|this, _, _, cx| this.clear_dictation_vocab(cx)),
                        ))
                    }),
            )
            .when(vocab_count > 0, |el| el.child(vocab_chips));

        section_card(
            &i18n::text("Dictation"),
            vec![
                setting_row(
                    &i18n::text("Always Start New Chat"),
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(toggle_switch(
                            "dictation-always-new-chat",
                            always_new,
                            colors,
                            {
                                let next = !always_new;
                                cx.listener(move |this, _, _, cx| {
                                    this.set_dictation_always_new_chat(next, cx);
                                })
                            },
                        ))
                        .child(action_button(
                            "dictation-open-cmd",
                            &i18n::text("Open Dictation…"),
                            colors,
                            cx.listener(|this, _, _, cx| this.open_in_xcast("xcast:dictate", cx)),
                        )),
                    Some(i18n::text(
                        "When using Dictate to AI, start a fresh AI Chat conversation instead of appending to the active one",
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Custom Vocabulary"),
                    vocab_control,
                    Some(format!(
                        "{vocab_count}/{} {} (max {} {})",
                        core_dictation::MAX_DICTATION_VOCABULARY_TERMS,
                        i18n::text("terms"),
                        core_dictation::MAX_DICTATION_VOCABULARY_TERM_CHARS,
                        i18n::text("chars per term · passed to Apple Speech & AI cleanup")
                    )),
                    colors,
                ),
            ],
            colors,
        )
    }

    fn render_local_mcp_server_card(
        &self,
        colors: theme::Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let cfg = &self.local_mcp_config;
        let enabled = cfg.enabled;
        let allow_mutations = cfg.allow_mutations;
        let port = cfg.port;
        let endpoint = format!(
            "http://{}:{}{}",
            core_mcp_server::DEFAULT_MCP_SERVER_HOST,
            port,
            core_mcp_server::MCP_ENDPOINT_PATH
        );

        let port_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(colors.secondary)
                    .child(format!("{}:", core_mcp_server::DEFAULT_MCP_SERVER_HOST)),
            )
            .child(
                div()
                    .w(px(96.))
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(colors.input)
                    .border_1()
                    .border_color(colors.border)
                    .child(self.local_mcp_port_input.clone()),
            )
            .child(action_button(
                "local-mcp-port-save",
                &i18n::text("Save Port"),
                colors,
                cx.listener(|this, _, _, cx| this.save_local_mcp_port(cx)),
            ))
            .child(action_button(
                "local-mcp-port-reset",
                &format!("{} ({})", i18n::text("Default"), core_mcp_server::DEFAULT_MCP_SERVER_PORT),
                colors,
                cx.listener(|this, _, _, cx| {
                    let mut next = core_mcp_server::load_config()
                        .unwrap_or_else(|_| this.local_mcp_config.clone());
                    next.port = core_mcp_server::DEFAULT_MCP_SERVER_PORT;
                    if this.save_local_mcp_config(next, "Reset Local MCP Server port to 8268", cx) {
                        this.local_mcp_port_input.update(cx, |input, cx| {
                            input.set_text(
                                &core_mcp_server::DEFAULT_MCP_SERVER_PORT.to_string(),
                                cx,
                            );
                        });
                    }
                }),
            ));

        let mut tokens_col = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(colors.input)
                        .border_1()
                        .border_color(colors.border)
                        .child(self.local_mcp_token_label_input.clone()),
                )
                .child(primary_action_button(
                    "local-mcp-token-create",
                    &i18n::text("Create Token"),
                    colors,
                    cx.listener(|this, _, _, cx| this.create_local_mcp_token(cx)),
                )),
        );

        if let Some(issued) = &self.local_mcp_newly_issued {
            let token_copy = issued.plaintext_token.clone();
            tokens_col = tokens_col.child(
                div()
                    .p_2p5()
                    .rounded(px(7.))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.focus)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.text)
                            .child(format!(
                                "{} \"{}\" — {}",
                                i18n::text("New token for"),
                                issued.record.label,
                                i18n::text("shown once only; copy before dismissing")
                            )),
                    )
                    .child(
                        div()
                            .p_2()
                            .rounded(px(5.))
                            .bg(colors.input)
                            .border_1()
                            .border_color(colors.divider)
                            .text_size(px(11.))
                            .text_color(colors.text)
                            .child(issued.plaintext_token.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .child(primary_action_button(
                                "local-mcp-token-copy",
                                &i18n::text("Copy Token"),
                                colors,
                                cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        token_copy.clone(),
                                    ));
                                    this.set_ok("Bearer token copied to clipboard");
                                    cx.notify();
                                }),
                            ))
                            .child(action_button(
                                "local-mcp-token-dismiss",
                                &i18n::text("Dismiss"),
                                colors,
                                cx.listener(|this, _, _, cx| {
                                    this.local_mcp_newly_issued = None;
                                    this.set_ok("Token hidden (only SHA-256 hash is stored)");
                                    cx.notify();
                                }),
                            )),
                    ),
            );
        }

        if cfg.clients.is_empty() {
            tokens_col = tokens_col.child(
                div()
                    .text_size(px(11.))
                    .text_color(colors.muted)
                    .child(i18n::text("No client tokens created yet")),
            );
        } else {
            let mut client_list = div().flex().flex_col().gap_1p5();
            for (idx, client) in cfg.clients.iter().enumerate() {
                let cid_revoke = client.id.clone();
                let cid_remove = client.id.clone();
                let (badge_label, badge_color, badge_bg) = if client.revoked {
                    (i18n::text("Revoked"), colors.danger, colors.badge)
                } else {
                    (i18n::text("Active"), rgb(0x22c55e), gpui::rgba(0x22c55e28))
                };
                client_list = client_list.child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.divider)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(colors.text)
                                                .child(client.label.clone()),
                                        )
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(px(4.))
                                                .bg(badge_bg)
                                                .text_size(px(10.))
                                                .text_color(badge_color)
                                                .child(badge_label),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(colors.muted)
                                        .child(format!("{}…", client.token_prefix)),
                                ),
                        )
                        .child(if client.revoked {
                            action_button(
                                ("local-mcp-client-remove", idx),
                                &i18n::text("Remove"),
                                colors,
                                cx.listener(move |this, _, _, cx| {
                                    this.remove_local_mcp_token(&cid_remove, cx);
                                }),
                            )
                        } else {
                            action_button(
                                ("local-mcp-client-revoke", idx),
                                &i18n::text("Revoke"),
                                colors,
                                cx.listener(move |this, _, _, cx| {
                                    this.revoke_local_mcp_token(&cid_revoke, cx);
                                }),
                            )
                        }),
                );
            }
            tokens_col = tokens_col.child(client_list);
        }

        let mut copy_btns = div().flex().flex_wrap().gap_1p5();
        let mut preview_tabs = div().flex().flex_wrap().gap_1();
        for (idx, target) in McpClientTarget::ALL.into_iter().enumerate() {
            let label = local_mcp_target_label(target);
            let selected = self.local_mcp_snippet_target == target;
            copy_btns = copy_btns.child(action_button(
                ("local-mcp-copy-snippet", idx),
                &format!("{} {label}", i18n::text("Copy")),
                colors,
                cx.listener(move |this, _, _, cx| {
                    this.local_mcp_snippet_target = target;
                    this.copy_local_mcp_snippet(target, false, cx);
                }),
            ));
            preview_tabs = preview_tabs.child(
                div()
                    .id(("local-mcp-preview-tab", idx))
                    .px_2()
                    .h(px(22.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .bg(if selected { colors.selected } else { colors.surface })
                    .border_1()
                    .border_color(if selected { colors.focus } else { colors.border })
                    .flex()
                    .items_center()
                    .text_size(px(10.))
                    .font_weight(if selected {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if selected { colors.text } else { colors.muted })
                    .child(label)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.local_mcp_snippet_target = target;
                            cx.notify();
                        }),
                    ),
            );
        }

        let snippet_token = local_mcp_snippet_token(self.local_mcp_newly_issued.as_ref());
        let selected_snippet = core_mcp_server::generate_client_config(
            self.local_mcp_snippet_target,
            port.max(1),
            snippet_token,
        )
        .ok();
        let mut snippets_col = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(copy_btns)
            .child(preview_tabs);
        if let Some(snippet) = selected_snippet {
            let has_cli = snippet.cli_command.is_some();
            let cli_target = snippet.target;
            let mut snippet_box = div()
                .p_2()
                .rounded(px(6.))
                .bg(colors.surface)
                .border_1()
                .border_color(colors.divider)
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(colors.muted)
                                .child(format!(
                                    "{} · {}",
                                    snippet.display_name, snippet.config_path_hint
                                )),
                        )
                        .when(has_cli, |hdr| {
                            hdr.child(action_button(
                                "local-mcp-copy-cli",
                                &i18n::text("Copy CLI Command"),
                                colors,
                                cx.listener(move |this, _, _, cx| {
                                    this.copy_local_mcp_snippet(cli_target, true, cx);
                                }),
                            ))
                        }),
                );
            for line in snippet.snippet.lines() {
                snippet_box = snippet_box.child(
                    div()
                        .text_size(px(10.))
                        .text_color(colors.secondary)
                        .child(line.to_owned()),
                );
            }
            snippets_col = snippets_col.child(snippet_box);
        }

        section_card(
            &i18n::text("Local MCP Server"),
            vec![
                setting_row(
                    &i18n::text("Enable Local MCP Server"),
                    toggle_switch("local-mcp-enabled", enabled, colors, {
                        let next_enabled = !enabled;
                        cx.listener(move |this, _, _, cx| {
                            let mut next = core_mcp_server::load_config()
                                .unwrap_or_else(|_| this.local_mcp_config.clone());
                            next.enabled = next_enabled;
                            this.save_local_mcp_config(
                                next,
                                if next_enabled {
                                    "Local MCP Server enabled on 127.0.0.1"
                                } else {
                                    "Local MCP Server disabled"
                                },
                                cx,
                            );
                        })
                    }),
                    Some(format!(
                        "{} {endpoint} ({})",
                        i18n::text("Off by default · loopback Streamable HTTP at"),
                        i18n::text("read-only tools by default; never exposes Keychain, OAuth, clipboard, or shell")
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Loopback Port"),
                    port_row,
                    Some(i18n::text(
                        "Strictly bound to 127.0.0.1 with Host checks and zero CORS (Origin rejected)",
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Allow Mutating Tools"),
                    toggle_switch("local-mcp-mutations", allow_mutations, colors, {
                        let next_mutations = !allow_mutations;
                        cx.listener(move |this, _, _, cx| {
                            let mut next = core_mcp_server::load_config()
                                .unwrap_or_else(|_| this.local_mcp_config.clone());
                            next.allow_mutations = next_mutations;
                            this.save_local_mcp_config(
                                next,
                                if next_mutations {
                                    "Local MCP mutating tools enabled (host confirmation required)"
                                } else {
                                    "Local MCP Server restricted to read-only tools"
                                },
                                cx,
                            );
                        })
                    }),
                    Some(i18n::text(
                        "Off by default — host confirmation required for every notes_create, quicklinks_create, or snippets_create call",
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Client Tokens"),
                    tokens_col,
                    Some(i18n::text(
                        "Per-client 256-bit bearer tokens stored only as SHA-256 hashes and individually revocable",
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Client Config Snippets"),
                    snippets_col,
                    Some(i18n::text(
                        "One-click setup snippets for Claude Code, Codex, Cursor, and Gemini CLI",
                    )),
                    colors,
                ),
            ],
            colors,
        )
    }

    fn render_cloud_tab(&mut self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let server_card = section_card(
            &i18n::text("Self-Hosted Cloud Server"),
            vec![
                setting_row(
                    &i18n::text("Cloud URL"),
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(colors.input)
                        .border_1()
                        .border_color(colors.border)
                        .child(self.cloud_url_input.clone()),
                    None,
                    colors,
                ),
                setting_row(
                    &i18n::text("Catalog Public Key"),
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(colors.input)
                        .border_1()
                        .border_color(colors.border)
                        .child(self.cloud_key_input.clone()),
                    Some(i18n::text("Optional; leave empty to use local-only mode without an account")),
                    colors,
                ),
                setting_row(
                    &i18n::text("Actions"),
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(action_button("save-cloud-btn", &i18n::text("Save Connection"), colors, cx.listener(|this, _, _, cx| {
                            this.save_cloud_connection(cx);
                        })))
                        .child(action_button("open-private-sync", &i18n::text("Private Sync & E2EE…"), colors, cx.listener(|this, _, _, cx| {
                            this.open_in_xcast("xcast:private-sync", cx);
                        }))),
                    None,
                    colors,
                ),
            ],
            colors,
        );

        let mut cat_rows = Vec::new();
        for (idx, cat) in SyncCategory::ALL.into_iter().enumerate() {
            let enabled = self.sync_categories.is_enabled(cat);
            let next = !enabled;
            cat_rows.push(setting_row(
                &i18n::text(cat.label()),
                toggle_switch(("sync-cat", idx), enabled, colors, cx.listener(move |this, _, _, cx| {
                    this.sync_categories.set_enabled(cat, next);
                    match this.sync_categories.save() {
                        Ok(()) => this.set_ok("Sync categories updated"),
                        Err(error) => this.set_err(error),
                    }
                    cx.notify();
                })),
                None,
                colors,
            ));
        }

        let backup_card = section_card(
            &i18n::text("Local Backups & Portable Config"),
            vec![setting_row(
                &i18n::text("Import & Export"),
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(action_button("sync-exp-bk", &i18n::text("Export Local Backup…"), colors, cx.listener(|this, _, _, cx| this.open_in_xcast("xcast:backup-export", cx))))
                    .child(action_button("sync-imp-bk", &i18n::text("Import Local Backup…"), colors, cx.listener(|this, _, _, cx| this.open_in_xcast("xcast:backup-import", cx))))
                    .child(action_button("sync-exp-rc", &i18n::text("Export .rayconfig…"), colors, cx.listener(|this, _, _, cx| this.export_rayconfig_inline(cx))))
                    .child(action_button("sync-imp-rc", &i18n::text("Import .rayconfig…"), colors, cx.listener(|this, _, _, cx| this.import_rayconfig_inline(cx)))),
                None,
                colors,
            )],
            colors,
        );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(server_card)
            .child(section_card(&i18n::text("Synced Categories"), cat_rows, colors))
            .child(backup_card)
    }

    fn render_account_tab(&mut self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let signed_in = self.cloud_signed_in;
        let status_text = if self.cloud_url.is_empty() {
            i18n::text("Local-only mode · no Cloud Server configured")
        } else if signed_in {
            format!("{} ({})", i18n::text("Signed in"), self.cloud_url)
        } else {
            format!("{} ({})", i18n::text("Signed out"), self.cloud_url)
        };

        let mut btns = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(action_button("acct-manage-btn", &i18n::text("Sign In / Manage Account…"), colors, cx.listener(|this, _, _, cx| {
                this.open_in_xcast("xcast:saas-account", cx);
            })));
        if signed_in {
            btns = btns.child(action_button("acct-logout-btn", &i18n::text("Sign Out"), colors, cx.listener(|this, _, _, cx| {
                this.sign_out_cloud(cx);
            })));
        }

        let acct_card = section_card(
            &i18n::text("Account"),
            vec![
                setting_row(
                    &i18n::text("Session Status"),
                    div().text_size(px(12.)).text_color(colors.text).child(status_text),
                    Some(i18n::text("All local XCast features work offline without an account")),
                    colors,
                ),
                setting_row(&i18n::text("Account Actions"), btns, None, colors),
            ],
            colors,
        );

        let security_card = section_card(
            &i18n::text("Authorizations & Policy"),
            vec![
                setting_row(
                    &i18n::text("Extension Authorizations"),
                    action_button("acct-oauth", &i18n::text("Manage Connections…"), colors, cx.listener(|this, _, _, cx| {
                        this.open_in_xcast("xcast:oauth-accounts", cx);
                    })),
                    Some(i18n::text("Inspect or revoke OAuth connections for extensions")),
                    colors,
                ),
                setting_row(
                    &i18n::text("Enterprise Policy"),
                    action_button("acct-policy", &i18n::text("Inspect Policy…"), colors, cx.listener(|this, _, _, cx| {
                        this.open_in_xcast("xcast:enterprise-policy", cx);
                    })),
                    Some(i18n::text("Inspect local MDM or organization compliance policy boundaries")),
                    colors,
                ),
            ],
            colors,
        );

        div().flex().flex_col().gap_4().child(acct_card).child(security_card)
    }

    fn render_advanced_tab(&mut self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let mut perm_rows = vec![setting_row(
            &i18n::text("Permission Status"),
            action_button(
                "adv-perm-refresh",
                &i18n::text(if self.macos_permissions_loading {
                    "Checking…"
                } else {
                    "Refresh Status"
                }),
                colors,
                cx.listener(|this, _, _, cx| this.refresh_macos_permissions(cx)),
            ),
            Some(i18n::text(
                "Grant macOS Privacy & Security permissions for native XCast features",
            )),
            colors,
        )];
        for (idx, &perm) in system_settings::PrivacyPermission::ALL.iter().enumerate() {
            let raw_status = self
                .macos_permissions
                .as_ref()
                .map(|s| s.status_for(perm));
            let (badge_text, badge_color, badge_bg) = match raw_status {
                None => (i18n::text("Checking…"), colors.muted, colors.badge),
                Some("granted") => (i18n::text("Granted"), rgb(0x22c55e), gpui::rgba(0x22c55e28)),
                Some("denied") => (i18n::text("Not Granted"), rgb(0xf59e0b), gpui::rgba(0xf59e0b28)),
                Some(_) => (i18n::text("Not Requested"), colors.muted, colors.badge),
            };
            perm_rows.push(setting_row(
                &i18n::text(perm.label()),
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .px_2()
                            .h(px(22.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .text_color(badge_color)
                            .bg(badge_bg)
                            .child(badge_text),
                    )
                    .child(action_button(
                        ("adv-perm-open", idx),
                        &i18n::text("Open Settings"),
                        colors,
                        cx.listener(move |this, _, _, cx| {
                            let perm_label = i18n::text(perm.label());
                            this.spawn_settings_task(
                                cx,
                                move || system_settings::open_privacy_settings(perm),
                                move |win, res, _| match res {
                                    Ok(()) => {
                                        win.status = Some((
                                            format!(
                                                "{} ({perm_label})",
                                                i18n::text("Opened macOS System Settings — enable XCast, then retry")
                                            ),
                                            false,
                                        ));
                                    }
                                    Err(err) => win.set_err(err),
                                },
                            );
                        }),
                    )),
                Some(i18n::text(perm.description())),
                colors,
            ));
        }
        let permissions_card = section_card(&i18n::text("macOS Permissions"), perm_rows, colors);

        let auto_quit_count = self.auto_quit_rules_count;
        let retention_seg = segmented_control(
            "clipboard-retention",
            vec![
                ("1d", "1d / 100".into(), self.clipboard_max_age_days == 1 && self.clipboard_max_count == 100),
                ("7d", "7d / 250".into(), self.clipboard_max_age_days == 7 && self.clipboard_max_count == 250),
                ("30d", "30d / 500".into(), self.clipboard_max_age_days == 30 && self.clipboard_max_count == 500),
                ("90d", "90d / 1000".into(), self.clipboard_max_age_days == 90 && self.clipboard_max_count == 1000),
            ],
            colors,
            cx,
            |this, id, cx| {
                let (days, count) = match id {
                    "1d" => (1, 100),
                    "7d" => (7, 250),
                    "90d" => (90, 1000),
                    _ => (30, 500),
                };
                if this.update_launcher(cx, move |launcher, _| launcher.set_clipboard_retention(days, count)) {
                    this.clipboard_max_age_days = days;
                    this.clipboard_max_count = count;
                    this.set_ok("Clipboard retention updated");
                }
                cx.notify();
            },
        );

        let features_card = section_card(
            &i18n::text("Clipboard & Local Features"),
            vec![
                setting_row(
                    &i18n::text("Clipboard History Capture"),
                    toggle_switch("adv-clipboard", self.clipboard_enabled, colors, {
                        let next = !self.clipboard_enabled;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, _| launcher.set_clipboard_capture_enabled(next)) {
                                this.set_ok(if next { "Clipboard capture enabled" } else { "Clipboard capture paused" });
                            }
                            cx.notify();
                        })
                    }),
                    Some(i18n::text("Starts disabled until opted in")),
                    colors,
                ),
                setting_row(
                    &i18n::text("Clipboard Retention"),
                    retention_seg,
                    Some(i18n::text("Pinned clipboard items remain exempt from automatic expiration")),
                    colors,
                ),
                setting_row(
                    &i18n::text("Text Expansion"),
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(toggle_switch("adv-expansion", self.text_expansion_enabled, colors, {
                            let next = !self.text_expansion_enabled;
                            cx.listener(move |this, _, _, cx| {
                                if this.update_launcher(cx, |launcher, _| launcher.set_text_expansion_enabled(next)) {
                                    this.text_expansion_enabled = next;
                                    this.set_ok(if next { "Text Expansion enabled" } else { "Text Expansion disabled" });
                                }
                                cx.notify();
                            })
                        }))
                        .child(action_button("adv-open-expansion", &i18n::text("Exclusions & Permissions…"), colors, cx.listener(|this, _, _, cx| {
                            this.open_in_xcast("xcast:text-expansion", cx);
                        }))),
                    Some(i18n::text("Requires macOS Accessibility / Input Monitoring permission")),
                    colors,
                ),
            ],
            colors,
        );

        let online_calc_card = self.render_online_calculator_card(colors, cx);
        let browser_bridge_card = self.render_browser_bridge_card(colors, cx);

        let gaps = self.window_gaps;
        let outer_gap_seg = segmented_control(
            "outer-gap",
            vec![
                ("0", "0 px".into(), gaps.outer == 0),
                ("4", "4 px".into(), gaps.outer == 4),
                ("8", "8 px".into(), gaps.outer == 8),
                ("12", "12 px".into(), gaps.outer == 12),
                ("16", "16 px".into(), gaps.outer == 16),
                ("24", "24 px".into(), gaps.outer == 24),
            ],
            colors,
            cx,
            |this, id, cx| {
                let outer = id.parse::<u32>().unwrap_or(0);
                let next = WindowGaps {
                    outer,
                    inner: this.window_gaps.inner,
                };
                if this.update_launcher(cx, move |launcher, _| launcher.set_window_gaps(next)) {
                    this.window_gaps = next;
                    this.set_ok("Window gaps saved");
                }
                cx.notify();
            },
        );
        let inner_gap_seg = segmented_control(
            "inner-gap",
            vec![
                ("0", "0 px".into(), gaps.inner == 0),
                ("4", "4 px".into(), gaps.inner == 4),
                ("8", "8 px".into(), gaps.inner == 8),
                ("12", "12 px".into(), gaps.inner == 12),
                ("16", "16 px".into(), gaps.inner == 16),
                ("24", "24 px".into(), gaps.inner == 24),
            ],
            colors,
            cx,
            |this, id, cx| {
                let inner = id.parse::<u32>().unwrap_or(0);
                let next = WindowGaps {
                    outer: this.window_gaps.outer,
                    inner,
                };
                if this.update_launcher(cx, move |launcher, _| launcher.set_window_gaps(next)) {
                    this.window_gaps = next;
                    this.set_ok("Window gaps saved");
                }
                cx.notify();
            },
        );
        let window_card = section_card(
            &i18n::text("Window Management"),
            vec![
                setting_row(&i18n::text("Outer Gap"), outer_gap_seg, None, colors),
                setting_row(&i18n::text("Inner Gap"), inner_gap_seg, None, colors),
                setting_row(
                    &i18n::text("Window Layouts"),
                    action_button("adv-win-layouts", &i18n::text("Configure…"), colors, cx.listener(|this, _, _, cx| {
                        this.open_in_xcast("xcast:window-layouts", cx);
                    })),
                    Some(i18n::text("Capture and apply multi-app window arrangements")),
                    colors,
                ),
            ],
            colors,
        );

        let roots_count = self.file_search_roots.len();
        let mut root_chips = div().flex().flex_wrap().gap_1p5();
        for (idx, path) in self.file_search_roots.iter().enumerate() {
            let label = path.display().to_string();
            let can_remove = roots_count > 1;
            let remove_path = path.clone();
            root_chips = root_chips.child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded(px(5.))
                    .bg(colors.badge)
                    .border_1()
                    .border_color(colors.border)
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(11.))
                    .text_color(colors.secondary)
                    .child(label)
                    .when(can_remove, |el| {
                        el.child(
                            div()
                                .id(("remove-search-root", idx))
                                .cursor_pointer()
                                .text_color(colors.muted)
                                .hover(|h| h.text_color(colors.danger))
                                .child("×")
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        let next: Vec<_> = this
                                            .file_search_roots
                                            .iter()
                                            .filter(|p| *p != &remove_path)
                                            .cloned()
                                            .collect();
                                        match file_search::save_roots(next) {
                                            Ok(()) => {
                                                this.refresh_disk_state();
                                                this.set_ok("Search directories updated");
                                            }
                                            Err(error) => this.set_err(error),
                                        }
                                        cx.notify();
                                    }),
                                ),
                        )
                    }),
            );
        }
        let scope_seg = segmented_control(
            "file-search-scope",
            vec![
                (
                    "roots",
                    i18n::text("Configured Folders"),
                    self.file_search_scope == file_search::SearchScope::ConfiguredRoots,
                ),
                (
                    "entire",
                    i18n::text("Entire Mac"),
                    self.file_search_scope == file_search::SearchScope::EntireMac,
                ),
            ],
            colors,
            cx,
            |this, id, cx| {
                let next = if id == "entire" {
                    file_search::SearchScope::EntireMac
                } else {
                    file_search::SearchScope::ConfiguredRoots
                };
                if this.update_launcher(cx, move |launcher, _| launcher.set_file_search_scope(next)) {
                    this.file_search_scope = next;
                    this.set_ok(if next == file_search::SearchScope::EntireMac {
                        "File Search scope set to Entire Mac"
                    } else {
                        "File Search scope set to Configured Folders"
                    });
                }
                cx.notify();
            },
        );
        let file_card = section_card(
            &i18n::text("File Search"),
            vec![
                setting_row(
                    &i18n::text("Search Scope"),
                    scope_seg,
                    Some(i18n::text("Switch between configured folders or Spotlight across your entire Mac (⌘⇧S in File Search)")),
                    colors,
                ),
                setting_row(
                &i18n::text("Indexed Directories"),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(root_chips)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(action_button("adv-add-root", &i18n::text("Add Folder…"), colors, cx.listener(|this, _, _, cx| {
                                this.add_file_search_roots(cx);
                            })))
                            .child(action_button("adv-reset-roots", &i18n::text("Reset to Home"), colors, cx.listener(|this, _, _, cx| {
                                let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
                                    this.set_err("Home directory unavailable");
                                    cx.notify();
                                    return;
                                };
                                match file_search::save_roots(vec![home]) {
                                    Ok(()) => {
                                        this.refresh_disk_state();
                                        this.set_ok("Reset search directories to Home");
                                    }
                                    Err(error) => this.set_err(error),
                                }
                                cx.notify();
                            })))
                            .child(action_button("adv-files-view", &i18n::text("Diagnostics…"), colors, cx.listener(|this, _, _, cx| {
                                this.open_in_xcast("files", cx);
                            }))),
                    ),
                Some(format!("{roots_count} {} (1–16)", i18n::text("indexed directories"))),
                colors,
            )],
            colors,
        );

        let mut modules = [
            ("xcast:clipboard-history", "Clipboard Exclusions & History", i18n::text("Manage excluded apps and browse clipboard items")),
            ("xcast:hyper-key", "Hyper Key", i18n::text("Remap Caps Lock via hidutil with explicit opt-in")),
            ("xcast:auto-quit", "Auto Quit Applications", format!("{auto_quit_count} {}", i18n::text("configured rules"))),
            ("xcast:docker-extensions", "Docker Extensions", i18n::text("Connections, containers, and runtime permissions")),
            ("xcast:backup-schedule", "Scheduled Backups", i18n::text("Automatic daily or weekly local v1 backups")),
        ]
        .into_iter()
        .enumerate()
        .map(|(idx, (id, title, desc))| {
            setting_row(
                &i18n::text(title),
                action_button(("adv-open", idx), &i18n::text("Configure…"), colors, cx.listener(move |this, _, _, cx| {
                    this.open_in_xcast(id, cx);
                })),
                Some(desc),
                colors,
            )
        })
        .collect::<Vec<_>>();
        modules.push(setting_row(
            &i18n::text("Import / Export .rayconfig"),
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(action_button("adv-exp-rc", &i18n::text("Export .rayconfig…"), colors, cx.listener(|this, _, _, cx| {
                    this.export_rayconfig_inline(cx);
                })))
                .child(action_button("adv-imp-rc", &i18n::text("Import .rayconfig…"), colors, cx.listener(|this, _, _, cx| {
                    this.import_rayconfig_inline(cx);
                }))),
            Some(i18n::text("Portable JSON bundle for snippets, quicklinks, notes, and aliases")),
            colors,
        ));

        let data_card = section_card(
            &i18n::text("Storage & Diagnostics"),
            vec![setting_row(
                &i18n::text("Data Folder"),
                action_button("adv-data-dir", &i18n::text("Reveal Data Folder in Finder"), colors, cx.listener(|this, _, _, cx| {
                    this.reveal_data_folder();
                    cx.notify();
                })),
                xcast_core::default_db_path()
                    .parent()
                    .map(|p| p.display().to_string()),
                colors,
            )],
            colors,
        );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(permissions_card)
            .child(features_card)
            .child(online_calc_card)
            .child(browser_bridge_card)
            .child(window_card)
            .child(file_card)
            .child(section_card(&i18n::text("Additional Modules & Config"), modules, colors))
            .child(data_card)
    }

    fn render_online_calculator_card(
        &self,
        colors: theme::Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let stocks_enabled = self.online_calc_settings.enable_stock_quotes;
        let has_saved_key = self
            .online_calc_settings
            .stock_api_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty());
        let key_desc = if has_saved_key {
            if self.stock_clear_saved_key {
                Some(i18n::text("Saved Stock API key will be cleared on Save"))
            } else {
                Some(i18n::text(
                    "Stock API key configured (hidden) — leave empty to keep saved key",
                ))
            }
        } else {
            Some(i18n::text(
                "Optional — masked input; sent only via HTTPS auth header (never logged or placed in URLs)",
            ))
        };

        let key_control = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(colors.input)
                    .border_1()
                    .border_color(colors.border)
                    .child(self.stock_api_key_input.clone()),
            )
            .when(has_saved_key, |el| {
                let clear_label = if self.stock_clear_saved_key {
                    i18n::text("Keep Saved Key")
                } else {
                    i18n::text("Clear Saved Key")
                };
                el.child(action_button(
                    "adv-stock-clear-key",
                    &clear_label,
                    colors,
                    cx.listener(|this, _, _, cx| {
                        this.stock_clear_saved_key = !this.stock_clear_saved_key;
                        cx.notify();
                    }),
                ))
            });

        section_card(
            &i18n::text("Online Calculator & BYO Stock Quotes"),
            vec![
                setting_row(
                    &i18n::text("Online Calculator Queries"),
                    toggle_switch("adv-calc-online", self.online_calc_enabled, colors, {
                        let next = !self.online_calc_enabled;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, _| {
                                launcher.set_online_calc_enabled(next)
                            }) {
                                this.set_ok(if next {
                                    "Online Calculator enabled"
                                } else {
                                    "Online Calculator disabled"
                                });
                            }
                            cx.notify();
                        })
                    }),
                    Some(i18n::text(
                        "Opt-in weather, forecast, distance, flight, and stock lookups",
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Enable Stock Quotes"),
                    toggle_switch("adv-stock-enabled", stocks_enabled, colors, {
                        let next_enabled = !stocks_enabled;
                        cx.listener(move |this, _, _, cx| {
                            if next_enabled {
                                this.save_online_calc_stock_settings(true, cx);
                            } else {
                                this.disable_online_calc_stock_quotes(cx);
                            }
                        })
                    }),
                    Some(i18n::text(
                        "Off by default — requires Online Calculator Queries enabled and a user-supplied HTTPS stock endpoint ($AAPL, stock NVDA)",
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Stock API URL"),
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(colors.input)
                        .border_1()
                        .border_color(colors.border)
                        .child(self.stock_api_url_input.clone()),
                    Some(i18n::text("Must use https:// (SSRF-pinned, no redirects, no cloud proxy)")),
                    colors,
                ),
                setting_row(&i18n::text("Stock API Key"), key_control, key_desc, colors),
                setting_row(
                    &i18n::text("Save Stock Settings"),
                    primary_action_button(
                        "adv-stock-save",
                        &i18n::text("Save Stock Quote Settings"),
                        colors,
                        cx.listener(move |this, _, _, cx| {
                            let enabled = this.online_calc_settings.enable_stock_quotes;
                            this.save_online_calc_stock_settings(enabled, cx);
                        }),
                    ),
                    None,
                    colors,
                ),
            ],
            colors,
        )
    }

    fn render_browser_bridge_card(
        &self,
        colors: theme::Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let active_pairing = self.browser_pairing.as_ref().and_then(|challenge| {
            format_pairing_countdown(challenge.expires_at_unix, unix_now())
                .map(|countdown| (challenge.code.clone(), countdown))
        });

        let pairing_control = if let Some((code, countdown)) = active_pairing {
            let code_for_copy = code.clone();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .p_2p5()
                        .rounded(px(7.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.focus)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(colors.text)
                                        .child(code),
                                )
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(px(5.))
                                        .bg(gpui::rgba(0xf59e0b28))
                                        .text_size(px(11.))
                                        .text_color(rgb(0xf59e0b))
                                        .child(format!(
                                            "{} {countdown}",
                                            i18n::text("Expires in")
                                        )),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1p5()
                        .child(action_button(
                            "browser-pair-copy",
                            &i18n::text("Copy Code"),
                            colors,
                            cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    code_for_copy.clone(),
                                ));
                                this.set_ok("6-digit pairing code copied");
                                cx.notify();
                            }),
                        ))
                        .child(action_button(
                            "browser-pair-begin",
                            &i18n::text("Regenerate"),
                            colors,
                            cx.listener(|this, _, _, cx| this.start_browser_pairing(cx)),
                        ))
                        .child(action_button(
                            "browser-pair-cancel",
                            &i18n::text("Cancel"),
                            colors,
                            cx.listener(|this, _, _, cx| this.cancel_browser_pairing(cx)),
                        )),
                )
        } else {
            div().child(primary_action_button(
                "browser-pair-begin",
                &i18n::text("Generate Pairing Code"),
                colors,
                cx.listener(|this, _, _, cx| this.start_browser_pairing(cx)),
            ))
        };

        let paired_clients_control = if self.browser_paired_clients.is_empty() {
            div()
                .text_size(px(12.))
                .text_color(colors.muted)
                .child(i18n::text("No paired browser clients yet"))
        } else {
            let mut list = div().flex().flex_col().gap_1p5();
            for (idx, client) in self.browser_paired_clients.iter().enumerate() {
                let cid = client.client_id.clone();
                let cid_rename = client.client_id.clone();
                let cid_save = client.client_id.clone();
                let current_nick = client.nickname.clone();
                let display_name = client
                    .nickname
                    .as_deref()
                    .unwrap_or(&client.label)
                    .to_owned();
                let short_id: String = client.client_id.chars().take(8).collect();
                let meta_line = if client.nickname.is_some() {
                    format!("{} · ID: {short_id}…", client.label)
                } else {
                    format!("ID: {short_id}…")
                };
                let is_renaming =
                    self.browser_rename_client_id.as_deref() == Some(client.client_id.as_str());
                let (state_text, state_color, state_bg) = if client.connected {
                    (i18n::text("Connected"), rgb(0x22c55e), gpui::rgba(0x22c55e28))
                } else {
                    (i18n::text("Paired"), colors.muted, colors.badge)
                };
                let mut title_row = div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(colors.text)
                            .child(display_name),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.))
                            .bg(state_bg)
                            .text_size(px(10.))
                            .text_color(state_color)
                            .child(state_text),
                    );
                if let Some(profile) = client.last_profile.as_deref() {
                    title_row = title_row.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.))
                            .bg(colors.badge)
                            .text_size(px(10.))
                            .text_color(colors.muted)
                            .child(profile.to_owned()),
                    );
                }
                let mut card = div()
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(6.))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.divider)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(title_row)
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(colors.muted)
                                            .child(meta_line),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(action_button(
                                        ("browser-client-rename", idx),
                                        &i18n::text("Rename"),
                                        colors,
                                        cx.listener(move |this, _, _, cx| {
                                            this.begin_rename_browser_client(
                                                &cid_rename,
                                                current_nick.as_deref(),
                                                cx,
                                            );
                                        }),
                                    ))
                                    .child(action_button(
                                        ("browser-client-revoke", idx),
                                        &i18n::text("Revoke"),
                                        colors,
                                        cx.listener(move |this, _, _, cx| {
                                            this.revoke_browser_client(&cid, cx);
                                        }),
                                    )),
                            ),
                    );
                if is_renaming {
                    card = card.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(div().flex_1().child(self.browser_rename_input.clone()))
                            .child(primary_action_button(
                                ("browser-client-rename-save", idx),
                                &i18n::text("Save"),
                                colors,
                                cx.listener(move |this, _, _, cx| {
                                    this.save_rename_browser_client(&cid_save, cx);
                                }),
                            ))
                            .child(action_button(
                                ("browser-client-rename-cancel", idx),
                                &i18n::text("Cancel"),
                                colors,
                                cx.listener(|this, _, _, cx| {
                                    this.cancel_rename_browser_client(cx);
                                }),
                            )),
                    );
                }
                list = list.child(card);
            }
            list
        };

        let mut personal_chips = div().flex().flex_wrap().gap_1p5();
        for (idx, domain) in self.browser_personal_blocked.iter().enumerate() {
            let remove_domain = domain.clone();
            personal_chips = personal_chips.child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded(px(5.))
                    .bg(colors.badge)
                    .border_1()
                    .border_color(colors.border)
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(11.))
                    .text_color(colors.secondary)
                    .child(domain.clone())
                    .child(
                        div()
                            .id(("browser-blocked-remove", idx))
                            .cursor_pointer()
                            .text_color(colors.muted)
                            .hover(|h| h.text_color(colors.danger))
                            .child("×")
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.remove_blocked_website(&remove_domain, cx);
                                }),
                            ),
                    ),
            );
        }

        let mut blocked_col = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(6.))
                            .bg(colors.input)
                            .border_1()
                            .border_color(colors.border)
                            .child(self.browser_blocked_input.clone()),
                    )
                    .child(action_button(
                        "browser-blocked-add",
                        &i18n::text("Add Domain"),
                        colors,
                        cx.listener(|this, _, _, cx| this.add_blocked_website(cx)),
                    )),
            )
            .when(!self.browser_personal_blocked.is_empty(), |el| {
                el.child(personal_chips)
            });

        if !self.browser_enterprise_blocked.is_empty() {
            let mut locked_chips = div().flex().flex_wrap().gap_1p5();
            for domain in &self.browser_enterprise_blocked {
                locked_chips = locked_chips.child(
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded(px(5.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.divider)
                        .text_size(px(11.))
                        .text_color(colors.muted)
                        .child(format!("🔒 {domain}")),
                );
            }
            blocked_col = blocked_col.child(
                div()
                    .pt_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.muted)
                            .child(if self.browser_enterprise_policy_stale {
                                i18n::text("Enterprise Policy Blocked Websites (Locked · Policy Stale)")
                            } else {
                                i18n::text("Enterprise Policy Blocked Websites (Locked · Read-Only)")
                            }),
                    )
                    .child(locked_chips),
            );
        }

        let consents_control = if self.browser_extension_consents.is_empty() {
            div()
                .text_size(px(12.))
                .text_color(colors.muted)
                .child(i18n::text("No per-extension browser consent decisions saved"))
        } else {
            let mut list = div().flex().flex_col().gap_1p5();
            for (idx, item) in self.browser_extension_consents.iter().enumerate() {
                let dir = item.directory.clone();
                let dir_label = item
                    .directory
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| item.directory.display().to_string());
                let (badge_label, badge_color, badge_bg) = if item.allowed {
                    (i18n::text("Allowed"), rgb(0x22c55e), gpui::rgba(0x22c55e28))
                } else {
                    (i18n::text("Denied"), rgb(0xf59e0b), gpui::rgba(0xf59e0b28))
                };
                list = list.child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.divider)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(colors.text)
                                                .child(item.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(px(4.))
                                                .bg(badge_bg)
                                                .text_size(px(10.))
                                                .text_color(badge_color)
                                                .child(badge_label),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(colors.muted)
                                        .child(dir_label),
                                ),
                        )
                        .child(action_button(
                            ("browser-consent-revoke", idx),
                            &i18n::text("Revoke"),
                            colors,
                            cx.listener(move |this, _, _, cx| {
                                this.revoke_extension_browser_consent(&dir, cx);
                            }),
                        )),
                );
            }
            list
        };

        section_card(
            &i18n::text("Browser Bridge"),
            vec![
                setting_row(
                    &i18n::text("Browser Pairing"),
                    pairing_control,
                    Some(i18n::text(
                        "Generate a one-time 6-digit pairing code (2 min expiry, 5-attempt lockout) to connect the XCast browser extension",
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Paired Browser Clients"),
                    paired_clients_control,
                    Some(i18n::text("Revoking immediately disconnects the browser client token")),
                    colors,
                ),
                setting_row(
                    &i18n::text("Blocked Websites"),
                    blocked_col,
                    Some(i18n::text(
                        "Tabs matching these domains are never exposed to AI Chat @tab or Raycast extensions",
                    )),
                    colors,
                ),
                setting_row(
                    &i18n::text("Extension Browser Consent"),
                    consents_control,
                    Some(i18n::text(
                        "Revoke remembered per-extension browser tab/content access permissions",
                    )),
                    colors,
                ),
            ],
            colors,
        )
    }

    fn render_about_tab(&self, colors: theme::Palette, cx: &mut Context<Self>) -> gpui::Div {
        let version = env!("CARGO_PKG_VERSION");
        div()
            .w_full()
            .py_8()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .child(
                div()
                    .size(px(64.))
                    .rounded(px(16.))
                    .bg(rgb(0x0c1b24))
                    .border_1()
                    .border_color(colors.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(30.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(0x6bf2d4))
                    .child("X"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(colors.text)
                            .child("XCast"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(colors.muted)
                            .child(format!("{} {version}", i18n::text("Version"))),
                    )
                    .child(
                        div()
                            .mt_1()
                            .text_size(px(12.))
                            .text_color(colors.secondary)
                            .child(i18n::text("Local-first macOS launcher built with Rust & GPUI")),
                    ),
            )
            .child(
                div()
                    .mt_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(action_button("about-updates", &i18n::text("Check for Updates…"), colors, cx.listener(|this, _, _, cx| {
                        if let Err(error) = updater::settings() {
                            this.set_err(error);
                        }
                        cx.notify();
                    })))
                    .child(action_button("about-folder", &i18n::text("Open Data Folder"), colors, cx.listener(|this, _, _, cx| {
                        this.reveal_data_folder();
                        cx.notify();
                    })))
                    .child(action_button("about-quit", &i18n::text("Quit XCast"), colors, cx.listener(|_, _, _, cx| {
                        cx.quit();
                    }))),
            )
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::palette(cx);
        let toolbar = self.render_toolbar(colors, cx);
        let is_extensions = self.active_tab == SettingsTab::Extensions;
        let content = match self.active_tab {
            SettingsTab::General => self.render_general_tab(colors, cx),
            SettingsTab::Extensions => self.render_extensions_tab(colors, cx),
            SettingsTab::Ai => self.render_ai_tab(colors, cx),
            SettingsTab::CloudSync => self.render_cloud_tab(colors, cx),
            SettingsTab::Account => self.render_account_tab(colors, cx),
            SettingsTab::Advanced => self.render_advanced_tab(colors, cx),
            SettingsTab::About => self.render_about_tab(colors, cx),
        };

        let body = if is_extensions {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p_4()
                .flex()
                .flex_col()
                .child(content)
                .into_any_element()
        } else {
            div()
                .id("settings-body-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .overflow_x_hidden()
                .track_scroll(&self.body_scroll)
                .child(
                    div()
                        .w_full()
                        .max_w(px(760.))
                        .mx_auto()
                        .p_5()
                        .child(content),
                )
                .into_any_element()
        };

        div()
            .id("settings-window-root")
            .flex()
            .flex_col()
            .size_full()
            .bg(colors.window)
            .text_color(colors.text)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &crate::window_lifecycle::CloseWindow, window, _| {
                window.remove_window();
            }))
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(toolbar)
            .child(body)
            .when_some(self.status.clone(), |root, (msg, is_error)| {
                root.child(
                    div()
                        .h(px(30.))
                        .px_4()
                        .bg(colors.surface)
                        .border_t_1()
                        .border_color(colors.divider)
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.))
                        .text_color(if is_error { colors.danger } else { colors.secondary })
                        .child(msg)
                        .child(
                            div()
                                .id("dismiss-settings-status")
                                .px_1p5()
                                .cursor_pointer()
                                .text_color(colors.muted)
                                .child("×")
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.status = None;
                                        cx.notify();
                                    }),
                                ),
                        ),
                )
            })
    }
}

fn section_card(title: &str, rows: Vec<gpui::Div>, colors: theme::Palette) -> gpui::Div {
    let mut card = div()
        .w_full()
        .rounded(px(12.))
        .border_1()
        .border_color(colors.divider)
        .bg(colors.card)
        .overflow_hidden()
        .flex()
        .flex_col();
    let last = rows.len().saturating_sub(1);
    for (idx, row) in rows.into_iter().enumerate() {
        card = card.child(if idx < last {
            row.border_b_1().border_color(colors.subtle_divider)
        } else {
            row
        });
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .px_1()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(colors.muted)
                .child(title.to_owned()),
        )
        .child(card)
}

fn setting_row(
    label: &str,
    control: impl IntoElement,
    description: Option<String>,
    colors: theme::Palette,
) -> gpui::Div {
    div()
        .w_full()
        .px_4()
        .py_2p5()
        .flex()
        .items_start()
        .gap_4()
        .child(
            div()
                .w(px(196.))
                .pt_0p5()
                .flex_shrink_0()
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(colors.text)
                .child(label.to_owned()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(control)
                .when_some(description, |col, desc| {
                    col.child(
                        div()
                            .text_size(px(11.))
                            .text_color(colors.muted)
                            .child(desc),
                    )
                }),
        )
}

fn toggle_switch<F>(
    id: impl Into<gpui::ElementId>,
    checked: bool,
    colors: theme::Palette,
    on_click: F,
) -> gpui::Stateful<gpui::Div>
where
    F: Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id(id)
        .w(px(38.))
        .h(px(22.))
        .p(px(2.))
        .rounded_full()
        .cursor_pointer()
        .bg(if checked { colors.focus } else { colors.surface })
        .border_1()
        .border_color(if checked { colors.focus } else { colors.border })
        .flex()
        .items_center()
        .justify_between()
        .when(checked, |el| el.child(div().flex_1()))
        .child(
            div()
                .size(px(16.))
                .rounded_full()
                .bg(if checked { colors.background } else { rgb(0xffffff) }),
        )
        .when(!checked, |el| el.child(div().flex_1()))
        .on_mouse_down(gpui::MouseButton::Left, on_click)
}

fn segmented_control<F>(
    id_prefix: &'static str,
    options: Vec<(&'static str, String, bool)>,
    colors: theme::Palette,
    cx: &mut Context<SettingsWindow>,
    on_select: F,
) -> gpui::Div
where
    F: Fn(&mut SettingsWindow, &'static str, &mut Context<SettingsWindow>) + Copy + 'static,
{
    let mut track = div()
        .p(px(3.))
        .rounded(px(8.))
        .bg(colors.input)
        .border_1()
        .border_color(colors.divider)
        .flex()
        .items_center()
        .gap_0p5()
        .flex_wrap();
    for (idx, (id, label, active)) in options.into_iter().enumerate() {
        track = track.child(
            div()
                .id((id_prefix, idx))
                .px_2p5()
                .h(px(24.))
                .rounded(px(6.))
                .border_1()
                .border_color(if active { colors.border } else { gpui::rgba(0x00000000) })
                .cursor_pointer()
                .flex()
                .items_center()
                .text_size(px(12.))
                .when(active, |el| {
                    el.bg(colors.selected)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(colors.text)
                })
                .when(!active, |el| {
                    el.text_color(colors.muted)
                        .hover(|h| h.bg(colors.hover).text_color(colors.text))
                })
                .child(label)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| on_select(this, id, cx)),
                ),
        );
    }
    track
}

fn action_button<F>(
    id: impl Into<gpui::ElementId>,
    label: &str,
    colors: theme::Palette,
    on_click: F,
) -> gpui::Stateful<gpui::Div>
where
    F: Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id(id)
        .px_2p5()
        .h(px(28.))
        .rounded(px(7.))
        .cursor_pointer()
        .bg(colors.surface)
        .border_1()
        .border_color(colors.border)
        .hover(|h| h.bg(colors.selected))
        .flex()
        .items_center()
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(colors.text)
        .child(label.to_owned())
        .on_mouse_down(gpui::MouseButton::Left, on_click)
}

fn primary_action_button<F>(
    id: impl Into<gpui::ElementId>,
    label: &str,
    colors: theme::Palette,
    on_click: F,
) -> gpui::Stateful<gpui::Div>
where
    F: Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id(id)
        .px_3()
        .h(px(28.))
        .rounded(px(7.))
        .cursor_pointer()
        .bg(colors.focus)
        .flex()
        .items_center()
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(colors.background)
        .child(label.to_owned())
        .on_mouse_down(gpui::MouseButton::Left, on_click)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_capture_and_formatting_match_raycast_conventions() {
        let bare = gpui::Keystroke::parse("space").unwrap();
        assert_eq!(keystroke_to_hotkey_string(&bare), None);

        let chord = gpui::Keystroke::parse("alt-space").unwrap();
        assert_eq!(
            keystroke_to_hotkey_string(&chord).as_deref(),
            Some("Alt+Space")
        );

        let multi = gpui::Keystroke::parse("cmd-shift-k").unwrap();
        assert_eq!(
            keystroke_to_hotkey_string(&multi).as_deref(),
            Some("Shift+Command+K")
        );

        assert_eq!(format_hotkey_display("Alt+Space"), "⌥ Space");
        assert_eq!(format_hotkey_display("Command+Shift+K"), "⌘ ⇧ K");
        assert_eq!(format_hotkey_display(""), i18n::text("Record Hotkey"));
    }

    #[test]
    fn settings_tabs_and_extension_filters_classify_cleanly() {
        assert_eq!(SettingsTab::from_shortcut_digit("1"), Some(SettingsTab::General));
        assert_eq!(SettingsTab::from_shortcut_digit("7"), Some(SettingsTab::About));
        assert_eq!(SettingsTab::from_shortcut_digit("8"), None);

        let rows = vec![
            (
                Entry {
                    id: "app:safari".into(),
                    kind: EntryKind::Application,
                    title: "Safari".into(),
                    subtitle: "".into(),
                    target: "".into(),
                },
                LauncherPreference {
                    alias: "web".into(),
                    hotkey: "".into(),
                    disabled: false,
                },
            ),
            (
                Entry {
                    id: "xcast:clipboard-history".into(),
                    kind: EntryKind::Command,
                    title: "Clipboard History".into(),
                    subtitle: "".into(),
                    target: "".into(),
                },
                LauncherPreference::default(),
            ),
            (
                Entry {
                    id: "ext:gh/search".into(),
                    kind: EntryKind::Extension,
                    title: "Search Repositories".into(),
                    subtitle: "".into(),
                    target: "".into(),
                },
                LauncherPreference {
                    alias: "".into(),
                    hotkey: "Alt+G".into(),
                    disabled: false,
                },
            ),
        ];

        assert_eq!(
            filter_extension_rows(&rows, ExtensionFilter::All, ""),
            vec![0, 1, 2]
        );
        assert_eq!(
            filter_extension_rows(&rows, ExtensionFilter::Applications, ""),
            vec![0]
        );
        assert_eq!(
            filter_extension_rows(&rows, ExtensionFilter::Extensions, "alt+g"),
            vec![2]
        );
        assert_eq!(
            filter_extension_rows(&rows, ExtensionFilter::All, "web"),
            vec![0]
        );
        assert!(filter_extension_rows(&rows, ExtensionFilter::Fallbacks, "").is_empty());
    }

    #[test]
    fn ai_profile_form_helpers_and_search_roots_behave_cleanly() {
        assert_eq!(slugify_profile_id("Work OpenAI", "openai"), "work-openai");
        assert_eq!(slugify_profile_id("   ", "claude-cli"), "claude-cli");

        let catalog = core_ai::ProviderCatalog {
            active_id: Some("openai".into()),
            profiles: vec![core_ai::ProviderProfile {
                id: "openai".into(),
                name: "OpenAI".into(),
                protocol: "openai".into(),
                base_url: "https://api.openai.com/v1".into(),
                model: "gpt-4o".into(),
                api_key: "sk-saved-secret".into(),
                fast_model: "gpt-4o-mini".into(),
                reasoning_model: "o3-mini".into(),
                default_reasoning: core_ai::ReasoningEffort::Medium,
                context_window: Some(128_000),
            }],
        };

        // Editing with empty key preserves existing saved API key and fast/reasoning metadata.
        let preserved = build_provider_profile(
            Some("openai"),
            "OpenAI Work",
            "openai",
            "https://api.openai.com/v1",
            "gpt-4o",
            "",
            false,
            core_ai::ReasoningEffort::High,
            Some(&catalog),
        );
        assert_eq!(preserved.id, "openai");
        assert_eq!(preserved.api_key, "sk-saved-secret");
        assert_eq!(preserved.fast_model, "gpt-4o-mini");
        assert_eq!(preserved.default_reasoning, core_ai::ReasoningEffort::High);

        // Explicitly clearing saved key removes it cleanly.
        let cleared = build_provider_profile(
            Some("openai"),
            "OpenAI",
            "openai",
            "",
            "gpt-4o",
            "",
            true,
            core_ai::ReasoningEffort::Off,
            Some(&catalog),
        );
        assert!(cleared.api_key.is_empty());
        assert_eq!(cleared.base_url, "https://api.openai.com/v1");

        // CLI protocols enforce cli:// endpoint and omit API keys.
        let cli = build_provider_profile(
            None,
            "Claude Code",
            "claude-cli",
            "https://ignored.example",
            "claude-sonnet-4-20250514",
            "ignored-key",
            false,
            core_ai::ReasoningEffort::Off,
            Some(&catalog),
        );
        assert_eq!(cli.id, "claude-code");
        assert_eq!(cli.base_url, "cli://claude");
        assert!(cli.api_key.is_empty());

        let merged = merge_unique_search_roots(
            &[PathBuf::from("/tmp")],
            &[PathBuf::from("/tmp"), PathBuf::from("/var")],
        );
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn suggested_hotkey_chips_all_parse_and_match_canonically() {
        assert_eq!(SUGGESTED_HOTKEY_CHIPS.len(), 6);
        let expected_labels = ["⌃⌥←", "⌃⌥→", "⌃⌥↩", "⌃⌥C", "⌃⌥N", "⌃⌥S"];
        for ((label, raw), expected) in SUGGESTED_HOTKEY_CHIPS.iter().zip(expected_labels) {
            assert_eq!(*label, expected);
            let parsed = launcher_hotkey::parse(raw)
                .unwrap_or_else(|e| panic!("suggested chip {label} ({raw}) failed to parse: {e}"));
            assert!(hotkey_matches_chip(&parsed.to_string(), raw));
            assert!(hotkey_matches_chip(raw, raw));
        }
        assert!(!hotkey_matches_chip("", "Control+Alt+C"));
        assert!(!hotkey_matches_chip("Command+K", "Control+Alt+C"));
    }

    #[test]
    fn region_summary_and_pairing_countdown_format_cleanly() {
        let auto = GeneralSettings { region: None };
        let auto_summary = format_region_defaults_summary(&auto);
        assert!(auto_summary.contains("MM/DD/YYYY"));
        assert!(auto_summary.contains("Metric"));
        assert!(auto_summary.contains("USD"));

        let us = GeneralSettings {
            region: Some("US".into()),
        };
        let us_summary = format_region_defaults_summary(&us);
        assert!(us_summary.contains("United States"));
        assert!(us_summary.contains("MM/DD/YYYY"));
        assert!(us_summary.contains("Imperial"));
        assert!(us_summary.contains("USD"));

        let gb = GeneralSettings {
            region: Some("GB".into()),
        };
        let gb_summary = format_region_defaults_summary(&gb);
        assert!(gb_summary.contains("United Kingdom"));
        assert!(gb_summary.contains("DD/MM/YYYY"));
        assert!(gb_summary.contains("Metric"));
        assert!(gb_summary.contains("GBP"));

        assert_eq!(format_pairing_countdown(1_120, 1_000), Some("2:00".into()));
        assert_eq!(format_pairing_countdown(1_065, 1_000), Some("1:05".into()));
        assert_eq!(format_pairing_countdown(1_042, 1_000), Some("42s".into()));
        assert_eq!(format_pairing_countdown(1_000, 1_000), None);
        assert_eq!(format_pairing_countdown(999, 1_000), None);
    }

    #[test]
    fn dictation_helpers_normalize_vocabulary_and_preserve_existing_fields() {
        let existing = DictationSettings {
            style: core_dictation::DictationStyle::Email,
            ai_cleanup: true,
            history_enabled: false,
            audio_input_id: Some("BuiltInMic".into()),
            vocabulary: vec!["XCast".into()],
            always_start_new_chat: false,
            ..DictationSettings::default()
        };

        let toggled = update_dictation_always_start_new_chat(&existing, true);
        assert!(toggled.always_start_new_chat);
        assert_eq!(toggled.style, core_dictation::DictationStyle::Email);
        assert!(toggled.ai_cleanup);
        assert!(!toggled.history_enabled);
        assert_eq!(toggled.audio_input_id.as_deref(), Some("BuiltInMic"));
        assert_eq!(toggled.vocabulary, vec!["XCast"]);

        // Dedupes case-insensitively, caps each term at 20 chars, and caps total at 50 terms.
        let mut raw_many = String::from("xcast, GPUI, SuperLongCustomVocabularyTermName");
        for idx in 0..60 {
            raw_many.push_str(&format!(", Term{idx}"));
        }
        let added = add_dictation_vocabulary_terms(&toggled, &raw_many);
        assert!(added.always_start_new_chat);
        assert_eq!(added.style, core_dictation::DictationStyle::Email);
        assert_eq!(added.audio_input_id.as_deref(), Some("BuiltInMic"));
        assert_eq!(
            added.vocabulary.len(),
            core_dictation::MAX_DICTATION_VOCABULARY_TERMS
        );
        assert_eq!(added.vocabulary[0], "XCast");
        assert_eq!(added.vocabulary[1], "GPUI");
        assert_eq!(
            added.vocabulary[2].chars().count(),
            core_dictation::MAX_DICTATION_VOCABULARY_TERM_CHARS
        );

        let removed = remove_dictation_vocabulary_term(&added, "gpui");
        assert!(!removed.vocabulary.iter().any(|t| t.eq_ignore_ascii_case("gpui")));
        assert_eq!(removed.style, core_dictation::DictationStyle::Email);
        assert_eq!(removed.audio_input_id.as_deref(), Some("BuiltInMic"));
    }

    #[test]
    fn masked_stock_quote_settings_preserve_key_and_enforce_https() {
        let existing = OnlineCalculatorSettings {
            enabled: true,
            metric: false,
            flight_api_url: Some("https://flights.example.com/v1".into()),
            enable_stock_quotes: false,
            stock_api_url: Some("https://quotes.example.com/v1".into()),
            stock_api_key: Some("sk-secret-stock-key".into()),
        };

        // Leaving key empty with clear_saved_key=false retains the saved secret and other fields.
        let retained = build_online_calculator_stock_settings(
            &existing,
            true,
            "https://quotes.example.com/v2",
            "",
            false,
        );
        assert!(retained.enabled);
        assert!(!retained.metric);
        assert_eq!(
            retained.flight_api_url.as_deref(),
            Some("https://flights.example.com/v1")
        );
        assert!(retained.enable_stock_quotes);
        assert_eq!(
            retained.stock_api_url.as_deref(),
            Some("https://quotes.example.com/v2")
        );
        assert_eq!(retained.stock_api_key.as_deref(), Some("sk-secret-stock-key"));

        // Explicit clear with empty input removes the saved secret.
        let cleared = build_online_calculator_stock_settings(
            &existing,
            false,
            "https://quotes.example.com/v1",
            "",
            true,
        );
        assert!(!cleared.enable_stock_quotes);
        assert_eq!(cleared.stock_api_key, None);

        // Entering a new key replaces the saved key even if clear_saved_key was toggled.
        let replaced = build_online_calculator_stock_settings(
            &existing,
            true,
            "https://quotes.example.com/v1",
            "sk-new-key",
            true,
        );
        assert_eq!(replaced.stock_api_key.as_deref(), Some("sk-new-key"));

        // Persistence rejects plain http:// stock URLs and accepts https://.
        let dir = std::env::temp_dir().join(format!("xcast-settings-stock-{}", uuid::Uuid::new_v4()));
        let path = dir.join("online-calculator.json");
        let insecure = build_online_calculator_stock_settings(
            &existing,
            true,
            "http://insecure.example.com/quote",
            "",
            false,
        );
        assert!(insecure.save_to(&path).is_err());
        retained.save_to(&path).unwrap();
        let reloaded = OnlineCalculatorSettings::load_from(&path).unwrap();
        assert_eq!(reloaded, retained);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extension_bulk_disable_and_reenable_preserve_aliases_and_hotkeys() {
        let dir_a = PathBuf::from("/tmp/xcast-test-ext-a");
        let dir_b = PathBuf::from("/tmp/xcast-test-ext-b");
        let target_a1 = serde_json::to_string(&extension::ExtensionTarget {
            directory: dir_a.clone(),
            command: "search".into(),
        })
        .unwrap();
        let target_a2 = serde_json::to_string(&extension::ExtensionTarget {
            directory: dir_a.clone(),
            command: "create".into(),
        })
        .unwrap();
        let target_b1 = serde_json::to_string(&extension::ExtensionTarget {
            directory: dir_b.clone(),
            command: "open".into(),
        })
        .unwrap();

        let rows = vec![
            (
                Entry {
                    id: "extension:aaa:search".into(),
                    kind: EntryKind::Extension,
                    title: "Search Issues".into(),
                    subtitle: "GitHub".into(),
                    target: target_a1,
                },
                LauncherPreference {
                    alias: "ghs".into(),
                    hotkey: "Control+Alt+S".into(),
                    disabled: false,
                },
            ),
            (
                Entry {
                    id: "extension:aaa:create".into(),
                    kind: EntryKind::Extension,
                    title: "Create Issue".into(),
                    subtitle: "GitHub".into(),
                    target: target_a2,
                },
                LauncherPreference {
                    alias: "ghc".into(),
                    hotkey: "Control+Alt+N".into(),
                    disabled: false,
                },
            ),
            (
                Entry {
                    id: "extension:bbb:open".into(),
                    kind: EntryKind::Extension,
                    title: "Open Linear".into(),
                    subtitle: "Linear".into(),
                    target: target_b1,
                },
                LauncherPreference {
                    alias: "lin".into(),
                    hotkey: "".into(),
                    disabled: false,
                },
            ),
            (
                Entry {
                    id: "xcast:settings".into(),
                    kind: EntryKind::Command,
                    title: "XCast Settings".into(),
                    subtitle: "".into(),
                    target: "".into(),
                },
                LauncherPreference::default(),
            ),
        ];

        assert!(summarize_extension_group(&rows, &rows[3].0).is_none());
        let summary = summarize_extension_group(&rows, &rows[0].0).unwrap();
        assert_eq!(summary.total_commands, 2);
        assert_eq!(summary.enabled_commands, 2);
        assert_eq!(summary.disabled_commands, 0);

        let disable_plan = plan_extension_bulk_toggle(&rows, &summary.group_key, true);
        assert_eq!(disable_plan.len(), 2);
        assert_eq!(disable_plan[0].0, "extension:aaa:search");
        assert!(disable_plan[0].1.disabled);
        assert_eq!(disable_plan[0].1.alias, "ghs");
        assert_eq!(disable_plan[0].1.hotkey, "Control+Alt+S");
        assert_eq!(disable_plan[1].0, "extension:aaa:create");
        assert!(disable_plan[1].1.disabled);
        assert_eq!(disable_plan[1].1.alias, "ghc");
        assert_eq!(disable_plan[1].1.hotkey, "Control+Alt+N");

        // Apply disable plan and verify re-enable restores both commands cleanly.
        let mut disabled_rows = rows.clone();
        for (id, pref) in &disable_plan {
            if let Some((_, existing_pref)) = disabled_rows.iter_mut().find(|(e, _)| &e.id == id) {
                *existing_pref = pref.clone();
            }
        }
        let after_disable = summarize_extension_group(&disabled_rows, &disabled_rows[0].0).unwrap();
        assert_eq!(after_disable.enabled_commands, 0);
        assert_eq!(after_disable.disabled_commands, 2);
        // Unrelated extension B remains untouched.
        assert!(!disabled_rows[2].1.disabled);

        let reenable_plan = plan_extension_bulk_toggle(&disabled_rows, &summary.group_key, false);
        assert_eq!(reenable_plan.len(), 2);
        assert!(!reenable_plan[0].1.disabled);
        assert_eq!(reenable_plan[0].1.alias, "ghs");
        assert_eq!(reenable_plan[0].1.hotkey, "Control+Alt+S");
        assert!(!reenable_plan[1].1.disabled);
        assert_eq!(reenable_plan[1].1.alias, "ghc");
        assert_eq!(reenable_plan[1].1.hotkey, "Control+Alt+N");
    }

    #[test]
    fn local_mcp_server_helpers_and_client_snippets_work_offline() {
        let default_cfg = McpServerConfig::default();
        assert!(!default_cfg.enabled);
        assert!(!default_cfg.allow_mutations);
        assert_eq!(default_cfg.port, core_mcp_server::DEFAULT_MCP_SERVER_PORT);

        assert_eq!(parse_local_mcp_port("8268").unwrap(), 8268);
        assert_eq!(parse_local_mcp_port(" 18268 ").unwrap(), 18268);
        assert!(parse_local_mcp_port("0").is_err());
        assert!(parse_local_mcp_port("80").is_err());
        assert!(parse_local_mcp_port("70000").is_err());
        assert!(parse_local_mcp_port("abc").is_err());

        // Placeholder token works with all 4 client snippet generators.
        let placeholder = local_mcp_snippet_token(None);
        assert_eq!(placeholder, LOCAL_MCP_SNIPPET_TOKEN_PLACEHOLDER);
        let snippets = core_mcp_server::generate_all_client_configs(8268, placeholder).unwrap();
        assert_eq!(snippets.len(), 4);
        assert!(snippets.iter().all(|s| s.snippet.contains("127.0.0.1:8268/mcp")));

        // Newly issued token populates snippet until dismissed.
        let mut cfg = McpServerConfig::default();
        let issued = cfg.create_client_token("Claude Code").unwrap();
        let live_token = local_mcp_snippet_token(Some(&issued));
        assert_eq!(live_token, issued.plaintext_token);
        let live_snippets = core_mcp_server::generate_all_client_configs(9001, live_token).unwrap();
        assert!(live_snippets
            .iter()
            .all(|s| s.snippet.contains(&issued.plaintext_token) && s.snippet.contains("127.0.0.1:9001/mcp")));
    }

    #[test]
    fn extension_browser_consent_collector_lists_and_reflects_revocation() {
        let root = std::env::temp_dir().join(format!("xcast-settings-consent-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let ext_dir = root.join("my-browser-ext");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(
            ext_dir.join("package.json"),
            r#"{"name":"my-browser-ext","title":"My Browser Helper","commands":[]}"#,
        )
        .unwrap();

        let target = serde_json::to_string(&extension::ExtensionTarget {
            directory: ext_dir.clone(),
            command: "tabs".into(),
        })
        .unwrap();
        let commands = vec![(
            Entry {
                id: "extension:test:tabs".into(),
                kind: EntryKind::Extension,
                title: "Tabs".into(),
                subtitle: "My Browser Helper".into(),
                target,
            },
            LauncherPreference::default(),
        )];

        assert!(collect_extension_browser_consents(&data_dir, &commands, None).is_empty());

        extension::set_browser_extension_consent(&data_dir, &ext_dir, true).unwrap();
        let listed = collect_extension_browser_consents(&data_dir, &commands, None);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "My Browser Helper");
        assert!(listed[0].allowed);

        extension::clear_browser_extension_consent(&data_dir, &ext_dir).unwrap();
        assert!(collect_extension_browser_consents(&data_dir, &commands, None).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}
