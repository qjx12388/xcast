use anyhow::Result;
use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, Entity, Focusable, KeyDownEvent,
    ScrollHandle, WeakEntity, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use std::process::Command;
use xcast_core::{
    ai as core_ai, auto_quit::AutoQuitConfig, fallback_commands::FallbackCommand,
    sync_config::{SyncCategory, SyncCategorySettings},
    Entry, EntryKind, LauncherPreference, Store,
};

use crate::{
    cloud, file_search, i18n, input::TextInput, launcher_hotkey, saas, session, theme, updater,
    Launcher, PopToRootPolicy,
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
    pub pop_to_root_policy: PopToRootPolicy,
    pub ai_usage_menubar_enabled: bool,
    pub clipboard_enabled: bool,
    pub text_expansion_enabled: bool,
    pub online_calc_enabled: bool,
    pub fallback_enabled: bool,
    pub fallback_commands: Vec<FallbackCommand>,
    pub commands: Vec<(Entry, LauncherPreference)>,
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

pub struct SettingsWindow {
    launcher: WeakEntity<Launcher>,
    main_window: Option<WindowHandle<Launcher>>,
    active_tab: SettingsTab,
    focus: gpui::FocusHandle,
    body_scroll: ScrollHandle,
    extensions_scroll: ScrollHandle,
    fallbacks_scroll: ScrollHandle,
    extensions_query_input: Entity<TextInput>,
    alias_input: Entity<TextInput>,
    cloud_url_input: Entity<TextInput>,
    cloud_key_input: Entity<TextInput>,
    extension_filter: ExtensionFilter,
    selected_ext_row: usize,
    selected_command_id: Option<String>,
    recording: Option<RecordingTarget>,
    status: Option<(String, bool)>,
    // Cached state synchronized with Launcher and disk outside render().
    hotkey_text: String,
    launch_at_login: bool,
    show_in_dock: bool,
    pop_to_root_policy: PopToRootPolicy,
    layout: theme::Layout,
    ai_usage_menubar_enabled: bool,
    ai_active_summary: String,
    ai_profiles: Option<core_ai::ProviderCatalog>,
    cloud_url: String,
    cloud_signed_in: bool,
    clipboard_enabled: bool,
    text_expansion_enabled: bool,
    online_calc_enabled: bool,
    fallback_enabled: bool,
    fallback_commands: Vec<FallbackCommand>,
    commands: Vec<(Entry, LauncherPreference)>,
    sync_categories: SyncCategorySettings,
    file_search_roots_count: usize,
    auto_quit_rules_count: usize,
    sign_out_pending: bool,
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
            fallbacks_scroll: ScrollHandle::new(),
            extensions_query_input,
            alias_input,
            cloud_url_input,
            cloud_key_input,
            extension_filter: ExtensionFilter::All,
            selected_ext_row: 0,
            selected_command_id: None,
            recording: None,
            status: None,
            hotkey_text: init.hotkey_text,
            launch_at_login: init.launch_at_login,
            show_in_dock: init.show_in_dock,
            pop_to_root_policy: init.pop_to_root_policy,
            layout: theme::Layout::Standard,
            ai_usage_menubar_enabled: init.ai_usage_menubar_enabled,
            ai_active_summary: String::new(),
            ai_profiles: None,
            cloud_url: String::new(),
            cloud_signed_in: false,
            clipboard_enabled: init.clipboard_enabled,
            text_expansion_enabled: init.text_expansion_enabled,
            online_calc_enabled: init.online_calc_enabled,
            fallback_enabled: init.fallback_enabled,
            fallback_commands: init.fallback_commands,
            commands: init.commands,
            sync_categories: SyncCategorySettings::default(),
            file_search_roots_count: 0,
            auto_quit_rules_count: 0,
            sign_out_pending: false,
        };
        this.refresh_disk_state();
        this.sync_selected_alias(cx);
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
        self.pop_to_root_policy = init.pop_to_root_policy;
        self.ai_usage_menubar_enabled = init.ai_usage_menubar_enabled;
        self.clipboard_enabled = init.clipboard_enabled;
        self.text_expansion_enabled = init.text_expansion_enabled;
        self.online_calc_enabled = init.online_calc_enabled;
        self.fallback_enabled = init.fallback_enabled;
        self.fallback_commands = init.fallback_commands;
        self.commands = init.commands;
    }

    fn set_tab(&mut self, tab: SettingsTab, refresh_launcher: bool, cx: &mut Context<Self>) {
        self.active_tab = tab;
        self.recording = None;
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
    }

    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.refresh_from_launcher(cx);
        self.refresh_disk_state();
        self.sync_selected_alias(cx);
        cx.notify();
    }

    fn refresh_disk_state(&mut self) {
        self.layout = theme::Layout::load();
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
        self.file_search_roots_count = file_search::roots().map(|r| r.len()).unwrap_or(0);
        self.auto_quit_rules_count = AutoQuitConfig::load_from(&AutoQuitConfig::default_path())
            .map(|c| c.rules.len())
            .unwrap_or(0);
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
        self.pop_to_root_policy = launcher.pop_to_root_policy;
        self.ai_usage_menubar_enabled = launcher.ai_usage_menubar_enabled;
        self.clipboard_enabled = launcher.clipboard_settings.enabled;
        self.text_expansion_enabled = launcher
            .store
            .text_expansion_settings()
            .map(|settings| settings.enabled)
            .unwrap_or(self.text_expansion_enabled);
        self.online_calc_enabled = launcher.online_calc_settings.enabled;
        self.fallback_enabled = launcher.fallback_config.enabled;
        self.fallback_commands = launcher.fallback_config.commands.clone();
        self.commands = launcher.settings_command_entries();
        if let Ok(text) = launcher_hotkey::settings_text() {
            self.hotkey_text = text;
        }
    }

    fn sync_selected_alias(&mut self, cx: &mut Context<Self>) {
        let query = self.extensions_query_input.read(cx).text().to_owned();
        let indices = filter_extension_rows(&self.commands, self.extension_filter, &query);
        if indices.is_empty() {
            self.selected_ext_row = 0;
            if self.selected_command_id.take().is_some() {
                self.alias_input.update(cx, |input, cx| input.set_text("", cx));
            }
            return;
        }
        if self.selected_ext_row >= indices.len() {
            self.selected_ext_row = indices.len() - 1;
        }
        let (entry, pref) = &self.commands[indices[self.selected_ext_row]];
        if self.selected_command_id.as_deref() != Some(&entry.id) {
            self.selected_command_id = Some(entry.id.clone());
            let alias = pref.alias.clone();
            self.alias_input.update(cx, |input, cx| input.set_text(&alias, cx));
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

    fn reveal_ai_provider_file(&mut self, cx: &mut Context<Self>) {
        let path = core_ai::settings_path();
        if path.is_file() {
            if let Err(error) = Command::new("/usr/bin/open").args(["-R"]).arg(&path).spawn() {
                self.set_err(error);
            }
        } else {
            self.open_in_xcast("xcast:ai-profiles", cx);
        }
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
                let alias = self.alias_input.read(cx).text().to_owned();
                if self.update_launcher(cx, move |launcher, _| launcher.set_command_preference(&id, alias, raw)) {
                    self.set_ok("Command settings saved on this Mac");
                }
            }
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
            let count = filter_extension_rows(&self.commands, self.extension_filter, &query).len();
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

    fn sign_out_cloud(&mut self, cx: &mut Context<Self>) {
        if self.sign_out_pending {
            return;
        }
        let _ = self.update_launcher(cx, |launcher, _| launcher.store.set_sync_enabled(false));
        self.sign_out_pending = true;
        self.set_ok("Signing out…");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = Store::open(&xcast_core::default_db_path()).and_then(|store| saas::logout(&store));
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok(result) => {
                    let _ = this.update(cx, |win, cx| {
                        win.sign_out_pending = false;
                        win.refresh_disk_state();
                        match result {
                            Ok(()) => win.set_ok("Signed out"),
                            Err(error) => win.set_err(error),
                        }
                        cx.notify();
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    gpui::Timer::after(std::time::Duration::from_millis(40)).await;
                }
                Err(_) => break,
            }
        })
        .detach();
        cx.notify();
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
        for (idx, preset) in theme::CustomTheme::presets().into_iter().enumerate() {
            let is_active = active_custom.as_deref() == Some(preset.name.as_str());
            let palette_preview = preset.to_palette().ok();
            let preset_name = preset.name.clone();
            let preset_for_click = preset.clone();
            let mut pill = div()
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
                .text_color(colors.text);
            if let Some(p) = palette_preview {
                pill = pill
                    .child(div().size(px(8.)).rounded_full().bg(p.background))
                    .child(div().size(px(8.)).rounded_full().bg(p.focus));
            }
            pill = pill.child(preset_name).on_mouse_down(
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
        let filtered_indices = filter_extension_rows(&self.commands, self.extension_filter, &query);
        let selected_idx = filtered_indices.get(self.selected_ext_row).copied();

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
        if filtered_indices.is_empty() {
            list = list.child(
                div()
                    .p_6()
                    .text_size(px(13.))
                    .text_color(colors.muted)
                    .child(i18n::text("No matching commands")),
            );
        } else {
            for (row_pos, &idx) in filtered_indices.iter().take(200).enumerate() {
                let (entry, pref) = &self.commands[idx];
                let selected = row_pos == self.selected_ext_row;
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
                                .overflow_hidden()
                                .text_ellipsis()
                                .font_weight(if selected { gpui::FontWeight::MEDIUM } else { gpui::FontWeight::NORMAL })
                                .text_color(colors.text)
                                .child(i18n::entry_title(entry)),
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
                                        .text_ellipsis()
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
                                        .text_ellipsis()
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
            let cmd_id_apply = cmd_id.clone();
            let cmd_id_clear_alias = cmd_id.clone();
            let cmd_id_record = cmd_id.clone();
            let cmd_id_clear_hotkey = cmd_id.clone();
            let cmd_id_open = cmd_id.clone();

            div()
                .w(px(290.))
                .flex_shrink_0()
                .rounded(px(12.))
                .border_1()
                .border_color(colors.divider)
                .bg(colors.card)
                .p_3()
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
                                        launcher.set_command_preference(&cmd_id_apply, alias, hk)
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
                                            launcher.set_command_preference(&cmd_id_clear_alias, String::new(), hk)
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
                                            launcher.set_command_preference(&cmd_id_clear_hotkey, alias, String::new())
                                        }) {
                                            this.recording = None;
                                            this.set_ok("Command settings saved on this Mac");
                                        }
                                        cx.notify();
                                    })))
                                }),
                        ),
                )
                .when(cmd_id_open.starts_with("xcast:"), |el| {
                    el.child(action_button(
                        "open-cmd-in-xcast",
                        &i18n::text("Open in XCast"),
                        colors,
                        cx.listener(move |this, _, _, cx| this.open_in_xcast(&cmd_id_open, cx)),
                    ))
                })
        } else {
            div()
                .w(px(290.))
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

        let status_card = section_card(
            &i18n::text("Local AI Provider"),
            vec![
                setting_row(
                    &i18n::text("Active Configuration"),
                    div().text_size(px(12.)).text_color(colors.text).child(active_summary),
                    Some(i18n::text("Configure local Ollama/LM Studio or OpenAI/Anthropic endpoints without an XCast account")),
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
                    &i18n::text("Configuration"),
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(action_button("ai-providers-btn", &i18n::text("Manage Providers…"), colors, cx.listener(|this, _, _, cx| {
                            this.open_in_xcast("xcast:ai-profiles", cx);
                        })))
                        .child(action_button("ai-json-btn", &i18n::text("Reveal ai-provider.json"), colors, cx.listener(|this, _, _, cx| {
                            this.reveal_ai_provider_file(cx);
                        }))),
                    None,
                    colors,
                ),
            ],
            colors,
        );

        let mut children = vec![status_card];
        if let Some(cat) = catalog {
            if !cat.profiles.is_empty() {
                let mut rows = Vec::new();
                for (idx, profile) in cat.profiles.iter().enumerate() {
                    let is_active = cat.active_id.as_deref() == Some(profile.id.as_str());
                    let id = profile.id.clone();
                    let label = format!("{} · {}", profile.protocol, profile.model);
                    let btn = if is_active {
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
                            match core_ai::activate_profile(&id) {
                                Ok(_) => {
                                    this.refresh_disk_state();
                                    this.set_ok("Active AI profile updated");
                                }
                                Err(error) => this.set_err(error),
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                    };
                    rows.push(setting_row(&profile.name, btn, Some(label), colors));
                }
                children.push(section_card(&i18n::text("Saved Provider Profiles"), rows, colors));
            }
        }

        let tool_rows = [
            ("xcast:ai-chat", "AI Chat", "Open floating AI Chat window"),
            ("xcast:ai-library", "Saved AI Commands", "Manage custom and preset AI commands"),
            ("xcast:cli-providers", "CLI AI Providers", "Detect Claude Code CLI or Codex CLI"),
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
                    .child(action_button("sync-exp-rc", &i18n::text("Export .rayconfig…"), colors, cx.listener(|this, _, _, cx| this.open_in_xcast("xcast:rayconfig-export", cx))))
                    .child(action_button("sync-imp-rc", &i18n::text("Import .rayconfig…"), colors, cx.listener(|this, _, _, cx| this.open_in_xcast("xcast:rayconfig-import", cx)))),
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
        let roots_count = self.file_search_roots_count;
        let auto_quit_count = self.auto_quit_rules_count;

        let features_card = section_card(
            &i18n::text("Local Features & Permissions"),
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
                    &i18n::text("Text Expansion"),
                    toggle_switch("adv-expansion", self.text_expansion_enabled, colors, {
                        let next = !self.text_expansion_enabled;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, _| launcher.set_text_expansion_enabled(next)) {
                                this.text_expansion_enabled = next;
                                this.set_ok(if next { "Text Expansion enabled" } else { "Text Expansion disabled" });
                            }
                            cx.notify();
                        })
                    }),
                    Some(i18n::text("Requires macOS Accessibility / Input Monitoring permission")),
                    colors,
                ),
                setting_row(
                    &i18n::text("Online Calculator Queries"),
                    toggle_switch("adv-calc-online", self.online_calc_enabled, colors, {
                        let next = !self.online_calc_enabled;
                        cx.listener(move |this, _, _, cx| {
                            if this.update_launcher(cx, |launcher, _| launcher.set_online_calc_enabled(next)) {
                                this.set_ok(if next { "Online Calculator enabled" } else { "Online Calculator disabled" });
                            }
                            cx.notify();
                        })
                    }),
                    Some(i18n::text("Opt-in weather, forecast, distance and flight lookups")),
                    colors,
                ),
            ],
            colors,
        );

        let modules = [
            ("xcast:clipboard-history", "Clipboard History", i18n::text("Configure retention limits and excluded applications")),
            ("xcast:text-expansion", "Text Expansion", i18n::text("Configure snippet permissions and excluded applications")),
            ("files", "File Search", format!("{roots_count} {}", i18n::text("indexed directories"))),
            ("xcast:hyper-key", "Hyper Key", i18n::text("Remap Caps Lock via hidutil with explicit opt-in")),
            ("xcast:auto-quit", "Auto Quit Applications", format!("{auto_quit_count} {}", i18n::text("configured rules"))),
            ("xcast:win-gaps", "Window Gaps", i18n::text("Outer screen margins and inner tiling spacing")),
            ("xcast:window-layouts", "Window Layouts", i18n::text("Capture and apply multi-app window arrangements")),
            ("xcast:docker-extensions", "Docker Extensions", i18n::text("Connections, containers, and runtime permissions")),
            ("xcast:backup-schedule", "Scheduled Backups", i18n::text("Automatic daily or weekly local v1 backups")),
            ("xcast:rayconfig-import", "Import / Export .rayconfig", i18n::text("Import portable Raycast configuration JSON")),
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
            .child(features_card)
            .child(section_card(&i18n::text("Module Settings"), modules, colors))
            .child(data_card)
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
}
