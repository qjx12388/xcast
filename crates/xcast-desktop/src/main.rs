use anyhow::{bail, Context as _, Result};
#[cfg(target_os = "macos")]
use cocoa::{
    base::{id, nil},
    foundation::NSString,
};
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use gpui::{
    div, img, prelude::*, px, rgb, rgba, size, App, AppContext, Application, Bounds, Context,
    Entity, Focusable, KeyDownEvent, ObjectFit, PathPromptOptions, PromptButton, PromptLevel,
    ScrollHandle, StyledImage, Timer, Window, WindowBackgroundAppearance, WindowBounds,
    WindowOptions,
};
#[cfg(target_os = "macos")]
use objc::{class, msg_send, sel, sel_impl};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tray_icon::{
    menu::{
        accelerator::{Accelerator, Code as MenuCode, Modifiers as MenuModifiers},
        ContextMenu, Icon as MenuIcon, IconMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem,
        PredefinedMenuItem, Submenu,
    },
    Icon as TrayIconImage, TrayIcon, TrayIconBuilder,
};
use xcast_core::{
    default_db_path, note_preview, parse_arguments, substitute_arguments, Argument, Entry,
    EntryKind, LauncherUsage, Store,
};
mod accessibility;
mod ai_views;
use xcast_core::{ai as core_ai, ai_history};
mod cloud;
mod i18n;
mod app_catalog;
mod app_actions;
mod browser_bridge;
mod clipboard;
mod container_runtime;
mod crypto;
mod currency;
mod date_picker;
mod deeplink;
mod extension;
mod extension_http;
mod extension_process;
mod extension_schedule;
mod extension_sql;
mod extension_store;
mod extension_safety;
mod extension_store_ui;
mod file_actions;
mod file_picker;
mod file_search;
mod file_icon;
use file_icon::resolve as resolve_file_icon;
mod input;
mod launcher_hotkey;
mod launcher_search;
use launcher_search::{primary_action as launcher_primary_action, rank as rank_launcher_entries, section as launcher_section};
mod markdown;
mod notification;
mod oauth;
mod remote_image;
mod remote_files;
mod remote_oauth;
mod oauth_accounts;
mod oauth_broker;
mod saas;
mod saas_ui;
mod script_commands;
mod session;
mod sharing;
mod snippet_json;
mod quicklink_json;
mod sync;
mod text_expansion;
mod tinted_image;
mod theme;
mod updater;
mod window_lifecycle;
use extension::remote_extensions;
use input::TextInput;
use notification::Notification;

fn remote_extension_entries(
    runtime: &remote_extensions::Runtime,
    client: &remote_extensions::Client,
) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for extension in client.extensions()? {
        for command in extension.commands {
            if command.mode == "menu-bar" {
                continue;
            }
            entries.push(Entry {
                id: format!(
                    "remote-extension:{}:{}:{}",
                    runtime.id, extension.id, command.name
                ),
                kind: EntryKind::Extension,
                title: command.title,
                subtitle: format!("{} · {} · Docker extension", extension.title, runtime.name),
                target: serde_json::to_string(&remote_extensions::RemoteTarget {
                    runtime_id: runtime.id.clone(),
                    runtime_url: Some(runtime.url.clone()),
                    remote_extension_id: extension.id.clone(),
                    command: command.name,
                })?,
            });
        }
    }
    Ok(entries)
}

fn register_remote_extensions(
    store: &Store,
    runtime: &remote_extensions::Runtime,
) -> Result<usize> {
    let entries = remote_extension_entries(runtime, &remote_extensions::client_for(&runtime.id)?)?;
    remote_extensions::with_current_runtime(runtime, || {
        store.replace_extension_entries(&format!("remote-extension:{}:", runtime.id), &entries)?;
        if runtime.id == remote_extensions::LEGACY_RUNTIME {
            for old in store.list()?.into_iter().filter(|entry| {
                entry.id.starts_with("remote-extension:")
                    && serde_json::from_str::<serde_json::Value>(&entry.target).is_ok_and(
                        |target| {
                            target.get("remoteExtensionId").is_some()
                                && target.get("runtimeId").is_none()
                        },
                    )
            }) {
                store.delete(&old.id)?;
            }
        }
        Ok(entries.len())
    })
}

fn remove_remote_extension_entries(store: &Store, id: &str) -> Result<()> {
    store.replace_extension_entries(&format!("remote-extension:{id}:"), &[])?;
    if id == remote_extensions::LEGACY_RUNTIME {
        for entry in store.list()?.into_iter().filter(|entry| {
            entry.id.starts_with("remote-extension:")
                && serde_json::from_str::<serde_json::Value>(&entry.target).is_ok_and(|target| {
                    target.get("remoteExtensionId").is_some() && target.get("runtimeId").is_none()
                })
        }) {
            store.delete(&entry.id)?;
        }
    }
    Ok(())
}

fn mcp_registry_files(data: &Path) -> Result<Vec<PathBuf>> {
    let root = data.join("extensions");
    let mut files = Vec::new();
    if !root.is_dir() {
        return Ok(files);
    }
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path().join("mcp-servers.json");
        if path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn mcp_servers(data: &Path) -> Result<Vec<(PathBuf, serde_json::Value)>> {
    let mut result = Vec::new();
    for path in mcp_registry_files(data)? {
        let value: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)
            .with_context(|| format!("read MCP registry {}", path.display()))?;
        for server in value.as_array().context("MCP registry must be an array")? {
            if server.get("name").and_then(|v| v.as_str()).is_some() {
                result.push((path.clone(), server.clone()));
            }
        }
    }
    Ok(result)
}

fn mcp_standard_config(server: &serde_json::Value) -> Result<serde_json::Value> {
    let transport = server["transport"]
        .as_str()
        .context("MCP server transport missing")?;
    match transport {
        "stdio" => Ok(serde_json::json!({
            "command": server["command"].as_str().context("stdio command missing")?,
            "args": server["args"].as_array().cloned().unwrap_or_default(),
            "env": server["env"].as_object().cloned().unwrap_or_default(),
        })),
        "sse" => Ok(serde_json::json!({
            "type": "sse",
            "url": server["url"].as_str().context("SSE URL missing")?,
            "headers": server["headers"].as_object().cloned().unwrap_or_default(),
        })),
        _ => bail!("unsupported MCP transport for export: {transport}"),
    }
}

fn mcp_command(data: &Path, args: &[String]) -> Result<()> {
    match args {
        [command] if command == "list" => {
            let servers = mcp_servers(data)?;
            println!("{}", serde_json::to_string_pretty(&servers.iter().map(|(path, server)| serde_json::json!({"source": path.parent().and_then(Path::file_name).and_then(|v| v.to_str()), "server": server})).collect::<Vec<_>>())?);
        }
        [command] if command == "export" => {
            let mut exported: BTreeMap<String, (PathBuf, serde_json::Value)> = BTreeMap::new();
            for (source, server) in mcp_servers(data)? {
                let name = server["name"].as_str().context("MCP server name missing")?;
                if let Some((previous, _)) = exported.get(name) {
                    bail!(
                        "duplicate MCP server name '{name}' in {} and {}",
                        previous.display(),
                        source.display()
                    );
                }
                exported.insert(name.to_owned(), (source, mcp_standard_config(&server)?));
            }
            let configs = exported
                .into_iter()
                .map(|(name, (_, config))| (name, config))
                .collect::<BTreeMap<_, _>>();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({"mcpServers": configs}))?
            );
        }
        [command, name] if command == "remove" => {
            if name.is_empty() || name.len() > 256 {
                bail!("invalid MCP server name");
            }
            let removed = mcp_remove_name(data, name)?;
            println!("Removed {removed} MCP server(s).");
        }
        _ => bail!("usage: mcp-servers list|export|remove NAME"),
    }
    Ok(())
}

fn mcp_remove_name(data: &Path, name: &str) -> Result<usize> {
    let mut removed = 0usize;
    for path in mcp_registry_files(data)? {
        let mut servers: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(&path)?)?;
        let before = servers.len();
        servers.retain(|server| server["name"].as_str() != Some(name));
        if servers.len() != before {
            mcp_write_registry(&path, &servers)?;
            removed += before - servers.len();
        }
    }
    Ok(removed)
}

fn mcp_remove_source(source: &Path, name: &str) -> Result<usize> {
    let mut servers: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(source)?)?;
    let before = servers.len();
    servers.retain(|server| server["name"].as_str() != Some(name));
    if servers.len() == before {
        return Ok(0);
    }
    mcp_write_registry(source, &servers)?;
    Ok(before - servers.len())
}

fn mcp_write_registry(path: &Path, servers: &[serde_json::Value]) -> Result<()> {
    let temporary = path.with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(servers)?;
    let result = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn settings_view() -> serde_json::Value {
    let items = [
        ("general", "General", "Language · appearance · window behavior", "cog-16"),
        ("xcast:saas-ai", "Conversations", "Encrypted local history · privacy controls", "terminal-16"),
        ("xcast:oauth-accounts", "Extension Authorizations", "Connections · disconnect · retry revocation", "lock-16"),
        ("files", "File Search", "Search directories · Spotlight indexing", "magnifying-glass-16"),
        ("cloud", "Cloud Services", "Self-hosted account · sync · signed extension catalog", "cloud-16"),
        ("xcast:launcher-shortcut", "Launcher Shortcut", "Global shortcut", "keyboard-16"),
        ("xcast:clipboard-history", "Clipboard History", "Capture · retention · application exclusions", "copy-clipboard-16"),
        ("xcast:text-expansion", "Text Expansion", "Permissions · application exclusions", "text-16"),
        ("xcast:docker-extensions", "Docker Extensions", "Connections · containers · permissions", "box-16"),
        ("xcast:automatic-updates", "Automatic Updates", "Signed updates · installation preferences", "arrow-clockwise-16"),
        ("xcast:private-sync", "Private Sync", "Optional account sync · local features work offline", "cloud-16"),
        ("commands", "Command Settings", "Aliases · global shortcuts · local preferences", "terminal-16"),
    ].into_iter().map(|(id, title, subtitle, icon)| serde_json::json!({
        "id":id, "title":i18n::text(title), "subtitle":i18n::text(subtitle),
        "keywords":[title, subtitle, match id {
            "general" => "theme dark light language appearance 主题 外观 深色 浅色 语言 主題 外觀 語言 テーマ 言語",
            "cloud" => "server account login 服务器 账号 登录 伺服器 帳號 登入 サーバー アカウント",
            "xcast:launcher-shortcut" => "hotkey keyboard 快捷键 热键 快捷鍵 熱鍵 ホットキー ショートカット",
            "xcast:clipboard-history" => "copy paste clipboard 复制 粘贴 剪贴板 複製 貼上 剪貼簿 コピー 貼り付け",
            "xcast:text-expansion" => "snippet abbreviation 片段 缩写 短语 縮寫 スニペット 略語",
            "xcast:docker-extensions" => "docker container extension 容器 扩展 容器 擴展 コンテナ 拡張",
            "xcast:automatic-updates" => "version update 版本 更新 アップデート",
            "xcast:private-sync" => "sync backup 同步 备份 備份 同期 バックアップ",
            _ => "alias hotkey keyboard 别名 快捷键 別名 快捷鍵 エイリアス ショートカット",
        }],
        "icon_path":resolve_quicklink_icon(Some(icon)),
        "actions":[{"id":"open","title":crate::i18n::text("Open Settings")}]
    })).collect::<Vec<_>>();
    serde_json::json!({"kind":"list", "xcastSettings":true, "items":items,
        "empty":crate::i18n::text("No matching settings")})
}

fn themed_icon(path: impl AsRef<Path>, colors: theme::Palette) -> gpui::Div {
    themed_image(path, colors, ObjectFit::Contain)
}

fn themed_image(path: impl AsRef<Path>, colors: theme::Palette, fit: ObjectFit) -> gpui::Div {
    let path = path.as_ref();
    let icon = if path.parent().is_some_and(|parent| parent.ends_with("bridge/icons")) {
        gpui::svg().path(path.file_name().unwrap().to_string_lossy().into_owned()).size_full().text_color(colors.text).into_any_element()
    } else {
        img(path.to_path_buf()).size_full().object_fit(fit).into_any_element()
    };
    div().flex_shrink_0().overflow_hidden().child(icon)
}

struct ExtensionTooltip(String);

impl Render for ExtensionTooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::palette(cx);
        div()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(colors.surface)
            .text_color(colors.text)
            .text_sm()
            .child(self.0.clone())
    }
}

fn emoji_entries(query: &str, preferences: &xcast_core::emoji_symbols::EmojiPreferences) -> Vec<Entry> {
    xcast_core::emoji_symbols::search_with_preferences_locale(query, 500, preferences, i18n::emoji_locale()).into_iter().map(|item| Entry {
        id: format!("emoji:{}", item.value), kind: EntryKind::Command, title: i18n::emoji_name(item).to_owned(),
        subtitle: item.category.clone(), target: item.value.clone(),
    }).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmojiMenu { CopyTone, PasteTone, DefaultTone, PrimaryAction, Category, Columns }

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmojiAction { Copy, CopyUnicode, Paste, PasteKeepOpen }

fn emoji_paste_result(result: Result<Option<String>>) -> (String, bool) {
    match result {
        Ok(None) => ("Paste keystroke sent to the previous application".into(), true),
        Ok(Some(error)) => (format!("Paste keystroke sent, but the launcher could not be restored: {error}"), true),
        Err(error) => (format!("Paste failed: {error}. The selected item remains on the clipboard."), false),
    }
}

fn is_emoji_pin_shortcut(key: &gpui::Keystroke) -> bool {
    key.modifiers.platform && !key.modifiers.shift && !key.modifiers.alt && !key.modifiers.control && key.key == "."
}

fn emoji_enter_shortcut(key: &gpui::Keystroke, primary: xcast_core::emoji_symbols::EmojiPrimaryAction) -> Option<EmojiAction> {
    if key.key != "enter" || key.modifiers.shift || key.modifiers.control { return None; }
    match (key.modifiers.platform, key.modifiers.alt) {
        (false, true) => Some(EmojiAction::PasteKeepOpen),
        (true, false) => Some(emoji_primary_action(primary, true)),
        _ => None,
    }
}

fn emoji_primary_action(primary: xcast_core::emoji_symbols::EmojiPrimaryAction, alternate: bool) -> EmojiAction {
    match (primary, alternate) {
        (xcast_core::emoji_symbols::EmojiPrimaryAction::Paste, false) | (xcast_core::emoji_symbols::EmojiPrimaryAction::Copy, true) => EmojiAction::Paste,
        _ => EmojiAction::Copy,
    }
}

fn emoji_ai_should_request(enabled: bool, query: &str, composing: bool, local_empty: bool, alternatives: bool) -> bool {
    enabled && !query.trim().is_empty() && !composing && (local_empty || alternatives)
}

fn save_emoji_ai_keyword_and_reload(store: &Store, preferences: &mut xcast_core::emoji_symbols::EmojiPreferences, value: &str, query: &str) -> Result<bool> {
    let saved = store.save_emoji_ai_keyword(value, query)?;
    if saved {
        *preferences = store.emoji_preferences().context("keyword was saved, but emoji preferences could not be refreshed")?;
    }
    Ok(saved)
}

fn emoji_section_text(entries: &[Entry], selected: usize, local_count: usize) -> Option<String> {
    if selected >= entries.len() { return None; }
    let split = local_count.min(entries.len());
    let section = if selected < split { &entries[..split] } else { &entries[split..] };
    Some(section.iter().map(|entry| entry.target.as_str()).collect::<Vec<_>>().join(" "))
}

fn new_emoji_snippet_id() -> String { format!("snippet:{}", uuid::Uuid::new_v4()) }

fn emoji_selection_is_ai(selected: usize, local_count: usize, count: usize) -> bool {
    selected >= local_count && selected < count
}

fn emoji_loading_selected(loading: bool, selected: usize, count: usize) -> bool {
    loading && selected == count
}

fn emoji_grid_move(selected: usize, count: usize, local_count: usize, columns: usize, key: &str) -> usize {
    if count == 0 { return 0; }
    let split = local_count.min(count);
    let (start, end) = if selected < split { (0, split) } else { (split, count) };
    let offset = selected - start;
    match key {
        "left" if selected > 0 => selected - 1,
        "right" if selected + 1 < count => selected + 1,
        "up" if offset >= columns => selected - columns,
        "up" if start > 0 => (start - 1).saturating_sub((start - 1) % columns).saturating_add(offset % columns).min(start - 1),
        "down" if selected + columns < end => selected + columns,
        "down" if offset / columns < (end - start - 1) / columns => end - 1,
        "down" if end < count => (end + offset % columns).min(count - 1),
        _ => selected,
    }
}

fn emoji_grid_scroll_index(selected: usize, local_count: usize, columns: usize, sections: bool) -> usize {
    if !sections { return selected / columns; }
    if selected < local_count { 1 + selected / columns }
    else { usize::from(local_count > 0) + local_count.div_ceil(columns) + 1 + (selected - local_count) / columns }
}

fn emoji_ai_catalog_entries(values: &[String]) -> Vec<&'static xcast_core::emoji_symbols::EmojiSymbol> {
    values.iter().filter_map(|value| xcast_core::emoji_symbols::entries().iter().find(|entry| entry.value == *value)).collect()
}

fn emoji_tone_choices(value: &str) -> Vec<&'static xcast_core::emoji_symbols::EmojiSymbol> {
    use xcast_core::emoji_symbols::{preferred_variant, variants, SkinTone};
    let family = variants(value);
    let Some(base) = family.iter().find(|item| !item.value.chars().any(|c| ('🏻'..='🏿').contains(&c))) else { return Vec::new(); };
    let mut choices = vec![*base];
    for tone in [SkinTone::Light, SkinTone::MediumLight, SkinTone::Medium, SkinTone::MediumDark, SkinTone::Dark] {
        if let Some(item) = preferred_variant(&base.value, Some(tone)) {
            if !choices.iter().any(|choice| choice.value == item.value) { choices.push(item); }
        }
    }
    choices
}

fn emoji_tone_label(value: &str) -> &'static str {
    match value.chars().find(|c| ('🏻'..='🏿').contains(c)) {
        Some('🏻') => "Light", Some('🏼') => "Medium Light", Some('🏽') => "Medium",
        Some('🏾') => "Medium Dark", Some('🏿') => "Dark", _ => "None",
    }
}

enum Mode {
    Search,
    FileSearch,
    EmojiSearch,
    ClipboardHistory,
    TextExpansion,
    SnippetKeyword {
        id: String,
        title: String,
    },
    Arguments {
        entry: Entry,
        fields: Vec<Argument>,
        values: Vec<String>,
        selected: usize,
        launch: Option<serde_json::Value>,
        snippet: Option<xcast_core::PreparedSnippet>,
        selection: Option<String>,
    },
    Note {
        id: Option<String>,
        title: String,
        body: String,
        field: NoteField,
    },
    ExtensionView {
        title: String,
        view: serde_json::Value,
    },
    Name {
        kind: EntryKind,
        id: Option<String>,
        existing_target: String,
        quicklink_icon: Option<String>,
        quicklink_application: Option<String>,
        snippet_keyword: Option<String>,
    },
    Value {
        kind: EntryKind,
        id: Option<String>,
        name: String,
        quicklink_icon: Option<String>,
        quicklink_application: Option<String>,
        snippet_keyword: Option<String>,
    },
    ConfirmDelete {
        id: String,
        title: String,
    },
}

fn can_dispatch_command_shortcut(mode: &Mode, action_panel_open: bool) -> bool {
    matches!(mode, Mode::Search) && !action_panel_open
}

fn abandons_emoji_snippet_draft(from: &Mode, to: &Mode) -> bool {
    (matches!(from, Mode::ExtensionView { view, .. } if view["xcastSnippet"] == true)
        || matches!(from, Mode::Name { .. } | Mode::Value { .. }))
        && !matches!((from, to), (Mode::Name { kind: EntryKind::Snippet, .. }, Mode::Value { kind: EntryKind::Snippet, .. }))
}

fn inline_emoji_enabled(mode: &Mode, selected: usize, extension_active: bool) -> bool {
    match mode {
        Mode::Search | Mode::Note { .. } => true,
        Mode::Name { kind, .. } => matches!(kind, EntryKind::Snippet | EntryKind::Quicklink),
        Mode::Value { kind, .. } => *kind == EntryKind::Snippet,
        Mode::ExtensionView { view, .. } if extension_active
            && matches!(view["kind"].as_str(), Some("list" | "grid"))
            && view["searchBarDisabled"] != true => true,
        Mode::ExtensionView { view, .. } if view["kind"] == "form" => {
            if !extension_active && view["xcastLocalAI"] != true && !(view["xcastSnippet"] == true && selected < 2) { return false; }
            let field = &view["fields"][selected];
            editable_form_row(field)
                && field["editable"] != false
                && field["readOnly"] != true
                && matches!(field["kind"].as_str(), Some("text" | "textfield" | "textarea"))
        }
        _ => false,
    }
}

#[cfg(test)]
mod inline_emoji_eligibility_tests {
    use super::*;

    #[test]
    fn emoji_snippet_parent_is_kept_only_while_advancing_the_draft() {
        let name = |kind| Mode::Name { kind, id: None, existing_target: String::new(), quicklink_icon: None, quicklink_application: None, snippet_keyword: None };
        let value = |kind| Mode::Value { kind, id: None, name: String::new(), quicklink_icon: None, quicklink_application: None, snippet_keyword: None };
        assert!(!abandons_emoji_snippet_draft(&Mode::EmojiSearch, &name(EntryKind::Snippet)));
        assert!(!abandons_emoji_snippet_draft(&name(EntryKind::Snippet), &value(EntryKind::Snippet)));
        assert!(abandons_emoji_snippet_draft(&name(EntryKind::Snippet), &name(EntryKind::Snippet)));
        assert!(abandons_emoji_snippet_draft(&value(EntryKind::Snippet), &name(EntryKind::Quicklink)));
        assert!(abandons_emoji_snippet_draft(&name(EntryKind::Snippet), &Mode::Search));
        assert!(abandons_emoji_snippet_draft(&name(EntryKind::Quicklink), &value(EntryKind::Quicklink)));
        let form = Mode::ExtensionView { title: String::new(), view: serde_json::json!({"kind":"form", "xcastSnippet":true}) };
        assert!(!abandons_emoji_snippet_draft(&Mode::EmojiSearch, &form));
        assert!(abandons_emoji_snippet_draft(&form, &Mode::Search));
    }

    #[test]
    fn completion_is_limited_to_plain_text_surfaces() {
        assert!(inline_emoji_enabled(&Mode::Search, 0, false));
        for field in [NoteField::Title, NoteField::Body] {
            assert!(inline_emoji_enabled(&Mode::Note { id: None, title: String::new(), body: String::new(), field }, 0, false));
        }
        for kind in [EntryKind::Snippet, EntryKind::Quicklink] {
            assert!(inline_emoji_enabled(&Mode::Name { kind, id: None, existing_target: String::new(), quicklink_icon: None, quicklink_application: None, snippet_keyword: None }, 0, false));
        }
        for (kind, expected) in [(EntryKind::Snippet, true), (EntryKind::Quicklink, false)] {
            assert_eq!(inline_emoji_enabled(&Mode::Value { kind, id: None, name: String::new(), quicklink_icon: None, quicklink_application: None, snippet_keyword: None }, 0, false), expected);
        }
        for mode in [Mode::EmojiSearch, Mode::FileSearch, Mode::ClipboardHistory, Mode::TextExpansion, Mode::SnippetKeyword { id: String::new(), title: String::new() }] {
            assert!(!inline_emoji_enabled(&mode, 0, false));
        }
        let view = serde_json::json!({"kind":"form", "fields":[
            {"id":"a","kind":"text"}, {"id":"b","kind":"textarea"},
            {"id":"c","kind":"password"}, {"id":"d","kind":"date"},
            {"id":"e","kind":"url"}, {"id":"f","kind":"textfield","readOnly":true},
            {"id":"g","kind":"textfield","editable":false}, {"id":"h","kind":"dropdown"}
        ]});
        let form = Mode::ExtensionView { title: String::new(), view: view.clone() };
        for (index, expected) in [true, true, false, false, false, false, false, false].into_iter().enumerate() {
            assert_eq!(inline_emoji_enabled(&form, index, true), expected, "field {index}");
            assert!(!inline_emoji_enabled(&form, index, false));
        }
        let mut ai = view;
        ai["xcastLocalAI"] = true.into();
        assert!(inline_emoji_enabled(&Mode::ExtensionView { title: String::new(), view: ai }, 0, false));
        for kind in ["list", "grid"] {
            let mode = Mode::ExtensionView { title: String::new(), view: serde_json::json!({"kind":kind}) };
            assert!(inline_emoji_enabled(&mode, 0, true));
            assert!(!inline_emoji_enabled(&mode, 0, false));
            let disabled = Mode::ExtensionView { title: String::new(), view: serde_json::json!({"kind":kind,"searchBarDisabled":true}) };
            assert!(!inline_emoji_enabled(&disabled, 0, true));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteField {
    Title,
    Body,
}

fn update_host_form_field(
    view: &mut serde_json::Value,
    index: usize,
    value: serde_json::Value,
) -> bool {
    if view["kind"] != "form"
        || (view["developerHub"] != true
            && !view["xcastSaas"].is_string()
            && view["xcastLocalSettings"] != true
            && view["xcastEmojiKeywords"] != true
            && view["xcastSnippet"] != true
            && view["xcastLocalAI"] != true
            && view["xcastDockerSettings"] != true
            && !view["xcastScriptEntry"].is_object())
    {
        return false;
    }
    let Some(field) = view["fields"]
        .as_array_mut()
        .and_then(|fields| fields.get_mut(index))
    else {
        return false;
    };
    field["value"] = value;
    true
}

fn parse_native_date(value: &str, date_only: bool) -> Option<i64> {
    let parts: Vec<i32> = value
        .split(|ch| ch == '-' || ch == ' ' || ch == ':')
        .filter_map(|part| part.parse().ok())
        .collect();
    if parts.len() < if date_only { 3 } else { 5 } {
        return None;
    }
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    tm.tm_year = parts[0] - 1900;
    tm.tm_mon = parts[1] - 1;
    tm.tm_mday = parts[2];
    if !date_only {
        tm.tm_hour = parts[3];
        tm.tm_min = parts[4];
        tm.tm_sec = parts.get(5).copied().unwrap_or(0);
    }
    tm.tm_isdst = -1;
    let seconds = unsafe { libc::mktime(&mut tm) };
    (seconds != -1).then_some(seconds as i64 * 1000)
}

fn format_native_date(ms: i64, date_only: bool) -> String {
    let seconds = ms.div_euclid(1000) as libc::time_t;
    let mut local = unsafe { std::mem::zeroed::<libc::tm>() };
    unsafe {
        libc::localtime_r(&seconds, &mut local);
    }
    if date_only {
        format!(
            "{:04}-{:02}-{:02}",
            local.tm_year + 1900,
            local.tm_mon + 1,
            local.tm_mday
        )
    } else {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            local.tm_year + 1900,
            local.tm_mon + 1,
            local.tm_mday,
            local.tm_hour,
            local.tm_min,
            local.tm_sec
        )
    }
}

fn debug_dev_launch(message: impl std::fmt::Display) {
    if std::env::var_os("XCAST_DEV_LAUNCH_DEBUG").is_some() {
        eprintln!("[dev-launch] {message}");
    }
}

fn should_apply_search_revision(latest_local: u64, snapshot: u64) -> bool {
    snapshot >= latest_local
}

fn should_apply_selection_revision(latest_local: u64, snapshot: u64) -> bool {
    snapshot >= latest_local
}

fn next_argument_choice(options: &[String], current: &str, forward: bool) -> Option<String> {
    let mut unique = Vec::new();
    for option in options {
        if !unique.contains(&option) { unique.push(option); }
    }
    if unique.is_empty() { return None; }
    let index = unique.iter().position(|option| option.as_str() == current);
    let Some(index) = index else {
        return Some(unique[if forward { 0 } else { unique.len() - 1 }].clone());
    };
    let next = if forward { (index + 1) % unique.len() } else { (index + unique.len() - 1) % unique.len() };
    Some(unique[next].clone())
}

fn mode_name(mode: &Mode) -> &'static str {
    match mode {
        Mode::Search => "Search",
        Mode::FileSearch => "FileSearch",
        Mode::EmojiSearch => "EmojiSearch",
        Mode::ClipboardHistory => "ClipboardHistory",
        Mode::TextExpansion => "TextExpansion",
        Mode::SnippetKeyword { .. } => "SnippetKeyword",
        Mode::Arguments { .. } => "Arguments",
        Mode::Note { .. } => "Note",
        Mode::ExtensionView { .. } => "ExtensionView",
        Mode::Name { .. } => "Name",
        Mode::Value { .. } => "Value",
        Mode::ConfirmDelete { .. } => "ConfirmDelete",
    }
}

fn expansion_snapshot(
    expansions: Vec<xcast_core::SnippetExpansion>, keyword: &str, revision: &str, text: &str,
) -> Result<xcast_core::PreparedSnippet> {
    expansions.into_iter()
        .find(|s| s.keyword == keyword && s.revision == revision && s.text == text)
        .and_then(|s| s.prepared)
        .context("snippet configuration changed")
}

fn argument_target(entry: &Entry, values: &[String]) -> Result<String> {
    if entry.kind == EntryKind::Quicklink {
        return xcast_core::render_quicklink_arguments(&entry.target, values);
    }
    let fields = parse_arguments(&entry.target)?;
    if fields.len() != values.len() {
        bail!("Argument count mismatch");
    }
    substitute_arguments(&entry.target, values)
}

/// Convert Raycast command argument declarations into the launcher's existing
/// argument editor model. Optional arguments use an empty default so they can
/// be submitted without forcing a value; the original declaration is still
/// sent to the extension as a named object below.
fn extension_arguments(target: &extension::ExtensionTarget) -> Result<Vec<Argument>> {
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(target.directory.join("package.json"))?)?;
    let Some(command) = manifest["commands"].as_array().and_then(|commands| {
        commands
            .iter()
            .find(|command| command["name"] == target.command)
    }) else {
        bail!("command is missing from extension manifest");
    };
    let Some(arguments) = command["arguments"].as_array() else {
        return Ok(Vec::new());
    };
    arguments
        .iter()
        .map(|argument| {
            let name = argument["name"]
                .as_str()
                .context("extension argument name required")?;
            let placeholder = argument["placeholder"].as_str().unwrap_or(name);
            let required = argument["required"].as_bool().unwrap_or(false);
            Ok(Argument {
                name: name.to_owned(),
                placeholder: placeholder.to_owned(),
                default: if required { None } else { Some(String::new()) },
                options: Vec::new(),
            })
        })
        .collect()
}

fn validate_quicklink_open_arguments(target: &str, application: Option<&str>) -> Result<()> {
    if target.starts_with('-') || target.contains('\0') {
        bail!("Quicklink target cannot start with a dash or contain a NUL character");
    }
    if application.is_some_and(|application| application.len() > 1024 || application.contains('\0') || application.starts_with('-')) {
        bail!("invalid Quicklink application metadata");
    }
    Ok(())
}

fn open_quicklink(store: &Store, entry: &Entry) -> Result<()> {
    let application = store
        .quicklink_metadata(&entry.id)?
        .and_then(|(_, application)| application)
        .filter(|application| !application.is_empty());
    validate_quicklink_open_arguments(&entry.target, application.as_deref())?;
    let mut command = Command::new("/usr/bin/open");
    if let Some(application) = application {
        command.arg("-a").arg(application);
    }
    command.arg(&entry.target).spawn()?;
    Ok(())
}

fn editable_form_row(field: &serde_json::Value) -> bool {
    field["id"].is_string() && field["kind"] != "description" && field["kind"] != "separator"
}

/// Fields whose displayed input text is a host-to-extension text edit.
fn host_text_editable_form_row(field: &serde_json::Value) -> bool {
    editable_form_row(field)
        && !matches!(
            field["kind"].as_str(),
            Some("checkbox" | "dropdown" | "tagpicker" | "filepicker")
        )
}

// Keep incomplete date text in the editor; never send a transient host reset.
fn date_text_edit_ready(field: &serde_json::Value, text: &str, user_edited: bool) -> bool {
    if !user_edited {
        return false;
    }
    if text.is_empty() {
        return true;
    }
    let date_only = field["dateType"] == "date";
    let Some(ms) = parse_native_date(text, date_only) else {
        return false;
    };
    if field["min"].as_i64().is_some_and(|min| ms < min)
        || field["max"].as_i64().is_some_and(|max| ms > max)
    {
        return false;
    }
    let formatted = format_native_date(ms, date_only);
    formatted == text || (!date_only && formatted.strip_suffix(":00") == Some(text))
}

fn appearance_settings_path() -> PathBuf {
    default_db_path().with_file_name("appearance.json")
}

fn pop_to_root_settings_path() -> PathBuf {
    default_db_path().with_file_name("window-settings.json")
}

fn load_pop_to_root_suspended(path: &Path) -> bool {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| {
            value["popToRootType"]
                .as_str()
                .map(|value| value == "suspended")
        })
        .unwrap_or(false)
}

fn save_pop_to_root_suspended(path: &Path, suspended: bool) -> Result<()> {
    let parent = path.parent().context("window settings directory")?;
    std::fs::create_dir_all(parent)?;
    let temporary = parent.join(format!("window-settings-{}.tmp", std::process::id()));
    let value =
        serde_json::json!({"popToRootType": if suspended { "suspended" } else { "immediate" }});
    std::fs::write(&temporary, serde_json::to_vec_pretty(&value)?)?;
    std::fs::rename(temporary, path)?;
    Ok(())
}

fn nearest_form_row(view: &serde_json::Value, preferred: usize) -> Option<usize> {
    let fields = view["fields"].as_array()?;
    fields
        .iter()
        .enumerate()
        .filter(|(_, field)| editable_form_row(field))
        .min_by_key(|(index, _)| index.abs_diff(preferred))
        .map(|(index, _)| index)
}

fn extension_actions(view: &serde_json::Value, selected: usize) -> &serde_json::Value {
    if view["kind"] == "detail"
        || view["kind"] == "form"
        || view["items"].as_array().is_some_and(Vec::is_empty)
    {
        &view["actions"]
    } else {
        view["items"]
            .as_array()
            .and_then(|items| items.get(selected))
            .map(|item| &item["actions"])
            .filter(|actions| actions.as_array().is_some_and(|items| !items.is_empty()))
            .unwrap_or(&view["actions"])
    }
}

fn extension_heading(title: &str, view: &serde_json::Value) -> String {
    let path = view["submenuPath"]
        .as_array()
        .filter(|_| view["submenuOpen"] == true);
    let Some(path) = path else {
        return title.to_owned();
    };
    let parts: Vec<_> = path.iter().filter_map(serde_json::Value::as_str).collect();
    if parts.is_empty() {
        title.to_owned()
    } else {
        format!("{title}  ›  {}", parts.join("  ›  "))
    }
}

fn menu_item_has_content(item: &serde_json::Value) -> bool {
    match item["kind"].as_str() {
        Some("section") => {
            item["title"]
                .as_str()
                .is_some_and(|title| !title.is_empty())
                || item["items"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(menu_item_has_content))
        }
        Some("separator" | "submenu" | "item") => true,
        _ => false,
    }
}

fn append_menu_items(
    items: &[serde_json::Value],
    generation: u64,
    menu: &dyn ContextMenu,
    append: &dyn Fn(&dyn IsMenuItem) -> tray_icon::menu::Result<()>,
) -> Result<()> {
    let mut previous_kind = None;
    for item in items.iter().filter(|item| menu_item_has_content(item)) {
        match item["kind"].as_str() {
            Some("separator") => append(&PredefinedMenuItem::separator())?,
            Some("section") => {
                if previous_kind.is_some_and(|kind| kind != "separator") {
                    append(&PredefinedMenuItem::separator())?;
                }
                if let Some(title) = item["title"].as_str().filter(|title| !title.is_empty()) {
                    append(&MenuItem::new(title, false, None))?;
                }
                append_menu_items(
                    item["items"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                    generation,
                    menu,
                    append,
                )?;
            }
            Some("submenu") => {
                let submenu = Submenu::new(item["title"].as_str().unwrap_or(""), true);
                append_menu_items(
                    item["items"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                    generation,
                    &submenu,
                    &|child| submenu.append(child),
                )?;
                append(&submenu)?;
            }
            Some("item") => {
                let title = item["title"].as_str().unwrap_or("");
                let id = item["id"].as_str();
                let enabled = id.is_some() && item["disabled"] != true;
                let native = IconMenuItem::with_id(
                    format!("xcast:{generation}:{}", id.unwrap_or("disabled")),
                    title,
                    enabled,
                    menu_icon(&item["icon_path"]),
                    menu_accelerator_for_item(&item["shortcut"], item["alternate"].is_object()),
                );
                append(&native)?;
                #[cfg(target_os = "macos")]
                apply_native_menu_item_metadata(menu, item, false);
                if let Some(alternate) = item["alternate"].as_object() {
                    let alternate = serde_json::Value::Object(alternate.clone());
                    let alternate_id = alternate["id"].as_str().unwrap_or("disabled");
                    let alternate_native = IconMenuItem::with_id(
                        format!("xcast:{generation}:{alternate_id}"),
                        alternate["title"].as_str().unwrap_or(""),
                        alternate_id != "disabled" && alternate["disabled"] != true,
                        menu_icon(&alternate["icon_path"]),
                        menu_accelerator_for_alternate(&item["shortcut"]),
                    );
                    append(&alternate_native)?;
                    #[cfg(target_os = "macos")]
                    apply_native_menu_item_metadata(menu, &alternate, true);
                }
            }
            _ => {}
        }
        previous_kind = item["kind"].as_str();
    }
    Ok(())
}

fn menu_accelerator_for_item(
    value: &serde_json::Value,
    has_alternate: bool,
) -> Option<Accelerator> {
    let mut value = value.clone();
    if has_alternate {
        if let Some(modifiers) = value["modifiers"].as_array() {
            value["modifiers"] = modifiers
                .iter()
                .filter(|modifier| !matches!(modifier.as_str(), Some("opt" | "alt")))
                .cloned()
                .collect();
        }
    }
    menu_accelerator(&value)
}

fn menu_accelerator_for_alternate(value: &serde_json::Value) -> Option<Accelerator> {
    let mut value = value.clone();
    let modifiers = value["modifiers"]
        .as_array()?
        .iter()
        .filter(|modifier| !matches!(modifier.as_str(), Some("opt" | "alt")))
        .cloned()
        .chain(std::iter::once(serde_json::Value::String("opt".to_owned())))
        .collect();
    value["modifiers"] = modifiers;
    menu_accelerator(&value)
}

#[cfg(target_os = "macos")]
fn apply_native_menu_item_metadata(
    menu: &dyn ContextMenu,
    value: &serde_json::Value,
    alternate: bool,
) {
    // NSMenu only evaluates an alternate item while the Option modifier is
    // held when the item carries the corresponding native modifier mask. This
    // is required even when the Raycast item has no keyboard shortcut.
    const NS_EVENT_MODIFIER_FLAG_OPTION: usize = 1 << 19;
    let tooltip = value["tooltip"].as_str().filter(|value| !value.is_empty());
    let menu = menu.ns_menu() as id;
    if menu.is_null() {
        return;
    }
    unsafe {
        let items: id = msg_send![menu, itemArray];
        let count: usize = msg_send![items, count];
        if count == 0 {
            return;
        }
        let native: id = msg_send![items, objectAtIndex: count - 1];
        if native.is_null() {
            return;
        }
        if alternate {
            let _: () =
                msg_send![native, setKeyEquivalentModifierMask: NS_EVENT_MODIFIER_FLAG_OPTION];
            let _: () = msg_send![native, setAlternate: true];
        }
        // AppKit rebuilds an alternate item's presentation when `alternate`
        // is enabled. Set the tooltip last so it remains attached to the
        // alternate NSMenuItem while the menu is tracking it.
        let tooltip = tooltip.map(|value| NSString::alloc(nil).init_str(value));
        let _: () = msg_send![native, setToolTip: tooltip.as_ref().map_or(nil, |value| *value)];
    }
}

fn menu_accelerator(value: &serde_json::Value) -> Option<Accelerator> {
    let key = value["key"].as_str()?;
    let key = match key {
        "arrowUp" => "ArrowUp".to_owned(),
        "arrowDown" => "ArrowDown".to_owned(),
        "arrowLeft" => "ArrowLeft".to_owned(),
        "arrowRight" => "ArrowRight".to_owned(),
        "return" | "enter" => "Enter".to_owned(),
        "escape" => "Escape".to_owned(),
        "backspace" | "delete" => "Backspace".to_owned(),
        "space" => "Space".to_owned(),
        key if key.len() == 1 && key.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) => {
            format!("Key{}", key.to_ascii_uppercase())
        }
        key if key.len() == 1 && key.chars().next().is_some_and(|c| c.is_ascii_digit()) => {
            format!("Digit{key}")
        }
        key => key.to_owned(),
    };
    let mut modifiers = MenuModifiers::empty();
    for modifier in value["modifiers"].as_array()? {
        match modifier.as_str()? {
            "cmd" => modifiers.insert(MenuModifiers::SUPER),
            "ctrl" => modifiers.insert(MenuModifiers::CONTROL),
            "opt" | "alt" => modifiers.insert(MenuModifiers::ALT),
            "shift" => modifiers.insert(MenuModifiers::SHIFT),
            _ => return None,
        }
    }
    Some(Accelerator::new(
        Some(modifiers),
        key.parse::<MenuCode>().ok()?,
    ))
}

fn menu_action_message(action_id: &str, event_type: &str) -> serde_json::Value {
    serde_json::json!({"type": "action", "action_id": action_id, "event_type": event_type})
}

#[cfg(target_os = "macos")]
fn menu_event_type() -> &'static str {
    // tao/tray-icon's MenuEvent intentionally only carries the item id. Read
    // AppKit's current event while handling it so a context-menu invocation
    // can preserve Raycast's ItemActionEvent contract.
    unsafe {
        let app: id = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return "left-click";
        }
        let event: id = msg_send![app, currentEvent];
        if event.is_null() {
            return "left-click";
        }
        let event_type: usize = msg_send![event, type];
        let button_number: usize = msg_send![event, buttonNumber];
        // AppKit uses button 1 for the secondary (right) mouse button. Keep
        // other auxiliary buttons on the normal left-click compatibility path.
        if matches!(event_type, 3 | 4) || button_number == 1 {
            "right-click"
        } else {
            "left-click"
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn menu_event_type() -> &'static str {
    "left-click"
}

fn menu_icon(path: &serde_json::Value) -> Option<MenuIcon> {
    let path = path.as_str()?;
    let image = image::open(path).ok()?.to_rgba8();
    let (width, height) = (image.width(), image.height());
    MenuIcon::from_rgba(image.into_raw(), width, height).ok()
}

fn tray_icon(path: &serde_json::Value) -> Option<TrayIconImage> {
    let path = path.as_str()?;
    let image = image::open(path).ok()?.to_rgba8();
    let (width, height) = (image.width(), image.height());
    TrayIconImage::from_rgba(image.into_raw(), width, height).ok()
}

/// Menu bar extras use template images on macOS so the system can apply the
/// correct light/dark status-item tint. Other platforms ignore this setting.
fn tray_icon_is_template(view: &serde_json::Value) -> bool {
    #[cfg(target_os = "macos")]
    {
        view["icon_path"].is_string()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = view;
        false
    }
}

fn menu_bar_title(view: &serde_json::Value) -> String {
    let title = view["title"].as_str().unwrap_or("XCast");
    if view["isLoading"] == true {
        format!("⟳ {title}")
    } else {
        title.to_owned()
    }
}

fn action_shortcut_label(shortcut: &serde_json::Value) -> Option<String> {
    let key = shortcut["key"].as_str()?;
    let modifiers = shortcut["modifiers"].as_array();
    let has = |name| modifiers.is_some_and(|values| values.iter().any(|value| value == name));
    let mut label = String::new();
    for (enabled, symbol) in [
        (has("ctrl"), "⌃"),
        (has("opt") || has("alt"), "⌥"),
        (has("shift"), "⇧"),
        (has("cmd"), "⌘"),
    ] {
        if enabled {
            label.push_str(symbol);
        }
    }
    label.push_str(&match key {
        "return" | "enter" => "↵".to_owned(),
        "arrowUp" => "↑".to_owned(),
        "arrowDown" => "↓".to_owned(),
        "arrowLeft" => "←".to_owned(),
        "arrowRight" => "→".to_owned(),
        "escape" => "⎋".to_owned(),
        "backspace" | "delete" => "⌫".to_owned(),
        "deleteForward" => "⌦".to_owned(),
        "space" => "Space".to_owned(),
        "tab" => "⇥".to_owned(),
        other => other.to_uppercase(),
    });
    Some(label)
}

fn shortcut_keycaps(label: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut rest = label;
    while let Some(symbol) = rest.chars().next().filter(|c| "⌃⌥⇧⌘".contains(*c)) {
        keys.push(symbol.to_string());
        rest = &rest[symbol.len_utf8()..];
    }
    if !rest.is_empty() {
        keys.push(rest.to_owned());
    }
    keys
}

fn shortcut_badges(label: &str, colors: theme::Palette) -> gpui::Div {
    div()
        .flex()
        .gap(px(3.))
        .items_center()
        .children(shortcut_keycaps(label).into_iter().map(|key| {
            div()
                .min_w(px(16.))
                .h(px(18.))
                .px(px(2.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(colors.keycap)
                .text_size(px(12.))
                .text_color(colors.secondary)
                .child(key)
        }))
}

fn extension_default_action_modifiers(
    view: &serde_json::Value,
    index: usize,
) -> Option<gpui::Modifiers> {
    if index > 1 || view["submenuOpen"] == true || view["kind"] == "launcher" {
        return None;
    }
    let form = view["kind"] == "form";
    Some(gpui::Modifiers {
        platform: form || index == 1,
        shift: form && index == 1,
        ..Default::default()
    })
}

fn extension_shortcut_action<'a>(
    view: &'a serde_json::Value,
    selected: usize,
    keystroke: &gpui::Keystroke,
    searching_actions: bool,
) -> Option<&'a str> {
    // Search text, navigation and standard editing keys take precedence over actions.
    if searching_actions
        && !keystroke.modifiers.control
        && !keystroke.modifiers.alt
        && (!keystroke.modifiers.platform
            || (!keystroke.modifiers.shift
                && matches!(keystroke.key.to_lowercase().as_str(), "a" | "c" | "x" | "v")))
    {
        return None;
    }
    let actions = extension_actions(view, selected).as_array()?;
    // Plain Return executes the focused row through submit(), including in submenus.
    if keystroke.key == "enter" && keystroke.modifiers.platform {
        if let Some(id) = actions
            .iter()
            .take(2)
            .enumerate()
            .find_map(|(index, action)| {
                (extension_default_action_modifiers(view, index) == Some(keystroke.modifiers))
                    .then(|| action["id"].as_str())
                    .flatten()
            })
        {
            return Some(id);
        }
    }
    actions.iter().find_map(|action| {
        let shortcut = &action["shortcut"];
        let modifiers = shortcut["modifiers"].as_array()?;
        let has = |name| modifiers.iter().any(|value| value == name);
        let expected_key = shortcut["key"].as_str()?;
        let key = match expected_key {
            "arrowUp" => "up",
            "arrowDown" => "down",
            "arrowLeft" => "left",
            "arrowRight" => "right",
            "return" | "enter" => "enter",
            "escape" => "escape",
            "backspace" | "delete" => "backspace",
            "deleteForward" => "delete",
            other => other,
        };
        (keystroke.key.eq_ignore_ascii_case(key)
            && keystroke.modifiers.platform == has("cmd")
            && keystroke.modifiers.control == has("ctrl")
            && keystroke.modifiers.alt == (has("opt") || has("alt"))
            && keystroke.modifiers.shift == has("shift")
            && !keystroke.modifiers.function)
            .then(|| action["id"].as_str())
            .flatten()
    })
}

fn resolve_extension_icon(root: &Path, source: &str) -> Option<String> {
    if let Some(path) = source.strip_prefix("file-icon:") {
        return resolve_file_icon(path);
    }
    let builtin = extension::bridge_root().join("icons");
    let candidate = if source.ends_with("-16")
        && source
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        builtin.join(format!("{source}.svg"))
    } else if !source.contains("://") && !source.starts_with("data:") {
        let direct = root.join(source);
        if direct.exists() || Path::new(source).is_absolute() {
            direct
        } else {
            root.join("assets").join(source)
        }
    } else {
        return None;
    };
    let path = candidate.canonicalize().ok()?;
    let allowed = path.starts_with(root.canonicalize().ok()?)
        || path.starts_with(builtin.canonicalize().ok()?);
    let image = path.extension()?.to_str()?.to_ascii_lowercase();
    (allowed && ["png", "jpg", "jpeg", "webp", "gif", "svg", "ico"].contains(&image.as_str()))
        .then(|| path.to_string_lossy().into_owned())
}


fn resolve_quicklink_icon(source: Option<&str>) -> Option<String> {
    let source = source?;
    if !source.ends_with("-16")
        || !source
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return None;
    }
    let builtin = extension::bridge_root().join("icons");
    let path = builtin.join(format!("{source}.svg")).canonicalize().ok()?;
    let allowed = builtin.canonicalize().ok()?;
    path.starts_with(allowed)
        .then(|| path.to_string_lossy().into_owned())
}

fn prepare_extension_icons(
    view: &mut serde_json::Value,
    root: &Path,
    remote_paths: &HashMap<String, Option<String>>,
    requests: &mut Vec<String>,
    image_cache_dir: &Path,
) {
    fn resolve(
        root: &Path,
        source: &str,
        remote_paths: &HashMap<String, Option<String>>,
        requests: &mut Vec<String>,
    ) -> Option<String> {
        if remote_image::valid_source(source) {
            if let Some(path) = remote_paths.get(source) {
                return path.clone();
            }
            requests.push(source.to_owned());
            None
        } else {
            resolve_extension_icon(root, source)
        }
    }
    fn prepare_icon(
        value: &mut serde_json::Value,
        root: &Path,
        remote_paths: &HashMap<String, Option<String>>,
        requests: &mut Vec<String>,
        image_cache_dir: &Path,
    ) {
        let source = value["icon"].as_str().unwrap_or_default();
        let fallback = value["icon_fallback"].as_str().unwrap_or_default();
        let path = resolve(root, source, remote_paths, requests)
            .or_else(|| resolve(root, fallback, remote_paths, requests));
        value["icon_path"] = tint_path(path, value["icon_tint"].as_str(), image_cache_dir).into();
    }
    fn tint_path(path: Option<String>, tint: Option<&str>, cache: &Path) -> Option<String> {
        match (path, tint.and_then(grid_color_rgba)) {
            (Some(path), Some(color)) => Some(
                tinted_image::render_rgba(Path::new(&path), color, cache)
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or(path),
            ),
            (path, _) => path,
        }
    }
    fn prepare_markdown_images(
        detail: &mut serde_json::Value,
        root: &Path,
        remote_paths: &HashMap<String, Option<String>>,
        requests: &mut Vec<String>,
        image_cache_dir: &Path,
    ) {
        let mut paths = serde_json::Map::new();
        if let Some(markdown) = detail["markdown"].as_str() {
            for block in markdown::blocks(markdown) {
                if let markdown::BlockKind::Image { source, tint, .. } = block.kind {
                    let path = resolve(root, &source, remote_paths, requests);
                    let path = match tint {
                        Some(color) => path.map(|path| {
                            tinted_image::render_rgba(Path::new(&path), color, image_cache_dir)
                                .map(|path| path.to_string_lossy().into_owned())
                                .unwrap_or(path)
                        }),
                        None => path,
                    };
                    paths.insert(markdown::image_key(&source, tint), path.into());
                }
            }
        }
        detail["markdown_image_paths"] = paths.into();
    }
    fn prepare_metadata_icons(
        detail: &mut serde_json::Value,
        root: &Path,
        remote_paths: &HashMap<String, Option<String>>,
        requests: &mut Vec<String>,
        image_cache_dir: &Path,
    ) {
        if let Some(rows) = detail["metadata"].as_array_mut() {
            for row in rows {
                if row["icon"].is_string() {
                    prepare_icon(row, root, remote_paths, requests, image_cache_dir);
                }
                if let Some(items) = row["tag_items"].as_array_mut() {
                    for item in items {
                        if item["icon"].is_string() {
                            prepare_icon(item, root, remote_paths, requests, image_cache_dir);
                        }
                    }
                }
            }
        }
    }
    fn prepare_menu_items(
        items: &mut [serde_json::Value],
        root: &Path,
        remote_paths: &HashMap<String, Option<String>>,
        requests: &mut Vec<String>,
        image_cache_dir: &Path,
    ) {
        for item in items {
            if item["kind"] == "item" {
                prepare_icon(item, root, remote_paths, requests, image_cache_dir);
                if item["alternate"].is_object() {
                    prepare_icon(
                        &mut item["alternate"],
                        root,
                        remote_paths,
                        requests,
                        image_cache_dir,
                    );
                }
            }
            if let Some(children) = item["items"].as_array_mut() {
                prepare_menu_items(children, root, remote_paths, requests, image_cache_dir);
            }
        }
    }
    if view["kind"] == "menu-bar" {
        let source = view["icon"].as_str().unwrap_or_default();
        let fallback = view["icon_fallback"].as_str().unwrap_or_default();
        let path = resolve(root, source, remote_paths, requests)
            .or_else(|| resolve(root, fallback, remote_paths, requests));
        view["icon_path"] = tint_path(path, view["icon_tint"].as_str(), image_cache_dir).into();
        if let Some(items) = view["items"].as_array_mut() {
            prepare_menu_items(items, root, remote_paths, requests, image_cache_dir);
        }
    }
    if view["kind"] == "detail" {
        prepare_markdown_images(view, root, remote_paths, requests, image_cache_dir);
        prepare_metadata_icons(view, root, remote_paths, requests, image_cache_dir);
    }
    // Form/dropdown options are rendered outside the list/grid item path, so
    // resolve their icons here as well.
    if let Some(fields) = view["fields"].as_array_mut() {
        for field in fields {
            if let Some(options) = field["options"].as_array_mut() {
                for option in options {
                    prepare_icon(option, root, remote_paths, requests, image_cache_dir);
                }
            }
        }
    }
    if let Some(options) = view["searchBarAccessory"]["options"].as_array_mut() {
        for option in options {
            prepare_icon(option, root, remote_paths, requests, image_cache_dir);
        }
    }
    if view["emptyIcon"].is_object() {
        prepare_icon(
            &mut view["emptyIcon"],
            root,
            remote_paths,
            requests,
            image_cache_dir,
        );
    }
    if let Some(actions) = view["actions"].as_array_mut() {
        for action in actions {
            prepare_icon(action, root, remote_paths, requests, image_cache_dir);
        }
    }
    if let Some(items) = view["items"].as_array_mut() {
        for item in items {
            prepare_icon(item, root, remote_paths, requests, image_cache_dir);
            if item["detail"].is_object() {
                prepare_markdown_images(
                    &mut item["detail"],
                    root,
                    remote_paths,
                    requests,
                    image_cache_dir,
                );
                prepare_metadata_icons(
                    &mut item["detail"],
                    root,
                    remote_paths,
                    requests,
                    image_cache_dir,
                );
            }
            let content_path = item["content"]
                .as_str()
                .and_then(|source| resolve(root, source, remote_paths, requests))
                .or_else(|| {
                    item["content_fallback"]
                        .as_str()
                        .and_then(|source| resolve(root, source, remote_paths, requests))
                });
            item["content_path"] =
                tint_path(content_path, item["content_tint"].as_str(), image_cache_dir).into();
            let accessory_path = item["accessory_icon"]
                .as_str()
                .and_then(|source| resolve(root, source, remote_paths, requests));
            item["accessory_icon_path"] = tint_path(
                accessory_path,
                item["accessory_icon_tint"].as_str(),
                image_cache_dir,
            )
            .into();
            if let Some(actions) = item["actions"].as_array_mut() {
                for action in actions {
                    prepare_icon(action, root, remote_paths, requests, image_cache_dir);
                }
            }
            if let Some(accessories) = item["accessory_data"].as_array_mut() {
                for accessory in accessories {
                    prepare_icon(accessory, root, remote_paths, requests, image_cache_dir);
                }
            }
        }
    }
}

fn grid_columns(view: &serde_json::Value) -> usize {
    view["columns"].as_u64().unwrap_or(5).clamp(1, 8) as usize
}

fn dropdown_option_matches(option: &serde_json::Value, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || std::iter::once(option["title"].as_str().unwrap_or_default())
            .chain(
                option["keywords"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_str),
            )
            .any(|value| value.to_lowercase().contains(&query))
}

fn extension_selected_index(view: &serde_json::Value, item_count: usize) -> usize {
    view["selectedIndex"]
        .as_u64()
        .map(|index| index as usize)
        .or_else(|| {
            let selected_id = view["selectedItemId"].as_str()?;
            view["items"]
                .as_array()?
                .iter()
                .position(|item| item["id"].as_str() == Some(selected_id))
        })
        .unwrap_or(0)
        .min(item_count.saturating_sub(1))
}

fn extension_initial_action(view: &serde_json::Value, selected: usize) -> usize {
    extension_actions(view, selected)
        .as_array()
        .and_then(|actions| {
            actions
                .iter()
                .position(|action| action["autoFocus"] == true)
        })
        .unwrap_or(0)
}

fn filtered_action_indices(actions: &serde_json::Value, query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    actions
        .as_array()
        .map(|actions| {
            actions
                .iter()
                .enumerate()
                .filter_map(|(index, action)| {
                    action["title"]
                        .as_str()
                        .unwrap_or("Action")
                        .to_lowercase()
                        .contains(&query)
                        .then_some(index)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Return the child index in the action panel's scroll container for an action.
/// The container has a title row first, then section headings interleaved with
/// action rows, so the action index is not the scroll child index when sections
/// are present.
fn action_panel_scroll_index(actions: &serde_json::Value, selected: usize, query: &str) -> usize {
    let indices = filtered_action_indices(actions, query);
    let Some(actions) = actions.as_array() else {
        return 0;
    };
    let mut child = 1; // panel title
    let mut previous_section: Option<&str> = None;
    for index in indices {
        let action = &actions[index];
        let section = action["section_title"].as_str().unwrap_or_default();
        let section_changed = !section.is_empty() && previous_section != Some(section);
        if section_changed {
            child += 1;
        }
        if index == selected {
            return child;
        }
        child += 1;
        if !section.is_empty() {
            previous_section = Some(section);
        }
    }
    child.saturating_sub(1)
}

fn host_view_initial_selection(view: &serde_json::Value) -> usize {
    if view["kind"] == "form" {
        let preferred = view["fields"]
            .as_array()
            .and_then(|fields| fields.iter().position(|field| field["autoFocus"] == true))
            .unwrap_or(0);
        nearest_form_row(view, preferred).unwrap_or(0)
    } else {
        extension_selected_index(view, view["items"].as_array().map_or(0, Vec::len))
    }
}

fn grid_item_columns(view: &serde_json::Value, item: &serde_json::Value) -> usize {
    item["sectionColumns"]
        .as_u64()
        .map(|value| value.clamp(1, 8) as usize)
        .unwrap_or_else(|| grid_columns(view))
}

fn grid_aspect_ratio(view: &serde_json::Value, item: &serde_json::Value) -> f32 {
    match item["sectionAspectRatio"]
        .as_str()
        .or_else(|| view["aspectRatio"].as_str())
    {
        Some("3/2") => 1.5,
        Some("2/3") => 2. / 3.,
        Some("4/3") => 4. / 3.,
        Some("3/4") => 0.75,
        Some("16/9") => 16. / 9.,
        Some("9/16") => 9. / 16.,
        _ => 1.,
    }
}

fn grid_content_layout(
    view: &serde_json::Value,
    item: &serde_json::Value,
    card_width: f32,
) -> (f32, f32, ObjectFit) {
    let prop = |name: &str, section_name: &str| {
        item[section_name].as_str().or_else(|| view[name].as_str())
    };
    let ratio = grid_aspect_ratio(view, item);
    let inset = match prop("inset", "sectionInset") {
        Some("sm") => 8.,
        Some("md") => 16.,
        Some("lg") => 24.,
        _ => 0.,
    };
    let icon = item["content"].as_str().is_some_and(|source| resolve_quicklink_icon(Some(source)).is_some());
    let width = (card_width - 36. - inset * 2.).clamp(20., if icon { 64. } else { 160. });
    let fit = if prop("fit", "sectionFit") == Some("fill") {
        ObjectFit::Fill
    } else {
        ObjectFit::Contain
    };
    (width, width / ratio, fit)
}

fn grid_row_target(view: &serde_json::Value, selected: usize, down: bool) -> usize {
    let Some(items) = view["items"].as_array() else {
        return selected;
    };
    let Some(item) = items.get(selected) else {
        return selected;
    };
    let section = &item["section"];
    let start = (0..selected)
        .rev()
        .find(|&index| items[index]["section"] != *section)
        .map_or(0, |index| index + 1);
    let end = (selected + 1..items.len())
        .find(|&index| items[index]["section"] != *section)
        .unwrap_or(items.len());
    let columns = grid_item_columns(view, item);
    if down {
        let target = selected + columns;
        if target < end {
            target
        } else {
            end.min(items.len().saturating_sub(1))
        }
    } else if selected >= start + columns {
        selected - columns
    } else {
        start.saturating_sub(1)
    }
}

fn grid_scroll_index(view: &serde_json::Value, selected: usize) -> Option<usize> {
    let items = view["items"].as_array()?;
    if selected >= items.len() {
        return None;
    }
    let mut offset = 0;
    let mut child_index = 0;
    while offset < items.len() {
        let section = &items[offset]["section"];
        let end = (offset + 1..items.len())
            .find(|&index| items[index]["section"] != *section)
            .unwrap_or(items.len());
        let columns = grid_item_columns(view, &items[offset]);
        if selected < end {
            let row = (selected - offset) / columns;
            return Some(child_index + if section.is_number() { 1 } else { 0 } + row);
        }
        child_index += if section.is_number() { 1 } else { 0 };
        child_index += (end - offset).div_ceil(columns);
        offset = end;
    }
    None
}

fn grid_color(value: &str) -> Option<u32> {
    let semantic = match value {
        "raycast-blue" => Some(0x4a9fff),
        "raycast-green" => Some(0x4ecb71),
        "raycast-magenta" => Some(0xd663d8),
        "raycast-orange" => Some(0xf3a449),
        "raycast-purple" => Some(0xa986ef),
        "raycast-red" => Some(0xf36b6b),
        "raycast-yellow" => Some(0xe9cf62),
        "raycast-primary-text" => Some(0xeeeeee),
        "raycast-secondary-text" => Some(0xa0a0a0),
        _ => None,
    };
    if semantic.is_some() {
        return semantic;
    }
    if matches!(value.len(), 3 | 4 | 6 | 8) && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [red, green, blue, alpha] = csscolorparser::parse(value).ok()?.to_rgba8();
    (alpha == 255).then_some(u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue))
}

fn grid_color_rgba(value: &str) -> Option<[u8; 4]> {
    let semantic = match value {
        "raycast-blue" => Some([0x4a, 0x9f, 0xff, 0xff]),
        "raycast-green" => Some([0x4e, 0xcb, 0x71, 0xff]),
        "raycast-magenta" => Some([0xd6, 0x63, 0xd8, 0xff]),
        "raycast-orange" => Some([0xf3, 0xa4, 0x49, 0xff]),
        "raycast-purple" => Some([0xa9, 0x86, 0xef, 0xff]),
        "raycast-red" => Some([0xf3, 0x6b, 0x6b, 0xff]),
        "raycast-yellow" => Some([0xe9, 0xcf, 0x62, 0xff]),
        "raycast-primary-text" => Some([0xf2, 0xf4, 0xf8, 0xff]),
        "raycast-secondary-text" => Some([0x9d, 0xa5, 0xb5, 0xff]),
        _ => None,
    };
    semantic.or_else(|| {
        let [red, green, blue, alpha] = csscolorparser::parse(value).ok()?.to_rgba8();
        Some([red, green, blue, alpha])
    })
}

/// Use a translucent tint for metadata tag backgrounds. `rgb()` always
/// creates an opaque color, so masking a 24-bit RGB value cannot express alpha.
fn metadata_tag_background(color: u32) -> gpui::Rgba {
    rgba((color << 8) | 0x33)
}

fn extension_rgba(color: [u8; 4]) -> gpui::Rgba {
    rgba(
        u32::from(color[0]) << 24
            | u32::from(color[1]) << 16
            | u32::from(color[2]) << 8
            | u32::from(color[3]),
    )
}

#[cfg(test)]
mod action_tests {
    #[test]
    fn emoji_ai_requests_only_opted_in_finished_searches_without_matches_or_with_alternatives() {
        assert!(!super::emoji_ai_should_request(false, "thoughtful mood", false, true, false));
        assert!(!super::emoji_ai_should_request(true, " ", false, true, false));
        assert!(!super::emoji_ai_should_request(true, "thoughtful mood", true, true, false));
        assert!(!super::emoji_ai_should_request(true, "happy", false, false, false));
        assert!(super::emoji_ai_should_request(true, "thoughtful mood", false, true, false));
        assert!(super::emoji_ai_should_request(true, "happy", false, false, true));
    }

    #[test]
    fn saved_ai_keyword_is_immediately_available_to_local_search() {
        let store = super::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut prefs = store.emoji_preferences().unwrap();
        prefs.ai_results = true;
        prefs.save_ai_keywords = true;
        store.set_emoji_preferences(&prefs).unwrap();
        let query = "serendipitous purple platypus";
        assert!(xcast_core::emoji_symbols::search_with_preferences(query, 5, &prefs).is_empty());
        super::save_emoji_ai_keyword_and_reload(&store, &mut prefs, "👍", query).unwrap();
        assert!(xcast_core::emoji_symbols::search_with_preferences(query, 5, &prefs).iter().any(|entry| entry.value == "👍"));
    }

    #[test]
    fn emoji_section_copy_preserves_section_order_and_duplicates() {
        let entry = |value: &str| super::Entry { id: value.into(), kind: xcast_core::EntryKind::Command, title: value.into(), subtitle: String::new(), target: value.into() };
        let entries = vec![entry("🚀"), entry("👩‍🚀"), entry("🚀"), entry("✨")];
        assert_eq!(super::emoji_section_text(&entries, 0, 2).as_deref(), Some("🚀 👩‍🚀"));
        assert_eq!(super::emoji_section_text(&entries, 2, 2).as_deref(), Some("🚀 ✨"));
        assert!(super::emoji_section_text(&entries, 4, 2).is_none());
    }

    #[test]
    fn emoji_snippets_with_same_name_do_not_overwrite() {
        let store = super::Store::open(std::path::Path::new(":memory:")).unwrap();
        let entry = |target: &str| super::Entry { id: super::new_emoji_snippet_id(), kind: xcast_core::EntryKind::Snippet, title: "same".into(), subtitle: "Copy snippet".into(), target: target.into() };
        let first = entry("👍");
        let second = entry("🚀");
        store.upsert(&first).unwrap(); store.upsert(&second).unwrap();
        assert_eq!(store.get(&first.id).unwrap().unwrap().target, "👍");
        assert_eq!(store.get(&second.id).unwrap().unwrap().target, "🚀");
    }

    #[test]
    fn emoji_grid_navigation_respects_section_boundaries() {
        assert!(!super::emoji_selection_is_ai(0, 4, 12));
        assert!(super::emoji_selection_is_ai(4, 4, 12));
        assert!(!super::emoji_selection_is_ai(12, 4, 12));
        assert_eq!(super::emoji_grid_move(3, 12, 4, 6, "down"), 7);
        assert_eq!(super::emoji_grid_move(7, 12, 4, 6, "up"), 3);
        for (selected, key, expected) in [
            (0, "left", 0), (3, "right", 4), (4, "left", 3),
            (9, "right", 10), (10, "left", 9), (11, "right", 11),
        ] {
            assert_eq!(super::emoji_grid_move(selected, 12, 4, 6, key), expected, "{key} from {selected}");
        }
        assert_eq!(super::emoji_grid_scroll_index(4, 4, 6, true), 3);
    }

    #[test]
    fn emoji_loading_tile_is_navigable_but_not_a_result() {
        assert!(super::emoji_loading_selected(true, 4, 4));
        assert!(!super::emoji_loading_selected(false, 4, 4));
        assert!(!super::emoji_loading_selected(true, 3, 4));
        assert_eq!(super::emoji_grid_move(4, 5, 4, 8, "left"), 3);
        assert_eq!(super::emoji_grid_move(4, 5, 4, 8, "up"), 0);
        assert_eq!(super::emoji_grid_move(3, 5, 4, 8, "right"), 4);
        assert_eq!(super::emoji_grid_move(0, 1, 0, 8, "left"), 0);
        assert_eq!(super::emoji_section_text(&[], 0, 0), None);
        assert!(!super::emoji_selection_is_ai(4, 4, 4));
    }

    #[test]
    fn emoji_ai_results_keep_provider_order_across_categories() {
        let catalog = xcast_core::emoji_symbols::entries();
        let first = &catalog[0];
        let other = catalog.iter().find(|entry| entry.category != first.category).unwrap();
        let values = vec![first.value.clone(), other.value.clone()];
        let items = super::emoji_ai_catalog_entries(&values);
        assert_eq!(items.iter().map(|item| &item.value).collect::<Vec<_>>(), vec![&first.value, &other.value]);
    }

    #[test]
    fn emoji_pin_shortcut_does_not_match_cancel_or_modified_keys() {
        for (key, expected) in [("cmd-.", true), ("escape", false), ("cmd-shift-.", false), ("cmd-alt-.", false), ("ctrl-.", false)] {
            assert_eq!(super::is_emoji_pin_shortcut(&gpui::Keystroke::parse(key).unwrap()), expected, "{key}");
        }
    }
    #[test]
    fn emoji_primary_shortcuts_and_tone_choices() {
        use xcast_core::emoji_symbols::EmojiPrimaryAction;
        assert!(matches!(super::emoji_primary_action(EmojiPrimaryAction::Paste, false), super::EmojiAction::Paste));
        assert!(matches!(super::emoji_primary_action(EmojiPrimaryAction::Paste, true), super::EmojiAction::Copy));
        assert!(matches!(super::emoji_primary_action(EmojiPrimaryAction::Copy, false), super::EmojiAction::Copy));
        assert!(matches!(super::emoji_primary_action(EmojiPrimaryAction::Copy, true), super::EmojiAction::Paste));
        assert_eq!(super::emoji_tone_choices("👍").len(), 6);
        assert_eq!(super::emoji_tone_choices("∑").len(), 1);
        let choices = super::emoji_tone_choices("👍🏽");
        assert_eq!(choices.iter().map(|item| super::emoji_tone_label(&item.value)).collect::<Vec<_>>(), ["None", "Light", "Medium Light", "Medium", "Medium Dark", "Dark"]);
        assert_eq!(choices[3].value, "👍🏽");
    }
    #[test]
    fn emoji_enter_shortcuts_require_exact_modifiers() {
        use xcast_core::emoji_symbols::EmojiPrimaryAction;
        for (key, keep_open, alternate) in [("alt-enter", true, false), ("cmd-enter", false, true), ("cmd-shift-enter", false, false), ("ctrl-alt-enter", false, false), ("cmd-alt-enter", false, false), ("enter", false, false)] {
            let action = super::emoji_enter_shortcut(&gpui::Keystroke::parse(key).unwrap(), EmojiPrimaryAction::Copy);
            assert_eq!(action == Some(super::EmojiAction::PasteKeepOpen), keep_open, "{key}");
            assert_eq!(action == Some(super::EmojiAction::Paste), alternate, "{key}");
        }
    }
    #[test]
    fn emoji_paste_counts_dispatch_even_if_launcher_restore_fails() {
        let (status, dispatched) = super::emoji_paste_result(Ok(Some("restore denied".into())));
        assert!(dispatched);
        assert!(status.contains("keystroke sent"));
        assert!(status.contains("restore denied"));
        let (_, dispatched) = super::emoji_paste_result(Err(anyhow::anyhow!("dispatch denied")));
        assert!(!dispatched);
    }
    #[test]
    fn emoji_results_keep_the_exact_selected_sequence() {
        for value in ["👩‍💻", "👍🏽", "∑"] {
            let entries = super::emoji_entries(value, &Default::default());
            assert_eq!(entries[0].target, value);
        }
        assert!(super::emoji_entries("not-a-real-unicode-symbol-query", &Default::default()).is_empty());
    }
    #[test]
    fn command_shortcuts_preserve_open_modes_and_action_panel() {
        assert!(super::can_dispatch_command_shortcut(&super::Mode::Search, false));
        assert!(!super::can_dispatch_command_shortcut(&super::Mode::Search, true));
        assert!(!super::can_dispatch_command_shortcut(&super::Mode::FileSearch, false));
        assert!(!super::can_dispatch_command_shortcut(&super::Mode::Name {
            kind: xcast_core::EntryKind::Note, id: None, existing_target: String::new(),
            quicklink_icon: None, quicklink_application: None, snippet_keyword: None,
        }, false));
    }
    #[test]
    fn empty_menu_sections_do_not_contribute_separators() {
        let items = serde_json::json!([
            {"kind":"section", "items":[{"kind":"section", "items":[]}]},
            {"kind":"item", "title":"First"},
            {"kind":"section", "items":[]},
            {"kind":"section", "title":crate::i18n::text("Heading"), "items":[]},
            {"kind":"section", "items":[{"kind":"item", "title":"Last"}]},
            {"kind":"section"},
            {"kind":"unknown"}
        ]);
        let visible: Vec<_> = items
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| super::menu_item_has_content(item))
            .collect();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[0]["title"], "First");
        assert_eq!(visible[1]["title"], "Heading");
        assert_eq!(visible[2]["items"][0]["title"], "Last");
    }

    #[test]
    fn mcp_source_remove_is_scoped_and_keeps_private_registry_mode() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let first = directory.path().join("first-mcp-servers.json");
        let second = directory.path().join("second-mcp-servers.json");
        let demo = serde_json::json!({"name":"Demo", "transport":"stdio", "command":"echo"});
        let other = serde_json::json!({"name":"Other", "transport":"stdio", "command":"echo"});
        std::fs::write(&first, serde_json::to_vec(&vec![demo.clone()]).unwrap()).unwrap();
        std::fs::write(&second, serde_json::to_vec(&vec![demo, other]).unwrap()).unwrap();

        assert_eq!(super::mcp_remove_source(&first, "Demo").unwrap(), 1);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&first).unwrap()).unwrap(),
            serde_json::json!([])
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&second).unwrap()).unwrap()
                [0]["name"],
            "Demo"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&first).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn action_shortcuts_show_modifiers_and_special_keys() {
        assert_eq!(
            super::shortcut_keycaps("⌃⌥⇧⌘F12"),
            ["⌃", "⌥", "⇧", "⌘", "F12"]
        );
        assert_eq!(super::shortcut_keycaps("Space"), ["Space"]);
        assert_eq!(super::shortcut_keycaps(""), Vec::<String>::new());
        use serde_json::json;
        assert_eq!(super::action_shortcut_label(&json!(null)), None);
        for (shortcut, expected) in [
            (json!({"modifiers":["cmd"], "key":"return"}), "⌘↵"),
            (
                json!({"modifiers":["cmd","shift","alt","ctrl"], "key":"a"}),
                "⌃⌥⇧⌘A",
            ),
            (json!({"modifiers":["opt","alt"], "key":"arrowDown"}), "⌥↓"),
            (json!({"modifiers":[], "key":"deleteForward"}), "⌦"),
        ] {
            assert_eq!(
                super::action_shortcut_label(&shortcut).as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn action_panel_scroll_index_accounts_for_title_and_sections() {
        let actions = serde_json::json!([
            {"title":"A"},
            {"title":"B", "section_title":"Files"},
            {"title":"C", "section_title":"Files"},
            {"title":"D", "section_title":"Other"},
        ]);
        assert_eq!(super::action_panel_scroll_index(&actions, 0, ""), 1);
        assert_eq!(super::action_panel_scroll_index(&actions, 1, ""), 3);
        assert_eq!(super::action_panel_scroll_index(&actions, 2, ""), 4);
        assert_eq!(super::action_panel_scroll_index(&actions, 3, ""), 6);
        assert_eq!(super::action_panel_scroll_index(&actions, 99, ""), 6);
    }

    #[test]
    fn action_search_preserves_original_indices_and_filtered_section_offsets() {
        let actions = serde_json::json!([
            {"title":"First"},
            {"title":"OPEN Café", "section_title":"Files"},
            {"title":"Open 中文", "section_title":"Files"},
            {"title":"Last", "section_title":"Other"},
        ]);
        assert_eq!(
            super::filtered_action_indices(&actions, "  oPeN "),
            vec![1, 2]
        );
        assert_eq!(super::filtered_action_indices(&actions, "CAFÉ"), vec![1]);
        assert_eq!(super::filtered_action_indices(&actions, "中文"), vec![2]);
        assert_eq!(
            super::filtered_action_indices(&actions, ""),
            vec![0, 1, 2, 3]
        );
        assert!(super::filtered_action_indices(&actions, "missing").is_empty());
        assert!(super::filtered_action_indices(&serde_json::Value::Null, "").is_empty());
        assert_eq!(super::action_panel_scroll_index(&actions, 1, "open"), 2);
        assert_eq!(super::action_panel_scroll_index(&actions, 2, "open"), 3);
        assert_eq!(super::action_panel_scroll_index(&actions, 2, "中文"), 2);
    }

    #[test]
    fn date_text_edits_require_user_input_and_a_complete_valid_date() {
        let text = serde_json::json!({"id": "name", "kind": "text"});
        let date = serde_json::json!({"id": "when", "kind": "date"});
        let dropdown = serde_json::json!({"id": "choice", "kind": "dropdown"});
        assert!(super::host_text_editable_form_row(&text));
        assert!(super::host_text_editable_form_row(&date));
        let date = serde_json::json!({"id": "when", "kind": "date", "dateType": "date"});
        assert!(!super::date_text_edit_ready(&date, "", false));
        assert!(super::date_text_edit_ready(&date, "", true));
        assert!(super::date_text_edit_ready(&date, "2026-11-02", true));
        assert!(!super::date_text_edit_ready(&date, "2026-11-", true));
        assert!(!super::date_text_edit_ready(&date, "2026-02-30", true));
        let time = serde_json::json!({"kind": "date", "dateType": "date_time"});
        assert!(super::date_text_edit_ready(
            &time,
            "2026-11-02 14:30:00",
            true
        ));
        assert!(super::date_text_edit_ready(&time, "2026-11-02 14:30", true));
        assert!(!super::date_text_edit_ready(
            &time,
            "2026-11-0214:30:00",
            true
        ));
        let bounded = serde_json::json!({"kind":"date", "dateType":"date", "min":super::parse_native_date("2026-11-02", true), "max":super::parse_native_date("2026-11-04", true)});
        assert!(super::date_text_edit_ready(&bounded, "2026-11-02", true));
        assert!(super::date_text_edit_ready(&bounded, "2026-11-04", true));
        assert!(!super::date_text_edit_ready(&bounded, "2026-11-01", true));
        assert!(!super::date_text_edit_ready(&bounded, "2026-11-05", true));
        assert!(!super::host_text_editable_form_row(&dropdown));
    }

    #[test]
    fn native_date_conversion_round_trips_raycasts_date_formats() {
        let date = "2026-11-02";
        let date_ms = super::parse_native_date(date, true).expect("date should parse");
        assert_eq!(super::format_native_date(date_ms, true), date);

        let date_time = "2026-11-02 14:30:00";
        let date_time_ms =
            super::parse_native_date(date_time, false).expect("date-time should parse");
        assert_eq!(super::format_native_date(date_time_ms, false), date_time);
        assert!(super::parse_native_date("not-a-date", true).is_none());
    }

    #[test]
    fn stale_search_snapshot_is_rejected_but_equal_revision_is_authoritative() {
        assert!(!super::should_apply_search_revision(2, 1));
        assert!(super::should_apply_search_revision(2, 2));
        assert!(super::should_apply_search_revision(2, 3));
    }

    #[test]
    fn stale_selection_snapshot_is_rejected_but_equal_revision_is_authoritative() {
        assert!(!super::should_apply_selection_revision(2, 1));
        assert!(super::should_apply_selection_revision(2, 2));
        assert!(super::should_apply_selection_revision(2, 3));
    }

    #[test]
    fn menu_action_protocol_preserves_raycast_event_type() {
        assert_eq!(
            super::menu_action_message("42", "left-click"),
            serde_json::json!({"type":"action", "action_id":"42", "event_type":"left-click"})
        );
        assert_eq!(
            super::menu_action_message("42", "right-click")["event_type"],
            "right-click"
        );
    }

    #[test]
    fn color_like_accepts_transparent_css_without_changing_opaque_semantics() {
        assert_eq!(
            super::grid_color_rgba("raycast-blue"),
            Some([0x4a, 0x9f, 0xff, 0xff])
        );
        assert_eq!(super::grid_color_rgba("transparent"), Some([0, 0, 0, 0]));
        let hsla = super::grid_color_rgba("hsla(200, 20%, 33%, 0.2)").unwrap();
        assert_eq!(hsla[3], 51);
        assert_eq!(super::grid_color("transparent"), None);
    }

    #[test]
    fn emoji_keyword_form_keeps_edits_without_a_worker() {
        let mut view = serde_json::json!({"kind":"form", "xcastEmojiKeywords":true,
            "fields":[{"id":"keywords", "value":""}]});
        assert!(super::update_host_form_field(&mut view, 0, serde_json::json!("customquasar first")));
        assert_eq!(view["fields"][0]["value"], "customquasar first");
    }

    #[test]
    fn snippet_form_keeps_each_local_field_edit() {
        let mut view = serde_json::json!({"kind":"form", "xcastSnippet":true, "fields":[
            {"id":"name", "kind":"textfield", "value":"old"},
            {"id":"body", "kind":"textarea", "value":"old"},
            {"id":"keyword", "kind":"textfield", "value":""}
        ]});
        for (index, value) in ["Name", "first\nsecond", ";hello"].into_iter().enumerate() {
            assert!(super::update_host_form_field(&mut view, index, serde_json::json!(value)));
        }
        assert_eq!(view["fields"][1]["value"], "first\nsecond");
        let mode = super::Mode::ExtensionView { title: String::new(), view };
        assert!(super::inline_emoji_enabled(&mode, 0, false));
        assert!(super::inline_emoji_enabled(&mode, 1, false));
        assert!(!super::inline_emoji_enabled(&mode, 2, false));
    }

    #[test]
    fn native_developer_form_keeps_edits_without_a_worker() {
        let mut view = serde_json::json!({"kind":"form", "developerHub":true,
            "fields":[{"id":"tool","value":"echo"},{"id":"input","value":"{}"}]});
        assert!(super::update_host_form_field(
            &mut view,
            1,
            serde_json::json!("{\"message\":\"hello\"}")
        ));
        assert_eq!(view["fields"][1]["value"], "{\"message\":\"hello\"}");
        assert!(super::update_host_form_field(
            &mut view,
            0,
            serde_json::json!("resource")
        ));
        assert_eq!(view["fields"][0]["value"], "resource");
        assert!(!super::update_host_form_field(
            &mut view,
            2,
            serde_json::json!("ignored")
        ));
        view["developerHub"] = serde_json::json!(false);
        assert!(!super::update_host_form_field(
            &mut view,
            1,
            serde_json::json!("ignored")
        ));
    }

    #[test]
    fn native_saas_form_keeps_edits_without_a_worker() {
        let mut view = serde_json::json!({"kind":"form", "xcastSaas":"account",
            "fields":[{"id":"email","value":""},{"id":"password","value":""}]});
        assert!(super::update_host_form_field(
            &mut view,
            0,
            serde_json::json!("user@example.invalid")
        ));
        assert!(super::update_host_form_field(
            &mut view,
            1,
            serde_json::json!("fixture-password")
        ));
        assert_eq!(view["fields"][0]["value"], "user@example.invalid");
        assert_eq!(view["fields"][1]["value"], "fixture-password");
        view["kind"] = serde_json::json!("list");
        assert!(!super::update_host_form_field(
            &mut view,
            0,
            serde_json::json!("ignored")
        ));
    }

    #[test]
    fn native_settings_and_script_forms_keep_password_and_dropdown_values() {
        for marker in [
            "xcastLocalSettings",
            "xcastDockerSettings",
            "xcastLocalAI",
            "xcastScriptEntry",
        ] {
            let mut view = serde_json::json!({"kind":"form", "fields":[
                {"id":"secret","kind":"password","value":""},
                {"id":"choice","kind":"dropdown","value":"one"}
            ]});
            view[marker] = if marker == "xcastScriptEntry" {
                serde_json::json!({})
            } else {
                serde_json::json!(true)
            };
            assert!(super::update_host_form_field(
                &mut view,
                0,
                serde_json::json!("  secret  ")
            ));
            assert!(super::update_host_form_field(
                &mut view,
                1,
                serde_json::json!("two")
            ));
            assert_eq!(view["fields"][0]["value"], "  secret  ");
            assert_eq!(view["fields"][1]["value"], "two");
            assert!(!super::update_host_form_field(
                &mut view,
                2,
                serde_json::json!("ignored")
            ));
        }
    }

    #[test]
    fn dropdown_filter_matches_title_and_keywords_case_insensitively() {
        let option = serde_json::json!({
            "title": "United States",
            "keywords": ["america", "north"]
        });
        assert!(super::dropdown_option_matches(&option, "states"));
        assert!(super::dropdown_option_matches(&option, "AMERICA"));
        assert!(!super::dropdown_option_matches(&option, "europe"));
    }

    use super::{
        extension_actions, extension_heading, extension_shortcut_action, grid_color, grid_columns,
        grid_content_layout, grid_item_columns, grid_row_target, grid_scroll_index,
        load_pop_to_root_suspended, menu_bar_title, prepare_extension_icons,
        resolve_extension_icon, resolve_quicklink_icon, save_pop_to_root_suspended,
        tray_icon_is_template,
    };

    #[test]
    fn controlled_extension_selection_prefers_index_then_id_and_clamps() {
        let by_id = serde_json::json!({"items":[{"id":"first"},{"id":"second"}], "selectedItemId":"second"});
        assert_eq!(super::extension_selected_index(&by_id, 2), 1);
        let by_index =
            serde_json::json!({"items":[{"id":"first"},{"id":"second"}], "selectedIndex":99});
        assert_eq!(super::extension_selected_index(&by_index, 2), 1);
        let missing = serde_json::json!({"items":[{"id":"first"}], "selectedItemId":"missing"});
        assert_eq!(super::extension_selected_index(&missing, 1), 0);
        assert_eq!(super::extension_selected_index(&missing, 0), 0);
    }

    #[test]
    fn host_view_navigation_selects_a_valid_row_and_its_actions() {
        let form = serde_json::json!({"kind":"form","fields":[
            {"kind":"description"},
            {"kind":"textfield","id":"email","autoFocus":true},
            {"kind":"password","id":"password"}
        ]});
        assert_eq!(super::host_view_initial_selection(&form), 1);
        let members = serde_json::json!({"kind":"list","items":[{
            "id":"member","actions":[{"id":"remove"},{"id":"promote"}]
        }],"actions":[{"id":"add"}]});
        let selected = super::host_view_initial_selection(&members);
        assert_eq!(selected, 0);
        assert_eq!(
            super::extension_actions(&members, selected)[1]["id"],
            "promote"
        );
        assert_eq!(
            super::host_view_initial_selection(&serde_json::json!({"kind":"list","items":[]})),
            0
        );
    }

    #[test]
    fn extension_actions_fall_back_to_root_and_honor_auto_focus() {
        let view = serde_json::json!({
            "kind":"grid",
            "actions":[{"id":"root","autoFocus":true}],
            "items":[{"id":"item"}]
        });
        assert_eq!(super::extension_actions(&view, 0)[0]["id"], "root");
        assert_eq!(super::extension_initial_action(&view, 0), 0);
        let view = serde_json::json!({
            "kind":"list",
            "actions":[{"id":"root"}],
            "items":[{"id":"item","actions":[
                {"id":"first"},{"id":"focused","autoFocus":true}
            ]}]
        });
        assert_eq!(super::extension_actions(&view, 0)[1]["id"], "focused");
        assert_eq!(super::extension_initial_action(&view, 0), 1);
    }
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn argument_choices_cycle_without_selecting_an_initial_value() {
        let options = vec!["One".to_owned(), "Two".to_owned()];
        assert_eq!(super::next_argument_choice(&options, "", true).as_deref(), Some("One"));
        assert_eq!(super::next_argument_choice(&options, "", false).as_deref(), Some("Two"));
        assert_eq!(super::next_argument_choice(&options, "Two", true).as_deref(), Some("One"));
        assert_eq!(super::next_argument_choice(&[], "", true), None);
        let duplicates = vec!["one".into(), "one".into(), "two".into()];
        assert_eq!(super::next_argument_choice(&duplicates, "one", true).as_deref(), Some("two"));
        assert_eq!(super::next_argument_choice(&duplicates, "one", false).as_deref(), Some("two"));
        assert_eq!(super::next_argument_choice(&duplicates[..2], "one", true).as_deref(), Some("one"));
        let separated = vec!["a".into(), "b".into(), "a".into(), "c".into()];
        assert_eq!(super::next_argument_choice(&separated, "b", true).as_deref(), Some("c"));
    }

    #[test]
    fn quicklink_arguments_encode_values_and_defaults_as_url_components() {
        let entry = xcast_core::Entry {
            id: "link:test".into(), kind: xcast_core::EntryKind::Quicklink,
            title: "Test".into(), subtitle: String::new(),
            target: r#"https://example.com/{argument name="path"}?q={argument default="tea & 🍵"}&again={argument name="path"}"#.into(),
        };
        let original = entry.target.clone();
        assert_eq!(
            super::argument_target(&entry, &["京都/&?#% -._~".into(), "".into()]).unwrap(),
            "https://example.com/%E4%BA%AC%E9%83%BD%2F%26%3F%23%25%20-._~?q=tea%20%26%20%F0%9F%8D%B5&again=%E4%BA%AC%E9%83%BD%2F%26%3F%23%25%20-._~"
        );
        assert_eq!(entry.target, original);
        assert!(super::argument_target(&entry, &["".into(), "".into()]).is_err());
        assert!(super::argument_target(&entry, &[]).is_err());
    }

    #[test]
    fn quicklink_arguments_limit_distinct_names_but_allow_repeats() {
        let mut entry = xcast_core::Entry {
            id: "link:test".into(), kind: xcast_core::EntryKind::Quicklink,
            title: "Test".into(), subtitle: String::new(),
            target: r#"https://example.com/{argument name="a"}/{argument name="b"}/{argument name="c"}/{argument name="a"}"#.into(),
        };
        assert_eq!(xcast_core::parse_quicklink_arguments(&entry.target).unwrap().len(), 3);
        assert_eq!(super::argument_target(&entry, &["one".into(), "two".into(), "three".into()]).unwrap(),
            "https://example.com/one/two/three/one");
        entry.target.push_str(r#"/{argument name="d"}"#);
        assert!(xcast_core::parse_quicklink_arguments(&entry.target).is_err());
        assert!(super::argument_target(&entry, &["one".into(), "two".into(), "three".into(), "four".into()]).is_err());
    }

    #[test]
    fn menu_bar_loading_title_is_visible_and_restores() {
        assert_eq!(menu_bar_title(&json!({"title":crate::i18n::text("Sync")})), "Sync");
        assert_eq!(
            menu_bar_title(&json!({"title":crate::i18n::text("Sync"), "isLoading":true})),
            "⟳ Sync"
        );
    }

    #[test]
    fn template_images_are_opted_in_only_for_native_macos_tray() {
        let view = json!({"icon_path":"/tmp/icon.png"});
        #[cfg(target_os = "macos")]
        assert!(tray_icon_is_template(&view));
        #[cfg(not(target_os = "macos"))]
        assert!(!tray_icon_is_template(&view));
    }

    #[test]
    fn menu_icons_resolve_nested_alternates_and_refresh_cached_images() {
        let root = std::env::temp_dir().join(format!("xcast-menu-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let icon = root.join("icon.png");
        std::fs::write(&icon, b"fixture").unwrap();
        let source = "https://images.example.com/menu.png";
        let mut view = json!({"kind":"menu-bar", "icon":source, "icon_fallback":"icon.png", "items":[
            {"kind":"submenu", "items":[{"kind":"item", "icon":"icon.png", "alternate":{"icon":source,"icon_fallback":"star-16"}}]},
            {"kind":"item", "alternate":{"icon":"../../../../etc/passwd"}}
        ]});
        let mut requests = Vec::new();
        prepare_extension_icons(&mut view, &root, &HashMap::new(), &mut requests, &root);
        assert_eq!(view["icon_path"], icon.to_string_lossy().as_ref());
        assert_eq!(view["items"][0]["items"][0]["icon_path"], view["icon_path"]);
        assert!(view["items"][0]["items"][0]["alternate"]["icon_path"]
            .as_str()
            .unwrap()
            .ends_with("star-16.svg"));
        assert!(view["items"][1]["alternate"]["icon_path"].is_null());
        assert!(requests.iter().any(|request| request == source));
        let cached = root.join("remote.png").to_string_lossy().into_owned();
        let paths = HashMap::from([(source.to_owned(), Some(cached.clone()))]);
        requests.clear();
        prepare_extension_icons(&mut view, &root, &paths, &mut requests, &root);
        assert_eq!(view["icon_path"], cached);
        assert_eq!(
            view["items"][0]["items"][0]["alternate"]["icon_path"],
            cached
        );
        assert!(requests.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn snippet_launch_resolves_a_snapshot_before_discovering_arguments() {
        let store = super::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = super::Entry {
            id: "child".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Child".into(), subtitle: String::new(),
            target: "{argument name=\"person\"} {clipboard} {date}".into(),
        };
        store.upsert(&child).unwrap();
        let parent = super::Entry {
            id: "parent".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Parent".into(), subtitle: String::new(),
            target: "Hello {snippet name=\"Child\"}".into(),
        };
        let prepared = store.prepare_snippet(&parent.target).unwrap();
        assert_eq!(prepared.arguments().unwrap().len(), 1);
        assert!(prepared.uses_clipboard().unwrap());
        assert!(prepared.uses_clock().unwrap());
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        assert_eq!(prepared.text(), "Hello {argument name=\"person\"} {clipboard} {date}");
        assert_eq!(store.prepare_snippet(&parent.target).unwrap().text(), "Hello changed");
    }

    #[test]
    fn expansion_snapshot_uses_keyword_revision_and_text() {
        let store = super::Store::open(std::path::Path::new(":memory:")).unwrap();
        let child = super::Entry { id: "child".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Child".into(), subtitle: String::new(), target: "{argument}".into() };
        store.upsert(&child).unwrap();
        for (id, keyword, target) in [("one", ";one", "{snippet name=\"Child\" | uppercase}"), ("two", ";two", "{snippet name=\"Child\" | lowercase}")] {
            let entry = super::Entry { id: id.into(), kind: xcast_core::EntryKind::Snippet,
                title: id.into(), subtitle: String::new(), target: target.into() };
            store.upsert(&entry).unwrap();
            store.set_snippet_keyword(id, keyword).unwrap();
        }
        let snapshots = store.snippet_expansions().unwrap();
        let one = snapshots.iter().find(|s| s.keyword == ";one").unwrap();
        let two = snapshots.iter().find(|s| s.keyword == ";two").unwrap();
        assert_eq!(one.text, two.text);
        let selected = super::expansion_snapshot(snapshots.clone(), &one.keyword, &one.revision, &one.text).unwrap();
        assert_eq!(selected.render_expansion(&["MiXeD".into()], "", "", None).unwrap(), "MIXED");
        let selected = super::expansion_snapshot(snapshots.clone(), &two.keyword, &two.revision, &two.text).unwrap();
        assert_eq!(selected.render_expansion(&["MiXeD".into()], "", "", None).unwrap(), "mixed");
        assert!(super::expansion_snapshot(snapshots.clone(), &one.keyword, "stale", &one.text).is_err());
    }

    #[test]
    fn snippet_launch_rejects_missing_or_ambiguous_references() {
        let store = super::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut entry = super::Entry {
            id: "parent".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Parent".into(), subtitle: String::new(),
            target: "{snippet name=\"Child\"}".into(),
        };
        assert!(store.prepare_snippet(&entry.target).is_err());
        entry.title = "Child".into();
        entry.target = "one".into();
        store.upsert(&entry).unwrap();
        entry.id = "child2".into();
        store.upsert(&entry).unwrap();
        entry.target = "{snippet name=\"Child\"}".into();
        assert!(store.prepare_snippet(&entry.target).is_err());
    }

    #[test]
    fn snippet_arguments_keep_whitespace_and_placeholder_text_literal() {
        let entry = xcast_core::Entry {
            id: "snippet:test".into(),
            kind: xcast_core::EntryKind::Snippet,
            title: "Test".into(),
            subtitle: String::new(),
            target: "  {argument}\n{argument default=\"fallback\"}".into(),
        };
        assert_eq!(
            super::text_expansion::render_prepared(&super::Store::open(std::path::Path::new(":memory:")).unwrap().prepare_snippet(&entry.target).unwrap(), &["{argument} & 🍵".into(), "".into()], true).unwrap(),
            "  {argument} & 🍵\nfallback"
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn snippet_copy_renders_original_tokens_once_without_insertion_limits() {
        let mut entry = xcast_core::Entry {
            id: "snippet:test".into(),
            kind: xcast_core::EntryKind::Snippet,
            title: "Test".into(),
            subtitle: String::new(),
            target: r#"{uuid}/{argument}/{argument default="{clipboard}/{uuid}"}"#.into(),
        };
        let store = super::Store::open(std::path::Path::new(":memory:")).unwrap();
        let render = |text: &str, values: &[String]| super::text_expansion::render_prepared(&store.prepare_snippet(text).unwrap(), values, true).unwrap();
        let output = render(&entry.target, &["{date}".into(), "".into()]);
        let (uuid, literal) = output.split_once('/').unwrap();
        assert!(uuid::Uuid::parse_str(uuid).is_ok());
        assert_eq!(literal, "{date}/{clipboard}/{uuid}");
        assert!(entry.target.starts_with("{uuid}"));
        entry.target.clear();
        assert_eq!(render(&entry.target, &[]), "");
        entry.target = "🍵".repeat(20_000);
        assert_eq!(render(&entry.target, &[]), entry.target);
        entry.target = r#"{argument default="{clipboard}"}"#.into();
        assert_eq!(render(&entry.target, &["".into()]), "{clipboard}");
    }

    #[test]
    fn empty_view_uses_its_actions_after_filtering() {
        let empty = json!({"kind":"list", "items":[], "actions":[{"id":"retry"}]});
        assert_eq!(extension_actions(&empty, 0)[0]["id"], "retry");
        let populated = json!({"kind":"list", "items":[{"actions":[{"id":"open"}]}],
            "actions":[{"id":"retry"}]});
        assert_eq!(extension_actions(&populated, 0)[0]["id"], "open");
    }

    #[test]
    fn submenu_heading_shows_current_navigation_path() {
        assert_eq!(extension_heading("Command", &json!({})), "Command");
        assert_eq!(
            extension_heading(
                "Command",
                &json!({"submenuOpen":true,"submenuPath":["Tools","More"]})
            ),
            "Command  ›  Tools  ›  More"
        );
    }

    #[test]
    fn shortcut_matches_selected_item_and_exact_modifiers() {
        let view = json!({"kind":"list","items":[
            {"actions":[{"id":"first","shortcut":{"modifiers":["cmd"],"key":"n"}}]},
            {"actions":[{"id":"second","shortcut":{"modifiers":["cmd","shift"],"key":"arrowUp"}}]}
        ]});
        let key = gpui::Keystroke::parse("cmd-n").unwrap();
        assert_eq!(
            extension_shortcut_action(&view, 0, &key, false),
            Some("first")
        );
        assert_eq!(extension_shortcut_action(&view, 1, &key, false), None);
        let key = gpui::Keystroke::parse("cmd-shift-up").unwrap();
        assert_eq!(
            extension_shortcut_action(&view, 1, &key, false),
            Some("second")
        );
        let view = json!({"kind":"list","items":[{"actions":[
            {"id":"select-all-action","shortcut":{"modifiers":["cmd"],"key":"a"}},
            {"id":"copy-action","shortcut":{"modifiers":["cmd"],"key":"c"}}
        ]}]});
        assert_eq!(
            extension_shortcut_action(&view, 0, &gpui::Keystroke::parse("cmd-a").unwrap(), false),
            Some("select-all-action")
        );
        assert_eq!(
            extension_shortcut_action(&view, 0, &gpui::Keystroke::parse("cmd-c").unwrap(), false),
            Some("copy-action")
        );
    }

    #[test]
    fn default_action_shortcuts_follow_view_kind_and_preserve_alternates() {
        for kind in ["list", "grid", "detail", "form"] {
            let mut view = json!({"kind":kind,"actions":[
                {"id":"first"},
                {"id":"second","shortcut":{"modifiers":["cmd","opt"],"key":"s"}}
            ]});
            let invoke = |view: &serde_json::Value, key: &str| {
                extension_shortcut_action(view, 0, &gpui::Keystroke::parse(key).unwrap(), true)
                    .map(str::to_owned)
            };
            assert_eq!(
                invoke(&view, "cmd-enter").as_deref(),
                Some(if kind == "form" { "first" } else { "second" })
            );
            assert_eq!(
                invoke(&view, "cmd-shift-enter").as_deref(),
                (kind == "form").then_some("second")
            );
            assert_eq!(invoke(&view, "cmd-alt-s").as_deref(), Some("second"));
            assert_eq!(invoke(&view, "cmd-alt-enter"), None);
            assert_eq!(invoke(&view, "cmd-ctrl-enter"), None);
            assert_eq!(invoke(&view, "enter"), None); // focused-row submission owns plain Return
            assert!(super::extension_default_action_modifiers(&view, 2).is_none());
            view["submenuOpen"] = json!(true);
            assert_eq!(invoke(&view, "cmd-enter"), None);
            assert_eq!(invoke(&view, "cmd-shift-enter"), None);
            assert_eq!(invoke(&view, "cmd-alt-s").as_deref(), Some("second"));
        }
        let view = json!({"kind":"list","actions":[{"id":"root"}],"items":[
            {"actions":[{"id":"item-first"},{"id":"item-second"}]},
            {"actions":[{"id":"only"}]}
        ]});
        let key = gpui::Keystroke::parse("cmd-enter").unwrap();
        assert_eq!(
            extension_shortcut_action(&view, 0, &key, false),
            Some("item-second")
        );
        assert_eq!(extension_shortcut_action(&view, 1, &key, false), None);
        assert_eq!(extension_shortcut_action(&view, 2, &key, false), None);
    }

    #[test]
    fn action_search_keeps_plain_and_shift_keys_for_input_and_navigation() {
        for (key, modifiers, shortcut) in [
            ("h", json!([]), "h"),
            ("h", json!(["shift"]), "shift-h"),
            ("return", json!([]), "enter"),
            ("arrowUp", json!([]), "up"),
        ] {
            let view = json!({"kind":"detail", "actions":[{"id":"action", "shortcut":{"key":key,"modifiers":modifiers}}]});
            let keystroke = gpui::Keystroke::parse(shortcut).unwrap();
            assert_eq!(
                extension_shortcut_action(&view, 0, &keystroke, false),
                Some("action")
            );
            assert_eq!(extension_shortcut_action(&view, 0, &keystroke, true), None);
        }
        for key in ["a", "c", "x", "v"] {
            let view = json!({"kind":"detail", "actions":[{"id":"editing", "shortcut":{"key":key,"modifiers":["cmd"]}}]});
            let keystroke = gpui::Keystroke::parse(&format!("cmd-{key}")).unwrap();
            assert_eq!(
                extension_shortcut_action(&view, 0, &keystroke, false),
                Some("editing")
            );
            assert_eq!(extension_shortcut_action(&view, 0, &keystroke, true), None);
        }
        let view = json!({"kind":"detail", "actions":[{"id":"modified", "shortcut":{"key":"return","modifiers":["cmd","shift"]}}]});
        assert_eq!(
            extension_shortcut_action(
                &view,
                0,
                &gpui::Keystroke::parse("cmd-shift-enter").unwrap(),
                true
            ),
            Some("modified")
        );
    }

    #[test]
    fn metadata_image_fallbacks_use_the_confined_shared_loader() {
        let root = std::env::temp_dir().join(format!("xcast-metadata-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let remote = "https://images.example.com/missing.png";
        let mut failed = HashMap::new();
        failed.insert(remote.to_owned(), None);
        let metadata = json!([
            {"kind":"label", "icon":remote, "icon_fallback":"circle-16", "icon_mask":"circle", "icon_tint":"raycast-blue"},
            {"kind":"tags", "tag_items":[
                {"text":"Plain"},
                {"text":"Fallback", "icon":"missing.png", "icon_fallback":"star-16", "icon_mask":"roundedRectangle"},
                {"text":crate::i18n::text("Denied"), "icon":"missing.png", "icon_fallback":"../../../../etc/passwd"}
            ]}
        ]);
        for mut view in [
            json!({"kind":"detail", "metadata":metadata}),
            json!({"kind":"list", "items":[{"detail":{"metadata":metadata}}]}),
        ] {
            prepare_extension_icons(&mut view, &root, &failed, &mut Vec::new(), &root);
            let rows = if view["kind"] == "detail" {
                &view["metadata"]
            } else {
                &view["items"][0]["detail"]["metadata"]
            };
            let tinted = rows[0]["icon_path"].as_str().unwrap();
            assert!(tinted.ends_with(".png"));
            assert!(image::open(tinted)
                .unwrap()
                .to_rgba8()
                .pixels()
                .any(|pixel| pixel.0 == [0x4a, 0x9f, 0xff, 0xff]));
            assert_eq!(rows[0]["icon_mask"], "circle");
            assert!(rows[1]["tag_items"][0]["icon_path"].is_null());
            assert!(rows[1]["tag_items"][1]["icon_path"]
                .as_str()
                .unwrap()
                .ends_with("star-16.svg"));
            assert_eq!(rows[1]["tag_items"][1]["icon_mask"], "roundedRectangle");
            assert!(rows[1]["tag_items"][2]["icon_path"].is_null());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extension_icon_paths_are_confined_to_extension_or_bundled_assets() {
        let root = std::env::temp_dir().join(format!("xcast-icon-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/custom.png"), b"png").unwrap();
        assert!(resolve_extension_icon(&root, "assets/custom.png").is_some());
        let root = root.canonicalize().unwrap();
        assert!(resolve_extension_icon(&root, "assets/custom.png").is_some());
        assert!(resolve_extension_icon(&root, "custom.png").is_some());
        assert!(resolve_extension_icon(&root, "circle-16").is_some());
        // A file icon is a host-derived icon, never the file's own bytes.
        assert!(resolve_extension_icon(&root, "file-icon:/tmp/does-not-exist").is_none());
        assert!(resolve_extension_icon(&root, "../../../../etc/passwd").is_none());
        assert!(resolve_extension_icon(&root, "https://example.com/icon.png").is_none());
        let mut view = json!({"actions":[{"icon":"circle-16", "icon_tint":"raycast-orange"}],"items":[{"icon":"circle-16","actions":[{"icon":"assets/custom.png"}]},{"icon":"../../../../etc/passwd", "icon_fallback":"assets/custom.png"},{"icon":"missing.png", "icon_fallback":"../../../../etc/passwd"}]});
        prepare_extension_icons(&mut view, &root, &HashMap::new(), &mut Vec::new(), &root);
        assert!(view["actions"][0]["icon_path"].is_string());
        assert!(view["actions"][0]["icon_path"]
            .as_str()
            .unwrap()
            .ends_with(".png"));
        assert!(view["items"][0]["icon_path"].is_string());
        assert!(view["items"][0]["actions"][0]["icon_path"].is_string());
        assert!(view["items"][1]["icon_path"].is_string());
        assert!(view["items"][2]["icon_path"].is_null());
        let mut empty = json!({"kind":"list", "items":[], "emptyIcon":{"icon":"../../../../etc/passwd", "icon_fallback":"circle-16"}});
        prepare_extension_icons(&mut empty, &root, &HashMap::new(), &mut Vec::new(), &root);
        assert!(empty["emptyIcon"]["icon_path"]
            .as_str()
            .unwrap()
            .contains("circle-16"));
        let mut grid = json!({"columns":2,"items":[{"content":"custom.png","accessory_icon":"circle-16"},{"content":"../../../../etc/passwd","content_fallback":"circle-16"}]});
        prepare_extension_icons(&mut grid, &root, &HashMap::new(), &mut Vec::new(), &root);
        assert!(grid["items"][0]["content_path"].is_string());
        let remote = "https://images.example.com/icon.png";
        let mut failed = HashMap::new();
        failed.insert(remote.to_owned(), None);
        let mut fallback = json!({"items":[{"content":remote,"content_fallback":"circle-16"}]});
        prepare_extension_icons(&mut fallback, &root, &failed, &mut Vec::new(), &root);
        assert!(fallback["items"][0]["content_path"].is_string());
        let mut detail = json!({"kind":"detail","markdown":"![A](custom.png?raycast-width=100)"});
        prepare_extension_icons(&mut detail, &root, &HashMap::new(), &mut Vec::new(), &root);
        assert!(detail["markdown_image_paths"]["custom.png"].is_string());
        let mut list = json!({"kind":"list","items":[{"detail":{"markdown":"![A](custom.png)"}}]});
        prepare_extension_icons(&mut list, &root, &HashMap::new(), &mut Vec::new(), &root);
        assert!(list["items"][0]["detail"]["markdown_image_paths"]["custom.png"].is_string());
        assert!(grid["items"][0]["accessory_icon_path"].is_string());
        assert!(grid["items"][1]["content_path"].is_string());
        assert_eq!(grid_columns(&grid), 2);
        assert_eq!(grid_columns(&json!({"columns":99})), 8);
        let sections = json!({"columns":5,"items":[
            {"section":1,"sectionColumns":2},{"section":1,"sectionColumns":2},
            {"section":1,"sectionColumns":2},{"section":2,"sectionColumns":8},
            {"section":2,"sectionColumns":8}]});
        assert_eq!(grid_item_columns(&sections, &sections["items"][0]), 2);
        assert_eq!(grid_row_target(&sections, 0, true), 2);
        assert_eq!(grid_row_target(&sections, 2, true), 3);
        assert_eq!(grid_row_target(&sections, 3, false), 2);
        assert_eq!(grid_scroll_index(&sections, 0), Some(1));
        assert_eq!(grid_scroll_index(&sections, 2), Some(2));
        assert_eq!(grid_scroll_index(&sections, 3), Some(4));
        assert_eq!(grid_scroll_index(&sections, 5), None);
        assert_eq!(grid_color("raycast-blue"), Some(0x4a9fff));
        assert_eq!(grid_color("#123abc"), Some(0x123abc));
        assert_eq!(grid_color("rebeccapurple"), Some(0x663399));
        assert_eq!(grid_color("rgb(255 128 0)"), Some(0xff8000));
        assert_eq!(grid_color("transparent"), None);
        assert_eq!(grid_color("bad"), None);
        assert_eq!(grid_color("not-a-color"), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn metadata_tag_background_preserves_rgb_and_uses_transparency() {
        let background = super::metadata_tag_background(0xf3a449);
        assert!((background.r - (0xf3 as f32 / 255.0)).abs() < f32::EPSILON);
        assert!((background.g - (0xa4 as f32 / 255.0)).abs() < f32::EPSILON);
        assert!((background.b - (0x49 as f32 / 255.0)).abs() < f32::EPSILON);
        assert!((background.a - (0x33 as f32 / 255.0)).abs() < f32::EPSILON);
    }

    #[test]
    fn quicklink_icons_only_resolve_bundled_16px_names() {
        assert!(resolve_quicklink_icon(Some("circle-16")).is_some());
        assert!(resolve_quicklink_icon(Some("../circle-16")).is_none());
        assert!(resolve_quicklink_icon(Some("Circle-16")).is_none());
        assert!(resolve_quicklink_icon(Some("https://example.com/icon.svg")).is_none());
        assert!(resolve_quicklink_icon(None).is_none());
    }

    #[test]
    fn grid_section_content_layout_overrides_root_values() {
        let view = json!({"aspectRatio":"1","fit":"contain","inset":"zero"});
        let item = json!({"sectionAspectRatio":"2/3","sectionFit":"fill","sectionInset":"lg"});
        let (width, height, fit) = grid_content_layout(&view, &item, 160.);
        assert_eq!(width, 76.);
        assert_eq!(height, 114.);
        assert!(matches!(fit, gpui::ObjectFit::Fill));
        let (width, height, fit) = grid_content_layout(&view, &json!({}), 160.);
        assert_eq!((width, height), (124., 124.));
        let (width, height, _) = grid_content_layout(&view, &json!({"content":"brush-16"}), 234.);
        assert_eq!((width, height), (64., 64.));
        assert!(matches!(fit, gpui::ObjectFit::Contain));
    }

    #[test]
    fn grid_tile_aspect_ratio_uses_section_then_root_then_square() {
        assert_eq!(super::grid_aspect_ratio(&json!({}), &json!({})), 1.);
        let view = json!({"aspectRatio":"16/9"});
        assert_eq!(super::grid_aspect_ratio(&view, &json!({})), 16. / 9.);
        assert_eq!(
            super::grid_aspect_ratio(&view, &json!({"sectionAspectRatio":"3/4"})),
            0.75
        );
        assert_eq!(
            super::grid_aspect_ratio(&view, &json!({"sectionAspectRatio":"invalid"})),
            1.
        );
    }

    #[test]
    fn pop_to_root_preference_defaults_to_immediate_and_round_trips() {
        let directory =
            std::env::temp_dir().join(format!("xcast-window-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("window-settings.json");
        assert!(!load_pop_to_root_suspended(&path));
        save_pop_to_root_suspended(&path, true).unwrap();
        assert!(load_pop_to_root_suspended(&path));
        save_pop_to_root_suspended(&path, false).unwrap();
        assert!(!load_pop_to_root_suspended(&path));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_pop_to_root_preference_fails_closed_to_immediate() {
        let directory =
            std::env::temp_dir().join(format!("xcast-window-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("window-settings.json");
        std::fs::write(&path, br#"{"popToRootType":"unexpected"}"#).unwrap();
        assert!(!load_pop_to_root_suspended(&path));
        std::fs::write(&path, b"not json").unwrap();
        assert!(!load_pop_to_root_suspended(&path));
        std::fs::remove_dir_all(directory).unwrap();
    }
}

fn extension_detail_rows(
    detail: &serde_json::Value,
    prefix: &str,
    focus: Option<&str>,
    scroll: &ScrollHandle,
    control: Option<&std::sync::mpsc::Sender<serde_json::Value>>,
    cx: &mut Context<Launcher>,
) -> Vec<gpui::Div> {
    let colors = theme::palette(cx);
    use markdown::{Block, BlockKind};
    let mut lines: Vec<Block> = Vec::new();
    let mut metadata_rows = Vec::new();
    let sidebar = prefix == "detail-control";
    if let Some(markdown) = detail["markdown"].as_str() {
        lines.extend(markdown::blocks(markdown));
    }
    if let Some(metadata) = detail["metadata"].as_array() {
        for (row_index, row) in metadata.iter().enumerate() {
            if row["kind"] == "separator" {
                metadata_rows.push(div().mx_4().my_2().h(px(1.)).bg(colors.border));
            } else if row["kind"] == "tags" {
                let title = row["title"].as_str().unwrap_or_default().to_owned();
                let items = row["tag_items"].as_array();
                let tags = row["tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(index, tag)| {
                        let item = items.and_then(|items| items.get(index));
                        let text = item
                            .and_then(|item| item["text"].as_str())
                            .or_else(|| tag.as_str())
                            .unwrap_or_default()
                            .to_owned();
                        let color = item
                            .and_then(|item| item["color"].as_str())
                            .and_then(grid_color_rgba);
                        let action = item
                            .and_then(|item| item["action"].as_str())
                            .map(str::to_owned);
                        let chip = accessibility::control(
                            format!("{prefix}:tag:{row_index}:{index}"),
                            focus,
                            scroll,
                        )
                        .id(("metadata-tag", index as u64))
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .h(px(20.))
                        .rounded(px(5.))
                        .text_color(color.map(extension_rgba).unwrap_or(colors.secondary))
                        .bg(color.map(|color| extension_rgba([color[0], color[1], color[2], 0x33])).unwrap_or(colors.badge))
                        .when_some(
                            item.and_then(|item| item["icon_path"].as_str()),
                            |chip, path| {
                                chip.child(
                                    themed_icon(path, colors)
                                        .size(px(16.))
                                        .when(
                                            item.is_some_and(|item| item["icon_mask"] == "circle"),
                                            |image| image.rounded_full(),
                                        )
                                        .when(
                                            item.is_some_and(|item| {
                                                item["icon_mask"] == "roundedRectangle"
                                            }),
                                            |image| image.rounded_md(),
                                        ),
                                )
                            },
                        )
                        .child(text);
                        if let (Some(action), Some(control)) = (action, control.cloned()) {
                            chip.on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |_, _, _, _| {
                                    let _ = control.send(
                                        serde_json::json!({"type":"action", "action_id": action}),
                                    );
                                }),
                            )
                        } else {
                            chip
                        }
                    })
                    .collect::<Vec<_>>();
                metadata_rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .mx_4()
                        .px_2()
                        .py_1()
                        .min_h(px(28.))
                        .rounded_md()
                        .when(!sidebar && row_index % 2 == 0, |row| row.bg(colors.input))
                        .text_size(px(11.))
                        .child(
                            div()
                                .w(gpui::relative(0.3))
                                .flex_shrink_0()
                                .text_color(colors.muted)
                                .child(title),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_wrap()
                                .justify_end()
                                .gap_1()
                                .children(tags),
                        ),
                );
            } else if let Some(title) = row["title"].as_str() {
                let target = (row["kind"] == "link")
                    .then(|| row["target"].as_str().unwrap_or_default().to_owned());
                let text = row["text"].as_str().unwrap_or_default().to_owned();
                let color = row["text_color"]
                    .as_str()
                    .and_then(grid_color_rgba)
                    .map(extension_rgba)
                    .unwrap_or(colors.text);
                let mut value =
                    accessibility::control(format!("{prefix}:metadata:{row_index}"), focus, scroll)
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_1()
                        .text_color(color);
                if let Some(path) = row["icon_path"].as_str() {
                    value = value.child(
                        themed_icon(path, colors)
                            .size(px(16.))
                            .flex_shrink_0()
                            .when(row["icon_mask"] == "circle", |image| image.rounded_full())
                            .when(row["icon_mask"] == "roundedRectangle", |image| {
                                image.rounded_md()
                            }),
                    );
                }
                value = value.child(
                    div()
                        .id(("metadata-value", row_index))
                        .flex_1()
                        .min_w_0()
                        .line_clamp(1)
                        .whitespace_normal()
                        .text_ellipsis()
                        .text_right()
                        .child(text.clone())
                        .tooltip(move |_, cx| cx.new(|_| ExtensionTooltip(text.clone())).into()),
                );
                if let (Some(target), Some(control)) = (target, control.cloned()) {
                    value = value
                        .child("↗")
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(colors.text)
                        .cursor_pointer()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |_, _, _, _| {
                                let _ = control.send(
                                    serde_json::json!({"type":"metadata_link", "target": target}),
                                );
                            }),
                        );
                }
                metadata_rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .mx_4()
                        .px_2()
                        .py_1()
                        .min_h(px(28.))
                        .rounded_md()
                        .when(!sidebar && row_index % 2 == 0, |row| row.bg(colors.input))
                        .text_size(px(11.))
                        .child(
                            div()
                                .w(gpui::relative(if sidebar { 0.48 } else { 0.3 }))
                                .flex_shrink_0()
                                .text_color(colors.muted)
                                .child(title.to_owned()),
                        )
                        .child(value),
                );
            }
        }
    }
    let mut rendered = lines
        .into_iter()
        .enumerate()
        .map(|(block_index, block)| {
            if let BlockKind::Image {
                source,
                width,
                height,
                tint,
            } = &block.kind
            {
                let path =
                    detail["markdown_image_paths"][markdown::image_key(source, *tint)].as_str();
                return if let Some(path) = path {
                    div().px_4().py_2().child(
                        img(std::path::PathBuf::from(path))
                            .w(px(*width as f32))
                            .h(px(*height as f32))
                            .object_fit(ObjectFit::Contain),
                    )
                } else {
                    div()
                        .px_4()
                        .py_2()
                        .text_color(colors.muted)
                        .child(block.text)
                };
            }
            if let BlockKind::TableHeader(cells) | BlockKind::TableRow(cells) = &block.kind {
                let header = matches!(block.kind, BlockKind::TableHeader(_));
                let mut row = div().flex().w_full().px_4();
                for (index, cell) in cells.iter().enumerate() {
                    let highlights = block
                        .table_spans
                        .get(index)
                        .into_iter()
                        .flatten()
                        .map(|span| {
                            let style = gpui::HighlightStyle {
                                font_weight: span.bold.then_some(gpui::FontWeight::BOLD),
                                font_style: span.italic.then_some(gpui::FontStyle::Italic),
                                background_color: span.code.then_some(colors.surface.into()),
                                strikethrough: span
                                    .strike
                                    .then_some(gpui::StrikethroughStyle::default()),
                                ..Default::default()
                            };
                            (span.start..span.end, style)
                        })
                        .collect::<Vec<_>>();
                    let mut cell_content = div().flex().flex_wrap();
                    let cell_links = block.table_links.get(index).cloned().unwrap_or_default();
                    if cell_links.is_empty() {
                        cell_content = cell_content
                            .child(gpui::StyledText::new(cell.clone()).with_highlights(highlights));
                    } else {
                        let mut cursor = 0usize;
                        for (link_index, link) in cell_links.into_iter().enumerate() {
                            let start = link.start.min(cell.len());
                            let end = link.end.min(cell.len()).max(start);
                            if cursor < start {
                                cell_content = cell_content
                                    .child(gpui::StyledText::new(cell[cursor..start].to_owned()));
                            }
                            let target = link.target;
                            let piece = cell[start..end].to_owned();
                            let control_for_link = control.cloned();
                            let child = accessibility::control(
                                format!("{prefix}:table:{block_index}:{index}:{link_index}"),
                                focus,
                                scroll,
                            )
                            .text_color(colors.link)
                            .child(gpui::StyledText::new(piece))
                            .when_some(
                                control_for_link,
                                |child, control| {
                                    child.on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |_, _, _, _| {
                                            let _ = control.send(serde_json::json!({
                                                "type": "metadata_link",
                                                "target": target
                                            }));
                                        }),
                                    )
                                },
                            );
                            cell_content = cell_content.child(child);
                            cursor = end;
                        }
                        if cursor < cell.len() {
                            cell_content = cell_content
                                .child(gpui::StyledText::new(cell[cursor..].to_owned()));
                        }
                    }
                    row = row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .py_2()
                            .border_b_1()
                            .border_color(colors.border)
                            .when(header, |cell| {
                                cell.font_weight(gpui::FontWeight::BOLD).bg(colors.surface)
                            })
                            .child(cell_content),
                    );
                }
                return row;
            }
            let highlights = block
                .spans
                .iter()
                .map(|span| {
                    let style = gpui::HighlightStyle {
                        font_weight: span.bold.then_some(gpui::FontWeight::BOLD),
                        font_style: span.italic.then_some(gpui::FontStyle::Italic),
                        background_color: span.code.then_some(colors.surface.into()),
                        strikethrough: span.strike.then_some(gpui::StrikethroughStyle::default()),
                        ..Default::default()
                    };
                    (span.start..span.end, style)
                })
                .collect::<Vec<_>>();
            let target = block.link;
            // A paragraph may contain several links. Render each link range as
            // its own hit target so activating one never opens the neighbor's URL.
            if !block.links.is_empty() {
                let mut content = div().flex().flex_wrap();
                let mut cursor = 0usize;
                for (link_index, link) in block.links.iter().enumerate() {
                    let start = link.start.min(block.text.len());
                    let end = link.end.min(block.text.len()).max(start);
                    if cursor < start {
                        content = content
                            .child(gpui::StyledText::new(block.text[cursor..start].to_owned()));
                    }
                    let target = link.target.clone();
                    let piece = block.text[start..end].to_owned();
                    let control_for_link = control.cloned();
                    let child = accessibility::control(
                        format!("{prefix}:link:{block_index}:{link_index}"),
                        focus,
                        scroll,
                    )
                    .text_color(colors.link)
                    .child(gpui::StyledText::new(piece))
                    .when_some(control_for_link, |child, control| {
                        child.on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |_, _, _, _| {
                                let _ = control.send(serde_json::json!({
                                    "type": "metadata_link",
                                    "target": target
                                }));
                            }),
                        )
                    });
                    content = content.child(child);
                    cursor = end;
                }
                if cursor < block.text.len() {
                    content = content.child(gpui::StyledText::new(block.text[cursor..].to_owned()));
                }
                return div().px_4().py_2().text_color(colors.text).child(content);
            }
            let row = div()
                .px_4()
                .py_2()
                .when(matches!(block.kind, BlockKind::Code), |row| {
                    row.mx_4().my_1().rounded_md().bg(colors.code).font_family("Menlo").text_size(px(12.))
                })
                .when(matches!(block.kind, BlockKind::Heading(_)), |row| {
                    row.font_weight(gpui::FontWeight::BOLD).text_lg()
                })
                .when(matches!(block.kind, BlockKind::Heading(1)), |row| {
                    row.text_size(px(24.))
                })
                .text_color(if target.is_some() {
                    colors.link
                } else if matches!(block.kind, BlockKind::Quote | BlockKind::Rule) {
                    colors.muted
                } else {
                    colors.text
                })
                .child(gpui::StyledText::new(block.text).with_highlights(highlights));
            if let (Some(target), Some(control)) = (target, control) {
                let control = control.clone();
                row.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |_, _, _, _| {
                        let _ = control
                            .send(serde_json::json!({"type":"metadata_link", "target":target}));
                    }),
                )
            } else {
                row
            }
        })
        .collect::<Vec<_>>();
    if prefix == "detail-control" && !metadata_rows.is_empty() {
        return vec![div().flex().min_h(px(340.)).items_start()
            .child(div().flex_1().min_w_0().py_3().children(rendered))
            .child(div().relative().child(accessibility::frame("metadata"))
                .w(px(270.)).flex_shrink_0().py_3().min_h(px(340.))
                .border_l_1().border_color(colors.divider).children(metadata_rows))];
    }
    let has_markdown = !rendered.is_empty();
    let metadata_count = metadata_rows.len();
    rendered.extend(metadata_rows.into_iter().enumerate().map(|(index, row)| {
        row.when(has_markdown && index == 0, |row| row.mt_auto())
            .when(has_markdown && index + 1 == metadata_count, |row| {
                row.mb_5()
            })
    }));
    rendered
}

struct EmojiSnippetReturn {
    query: String,
    category: Option<String>,
    entries: Vec<Entry>,
    selected: usize,
    local_count: usize,
    ai: xcast_core::emoji_ai::Suggestions,
    ai_mode: bool,
    ai_displayed: bool,
    status: Option<String>,
}

struct Launcher {
    pending_layout: Option<theme::Layout>,
    ai_command_draft: Option<ai_views::CommandDraft>,
    ai_history: ai_history::History,
    ai_generation: Arc<std::sync::atomic::AtomicU64>,
    host_form: Option<HostForm>,
    ax_focus: Option<String>,
    query: String,
    selected: usize,
    entries: Vec<Entry>,
    launcher_usage: HashMap<String, LauncherUsage>,
    launcher_preferences: HashMap<String, xcast_core::LauncherPreference>,
    search_index: xcast_core::SearchIndex,
    hotkeys: Option<launcher_hotkey::Registry>,
    settings_parent: Option<(String, usize)>,
    command_settings_parent: Option<(String, usize)>,
    search_parent: Option<(String, Option<String>)>,
    status: Option<String>,
    toast: Option<serde_json::Value>,
    notification_window: Option<gpui::WindowHandle<Notification>>,
    notification_generation: u64,
    store: Store,
    input: Entity<TextInput>,
    action_input: Entity<TextInput>,
    action_query: String,
    action_panel_was_open: bool,
    results_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
    action_panel_scroll: ScrollHandle,
    mode: Mode,
    extension_control: Option<std::sync::mpsc::Sender<serde_json::Value>>,
    remote_permission: Option<String>,
    extension_root: Option<std::path::PathBuf>,
    extension_icon: Option<PathBuf>,
    extension_generation: u64,
    store_registration_pending: bool,
    sharing_pending: bool,
    sync_pending: bool,
    sync_message: String,
    sync_next: Option<std::time::Instant>,
    extension_depth: usize,
    extension_query: String,
    invalid_date_drafts: HashMap<String, String>,
    // Monotonic host revisions prevent delayed worker snapshots overwriting native input.
    extension_search_revision: u64,
    // Monotonic host revisions prevent delayed worker selection snapshots overwriting native input.
    extension_selection_revision: u64,
    action_selection: usize,
    action_panel_open: bool,
    app_action_pending: bool,
    emoji_preferences: xcast_core::emoji_symbols::EmojiPreferences,
    emoji_preferences_error: Option<String>,
    emoji_menu: Option<EmojiMenu>,
    emoji_category: Option<String>,
    emoji_action_pending: bool,
    emoji_generation: u64,
    emoji_watch_epoch: u64,
    emoji_ai: xcast_core::emoji_ai::Suggestions,
    emoji_ai_mode: bool,
    emoji_ai_displayed: bool,
    emoji_local_count: usize,
    emoji_snippet_return: Option<EmojiSnippetReturn>,
    tag_option_selection: usize,
    dropdown_popup: Option<DropdownPopup>,
    selected_text: Option<String>,
    menu_sessions: HashMap<u64, MenuSession>,
    menu_controls: Arc<Mutex<HashMap<u64, std::sync::mpsc::Sender<serde_json::Value>>>>,
    next_menu_id: u64,
    entry_icons: HashMap<String, Option<String>>,
    entry_icon_pending: HashSet<String>,
    image_paths: HashMap<String, Option<String>>,
    image_pending: HashSet<String>,
    image_cache_dir: std::path::PathBuf,
    currency: currency::Currency,
    file_generation: Arc<std::sync::atomic::AtomicU64>,
    file_preview: file_actions::Preview,
    script_generation: Arc<std::sync::atomic::AtomicU64>,
    container_operation: bool,
    clipboard_watcher: Option<clipboard::Watcher>,
    clipboard_items: Vec<xcast_core::ClipboardItem>,
    clipboard_settings: xcast_core::ClipboardSettings,
    clipboard_confirm_clear: bool,
    clipboard_query: String,
    text_expander: text_expansion::Expander,
    expansion_request: Option<String>,
    expansion_result: Option<String>,
    pop_to_root_suspended: bool,
}

enum HostForm {
    Clipboard,
    Snippet(Option<String>),
    EmojiKeywords { query: String, target: String },
    Docker(String),
    DockerInstall(String),
    DockerUpgrade(String),
    DockerRollback(String),
    DockerDeleteVolume(String, String),
    Script(Entry),
    Hotkey,
    CommandPreferences(Entry),
    Preferences,
    Cloud,
}

#[derive(Clone, Copy)]
enum DropdownPopup {
    Form { field: usize, selected: usize },
    Tag { field: usize, selected: usize },
    Search { selected: usize },
}

struct MenuSession {
    target: String,
    root: PathBuf,
    view: Option<serde_json::Value>,
    tray: Option<TrayIcon>,
}

impl MenuSession {
    fn render(
        &mut self,
        id: u64,
        remote_paths: &HashMap<String, Option<String>>,
        cache_dir: &Path,
    ) -> Result<Vec<String>> {
        let Some(view) = self.view.as_mut() else {
            return Ok(Vec::new());
        };
        let mut requests = Vec::new();
        prepare_extension_icons(view, &self.root, remote_paths, &mut requests, cache_dir);
        let menu = Menu::new();
        append_menu_items(
            view["items"].as_array().map(Vec::as_slice).unwrap_or(&[]),
            id,
            &menu,
            &|item| menu.append(item),
        )?;
        if let Some(tray) = self.tray.as_ref() {
            tray.set_menu(Some(Box::new(menu)));
            tray.set_title(Some(menu_bar_title(view)));
            tray.set_tooltip(Some(view["tooltip"].as_str().unwrap_or_default()))?;
            tray.set_icon_with_as_template(
                tray_icon(&view["icon_path"]),
                tray_icon_is_template(view),
            )?;
        } else {
            let builder = TrayIconBuilder::new()
                .with_title(menu_bar_title(view))
                .with_tooltip(view["tooltip"].as_str().unwrap_or_default())
                .with_menu(Box::new(menu));
            let builder = if let Some(icon) = tray_icon(&view["icon_path"]) {
                builder
                    .with_icon(icon)
                    .with_icon_as_template(tray_icon_is_template(view))
            } else {
                builder
            };
            self.tray = Some(builder.build()?);
        }
        Ok(requests)
    }
}

#[derive(Clone, Copy)]
enum ClipboardAction {
    Copy,
    Paste,
    Pin,
    Delete,
    Clear,
    Toggle,
    Retention,
}

impl Drop for Launcher {
    fn drop(&mut self) {
        self.ai_generation.fetch_add(1, Ordering::Relaxed);
        self.script_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.file_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(&self.image_cache_dir);
    }
}

impl Launcher {
    fn current_actions(&self) -> serde_json::Value {
        match &self.mode {
            Mode::ExtensionView { view, .. } => extension_actions(view, self.selected).clone(),
            Mode::EmojiSearch => self.emoji_actions(),
            Mode::FileSearch => self.entries.get(self.selected).map(|_| serde_json::json!([
                {"id":"open", "title":crate::i18n::text("Open File"), "shortcut":{"modifiers":[],"key":"enter"}},
                {"id":"reveal", "title":crate::i18n::text("Show in Finder"), "shortcut":{"modifiers":["cmd"],"key":"enter"}},
                {"id":"quick_look", "title":crate::i18n::text("Quick Look")},
            ])).unwrap_or_else(|| serde_json::json!([])),
            Mode::Search => self.entries.get(self.selected).map(|entry| {
                let favorite = self.launcher_usage.get(&entry.id).is_some_and(|usage| usage.favorite);
                let mut actions = vec![
                    serde_json::json!({"id":"open", "title":launcher_primary_action(entry.kind), "shortcut":{"modifiers":[],"key":"enter"}}),
                    serde_json::json!({"id":"favorite", "title":crate::i18n::text(if favorite {"Remove from Favorites"} else {"Add to Favorites"}), "section_title":"Organize"}),
                    serde_json::json!({"id":"preferences", "title":crate::i18n::text("Configure Alias & Shortcut")}),
                ];
                if matches!(entry.kind, EntryKind::Application | EntryKind::File) {
                    actions.push(serde_json::json!({"id":"reveal", "title":crate::i18n::text("Show in Finder")}));
                }
                if entry.kind == EntryKind::Application {
                    actions.push(serde_json::json!({"id":"hide_app", "title":crate::i18n::text("Hide Application")}));
                    actions.push(serde_json::json!({"id":"quit_app", "title":crate::i18n::text("Quit Application")}));
                }
                if matches!(entry.kind, EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note) {
                    actions.push(serde_json::json!({"id":"edit", "title":crate::i18n::text("Edit"), "shortcut":{"modifiers":["cmd"],"key":"e"}}));
                    if entry.kind == EntryKind::Snippet {
                        actions.push(serde_json::json!({"id":"keyword", "title":crate::i18n::text("Set Snippet Keyword"), "shortcut":{"modifiers":["cmd","shift"],"key":"k"}}));
                    }
                    actions.push(serde_json::json!({"id":"delete", "title":crate::i18n::text("Delete"), "style":"destructive", "shortcut":{"modifiers":["cmd"],"key":"d"}}));
                }
                serde_json::Value::Array(actions)
            }).unwrap_or_else(|| serde_json::json!([])),
            _ => serde_json::json!([]),
        }
    }

    fn emoji_actions(&self) -> serde_json::Value {
        use xcast_core::emoji_symbols::EmojiPrimaryAction;
        if self.emoji_menu == Some(EmojiMenu::Category) {
            let mut items = vec![serde_json::json!({"id":"category:0", "title":i18n::text("All Categories")})];
            items.extend(xcast_core::emoji_symbols::categories().iter().enumerate().map(|(index, category)| serde_json::json!({"id":format!("category:{}", index + 1), "title":category})));
            return serde_json::Value::Array(items);
        }
        if self.emoji_menu == Some(EmojiMenu::Columns) {
            return serde_json::Value::Array((6..=10).map(|n| serde_json::json!({"id":format!("columns:{n}"), "title":format!("{n}")})).collect());
        }
        let settings_actions = || vec![
            serde_json::json!({"id":"emoji_ai_toggle", "title":i18n::text(if self.emoji_preferences.ai_results { "Disable AI Suggestions" } else { "Enable AI Suggestions (sends searches to your configured AI provider)" })}),
            serde_json::json!({"id":"emoji_ai_save_toggle", "title":i18n::text(if self.emoji_preferences.save_ai_keywords { "Save AI-generated keywords: On" } else { "Save AI-generated keywords: Off" })}),
        ];
        let Some(entry) = self.entries.get(self.selected) else { return serde_json::Value::Array(settings_actions()); };
        if let Some(menu) = self.emoji_menu {
            return match menu {
                EmojiMenu::CopyTone | EmojiMenu::PasteTone => serde_json::Value::Array(emoji_tone_choices(&entry.target).iter().enumerate().map(|(index, item)| serde_json::json!({"id":format!("variant:{index}"), "title":format!("{}  {}", item.value, i18n::text(emoji_tone_label(&item.value)))})).collect()),
                EmojiMenu::DefaultTone => serde_json::Value::Array(["Default", "Light", "Medium-Light", "Medium", "Medium-Dark", "Dark"].iter().enumerate().map(|(index, title)| serde_json::json!({"id":format!("default-tone:{index}"), "title":i18n::text(title)})).collect()),
                EmojiMenu::Category | EmojiMenu::Columns => unreachable!(),
                EmojiMenu::PrimaryAction => serde_json::json!([{"id":"primary:paste", "title":i18n::text("Paste")}, {"id":"primary:copy", "title":i18n::text("Copy to Clipboard")}]),
            };
        }
        let copy_first = self.emoji_preferences.primary_action == EmojiPrimaryAction::Copy;
        let primary = if copy_first { "copy_emoji" } else { "paste_emoji" };
        let secondary = if copy_first { "paste_emoji" } else { "copy_emoji" };
        let title = |id| i18n::text(if id == "copy_emoji" { "Copy to Clipboard" } else { "Paste into Previous Application" });
        let mut actions = vec![
            serde_json::json!({"id":primary,"title":title(primary),"shortcut":{"modifiers":[],"key":"enter"}}),
            serde_json::json!({"id":secondary,"title":title(secondary),"shortcut":{"modifiers":["cmd"],"key":"enter"}}),
            serde_json::json!({"id":"paste_keep_emoji","title":i18n::text("Paste and Keep Window Open"),"shortcut":{"modifiers":["alt"],"key":"enter"}}),
            serde_json::json!({"id":"pin_emoji","title":i18n::text(if self.emoji_preferences.favorites.contains(&entry.target) {"Unpin"} else {"Pin"}),"shortcut":{"modifiers":["cmd"],"key":"."}}),
        ];
        if emoji_tone_choices(&entry.target).len() > 1 {
            actions.push(serde_json::json!({"id":"paste_tone", "title":i18n::text("Paste with Skin Tone"),"shortcut":{"modifiers":["cmd","opt"],"key":"v"}}));
            actions.push(serde_json::json!({"id":"copy_tone", "title":i18n::text("Copy with Skin Tone"),"shortcut":{"modifiers":["cmd","opt"],"key":"c"}}));
        }
        actions.push(serde_json::json!({"id":"emoji_copy_section", "title":i18n::text("Copy All Emojis from Section"), "shortcut":{"modifiers":["ctrl","cmd"],"key":"c"}}));
        actions.push(serde_json::json!({"id":"emoji_snippet", "title":i18n::text("Save as Snippet"), "shortcut":{"modifiers":["cmd"],"key":"s"}}));
        actions.push(serde_json::json!({"id":"emoji_keywords", "title":i18n::text("Edit Custom Keywords"), "shortcut":{"modifiers":["cmd"],"key":"e"}}));
        actions.push(serde_json::json!({"id":"default_tone", "title":i18n::text("Default Skin Tone")}));
        actions.push(serde_json::json!({"id":"primary_action", "title":i18n::text("Primary Action")}));
        actions.push(serde_json::json!({"id":"emoji_category", "title":i18n::text("Category")}));
        actions.push(serde_json::json!({"id":"emoji_columns", "title":i18n::text("Grid Columns")}));
        actions.push(serde_json::json!({"id":"copy_unicode", "title":i18n::text("Copy Unicode"), "shortcut":{"modifiers":["cmd","opt","shift"],"key":"c"}}));
        actions.extend(settings_actions());
        serde_json::Value::Array(actions)
    }

    fn emoji_open_menu(&mut self, menu: EmojiMenu, cx: &mut Context<Self>) {
        self.emoji_menu = Some(menu);
        self.action_panel_open = true;
        self.action_selection = 0;
        self.action_query.clear();
        self.action_input.update(cx, |input, cx| input.set_text("", cx));
        self.action_panel_scroll.scroll_to_item(0);
        cx.notify();
    }

    fn emoji_loading_selected(&self) -> bool {
        emoji_loading_selected(self.emoji_ai.loading(), self.selected, self.entries.len())
    }

    fn emoji_move_selection(&mut self, key: &str) {
        let previous = self.selected;
        let count = self.entries.len() + usize::from(self.emoji_ai.loading());
        self.selected = emoji_grid_move(self.selected, count, self.emoji_local_count, usize::from(self.emoji_preferences.grid_columns), key);
        if self.selected != previous { self.notify_item_selection(); }
    }

    fn open_emoji_keywords(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.emoji_loading_selected() { return Ok(()); }
        let entry = self.entries.get(self.selected).context("No emoji or symbol selected")?.clone();
        let preferences = self.store.emoji_preferences()?;
        let keywords = preferences.custom_keywords.get(&entry.target).cloned().unwrap_or_default();
        let query = self.query.clone();
        self.set_host_form(HostForm::EmojiKeywords { query, target: entry.target.clone() }, Mode::ExtensionView {
            title: format!("{}  {}", entry.target, entry.title),
            view: serde_json::json!({"kind":"form", "xcastEmojiKeywords":true, "fields":[
                {"id":"keywords", "kind":"textfield", "title":i18n::text("Custom Keywords"), "value":keywords, "placeholder":i18n::text("Add words to find this emoji")},
                {"kind":"description", "text":i18n::text("Saved locally. Clear the field to remove custom keywords.")}
            ], "actions":[{"id":"save", "title":i18n::text("Save")}, {"id":"cancel", "title":i18n::text("Cancel")}]})
        }, &keywords, "Custom Keywords", cx);
        Ok(())
    }

    fn return_to_emoji(&mut self, query: &str, target: &str, cx: &mut Context<Self>) {
        self.set_mode(Mode::EmojiSearch, query, "Search emoji and symbols", cx);
        self.refresh_emoji(query, cx);
        self.selected = self.entries.iter().position(|entry| entry.target == target).unwrap_or(0);
        self.results_scroll.scroll_to_item(emoji_grid_scroll_index(self.selected, self.emoji_local_count, usize::from(self.emoji_preferences.grid_columns), self.emoji_ai_mode));
        cx.notify();
    }

    fn emoji_set_columns(&mut self, columns: u8, cx: &mut Context<Self>) -> Result<()> {
        let mut preferences = self.store.emoji_preferences()?;
        preferences.grid_columns = columns.clamp(6, 10);
        self.store.set_emoji_preferences(&preferences)?;
        self.emoji_preferences = preferences; self.emoji_preferences_error = None;
        self.emoji_generation = self.emoji_generation.wrapping_add(1);
        self.results_scroll.scroll_to_item(emoji_grid_scroll_index(self.selected, self.emoji_local_count, usize::from(self.emoji_preferences.grid_columns), self.emoji_ai_mode));
        cx.notify(); Ok(())
    }

    fn emoji_toggle_pin(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.emoji_loading_selected() { return Ok(()); }
        let value = self.entries.get(self.selected).context("No emoji or symbol selected")?.target.clone();
        let mut preferences = self.store.emoji_preferences()?;
        if let Some(index) = preferences.favorites.iter().position(|item| item == &value) { preferences.favorites.remove(index); }
        else { preferences.favorites.push(value.clone()); }
        self.store.set_emoji_preferences(&preferences)?;
        self.emoji_preferences = preferences;
        self.emoji_preferences_error = None;
        self.emoji_generation = self.emoji_generation.wrapping_add(1);
        let query = self.query.clone();
        self.refresh_emoji(&query, cx);
        self.results_scroll.scroll_to_item(emoji_grid_scroll_index(self.selected, self.emoji_local_count, usize::from(self.emoji_preferences.grid_columns), self.emoji_ai_mode));
        cx.notify();
        Ok(())
    }

    fn toggle_action_panel(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch | Mode::ExtensionView { .. }) { return; }
        self.action_panel_open = !self.action_panel_open;
        self.emoji_menu = None;
        self.ax_focus = None;
        if self.action_panel_open {
            if matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch) {
                self.action_selection = 0;
            }
            self.action_query.clear();
            self.action_input.update(cx, |input, cx| input.set_text("", cx));
            let index = action_panel_scroll_index(&self.current_actions(), self.action_selection, "");
            self.action_panel_scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    fn watch_emoji_ai(&mut self, select_first: bool, cx: &mut Context<Self>) {
        let request_query = self.emoji_ai.query().to_owned();
        let epoch = self.emoji_watch_epoch;
        cx.spawn(async move |this, cx| loop {
            Timer::after(Duration::from_millis(40)).await;
            let keep_waiting = this.update(cx, |launcher, cx| {
                if !matches!(launcher.mode, Mode::EmojiSearch) || launcher.emoji_watch_epoch != epoch || launcher.emoji_ai.query() != request_query { return false; }
                if launcher.emoji_ai.poll() {
                    let query = launcher.query.clone();
                    launcher.refresh_emoji(&query, cx);
                    if select_first && launcher.emoji_ai_displayed && !launcher.action_panel_open {
                        launcher.selected = launcher.emoji_local_count;
                        launcher.notify_item_selection();
                    }
                    cx.notify();
                }
                launcher.emoji_ai.loading()
            }).unwrap_or(false);
            if !keep_waiting { break; }
        }).detach();
    }

    fn copy_emoji_section(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.emoji_loading_selected() { return Ok(()); }
        if self.emoji_action_pending { return Ok(()); }
        let value = emoji_section_text(&self.entries, self.selected, self.emoji_local_count).context("No emoji section selected")?;
        let generation = self.emoji_generation;
        self.emoji_action_pending = true;
        self.status = Some(i18n::text("Copying…"));
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move {
                clipboard::request(&serde_json::json!({"method":"write", "text":value})).map(|_| ()).map_err(|error| error.to_string())
            }).await;
            let _ = this.update(cx, |launcher, cx| {
                launcher.emoji_action_pending = false;
                let current = matches!(launcher.mode, Mode::EmojiSearch) && launcher.emoji_generation == generation;
                match result {
                    Ok(()) => {
                        if current { cx.hide(); }
                        launcher.show_notification(serde_json::json!({"type":"hud", "title":i18n::text("Copied to clipboard")}), cx);
                    }
                    Err(error) if current => launcher.status = Some(format!("Clipboard write failed: {error}")),
                    Err(_) => {}
                }
                cx.notify();
            });
        }).detach();
        Ok(())
    }

    fn begin_emoji_snippet(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.emoji_loading_selected() { return Ok(()); }
        let entry = self.entries.get(self.selected).context("No emoji or symbol selected")?.clone();
        let is_ai = emoji_selection_is_ai(self.selected, self.emoji_local_count, self.entries.len());
        let name = if is_ai { entry.target.clone() } else { entry.title.clone() };
        self.emoji_watch_epoch = self.emoji_watch_epoch.wrapping_add(1);
        self.emoji_snippet_return = Some(EmojiSnippetReturn {
            query: self.query.clone(), category: self.emoji_category.clone(), entries: self.entries.clone(),
            selected: self.selected, local_count: self.emoji_local_count, ai: std::mem::take(&mut self.emoji_ai),
            ai_mode: self.emoji_ai_mode, ai_displayed: self.emoji_ai_displayed, status: self.status.clone(),
        });
        self.begin_create_prefilled(EntryKind::Snippet, name, entry.target, cx);
        Ok(())
    }

    fn return_to_emoji_snippet_parent(&mut self, cx: &mut Context<Self>) {
        let Some(parent) = self.emoji_snippet_return.take() else { return; };
        self.set_mode(Mode::EmojiSearch, &parent.query, "Search emoji and symbols", cx);
        self.query = parent.query;
        self.emoji_category = parent.category;
        self.entries = parent.entries;
        self.selected = parent.selected;
        self.emoji_local_count = parent.local_count;
        self.emoji_ai = parent.ai;
        self.emoji_ai_mode = parent.ai_mode;
        self.emoji_ai_displayed = parent.ai_displayed;
        self.status = parent.status;
        self.notify_item_selection();
        if self.emoji_ai.loading() { self.watch_emoji_ai(false, cx); }
        cx.notify();
    }

    fn refresh_emoji(&mut self, query: &str, cx: &mut Context<Self>) {
        let loading_selected = self.emoji_loading_selected();
        let mut request_started = false;
        if self.query != query {
            self.emoji_generation = self.emoji_generation.wrapping_add(1);
            self.emoji_ai.clear();
            self.emoji_ai_mode = false;
        }
        self.query = query.to_owned();
        let local = xcast_core::emoji_symbols::search_in_category_locale(query, 500, &self.emoji_preferences, self.emoji_category.as_deref(), i18n::emoji_locale());
        let use_ai = emoji_ai_should_request(self.emoji_preferences.ai_results, query, self.input.read(cx).is_composing(), local.is_empty(), self.emoji_ai_mode);
        if use_ai {
            self.emoji_ai_mode = true;
            let previous = self.emoji_ai.query().to_owned();
            let was_loading = self.emoji_ai.loading();
            self.emoji_ai.request(query);
            if self.emoji_ai.loading() && (!was_loading || previous != self.emoji_ai.query()) {
                request_started = true;
                self.emoji_watch_epoch = self.emoji_watch_epoch.wrapping_add(1);
                self.watch_emoji_ai(true, cx);
            }
        } else {
            self.emoji_ai.clear();
        }
        let ai_values = self.emoji_ai.values();
        let ai_items = emoji_ai_catalog_entries(ai_values);
        self.emoji_ai_displayed = use_ai && !ai_items.is_empty();
        let selected = self.entries.get(self.selected).map(|entry| entry.id.clone());
        self.emoji_local_count = local.len();
        self.entries = local.into_iter().map(|item| (item, false)).chain(ai_items.into_iter().filter(|_| use_ai).map(|item| (item, true)))
            .map(|(item, ai)| Entry { id: format!("{}:{}", if ai { "emoji-ai" } else { "emoji" }, item.value), kind: EntryKind::Command, title: i18n::emoji_name(item).to_owned(), subtitle: item.category.clone(), target: item.value.clone() }).collect();
        self.selected = selected.and_then(|id| self.entries.iter().position(|entry| entry.id == id)).unwrap_or(0);
        if self.emoji_ai.loading() && (request_started || loading_selected) { self.selected = self.entries.len(); }
        self.results_scroll.scroll_to_item(emoji_grid_scroll_index(self.selected, self.emoji_local_count, usize::from(self.emoji_preferences.grid_columns), self.emoji_ai_mode));
        self.status = Some(if let Some(error) = &self.emoji_preferences_error { format!("Emoji preferences could not be loaded: {error}") }
            else if use_ai && self.emoji_ai.loading() { i18n::text("Loading AI suggestions…") }
            else if use_ai && self.emoji_ai.error().is_some() { format!("{}: {}", i18n::text("AI suggestions unavailable"), self.emoji_ai.error().unwrap_or_default()) }
            else if self.emoji_ai_displayed { i18n::text("AI suggestions") }
            else if use_ai { i18n::text("No AI suggestions") }
            else if self.emoji_preferences.ai_results && !query.trim().is_empty() { i18n::text("AI suggestions send your search to your configured AI provider. Tab generates new suggestions.") }
            else { "Offline catalog · up to 500 results".into() });
    }

    fn toggle_emoji_ai(&mut self, save_keywords: bool, cx: &mut Context<Self>) -> Result<()> {
        let mut preferences = self.store.emoji_preferences()?;
        if save_keywords { preferences.save_ai_keywords = !preferences.save_ai_keywords; }
        else { preferences.ai_results = !preferences.ai_results; }
        self.store.set_emoji_preferences(&preferences)?;
        self.emoji_preferences = preferences;
        self.emoji_preferences_error = None;
        if !save_keywords {
            self.emoji_ai.clear();
            self.emoji_ai_mode = false;
            let query = self.query.clone();
            self.refresh_emoji(&query, cx);
        }
        cx.notify();
        Ok(())
    }

    fn record_emoji_use(&mut self, value: &str) {
        match self.store.record_launcher_use(&format!("emoji:{value}")).and_then(|_| self.store.launcher_usage()) {
            Ok(usage) => self.launcher_usage = usage,
            Err(error) => self.status = Some(format!("Emoji usage could not be saved or refreshed: {error}")),
        }
    }

    fn configure_inline_emoji(&mut self, cx: &mut Context<Self>) {
        let enabled = inline_emoji_enabled(&self.mode, self.selected, self.extension_control.is_some());
        let prefs = self.emoji_preferences.clone();
        let usage = self.launcher_usage.clone();
        self.input.update(cx, |input, cx| input.configure_inline_emoji(enabled, prefs, usage, cx));
    }

    fn emoji_action(&mut self, action: EmojiAction, value: Option<String>, cx: &mut Context<Self>) -> Result<()> {
        if self.emoji_loading_selected() { return Ok(()); }
        let paste = matches!(action, EmojiAction::Paste | EmojiAction::PasteKeepOpen);
        if self.emoji_action_pending {
            self.status = Some("Another clipboard action is in progress".into());
            cx.notify();
            return Ok(());
        }
        let save_ai_keyword = emoji_selection_is_ai(self.selected, self.emoji_local_count, self.entries.len()) && action != EmojiAction::CopyUnicode;
        let value = match value { Some(value) => value, None => self.entries.get(self.selected).context("No emoji or symbol selected")?.target.clone() };
        let clipboard_value = if action == EmojiAction::CopyUnicode { xcast_core::emoji_symbols::unicode_codepoints(&value) } else { value.clone() };
        let target = if paste { Some(clipboard::require_paste_target()?) } else { None };
        let generation = self.emoji_generation;
        let query = self.query.clone();
        self.emoji_action_pending = true;
        self.status = Some(if paste { "Pasting…" } else { "Copying…" }.into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (status, did_paste, succeeded, value) = cx.background_executor().spawn(async move {
                let mut did_paste = false;
                let status = match clipboard::request(&serde_json::json!({"method":"write", "text":clipboard_value})) {
                    Err(error) => format!("Clipboard write failed: {error}"),
                    Ok(_) => match target {
                        None => "Copied to clipboard".into(),
                        Some(pid) => {
                            let result = if action == EmojiAction::PasteKeepOpen { clipboard::paste_keep_open_to_captured_target(pid) } else { clipboard::paste_to_captured_target(pid).map(|()| None) };
                            let (status, dispatched) = emoji_paste_result(result);
                            did_paste = dispatched;
                            status
                        },
                    },
                };
                let succeeded = if paste { did_paste } else { status == "Copied to clipboard" };
                (status, did_paste, succeeded, value)
            }).await;
            let _ = this.update(cx, |launcher, cx| {
                launcher.emoji_action_pending = false;
                if matches!(launcher.mode, Mode::EmojiSearch) && launcher.emoji_generation == generation && launcher.query == query {
                    launcher.status = Some(status);
                } else if did_paste && action == EmojiAction::Paste {
                    cx.activate(true);
                }
                if succeeded {
                    let action_status = launcher.status.clone();
                    launcher.record_emoji_use(&value);
                    if launcher.status != action_status {
                        if let Some(status) = action_status {
                            if let Some(warning) = launcher.status.take() {
                                launcher.status = Some(format!("{status}. {warning}"));
                            }
                        }
                    }
                    if save_ai_keyword {
                        match save_emoji_ai_keyword_and_reload(&launcher.store, &mut launcher.emoji_preferences, &value, &query) {
                            Ok(true) if matches!(launcher.mode, Mode::EmojiSearch) && launcher.emoji_generation == generation && launcher.query == query => {
                                let status = launcher.status.clone();
                                launcher.refresh_emoji(&query, cx);
                                launcher.status = status;
                            }
                            Ok(_) => {}
                            Err(error) => {
                                let warning = format!("AI keyword could not be saved or refreshed: {error}");
                                launcher.status = Some(match launcher.status.take() {
                                    Some(status) => format!("{status}. {warning}"),
                                    None => warning,
                                });
                            }
                        }
                    }
                }
                if succeeded && action == EmojiAction::Copy {
                    if matches!(launcher.mode, Mode::EmojiSearch) && launcher.emoji_generation == generation && launcher.query == query { cx.hide(); }
                    launcher.show_notification(serde_json::json!({"type":"hud", "title":i18n::text("Copied to clipboard")}), cx);
                }
                cx.notify();
            });
        }).detach();
        Ok(())
    }

    fn run_file_action(&mut self, path: PathBuf, action: file_actions::FileAction, cx: &mut Context<Self>) {
        let generation = self.file_generation.load(Ordering::Relaxed);
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { file_actions::perform(action, &path) }).await;
            let _ = this.update(cx, |launcher, cx| {
                if matches!(launcher.mode, Mode::FileSearch) && launcher.file_generation.load(Ordering::Relaxed) == generation {
                    let label = match action { file_actions::FileAction::Open => "Open", file_actions::FileAction::Reveal => "Reveal" };
                    launcher.status = result.err().map(|error| format!("{label} failed: {error}"));
                    cx.notify();
                }
            });
        }).detach();
    }

    fn submit_launcher_action(&mut self, index: usize, cx: &mut Context<Self>) -> Result<()> {
        let actions = self.current_actions();
        let Some(id) = actions[index]["id"].as_str() else { return Ok(()); };
        if matches!(self.mode, Mode::EmojiSearch) && self.emoji_menu == Some(EmojiMenu::Category) {
          if let Some(index) = id.strip_prefix("category:").and_then(|n| n.parse::<usize>().ok()) {
            self.emoji_category = if index == 0 { None } else { Some(xcast_core::emoji_symbols::categories().get(index - 1).context("Invalid category")?.to_string()) };
            self.emoji_menu = None; self.action_panel_open = false; self.emoji_generation = self.emoji_generation.wrapping_add(1);
            let query = self.query.clone(); self.refresh_emoji(&query, cx); cx.notify(); return Ok(());
          }
        }
        if matches!(self.mode, Mode::EmojiSearch) && self.emoji_menu == Some(EmojiMenu::Columns) {
          if let Some(columns) = id.strip_prefix("columns:").and_then(|n| n.parse::<u8>().ok()) {
            self.emoji_menu = None; self.action_panel_open = false; self.emoji_set_columns(columns, cx)?; return Ok(());
          }
        }
        if matches!(self.mode, Mode::EmojiSearch) && matches!(id, "emoji_ai_toggle" | "emoji_ai_save_toggle") {
            self.action_panel_open = false;
            self.emoji_menu = None;
            self.toggle_emoji_ai(id == "emoji_ai_save_toggle", cx)?;
            return Ok(());
        }
        let Some(entry) = self.entries.get(self.selected).cloned() else { return Ok(()); };
        self.action_panel_open = false;
        self.action_selection = 0;
        if matches!(self.mode, Mode::EmojiSearch) {
            let menu = self.emoji_menu.take();
            if let Some(index) = id.strip_prefix("variant:").and_then(|n| n.parse::<usize>().ok()) {
                let value = emoji_tone_choices(&entry.target).get(index).context("Invalid skin tone")?.value.clone();
                return self.emoji_action(if menu == Some(EmojiMenu::PasteTone) { EmojiAction::Paste } else { EmojiAction::Copy }, Some(value), cx);
            }
            if let Some(index) = id.strip_prefix("default-tone:").and_then(|n| n.parse::<usize>().ok()) {
                use xcast_core::emoji_symbols::SkinTone;
                let tones = [None, Some(SkinTone::Light), Some(SkinTone::MediumLight), Some(SkinTone::Medium), Some(SkinTone::MediumDark), Some(SkinTone::Dark)];
                let mut prefs = self.store.emoji_preferences()?;
                prefs.default_skin_tone = *tones.get(index).context("Invalid skin tone")?;
                self.store.set_emoji_preferences(&prefs)?;
                self.emoji_preferences = prefs;
                self.emoji_preferences_error = None;
                self.emoji_generation = self.emoji_generation.wrapping_add(1);
                let query = self.query.clone(); self.refresh_emoji(&query, cx);
                cx.notify(); return Ok(());
            }
            if id == "primary:paste" || id == "primary:copy" {
                let mut prefs = self.store.emoji_preferences()?;
                prefs.primary_action = if id == "primary:paste" { xcast_core::emoji_symbols::EmojiPrimaryAction::Paste } else { xcast_core::emoji_symbols::EmojiPrimaryAction::Copy };
                self.store.set_emoji_preferences(&prefs)?; self.emoji_preferences = prefs; self.emoji_preferences_error = None;
                self.emoji_generation = self.emoji_generation.wrapping_add(1);
                cx.notify(); return Ok(());
            }
        }
        match id {
            "open" => self.launch(cx)?,
            "favorite" => {
                let usage = self.launcher_usage.entry(entry.id.clone()).or_default();
                let favorite = !usage.favorite;
                self.store.set_launcher_favorite(&entry.id, favorite)?;
                usage.favorite = favorite;
                self.refresh();
                self.selected = self.entries.iter().position(|item| item.id == entry.id).unwrap_or(0);
                self.results_scroll.scroll_to_item(self.selected);
            }
            "copy_emoji" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_action(EmojiAction::Copy, None, cx)?,
            "copy_unicode" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_action(EmojiAction::CopyUnicode, None, cx)?,
            "paste_emoji" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_action(EmojiAction::Paste, None, cx)?,
            "paste_keep_emoji" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_action(EmojiAction::PasteKeepOpen, None, cx)?,
            "pin_emoji" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_toggle_pin(cx)?,
            "copy_tone" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_open_menu(EmojiMenu::CopyTone, cx),
            "paste_tone" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_open_menu(EmojiMenu::PasteTone, cx),
            "default_tone" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_open_menu(EmojiMenu::DefaultTone, cx),
            "primary_action" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_open_menu(EmojiMenu::PrimaryAction, cx),
            "emoji_keywords" if matches!(self.mode, Mode::EmojiSearch) => self.open_emoji_keywords(cx)?,
            "emoji_snippet" if matches!(self.mode, Mode::EmojiSearch) => self.begin_emoji_snippet(cx)?,
            "emoji_copy_section" if matches!(self.mode, Mode::EmojiSearch) => self.copy_emoji_section(cx)?,
            "emoji_category" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_open_menu(EmojiMenu::Category, cx),
            "emoji_columns" if matches!(self.mode, Mode::EmojiSearch) => self.emoji_open_menu(EmojiMenu::Columns, cx),
            "reveal" if matches!(self.mode, Mode::FileSearch) => self.run_file_action(PathBuf::from(&entry.target), file_actions::FileAction::Reveal, cx),
            "reveal" => { Command::new("/usr/bin/open").arg("-R").arg(&entry.target).spawn()?; }
            "quick_look" if matches!(self.mode, Mode::FileSearch) => {
                let receiver = self.file_preview.toggle(PathBuf::from(&entry.target)).map_err(anyhow::Error::msg)?;
                let generation = self.file_generation.load(Ordering::Relaxed);
                cx.spawn(async move |this, cx| loop {
                    match receiver.try_recv() {
                        Ok(result) => {
                            let _ = this.update(cx, |launcher, cx| {
                                if matches!(launcher.mode, Mode::FileSearch) && launcher.file_generation.load(Ordering::Relaxed) == generation {
                                    launcher.status = result.err().map(|error| format!("Quick Look failed: {error}"));
                                    cx.notify();
                                }
                            });
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                        Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(30)).await; }
                    }
                }).detach();
            }
            "hide_app" | "quit_app" => {
                if self.app_action_pending { self.status = Some("An application action is already in progress".into()); return Ok(()); }
                self.app_action_pending = true;
                self.status = Some("Checking running applications…".into());
                let action = if id == "hide_app" { app_actions::Action::Hide } else { app_actions::Action::Quit };
                let instances = app_actions::snapshot();
                let target = entry.target.clone();
                cx.spawn(async move |this, cx| {
                    let matches = cx.background_executor().spawn(async move { app_actions::matching(&target, instances) }).await;
                    let _ = this.update(cx, |launcher, cx| {
                        let result = matches.and_then(|instances| app_actions::perform(instances, action));
                        launcher.app_action_pending = false;
                        launcher.status = result.err().map(|error| format!("Action failed: {error}"));
                        cx.notify();
                    });
                }).detach();
            },
            "preferences" => self.open_command_preferences(entry, cx),
            "edit" => self.begin_edit(cx),
            "keyword" => self.begin_snippet_keyword(cx)?,
            "delete" => self.begin_delete(cx),
            _ => {}
        }
        Ok(())
    }

    fn mode_label(&self) -> String {
        let label = match &self.mode {
            Mode::Search => "Search".to_owned(),
            Mode::FileSearch => "Search Files · Spotlight".to_owned(),
            Mode::EmojiSearch => "Search Emoji & Symbols · Offline catalog".to_owned(),
            Mode::ClipboardHistory => "Clipboard History · local only".to_owned(),
            Mode::TextExpansion => "Text Expansion · excluded applications".to_owned(),
            Mode::SnippetKeyword { title, .. } => crate::i18n::text(&format!("Snippet keyword · {title}")),
            Mode::Arguments {
                entry,
                fields,
                selected,
                ..
            } => crate::i18n::text(&format!(
                "{} · argument {}/{} · {}",
                entry.title,
                selected + 1,
                fields.len(),
                fields[*selected].name
            )),
            Mode::Note { id, field, .. } => crate::i18n::text(&format!(
                "{} Note · {}",
                if id.is_some() { crate::i18n::text("Edit") } else { crate::i18n::text("New") },
                if *field == NoteField::Title {
                    crate::i18n::text("title")
                } else {
                    crate::i18n::text("body")
                }
            )),
            Mode::ExtensionView { title, view } => return extension_heading(title, view),
            Mode::Name { kind, id, .. } => crate::i18n::text(&format!(
                "{} {} · name",
                if id.is_some() { crate::i18n::text("Edit") } else { crate::i18n::text("New") },
                if *kind == EntryKind::Quicklink {
                    crate::i18n::text("Quicklink")
                } else {
                    crate::i18n::text("Snippet")
                }
            )),
            Mode::Value { kind, id, .. } => crate::i18n::text(&format!(
                "{} {} · {}",
                if id.is_some() { crate::i18n::text("Edit") } else { crate::i18n::text("New") },
                if *kind == EntryKind::Quicklink {
                    crate::i18n::text("Quicklink")
                } else {
                    crate::i18n::text("Snippet")
                },
                if *kind == EntryKind::Quicklink {
                    "URL".to_owned()
                } else {
                    crate::i18n::text("text")
                }
            )),
            Mode::ConfirmDelete { title, .. } => crate::i18n::text(&format!("Delete {title}?")),
        };
        i18n::text(&label)
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.control && event.keystroke.modifiers.alt {
            return;
        }
        if window_lifecycle::reserved(&event.keystroke) { return; }
        let previous_ax_focus = self.ax_focus.take();
        if let Some(slot) = notification::shortcut_slot(&event.keystroke) {
            if let (Some(toast), Some(control)) = (&self.toast, &self.extension_control) {
                if toast[format!("{slot}Action")]["title"].is_string() {
                    let _ = control.send(serde_json::json!({"type":"toast_action", "toast_id":toast["id"], "slot":slot}));
                }
                return;
            }
        }

        if self.input.read(cx).is_composing()
            || (self.action_panel_open && self.action_input.read(cx).is_composing())
        {
            return;
        }
        if event.keystroke.modifiers.platform && !event.keystroke.modifiers.shift
            && !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control
            && event.keystroke.key == ","
        {
            self.open_settings(cx);
            return;
        }
        if let Some(popup) = self.dropdown_popup {
            let handled = match event.keystroke.key.as_str() {
                "escape" => {
                    self.close_dropdown_popup(cx);
                    true
                }
                "enter" => {
                    self.choose_dropdown_popup(cx);
                    true
                }
                "up" | "down" => {
                    let count = self.filtered_dropdown_indices(popup, cx).len();
                    if count > 0 {
                        let delta = usize::from(event.keystroke.key == "down");
                        let selected = match popup {
                            DropdownPopup::Form { selected, .. }
                            | DropdownPopup::Tag { selected, .. }
                            | DropdownPopup::Search { selected } => selected,
                        };
                        let next = if delta == 1 {
                            (selected + 1) % count
                        } else {
                            (selected + count - 1) % count
                        };
                        self.dropdown_popup = Some(match popup {
                            DropdownPopup::Form { field, .. } => DropdownPopup::Form {
                                field,
                                selected: next,
                            },
                            DropdownPopup::Tag { field, .. } => DropdownPopup::Tag {
                                field,
                                selected: next,
                            },
                            DropdownPopup::Search { .. } => {
                                DropdownPopup::Search { selected: next }
                            }
                        });
                    }
                    true
                }
                _ => false,
            };
            if handled {
                cx.notify();
                return;
            }
        }
        if matches!(&self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch | Mode::ExtensionView { .. })
            && event.keystroke.modifiers.platform && !event.keystroke.modifiers.shift
            && event.keystroke.key == "k"
        {
            self.toggle_action_panel(cx);
            return;
        }
        if let Mode::ExtensionView { view, .. } = &self.mode {
            if let Some(id) = extension_shortcut_action(
                view,
                self.selected,
                &event.keystroke,
                self.action_panel_open,
            ) {
                let id = id.to_owned();
                if let Err(error) = self.submit_extension_shortcut(&id, cx) {
                    self.status = Some(crate::i18n::text(&format!("Action failed: {error}")));
                }
                cx.notify();
                return;
            }
        }
        if matches!(self.mode, Mode::EmojiSearch) && !self.action_panel_open && event.keystroke.modifiers.platform {
            let key = event.keystroke.key.as_str();
            if event.keystroke.modifiers.alt && event.keystroke.modifiers.shift && !event.keystroke.modifiers.control && key == "c" {
                if let Err(error) = self.emoji_action(EmojiAction::CopyUnicode, None, cx) { self.status = Some(format!("Action failed: {error}")); }
                cx.notify(); return;
            }
            if is_emoji_pin_shortcut(&event.keystroke) {
                if let Err(error) = self.emoji_toggle_pin(cx) { self.status = Some(format!("Emoji preferences could not be saved: {error}")); }
                cx.notify(); return;
            }
            if event.keystroke.modifiers.alt && !event.keystroke.modifiers.shift && matches!(key, "c" | "v") {
                if self.entries.get(self.selected).is_some_and(|entry| emoji_tone_choices(&entry.target).len() > 1) {
                    self.emoji_open_menu(if key == "c" { EmojiMenu::CopyTone } else { EmojiMenu::PasteTone }, cx);
                }
                return;
            }
        }
        if matches!(self.mode, Mode::EmojiSearch) && !self.action_panel_open {
            if let Some(action) = emoji_enter_shortcut(&event.keystroke, self.emoji_preferences.primary_action) {
                if let Err(error) = self.emoji_action(action, None, cx) { self.status = Some(format!("Action failed: {error}")); }
                cx.notify(); return;
            }
            if event.keystroke.key == "enter" && (event.keystroke.modifiers.platform || event.keystroke.modifiers.alt || event.keystroke.modifiers.control || event.keystroke.modifiers.shift) { return; }
        }
        if self.action_panel_open {
            if matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch) {
                let actions = self.current_actions();
                let view = serde_json::json!({"kind":"launcher", "actions":actions});
                if let Some(id) = extension_shortcut_action(&view, 0, &event.keystroke, true) {
                    let index = view["actions"].as_array().unwrap().iter().position(|action| action["id"] == id).unwrap();
                    if let Err(error) = self.submit_launcher_action(index, cx) {
                        self.status = Some(crate::i18n::text(&format!("Action failed: {error}")));
                    }
                    cx.notify();
                    return;
                }
            }
            {
                let actions = self.current_actions();
                let indices = filtered_action_indices(&actions, &self.action_query);
                match event.keystroke.key.as_str() {
                    "escape" => self.action_panel_open = false,
                    "up" | "down" | "tab" if !indices.is_empty() => {
                        let position = indices
                            .iter()
                            .position(|index| *index == self.action_selection)
                            .unwrap_or(0);
                        let backwards = event.keystroke.key == "up"
                            || (event.keystroke.key == "tab" && event.keystroke.modifiers.shift);
                        let next = if backwards {
                            (position + indices.len() - 1) % indices.len()
                        } else {
                            (position + 1) % indices.len()
                        };
                        self.action_selection = indices[next];
                        self.action_panel_scroll
                            .scroll_to_item(action_panel_scroll_index(
                                &actions,
                                self.action_selection,
                                &self.action_query,
                            ));
                    }
                    "enter" if indices.contains(&self.action_selection) => {
                        self.status = None;
                        if let Err(error) = self.submit(cx) {
                            self.status = Some(crate::i18n::text(&format!("Action failed: {error}")));
                        }
                    }
                    _ => {}
                }
            }
            cx.notify();
            return;
        }
        if !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
        {
            if let Mode::ExtensionView { view, .. } = &self.mode {
                let controls = accessibility::view_controls(view, self.selected);
                let position = controls
                    .iter()
                    .position(|node| node["id"].as_str() == previous_ax_focus.as_deref());
                let order = accessibility::tab_order(view, self.selected);
                if event.keystroke.key == "tab"
                    && (order.len() > 1 || view["kind"] == "detail")
                    && !order.is_empty()
                {
                    let current_id = previous_ax_focus
                        .clone()
                        .filter(|id| order.contains(id))
                        .unwrap_or_else(|| {
                            if view["kind"] == "form" {
                                format!("field:{}", self.selected)
                            } else {
                                "input".into()
                            }
                        });
                    let current = order.iter().position(|id| *id == current_id);
                    let next = if event.keystroke.modifiers.shift {
                        current.map_or(order.len() - 1, |index| {
                            (index + order.len() - 1) % order.len()
                        })
                    } else {
                        current.map_or(0, |index| (index + 1) % order.len())
                    };
                    let id = order[next].clone();
                    if let Some(index) = id
                        .strip_prefix("field:")
                        .and_then(|index| index.parse::<usize>().ok())
                    {
                        self.selected = index;
                        self.show_selected_form_field(cx);
                        self.notify_form_focus();
                    }
                    self.ax_focus = Some(id);
                    cx.notify();
                    return;
                }
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    if previous_ax_focus.as_deref() == Some("search-options") {
                        self.open_dropdown_popup(DropdownPopup::Search { selected: 0 }, cx);
                        cx.notify();
                        return;
                    }
                    if previous_ax_focus.as_deref() == Some("load-more") {
                        self.request_load_more();
                        cx.notify();
                        return;
                    }
                    if previous_ax_focus.as_deref() == Some("form-link") {
                        if let Some(control) = &self.extension_control {
                            let _ = control.send(serde_json::json!({"type":"link"}));
                        }
                        self.ax_focus = previous_ax_focus;
                        cx.notify();
                        return;
                    }
                    if let (Some(index), Some(control)) = (position, &self.extension_control) {
                        let _ = control.send(controls[index]["message"].clone());
                        self.ax_focus = previous_ax_focus;
                        cx.notify();
                        return;
                    }
                }
            }
        }
        if matches!(self.mode, Mode::ClipboardHistory) && event.keystroke.modifiers.platform {
            let action = match event.keystroke.key.as_str() {
                "enter" => Some(ClipboardAction::Copy),
                "p" => Some(ClipboardAction::Pin),
                "d" if event.keystroke.modifiers.shift => Some(ClipboardAction::Clear),
                "d" => Some(ClipboardAction::Delete),
                "e" => Some(ClipboardAction::Toggle),
                "r" => Some(ClipboardAction::Retention),
                _ => None,
            };
            if let Some(action) = action {
                if let Err(error) = self.clipboard_action(action, cx) {
                    self.status = Some(error.to_string());
                }
                cx.notify();
                return;
            }
        }
        if event.keystroke.modifiers.platform {
            if matches!(self.mode, Mode::TextExpansion) {
                let action = match event.keystroke.key.as_str() {
                    "e" => "enable",
                    "p" => "pause",
                    "enter" => "save",
                    _ => "",
                };
                if let Err(error) = self.expansion_action(action, cx) {
                    self.status = Some(error.to_string());
                }
                cx.notify();
                return;
            }
            match event.keystroke.key.as_str() {
                "enter" if matches!(self.mode, Mode::FileSearch) => {
                    if let Some(entry) = self.entries.get(self.selected) {
                        self.run_file_action(PathBuf::from(&entry.target), file_actions::FileAction::Reveal, cx);
                    }
                }
                "enter"
                    if matches!(&self.mode, Mode::Note { .. } | Mode::Arguments { .. })
                        || matches!(self.host_form, Some(HostForm::Snippet(_)))
                        || matches!(&self.mode, Mode::ExtensionView { view, .. }
                            if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "textarea") =>
                {
                    self.status = None;
                    if let Err(error) = if matches!(self.mode, Mode::Note { .. }) {
                        self.save_note(cx)
                    } else if matches!(self.mode, Mode::Arguments { .. }) {
                        self.submit_arguments(cx)
                    } else {
                        self.submit(cx)
                    } {
                        self.status = Some(crate::i18n::text(&format!("Action failed: {error}")));
                    }
                }
                "l" => self.begin_create(EntryKind::Quicklink, cx),
                "s" if matches!(self.mode, Mode::EmojiSearch) && !event.keystroke.modifiers.shift && !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control => { if let Err(error) = self.begin_emoji_snippet(cx) { self.status = Some(error.to_string()); } },
                "s" if !matches!(self.mode, Mode::EmojiSearch) => self.begin_create(EntryKind::Snippet, cx),
                "n" if matches!(self.mode, Mode::Search) => self.begin_note(None, cx),
                "k" if matches!(self.mode, Mode::Search) && event.keystroke.modifiers.shift => {
                    if let Err(error) = self.begin_snippet_keyword(cx) {
                        self.status = Some(error.to_string());
                    }
                }
                "e" if matches!(self.mode, Mode::Search) => self.begin_edit(cx),
                "d" if matches!(self.mode, Mode::Search) => self.begin_delete(cx),
                _ => {}
            }
            cx.notify();
            return;
        }
        match event.keystroke.key.as_str() {
            "left" | "right"
                if matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "grid")
                    && !event.keystroke.modifiers.alt =>
            {
                let count = match &self.mode {
                    Mode::ExtensionView { view, .. } => {
                        view["items"].as_array().map_or(0, Vec::len)
                    }
                    _ => 0,
                };
                let previous = self.selected;
                self.selected = if event.keystroke.key == "left" {
                    self.selected.saturating_sub(1)
                } else {
                    (self.selected + 1).min(count.saturating_sub(1))
                };
                if self.selected != previous {
                    self.action_selection = 0;
                    self.notify_item_selection();
                }
            }
            "left" | "right"
                if event.keystroke.modifiers.alt
                    && matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if (view["kind"] == "list" || view["kind"] == "grid")
                            && view["searchBarAccessory"]["options"].is_array()) =>
            {
                if let Mode::ExtensionView { view, .. } = &self.mode {
                    let dropdown = &view["searchBarAccessory"];
                    if let (Some(options), Some(control)) = (
                        dropdown["options"].as_array(),
                        self.extension_control.as_ref(),
                    ) {
                        if !options.is_empty() {
                            let selected = options
                                .iter()
                                .position(|option| option["value"] == dropdown["value"]);
                            let next = if event.keystroke.key == "left" {
                                selected
                                    .map_or(0, |index| (index + options.len() - 1) % options.len())
                            } else {
                                selected.map_or(0, |index| (index + 1) % options.len())
                            };
                            let _ = control.send(serde_json::json!({"type":"dropdown", "value":options[next]["value"]}));
                        }
                    }
                }
            }
            "space"
                if matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "checkbox") =>
            {
                if let Mode::ExtensionView { view, .. } = &mut self.mode {
                    let field = &view["fields"][self.selected];
                    let value = serde_json::json!(field["value"] != true);
                    if let (Some(id), Some(control)) =
                        (field["id"].as_str(), self.extension_control.as_ref())
                    {
                        let _ = control.send(serde_json::json!({"type":"field", "field_id":id, "value":value}));
                    } else { update_host_form_field(view,self.selected,value); }
                }
            }
            "space"
                if matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "dropdown") =>
            {
                let selected = match &self.mode {
                    Mode::ExtensionView { view, .. } => view["fields"][self.selected]["options"]
                        .as_array()
                        .and_then(|options| {
                            options.iter().position(|option| {
                                option["value"] == view["fields"][self.selected]["value"]
                            })
                        })
                        .unwrap_or(0),
                    _ => 0,
                };
                self.open_dropdown_popup(
                    DropdownPopup::Form {
                        field: self.selected,
                        selected,
                    },
                    cx,
                );
            }
            "space"
                if matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "tagpicker") =>
            {
                let selected = self.tag_option_selection;
                self.open_dropdown_popup(
                    DropdownPopup::Tag {
                        field: self.selected,
                        selected,
                    },
                    cx,
                );
            }
            "space"
                if matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if (view["kind"] == "list" || view["kind"] == "grid")
                            && view["searchBarAccessory"]["options"].is_array()) =>
            {
                let selected = match &self.mode {
                    Mode::ExtensionView { view, .. } => view["searchBarAccessory"]["options"]
                        .as_array()
                        .and_then(|options| {
                            options.iter().position(|option| {
                                option["value"] == view["searchBarAccessory"]["value"]
                            })
                        })
                        .unwrap_or(0),
                    _ => 0,
                };
                self.open_dropdown_popup(DropdownPopup::Search { selected }, cx);
            }
            "left" | "right"
                if matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "tagpicker") =>
            {
                if let Mode::ExtensionView { view, .. } = &self.mode {
                    let count = view["fields"][self.selected]["options"]
                        .as_array()
                        .map_or(0, Vec::len);
                    if count > 0 {
                        self.tag_option_selection = if event.keystroke.key == "left" {
                            (self.tag_option_selection + count - 1) % count
                        } else {
                            (self.tag_option_selection + 1) % count
                        };
                    }
                }
            }
            "space"
                if matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "filepicker") =>
            {
                if let Mode::ExtensionView { view, .. } = &self.mode {
                    let field = &view["fields"][self.selected];
                    if let (Some(id), Some(control)) =
                        (field["id"].as_str(), self.extension_control.clone())
                    {
                        let id = id.to_owned();
                        let options = PathPromptOptions {
                            files: field["canChooseFiles"] != false,
                            directories: field["canChooseDirectories"] == true,
                            multiple: field["allowMultipleSelection"] != false,
                            prompt: Some(if self.remote_permission.is_some() { "Share Paths" } else { "Choose" }.into()),
                        };
                        let receiver = if field["showHiddenFiles"] == true {
                            file_picker::prompt_for_paths_with_hidden_files(cx, options)
                        } else {
                            cx.prompt_for_paths(options)
                        };
                        cx.spawn(async move |this, cx| {
                                    match receiver.await.unwrap_or_else(|error| Err(error.into())) {
                                        Ok(Some(paths)) => {
                                            let values = paths.iter().map(|path| extension::encode_path(path)).collect::<Vec<_>>();
                                            let _ = control.send(serde_json::json!({"type":"field", "field_id":id, "value":values, "file_picker":true}));
                                        }
                                        Ok(None) => {}
                                        Err(error) => {
                                            if let Some(this) = this.upgrade() {
                                                let _ = this.update(cx, |launcher, cx| {
                                                    launcher.status = Some(crate::i18n::text(&format!("Could not choose files or folders: {error}")));
                                                    cx.notify();
                                                });
                                            }
                                        }
                                    }
                                }).detach();
                    }
                }
            }
            "enter"
                if event.keystroke.modifiers.alt
                    && matches!(&self.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "date") =>
            {
                self.open_form_date_picker(cx);
            }
            "up" | "down" if matches!(self.mode, Mode::EmojiSearch) && (event.keystroke.modifiers.platform || event.keystroke.modifiers.alt || event.keystroke.modifiers.control || event.keystroke.modifiers.shift) => {}
            "left" | "right" | "up" | "down" if matches!(self.mode, Mode::EmojiSearch) && !event.keystroke.modifiers.platform && !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control && !event.keystroke.modifiers.shift => {
                self.emoji_move_selection(&event.keystroke.key);
            }
            "up" if matches!(
                self.mode,
                Mode::Search
                    | Mode::FileSearch
                    | Mode::EmojiSearch
                    | Mode::ClipboardHistory
                    | Mode::ExtensionView { .. }
            ) =>
            {
                let previous_selection = self.selected;
                if let Mode::ExtensionView { view, .. } = &self.mode {
                    if view["kind"] == "form" {
                        if let Some(fields) = view["fields"].as_array() {
                            if let Some(index) = (0..self.selected)
                                .rev()
                                .find(|&index| editable_form_row(&fields[index]))
                            {
                                self.selected = index;
                            }
                        }
                    } else if view["kind"] == "grid" {
                        self.selected = grid_row_target(view, self.selected, false);
                    } else {
                        self.selected = self.selected.saturating_sub(1);
                    }

                } else {
                    self.selected = self.selected.saturating_sub(1);
                }
                self.action_selection = 0;
                self.tag_option_selection = 0;
                self.show_selected_form_field(cx);
                self.notify_form_focus();
                if self.selected != previous_selection {
                    self.notify_item_selection();
                }
            }
            "down"
                if matches!(
                    self.mode,
                    Mode::Search
                        | Mode::FileSearch
                        | Mode::EmojiSearch
                        | Mode::ClipboardHistory
                        | Mode::ExtensionView { .. }
                ) =>
            {
                let previous_selection = self.selected;
                let count = match &self.mode {
                    Mode::ExtensionView { view, .. } => {
                        if view["kind"] == "form" {
                            view["fields"].as_array().map_or(0, Vec::len)
                        } else {
                            view["items"].as_array().map_or(0, Vec::len)
                        }
                    }
                    Mode::ClipboardHistory => self.clipboard_items.len(),
                    _ => self.entries.len(),
                };
                if let Mode::ExtensionView { view, .. } = &self.mode {
                    if view["kind"] == "form" {
                        if let Some(fields) = view["fields"].as_array() {
                            if let Some(index) = (self.selected + 1..fields.len())
                                .find(|&index| editable_form_row(&fields[index]))
                            {
                                self.selected = index;
                            }
                        }
                    } else if view["kind"] == "grid" {
                        self.selected = grid_row_target(view, self.selected, true);
                    } else {
                        self.selected = (self.selected + 1).min(count.saturating_sub(1));
                    }

                } else {
                    self.selected = (self.selected + 1).min(count.saturating_sub(1));
                }
                self.action_selection = 0;
                self.tag_option_selection = 0;
                self.show_selected_form_field(cx);
                self.notify_form_focus();
                if self.selected != previous_selection {
                    self.notify_item_selection();
                } else if let Mode::ExtensionView { view, .. } = &self.mode {
                    if view["kind"] != "form" && count > 0 && self.selected == count - 1 {
                        self.request_load_more();
                    }
                }
            }
            "tab" if matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form") => {
                if let Mode::ExtensionView { view, .. } = &self.mode {
                    let fields = view["fields"].as_array().cloned().unwrap_or_default();
                    if let Some(next) = accessibility::next_field(
                        &fields,
                        self.selected,
                        event.keystroke.modifiers.shift,
                    ) {
                        self.selected = next;
                        self.show_selected_form_field(cx);
                        self.notify_form_focus();
                    }
                }
            }
            "tab" if matches!(self.mode, Mode::ExtensionView { .. }) => {
                if let Mode::ExtensionView { view, .. } = &self.mode {
                    let actions = extension_actions(view, self.selected);
                    let count = actions.as_array().map_or(0, Vec::len);
                    if count > 0 {
                        self.action_selection = if event.keystroke.modifiers.shift {
                            (self.action_selection + count - 1) % count
                        } else {
                            (self.action_selection + 1) % count
                        };
                    }
                }
            }
            "tab" if matches!(self.mode, Mode::Note { .. }) => {
                let next = if matches!(
                    self.mode,
                    Mode::Note {
                        field: NoteField::Title,
                        ..
                    }
                ) {
                    NoteField::Body
                } else {
                    NoteField::Title
                };
                self.switch_note_field(next, cx);
            }
            "up" | "down" | "backspace" if matches!(&self.mode, Mode::Arguments { fields, selected, .. } if !fields[*selected].options.is_empty()) => {
                let current = self.input.read(cx).text().to_owned();
                let value = if event.keystroke.key == "backspace" {
                    String::new()
                } else if let Mode::Arguments { fields, selected, .. } = &self.mode {
                    next_argument_choice(&fields[*selected].options, &current, event.keystroke.key == "down").unwrap_or_default()
                } else { String::new() };
                self.set_argument_choice(value, cx);
            }
            "tab" if matches!(self.mode, Mode::Arguments { .. }) => {
                if let Mode::Arguments {
                    fields, selected, ..
                } = &self.mode
                {
                    let next = if event.keystroke.modifiers.shift {
                        (selected + fields.len() - 1) % fields.len()
                    } else {
                        (selected + 1) % fields.len()
                    };
                    self.switch_argument(next, cx);
                }
            }
            "enter" => {
                if matches!(
                    self.mode,
                    Mode::Note {
                        field: NoteField::Body,
                        ..
                    }
                ) || matches!(&self.mode, Mode::ExtensionView { view, .. }
                            if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "textarea")
                {
                    self.input.update(cx, |input, cx| input.insert_newline(cx));
                } else {
                    self.status = None;
                    if let Err(error) = self.submit(cx) {
                        self.status = Some(crate::i18n::text(&format!("Action failed: {error}")));
                    }
                }
            }
            "escape" => {
                self.navigate_back(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn private_sync_view(&self) -> Result<serde_json::Value> {
        Ok(crate::saas_ui::private_sync(
            self.store.sync_enabled()?,
            self.sync_pending,
            &self.sync_message,
        ))
    }

    fn open_private_sync(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let view = self.private_sync_view()?;
        self.set_mode(
            Mode::ExtensionView {
                title: crate::i18n::text("Private Sync"),
                view,
            },
            "",
            "Escape to return",
            cx,
        );
        self.status = None;
        Ok(())
    }

    fn refresh_private_sync(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.mode, Mode::ExtensionView { view, .. } if view["xcastSaas"] == "sync") {
            if let Ok(model) = self.private_sync_view() {
                if let Mode::ExtensionView { view, .. } = &mut self.mode {
                    *view = model;
                }
            }
            cx.notify();
        }
    }

    fn request_private_sync(&mut self, cx: &mut Context<Self>) {
        self.request_private_sync_operation("sync", None, cx);
    }

    fn request_private_sync_operation(
        &mut self,
        operation: &'static str,
        recovery: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.sync_pending {
            return;
        }
        self.sync_pending = true;
        self.sync_message = if operation == "export-file" { "Exporting recovery key…" } else { "Synchronizing…" }.into();
        self.refresh_private_sync(cx);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let path = default_db_path();
            let result = Store::open(&path).and_then(|store| {
                if operation == "sync" {
                    sync::run(&store, &path)
                } else {
                    sync::encryption(&store, &path, operation, recovery.as_deref())?;
                    if operation == "import" {
                        sync::run(&store, &path)?;
                    }
                    Ok(())
                }
            });
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok(result) => {
                    let _ = this.update(cx, |launcher, cx| {
                        launcher.sync_pending = false;
                        launcher.sync_next =
                            Some(std::time::Instant::now() + Duration::from_secs(60));
                        launcher.sync_message = match result {
                            Ok(()) if operation == "export-file" => "Recovery key exported. Keep this file private.".into(),
                            Err(error) if operation == "export-file" => format!("Recovery key export failed: {error}"),
                            Ok(()) => format!(
                                "Last sync succeeded at {}.",
                                format_native_date(
                                    std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_millis() as i64,
                                    false
                                )
                            ),
                            Err(error) => {
                                format!("Sync failed: {error}. Local changes are retained.")
                            }
                        };
                        if matches!(launcher.mode, Mode::Search) {
                            launcher.refresh_search_catalog();
                            cx.notify();
                        } else {
                            launcher.reconcile_command_shortcuts();
                        }
                        launcher.refresh_private_sync(cx);
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    Timer::after(Duration::from_millis(50)).await;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let _ = this.update(cx, |launcher, cx| {
                        launcher.sync_pending = false;
                        launcher.sync_next =
                            Some(std::time::Instant::now() + Duration::from_secs(60));
                        launcher.sync_message =
                            if operation == "export-file" { "Recovery key export worker stopped." } else { "Sync worker stopped. Local changes are retained." }.into();
                        launcher.refresh_private_sync(cx);
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn dropdown_options<'a>(&'a self, popup: DropdownPopup) -> Option<&'a [serde_json::Value]> {
        match popup {
            DropdownPopup::Form { field, .. } | DropdownPopup::Tag { field, .. } => {
                match &self.mode {
                    Mode::ExtensionView { view, .. } if view["kind"] == "form" => view["fields"]
                        .get(field)?["options"]
                        .as_array()
                        .map(Vec::as_slice),
                    _ => None,
                }
            }
            DropdownPopup::Search { .. } => match &self.mode {
                Mode::ExtensionView { view, .. } => view["searchBarAccessory"]["options"]
                    .as_array()
                    .map(Vec::as_slice),
                _ => None,
            },
        }
    }

    fn filtered_dropdown_indices(
        &self,
        popup: DropdownPopup,
        cx: &Context<Launcher>,
    ) -> Vec<usize> {
        let query = self.input.read(cx).text().to_owned();
        self.dropdown_options(popup)
            .map(|options| {
                options
                    .iter()
                    .enumerate()
                    .filter_map(|(index, option)| {
                        dropdown_option_matches(option, &query).then_some(index)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn open_dropdown_popup(&mut self, popup: DropdownPopup, cx: &mut Context<Self>) {
        self.dropdown_popup = Some(popup);
        self.input.update(cx, |input, cx| {
            // Choice fields are normally read-only: their value is changed with
            // Space/arrow actions. The popup reuses this same TextInput as its
            // filter query, so temporarily make it editable while the popup is
            // open. `close_dropdown_popup` restores the field configuration.
            input.set_editable(true, cx);
            input.set_masked(false, cx);
            input.set_multiline(false, cx);
            input.set_placeholder(&crate::i18n::text("Filter options"), cx);
            input.set_text("", cx);
        });
    }

    fn close_dropdown_popup(&mut self, cx: &mut Context<Self>) {
        self.dropdown_popup = None;
        self.input.update(cx, |input, cx| input.set_text("", cx));
        if matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form") {
            self.show_selected_form_field(cx);
        } else {
            self.input
                .update(cx, |input, cx| input.set_placeholder(&crate::i18n::text("Search"), cx));
        }
    }

    fn choose_dropdown_popup(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.dropdown_popup else {
            return;
        };
        let indices = self.filtered_dropdown_indices(popup, cx);
        let selected = match popup {
            DropdownPopup::Form { selected, .. }
            | DropdownPopup::Tag { selected, .. }
            | DropdownPopup::Search { selected } => selected.min(indices.len().saturating_sub(1)),
        };
        let Some(index) = indices.get(selected).copied() else {
            return;
        };
        let Some(option) = self
            .dropdown_options(popup)
            .and_then(|options| options.get(index))
        else {
            return;
        };
        let value = option["value"].clone();
        match popup {
            DropdownPopup::Form { field, .. } => {
                let id = self.mode_view().and_then(|view| {
                    view["fields"]
                        .get(field)?
                        .get("id")?
                        .as_str()
                        .map(str::to_owned)
                });
                if let Some(id) = id {
                    if let Some(control) = self.extension_control.as_ref() {
                        let _ = control.send(
                            serde_json::json!({"type":"field", "field_id":id, "value":value}),
                        );
                    } else if let Mode::ExtensionView { view, .. } = &mut self.mode {
                        update_host_form_field(view, field, value);
                    }
                }
            }
            DropdownPopup::Tag { field, .. } => {
                let id = self.mode_view().and_then(|view| {
                    view["fields"]
                        .get(field)?
                        .get("id")?
                        .as_str()
                        .map(str::to_owned)
                });
                if let (Some(id), Some(view)) = (id, self.mode_view()) {
                    let mut values = view["fields"][field]["value"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    if let Some(index) = values.iter().position(|item| item == &value) {
                        values.remove(index);
                    } else {
                        values.push(value);
                    }
                    if let Some(control) = self.extension_control.as_ref() {
                        let _ = control.send(
                            serde_json::json!({"type":"field", "field_id":id, "value":values}),
                        );
                    }
                }
            }
            DropdownPopup::Search { .. } => {
                if let Some(control) = self.extension_control.as_ref() {
                    let _ = control.send(serde_json::json!({"type":"dropdown", "value":value}));
                }
            }
        }
        self.close_dropdown_popup(cx);
    }

    fn mode_view(&self) -> Option<&serde_json::Value> {
        match &self.mode {
            Mode::ExtensionView { view, .. } => Some(view),
            _ => None,
        }
    }
    fn expansion_data() -> std::path::PathBuf {
        default_db_path()
            .parent()
            .expect("data directory")
            .to_owned()
    }

    fn begin_snippet_keyword(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let entry = self
            .entries
            .get(self.selected)
            .context("Select a snippet first")?;
        if entry.kind != EntryKind::Snippet {
            bail!("Select a Snippet to assign its expansion keyword");
        }
        let document = self.store.content_document(&entry.id)?.context("Snippet not found")?;
        let inactive = crate::sharing::keyword_inactive(&self.store, &document)?;
        let keyword = document.metadata.snippet_keyword;
        self.set_mode(
            Mode::SnippetKeyword {
                id: entry.id.clone(),
                title: entry.title.clone(),
            },
            &keyword,
            "Keyword, e.g. ;signature (empty removes it)",
            cx,
        );
        self.status = Some(if inactive {
            "Keyword inactive because it is already in use · Choose another keyword".into()
        } else {
            crate::i18n::text("Expansion settings stay local · 2–64 characters · followed by Space, Tab or Return").into()
        });
        Ok(())
    }

    fn expansion_action(&mut self, action: &str, cx: &mut Context<Self>) -> Result<()> {
        let mut settings = self.store.text_expansion_settings()?;
        match action {
            "grant" => {
                if self.store.snippet_expansions()?.is_empty() {
                    bail!("Assign a snippet keyword (⌘⇧K) first");
                }
                text_expansion::request_permissions(&Self::expansion_data())?;
                self.status = Some(crate::i18n::text("Grant Accessibility and Input Monitoring in System Settings, then click Enable / retry.").into());
                return Ok(());
            }
            "enable" => {
                if self.store.snippet_expansions()?.is_empty() {
                    bail!("Assign a snippet keyword (⌘⇧K) first");
                }
                settings.enabled = true;
            }
            "pause" => settings.enabled = false,
            "save" => {
                settings.excluded_apps = self
                    .input
                    .read(cx)
                    .text()
                    .split([',', '\n'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            _ => return Ok(()),
        }
        self.store.set_text_expansion_settings(&settings)?;
        self.text_expander.retry();
        self.text_expander
            .sync(&self.store, &Self::expansion_data())?;
        self.status = Some(crate::i18n::text(&self.text_expander.status));
        cx.notify();
        Ok(())
    }

    fn start_clipboard(&mut self) -> Result<()> {
        self.clipboard_settings = self.store.clipboard_settings()?;
        self.store.prune_clipboard(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs() as i64,
        )?;
        if self.clipboard_settings.enabled && self.clipboard_watcher.is_none() {
            self.clipboard_watcher = Some(clipboard::Watcher::start(default_db_path())?);
        } else if !self.clipboard_settings.enabled {
            self.clipboard_watcher = None;
        }
        Ok(())
    }

    fn refresh_clipboard(&mut self, query: &str) -> Result<()> {
        self.clipboard_query = query.to_owned();
        let selected = self
            .clipboard_items
            .get(self.selected)
            .map(|item| item.id.clone());
        self.clipboard_items = self.store.clipboard_history(query, 1000)?;
        self.selected = selected
            .and_then(|id| self.clipboard_items.iter().position(|item| item.id == id))
            .unwrap_or(self.selected)
            .min(self.clipboard_items.len().saturating_sub(1));
        Ok(())
    }

    fn edit_clipboard_exclusions(&mut self, cx: &mut Context<Self>) {
        let value = self.clipboard_settings.excluded_apps.join(", ");
        self.selected = 0;
        self.set_host_form(HostForm::Clipboard, Mode::ExtensionView {
            title: crate::i18n::text("Clipboard Application Exclusions"),
            view: serde_json::json!({"kind":"form", "xcastLocalSettings":true,
                "fields":[{"id":"excluded","kind":"textfield","title":crate::i18n::text("Excluded application bundle IDs"), "value":value,
                    "placeholder":"com.example.app, com.example.password-manager"}],
                "actions":[{"id":"save","title":crate::i18n::text("Save Exclusions")}]}),
        }, &value, "Application bundle IDs, separated by commas", cx);
    }

    fn toggle_snippet_expansion(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let Mode::SnippetKeyword { id, .. } = &self.mode else {
            return Ok(());
        };
        let enabled = self
            .store
            .snippet_expansion_enabled(id)?
            .context("Save a keyword first")?;
        self.store.set_snippet_expansion_enabled(id, !enabled)?;
        self.text_expander
            .sync(&self.store, &Self::expansion_data())?;
        self.status = Some(crate::i18n::text(if enabled {
            "Expansion paused for this snippet"
        } else {
            "Expansion enabled for this snippet"
        }));
        cx.notify();
        Ok(())
    }

    fn discover_remote_extensions(&mut self, cx: &mut Context<Self>) {
        self.discover_remote_runtime(None, cx);
    }

    fn discover_remote_runtime(&mut self, selected: Option<String>, cx: &mut Context<Self>) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.status = Some(crate::i18n::text("Connecting to extension runtime…").into());
        std::thread::spawn(move || {
            let result = (|| {
                let runtimes = remote_extensions::runtimes()?;
                let runtimes: Vec<_> = runtimes
                    .into_iter()
                    .filter(|runtime| selected.as_ref().is_none_or(|id| id == &runtime.id))
                    .collect();
                if runtimes.is_empty() {
                    anyhow::bail!("extension runtime is not configured");
                }
                let store = Store::open(&default_db_path())?;
                let mut count = 0;
                let mut errors = Vec::new();
                for runtime in runtimes {
                    match register_remote_extensions(&store, &runtime) {
                        Ok(found) => count += found,
                        Err(error) => errors.push(format!("{}: {error}", runtime.name)),
                    }
                }
                if errors.is_empty() {
                    Ok(format!(
                        "Connected · {count} Docker extension commands available"
                    ))
                } else {
                    Ok(format!(
                        "{count} Docker commands refreshed; connection failed: {}",
                        errors.join("; ")
                    ))
                }
            })()
            .map_err(|error: anyhow::Error| error.to_string());
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok(result) => {
                    let _ = this.update(cx, |launcher, cx| {
                        if matches!(launcher.mode, Mode::Search) {
                            launcher.refresh_search_catalog();
                        }
                        launcher.status = Some(match result {
                            Ok(message) => message,
                            Err(error) => format!("Extension connection failed: {error}"),
                        });
                        cx.notify();
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    Timer::after(Duration::from_millis(50)).await;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        })
        .detach();
    }

    fn docker_runtime_form(&mut self, id: Option<&str>, cx: &mut Context<Self>) -> Result<()> {
        let runtime = match id {
            Some(id) => Some(
                remote_extensions::runtimes()?
                    .into_iter()
                    .find(|runtime| runtime.id == id)
                    .context("extension runtime is not configured")?,
            ),
            None => None,
        };
        let id = runtime
            .as_ref()
            .map(|runtime| runtime.id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let url = runtime
            .as_ref()
            .map(|runtime| runtime.url.as_str())
            .unwrap_or("http://127.0.0.1:8790");
        let name = runtime
            .as_ref()
            .map(|runtime| runtime.name.as_str())
            .unwrap_or("Docker runtime");
        self.set_host_form(HostForm::Docker(id), Mode::ExtensionView {
            title: crate::i18n::text("Docker Extension Connection"),
            view: serde_json::json!({"kind":"form","xcastDockerSettings":true,
                "fields":[
                    {"id":"url","kind":"textfield","title":crate::i18n::text("Runtime URL"),"value":url,"placeholder":crate::i18n::text("HTTPS URL or loopback HTTP URL")},
                    {"id":"token","kind":"password","title":crate::i18n::text("Runtime token"),"value":"","placeholder":crate::i18n::text(if runtime.is_some() {"Leave empty to keep token"} else {"Access token"})},
                    {"id":"name","kind":"textfield","title":crate::i18n::text("Connection name"),"value":name,"placeholder":crate::i18n::text("My extension runtime")}],
                "actions":[{"id":"connect","title":crate::i18n::text("Save and Connect")}]}),
        }, url, "Runtime URL", cx);
        self.status = Some(crate::i18n::text("No account required. Tokens are saved in a private local file. Environment overrides take precedence.").into());
        Ok(())
    }

    fn docker_diagnostics(&mut self, cx: &mut Context<Self>) {
        let request = uuid::Uuid::new_v4().to_string();
        self.set_mode(Mode::ExtensionView { title:i18n::text("Docker Diagnostics"), view:serde_json::json!({
            "kind":"detail","xcastDockerDiagnostic":true,"request":request,"markdown":i18n::text("Checking Docker…")
        })}, "", "Escape to return", cx);
        let (tx,rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {let _ = tx.send(container_runtime::diagnostics());});
        cx.spawn(async move |this,cx| loop {
            match rx.try_recv() {
                Ok(result) => {let _ = this.update(cx, |launcher,cx| {
                    if let Mode::ExtensionView {view,..} = &mut launcher.mode {
                        if view["request"].as_str() == Some(&request) { *view = result; cx.notify(); }
                    }
                }); break;},
                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(50)).await; },
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }).detach();
    }

    fn docker_runtime_list(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let runtimes = remote_extensions::runtimes()?;
        let overridden = remote_extensions::environment_override();
        let mut items = if overridden {
            vec![]
        } else {
            vec![
                serde_json::json!({"id":"add", "title":crate::i18n::text("Add Connection…"), "actions":[{"id":"add","title":crate::i18n::text("Add Connection…")}]}),
                serde_json::json!({"id":"install", "title":crate::i18n::text("Install Container…"), "actions":[{"id":"install","title":crate::i18n::text("Install Container…")}]}),
            ]
        };
        items.push(serde_json::json!({"id":"diagnostics","title":i18n::text("Docker Diagnostics"),
            "subtitle":i18n::text("Check Docker and find recovery steps"),"actions":[{"id":"diagnostics","title":i18n::text("Docker Diagnostics")}]}));
        for runtime in runtimes {
            let actions = if !overridden && runtime.pending_image.is_some() {
                serde_json::json!([{"id":"retry-install","title":crate::i18n::text("Retry Installation…")}])
            } else { serde_json::json!([{"id":"refresh","title":crate::i18n::text("Refresh Connection")}]) };
            items.push(
                serde_json::json!({"id":runtime.id, "title":runtime.name, "subtitle":runtime.url,
                "pending":runtime.pending_image.is_some(), "actions":actions}),
            );
        }
        self.set_mode(Mode::ExtensionView { title:crate::i18n::text("Docker Extensions"), view:serde_json::json!({
            "kind":"list", "xcastDockerList":true, "items":items,
            "actions":if overridden { serde_json::json!([]) } else { serde_json::json!([{"id":"add","title":crate::i18n::text("Add Connection…")}]) }}) }, "", "Docker connections", cx);
        self.status = Some(
            if overridden {
                "Connection is controlled by environment variables."
            } else {
                "Select a connection to edit; use Actions to refresh or remove it."
            }
            .into(),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = tx.send(container_runtime::list_managed()); });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok(result) => {
                    let _ = this.update(cx, |launcher, cx| {
                        if let Mode::ExtensionView { view, .. } = &mut launcher.mode {
                            if view["xcastDockerList"] == true {
                                match result {
                                    Ok(instances) => {
                                        if let Some(items) = view["items"].as_array_mut() {
                                            for item in items.iter_mut() {
                                                let id = item["id"].as_str().unwrap_or("");
                                                if !overridden && id != "add" && id != "install" && id != "diagnostics" && item["pending"] != true && !instances.iter().any(|instance| instance.id == id) {
                                                    item["actions"] = serde_json::json!([{"id":"edit","title":crate::i18n::text("Edit Connection…")},{"id":"refresh","title":crate::i18n::text("Refresh Connection")},{"id":"remove","title":crate::i18n::text("Remove Connection")}]);
                                                }
                                            }
                                            for instance in instances {
                                                if let Some(item) = items.iter_mut().find(|item| item["id"] == instance.id) {
                                                    item["subtitle"] = serde_json::json!(format!("{} · {} · {}", instance.image, instance.state, item["subtitle"].as_str().unwrap_or("")));
                                                    if !overridden && item["pending"] != true {
                                                        if let Some(actions) = item["actions"].as_array_mut() {
                                                            actions.push(serde_json::json!({"id":"recover","title":crate::i18n::text("Restart or Recover Container")}));
                                                            actions.push(serde_json::json!({"id":"retained-volumes","title":crate::i18n::text("Manage Retained Data…")}));
                                                            if instance.state == "running" { actions.push(serde_json::json!({"id":"upgrade","title":crate::i18n::text("Upgrade Container…")})); }
                                                            if instance.previous { actions.push(serde_json::json!({"id":"rollback","title":crate::i18n::text("Roll Back Container")})); }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        launcher.status = Some(crate::i18n::text("Docker connection status loaded").into());
                                    }
                                    Err(error) => launcher.status = Some(crate::i18n::text(&format!("Docker status unavailable: {error}"))),
                                }
                                cx.notify();
                            }
                        }
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(50)).await; }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }).detach();
        Ok(())
    }

    fn docker_install_form(&mut self, runtime: Option<remote_extensions::Runtime>, cx: &mut Context<Self>) {
        let id = runtime.as_ref().map(|runtime| runtime.id.clone()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let name = runtime.as_ref().map(|runtime| runtime.name.as_str()).unwrap_or("Docker runtime");
        let image = runtime.as_ref().and_then(|runtime| runtime.pending_image.as_deref()).unwrap_or("");
        self.set_host_form(HostForm::DockerInstall(id), Mode::ExtensionView {
            title: crate::i18n::text("Install Container"),
            view: serde_json::json!({"kind":"form", "xcastDockerSettings":true,
                "fields":[{"id":"name","kind":"textfield","title":crate::i18n::text("Connection name"),"value":name},
                          {"id":"image","kind":"textfield","title":crate::i18n::text("Container image"),"value":image}],
                "actions":[{"id":"install","title":crate::i18n::text("Install Container")}]}),
        }, name, "Connection name", cx);
        self.status = Some(crate::i18n::text("Enter a trusted image. Its token is generated locally and visible in Docker metadata.").into());
    }

    fn docker_upgrade_form(&mut self, id: String, cx: &mut Context<Self>) {
        self.docker_upgrade_image_form(id, "", cx);
    }

    fn docker_upgrade_image_form(&mut self, id: String, image: &str, cx: &mut Context<Self>) {
        self.set_host_form(HostForm::DockerUpgrade(id), Mode::ExtensionView {
            title: crate::i18n::text("Upgrade Container"),
            view: serde_json::json!({"kind":"form", "xcastDockerSettings":true,
                "fields":[{"id":"image","kind":"textfield","title":crate::i18n::text("New image"),"value":image}],
                "actions":[{"id":"upgrade","title":crate::i18n::text("Upgrade Container")}]}),
        }, image, "New image", cx);
        self.status = Some(crate::i18n::text("Upgrade copies the current data into a separate volume. Copying may take up to 15 minutes; the previous version and its data remain available for rollback.").into());
    }

    fn docker_rollback_form(&mut self, id: String, cx: &mut Context<Self>) {
        self.set_host_form(HostForm::DockerRollback(id), Mode::ExtensionView {
            title: crate::i18n::text("Restore Previous Container and Data"),
            view: serde_json::json!({"kind":"form", "xcastDockerSettings":true,
                "fields":[{"kind":"description","title":crate::i18n::text("Restore the previous version and its data"),
                    "text":crate::i18n::text("Changes made after the upgrade will no longer be active. They remain in the newer version's separate volume. Reopen extension commands after restoring.")}],
                "actions":[{"id":"rollback","title":crate::i18n::text("Restore Previous Version")}]}),
        }, "", "Return restores the previous version; Esc cancels", cx);
        self.status = Some(crate::i18n::text("Restore the previous container together with its data? Esc cancels.").into());
    }

    fn docker_retained_volumes(&mut self, id: String, cx: &mut Context<Self>) -> Result<()> {
        if remote_extensions::environment_override() { bail!("environment-controlled extension connections cannot be edited"); }
        if self.container_operation { bail!("a container operation is already in progress"); }
        self.set_mode(Mode::ExtensionView {
            title: crate::i18n::text("Retained Container Data"),
            view: serde_json::json!({"kind":"list","xcastDockerVolumes":true,"runtimeId":id,"isLoading":true,"items":[]}),
        }, "", "Search retained volumes", cx);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = container_runtime::retained_volumes(&id).map_err(|error| error.to_string());
            let _ = tx.send((id, result));
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok((id, result)) => {
                    let _ = this.update(cx, |launcher, cx| {
                        if let Mode::ExtensionView { view, .. } = &mut launcher.mode {
                            if view["xcastDockerVolumes"] == true && view["runtimeId"] == id {
                                view["isLoading"] = false.into();
                                match result {
                                    Ok(volumes) => {
                                        view["items"] = serde_json::json!(volumes.into_iter().map(|volume| serde_json::json!({
                                            "id":volume,"title":volume,"subtitle":crate::i18n::text("Unreferenced data · may be needed for manual recovery"),
                                            "actions":[{"id":"delete-volume","title":crate::i18n::text("Permanently Delete Volume…")}]
                                        })).collect::<Vec<_>>());
                                        view["empty"] = serde_json::json!("No unreferenced volumes match");
                                        view["allItems"] = view["items"].clone();
                                        crate::saas_ui::filter(view, &launcher.input.read(cx).text().to_owned());
                                        launcher.status = Some(crate::i18n::text("Only data unused by all containers is listed. Deletion is permanent.").into());
                                    }
                                    Err(error) => launcher.status = Some(crate::i18n::text(&format!("Cannot list retained data: {error}"))),
                                }
                                cx.notify();
                            }
                        }
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(50)).await; }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }).detach();
        Ok(())
    }

    fn docker_delete_volume_form(&mut self, id: String, volume: String, cx: &mut Context<Self>) {
        self.set_host_form(HostForm::DockerDeleteVolume(id, volume.clone()), Mode::ExtensionView {
            title: crate::i18n::text("Permanently Delete Retained Data"),
            view: serde_json::json!({"kind":"form","xcastDockerSettings":true,
                "fields":[{"kind":"description","title":volume,
                    "text":crate::i18n::text("Permanently delete all data in this volume? It may contain a historical version or failed migration needed for manual recovery. This cannot be undone. Data used by any container cannot be deleted.")}],
                "actions":[{"id":"delete-volume","title":crate::i18n::text("Permanently Delete Volume")}]}),
        }, "", "Return permanently deletes this volume; Esc cancels", cx);
        self.status = Some(crate::i18n::text("Permanent deletion requires confirmation. Esc cancels.").into());
    }

    fn docker_container_operation(&mut self, operation: &str, id: String, name: String, target: String, cx: &mut Context<Self>) -> Result<()> {
        if remote_extensions::environment_override() { bail!("environment-controlled extension connections cannot be edited"); }
        if self.container_operation { bail!("a container operation is already in progress"); }
        if matches!(operation, "install" | "upgrade") && target.trim().is_empty() { bail!("container image is required"); }
        self.container_operation = true;
        self.status = Some(match operation {
            "delete-volume" => crate::i18n::text("Deleting retained volume…"),
            _ => crate::i18n::text(&format!("{} container…", crate::i18n::text(match operation { "install" => "Installing", "upgrade" => "Upgrading", "recover" => "Recovering", _ => "Rolling back" }))),
        });
        cx.notify();
        let operation = operation.to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> Result<()> {
                let token = if operation == "install" {
                    let existing = remote_extensions::runtimes()?.into_iter().find(|item| item.id == id);
                    let (url, token) = if let Some(existing) = existing {
                        let url = if container_runtime::status(&id)?.is_some() {
                            existing.url
                        } else {
                            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
                            format!("http://127.0.0.1:{}", listener.local_addr()?.port())
                        };
                        (url, remote_extensions::token_for_managed(&id)?)
                    } else {
                        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
                        let port = listener.local_addr()?.port();
                        (format!("http://127.0.0.1:{port}"), format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()))
                    };
                    remote_extensions::save_pending_runtime(&id, &name, &url, &token, target.trim())?;
                    let port = url.rsplit(':').next().context("invalid managed port")?.parse()?;
                    container_runtime::install(&id, target.trim(), &token, Some(port))?;
                    remote_extensions::set_pending_image(&id, None)?;
                    token
                } else {
                    remote_extensions::token_for_managed(&id)?
                };
                match operation.as_str() {
                    "upgrade" => {
                        container_runtime::upgrade(&id, target.trim(), &token)?;
                    }
                    "rollback" => { container_runtime::rollback(&id, &token)?; }
                    "recover" => { container_runtime::recover(&id, &token)?; }
                    "delete-volume" => container_runtime::remove_retained_volume(&id, &target)?,
                    _ => {}
                }
                Ok(())
            })().map_err(|error| error.to_string());
            let _ = tx.send((id, operation, result));
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok((id, operation, result)) => {
                    let _ = this.update(cx, |launcher, cx| {
                        launcher.container_operation = false;
                        match result {
                            Ok(()) => {
                                if operation == "delete-volume" {
                                    if let Err(error) = launcher.docker_retained_volumes(id, cx) {
                                        launcher.status = Some(crate::i18n::text(&format!("Volume deleted; cannot refresh: {error}")));
                                        cx.notify();
                                    }
                                } else {
                                    launcher.set_mode(Mode::Search, "", "Search apps and commands", cx);
                                    launcher.discover_remote_runtime(Some(id), cx);
                                }
                            }
                            Err(error) => { launcher.status = Some(crate::i18n::text(&format!("Container operation failed: {error}. You can retry."))); cx.notify(); }
                        }
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(50)).await; }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let _ = this.update(cx, |launcher, cx| {
                        launcher.container_operation = false;
                        launcher.status = Some(crate::i18n::text("Container operation stopped unexpectedly; check Docker and retry").into());
                        cx.notify();
                    });
                    break;
                }
            }
        }).detach();
        Ok(())
    }

    fn clipboard_action(&mut self, action: ClipboardAction, cx: &mut Context<Self>) -> Result<()> {
        match action {
            ClipboardAction::Toggle => {
                let mut settings = self.clipboard_settings.clone();
                settings.enabled = !settings.enabled;
                self.store.set_clipboard_settings(&settings)?;
                self.start_clipboard()?;
                self.status = Some(if settings.enabled {
                    crate::i18n::text("Starting clipboard capture · local only")
                } else {
                    crate::i18n::text("Capture paused. Saved history remains until deleted or expired.")
                });
            }
            ClipboardAction::Retention => {
                let mut settings = self.clipboard_settings.clone();
                (settings.max_age_days, settings.max_count) = match settings.max_age_days {
                    1 => (7, 250),
                    7 => (30, 500),
                    30 => (90, 1000),
                    _ => (1, 100),
                };
                self.store.set_clipboard_settings(&settings)?;
                self.clipboard_settings = settings;
                self.status = Some(crate::i18n::text("Retention updated · pinned items are exempt").into());
            }
            ClipboardAction::Clear if !self.clipboard_confirm_clear => {
                self.clipboard_confirm_clear = true;
                self.status = Some(crate::i18n::text("Clear all saved history, including pinned items? Click Confirm clear or press ⌘⇧D again. Esc cancels.").into());
            }
            ClipboardAction::Clear => {
                self.store.clear_clipboard_history()?;
                self.clipboard_confirm_clear = false;
                self.status =
                    Some(crate::i18n::text("Saved history cleared. The system clipboard is unchanged.").into());
            }
            _ => {
                let item = self
                    .clipboard_items
                    .get(self.selected)
                    .context("No clipboard item selected")?;
                match action {
                    ClipboardAction::Copy | ClipboardAction::Paste => {
                        clipboard::write_item(item)?;
                        if matches!(action, ClipboardAction::Paste) {
                            // Let the main run loop finish hiding before automation sends keys.
                            // Waiting for osascript here can deliver Command+V into our search input.
                            cx.hide();
                            self.status = Some(crate::i18n::text("Pasting…").into());
                            cx.spawn(async move |this, cx| {
                                Timer::after(Duration::from_millis(50)).await;
                                let result = cx
                                    .background_executor()
                                    .spawn(async { clipboard::paste() })
                                    .await;
                                let _ = this.update(cx, |launcher, cx| {
                                    launcher.status = Some(match result {
                                        Ok(()) => "Paste sent to the previous application".into(),
                                        Err(error) => error.to_string(),
                                    });
                                    cx.notify();
                                });
                            })
                            .detach();
                        } else {
                            self.status = Some(crate::i18n::text("Copied to clipboard").into());
                        }
                    }
                    ClipboardAction::Pin => self.store.pin_clipboard(&item.id, !item.pinned)?,
                    ClipboardAction::Delete => self.store.delete_clipboard(&item.id)?,
                    _ => unreachable!(),
                }
            }
        }
        self.refresh_clipboard(&self.clipboard_query.clone())?;
        Ok(())
    }

    fn open_calculator_history(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let items = self.store.calculator_history()?.into_iter().map(|entry| serde_json::json!({
            "id":entry.id,"title":entry.title,"subtitle":entry.subtitle,"calculation":entry,
            "actions":[{"id":"copy-calculation","title":i18n::text("Copy Result")},
                {"id":"delete-calculation","title":i18n::text("Delete Calculation")},
                {"id":"clear-calculations","title":i18n::text("Clear Calculation History")}]
        })).collect::<Vec<_>>();
        self.set_mode(Mode::ExtensionView {title:i18n::text("Calculator History"),view:serde_json::json!({
            "kind":"list","xcastCalculatorHistory":true,"items":items,"empty":i18n::text("Copy a calculation result to save it here. History stays on this Mac."),
            "actions":[{"id":"clear-calculations","title":i18n::text("Clear Calculation History")}]
        })}, "", "Search calculations", cx);
        Ok(())
    }

    fn provider_action(&mut self, mut view: serde_json::Value, action: &str, cx: &mut Context<Self>) -> Result<()> {
        match action {
            "local-prepare" => {
                let settings = ai_views::settings(&view)?;
                if let Some(id) = view["conversationId"].as_str() {
                    core_ai::check_conversation(&settings, self.ai_history.get(id)?)?;
                }
                let draft = ai_views::CommandDraft::prepare(&self.store, view, self.selected_text.clone(), settings)?;
                let arguments = draft.argument_view()?;
                self.ai_command_draft = Some(draft);
                self.set_mode(Mode::ExtensionView {title:i18n::text("AI Command Arguments"),view:arguments}, "", "", cx);
                self.show_selected_form_field(cx);
                return Ok(());
            },
            "local-preview" => {
                let draft = self.ai_command_draft.as_mut().context("AI command draft unavailable")?;
                let values = view["fields"].as_array().context("AI arguments unavailable")?.iter()
                    .filter(|field| field["id"].as_str().is_some_and(|id| id.starts_with("argument-")))
                    .map(|field| field["value"].as_str().unwrap_or("").to_owned()).collect::<Vec<_>>();
                draft.preview(&values, xcast_core::SnippetClock::capture, || {
                    Ok(clipboard::request(&serde_json::json!({"method":"read_text","respect_privacy":true}))?["text"]
                        .as_str().context("Clipboard has no available text")?.to_owned())
                })?;
                let preview = draft.preview_view()?;
                self.set_mode(Mode::ExtensionView {title:i18n::text("AI Command Preview"),view:preview}, "", "", cx);
                return Ok(());
            },
            "local-back" => {
                let draft = self.ai_command_draft.take().context("AI command draft unavailable")?;
                self.set_mode(Mode::ExtensionView {title:i18n::text("AI Commands"),view:draft.form}, "", "", cx);
                self.show_selected_form_field(cx);
                return Ok(());
            },
            "local-send" | "local-send-preview" => {
                let (preview_prompt, settings) = if action == "local-send-preview" {
                    let draft = self.ai_command_draft.as_ref().context("AI command draft unavailable")?;
                    let current = ai_views::settings(&draft.form)?;
                    anyhow::ensure!(current.protocol == draft.settings.protocol && current.base_url == draft.settings.base_url && current.model == draft.settings.model && current.api_key == draft.settings.api_key, "AI configuration changed; prepare a new preview");
                    view = draft.form.clone();
                    (Some(draft.prompt.clone().context("AI preview unavailable")?), draft.settings.clone())
                } else { (None, ai_views::settings(&view)?) };
                let prompt = match preview_prompt { Some(prompt) => prompt, None => core_ai::prompt(ai_views::field(&view,"command").as_str().unwrap_or("ask"), ai_views::field(&view,"prompt").as_str().unwrap_or(""), ai_views::field(&view,"input").as_str().unwrap_or(""))? };
                let documents: Vec<core_ai::Document> = serde_json::from_value(view["documents"].clone())?;
                let tools = ai_views::field(&view,"tools").as_bool().unwrap_or(false);
                core_ai::validate_documents(&documents)?;
                let id = if let Some(id) = view["conversationId"].as_str() {
                    let chat = self.ai_history.get_mut(id)?;
                    core_ai::check_conversation(&settings,chat)?;
                    chat.tools = tools; chat.documents = documents;
                    id.to_owned()
                } else {
                    let id = self.ai_history.start_provider(&settings,tools,documents)?;
                    self.ai_history.get_mut(&id)?.team_name = i18n::text("AI Commands");
                    id
                };
                self.ai_command_draft = None;
                return self.send_ai_with_settings(id,prompt,Some(settings),cx);
            },
            "local-selected" | "local-clipboard" => {
                let input = if action == "local-selected" {self.selected_text.clone().context("No selected text captured")?} else {
                    clipboard::request(&serde_json::json!({"method":"read_text","respect_privacy":true}))?["text"].as_str().context("Clipboard has no available text")?.to_owned()
                };
                anyhow::ensure!(input.len() <= 40_000, "AI input exceeds 40000 bytes");
                ai_views::set_field(&mut view,"input",input.into());
            },
            "local-remove" => ai_views::attach(&mut view,vec![]),
            "local-attach" => {
                let session = view["session"].clone();
                let receiver = cx.prompt_for_paths(PathPromptOptions {files:true,directories:false,multiple:true,prompt:Some(i18n::text("Choose Text Attachments…").into())});
                cx.spawn(async move |this,cx| {
                    let paths = match receiver.await {Ok(Ok(Some(paths))) => paths, _ => return};
                    let result = cx.background_executor().spawn(async move {ai_views::documents(&paths)}).await;
                    let _ = this.update(cx, |launcher,cx| {
                        if !matches!(&launcher.mode,Mode::ExtensionView {view,..} if view["xcastLocalAI"] == true && view["session"] == session) {return;}
                        match result {
                            Ok(documents) => {if let Mode::ExtensionView {view,..} = &mut launcher.mode {ai_views::attach(view,documents);}},
                            Err(error) => launcher.status = Some(error.to_string()),
                        }
                        cx.notify();
                    });
                }).detach();
                return Ok(());
            },
            "local-config" => {Command::new("open").arg("-t").arg(core_ai::init()?).spawn()?; return Ok(());},
            "local-check" => {
                let settings = ai_views::settings(&view)?;
                let session = view["session"].clone();
                self.status = Some(i18n::text("Checking AI models…"));
                cx.spawn(async move |this,cx| {
                    let result = cx.background_executor().spawn(async move {core_ai::models(&settings)}).await;
                    let _ = this.update(cx, |launcher,cx| {
                        if !matches!(&launcher.mode,Mode::ExtensionView {view,..} if view["xcastLocalAI"] == true && view["session"] == session) {return;}
                        launcher.status = Some(match result {Ok(models) => models.join(", "),Err(error) => error.to_string()}); cx.notify();
                    });
                }).detach(); return Ok(());
            },
            "local-history" => {self.set_mode(Mode::ExtensionView {title:i18n::text("Conversations"),view:ai_views::list(&self.ai_history)},"","",cx);return Ok(());},
            _ => return Ok(()),
        }
        // Preserve the active field and selection when filling or removing input.
        if let Mode::ExtensionView {view: current,..} = &mut self.mode {*current = view;}
        self.show_selected_form_field(cx); cx.notify();
        Ok(())
    }

    fn send_ai(&mut self, id: String, prompt: String, cx: &mut Context<Self>) -> Result<()> {
        self.send_ai_with_settings(id, prompt, None, cx)
    }

    fn send_ai_with_settings(&mut self, id: String, prompt: String, provided: Option<core_ai::Settings>, cx: &mut Context<Self>) -> Result<()> {
        let chat = self.ai_history.get(&id)?;
        let provider = if chat.protocol.is_empty() {None} else {
            let settings = match provided { Some(settings) => settings, None => ai_views::settings(&serde_json::Value::Null)? };
            core_ai::check_conversation(&settings,chat)?;
            Some(settings)
        };
        let messages = self.ai_history.send(&id, &prompt)?;
        let chat = self.ai_history.get(&id)?.clone();
        self.set_mode(Mode::ExtensionView {title:i18n::text(if chat.protocol.is_empty() {"SaaS AI"} else {"AI Commands"}),view:ai_views::view(&self.ai_history,&id,true)?}, "", "Escape to return",cx);
        let generation = self.ai_generation.load(Ordering::Relaxed);
        let guard = self.ai_generation.clone();
        let (tx,rx) = std::sync::mpsc::sync_channel::<Result<Option<String>>>(32);
        std::thread::spawn(move || {
            let active = || guard.load(Ordering::Relaxed) == generation;
            let output = |chunk: &str| {
                anyhow::ensure!(active(), "AI generation stopped");
                tx.send(Ok(Some(chunk.into()))).context("AI view closed")?;
                Ok(())
            };
            let result = if let Some(settings) = provider { core_ai::run(&settings, &messages, &chat.documents, chat.tools, &core_ai::RunLabels { shared_sources: &i18n::text("Shared Sources"), read_only_tool: &i18n::text("Read-only Tool") }, active, output) }
                else {crate::saas::chat_stream(&chat.server, &chat.team, &chat.model, &messages, output)};
            let _ = tx.send(result.map(|_|None));
        });
        self.status = Some(i18n::text("Generating AI response…"));
        cx.spawn(async move |this,cx| loop {
            let mut chunks = String::new();
            let mut completed = None;
            loop {
                match rx.try_recv() {
                    Ok(Ok(Some(chunk))) => chunks.push_str(&chunk),
                    Ok(Ok(None)) => {completed=Some(Ok(()));break;},
                    Ok(Err(error)) => {completed=Some(Err(error));break;},
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {completed=Some(Err(anyhow::anyhow!("AI connection closed")));break;},
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                }
                if chunks.len() > 50_000 { completed=Some(Err(anyhow::anyhow!("AI response exceeds 50000 bytes")));break; }
            }
            let finished = completed.is_some();
            let active = this.update(cx, |launcher,cx| {
                if launcher.ai_generation.load(Ordering::Relaxed) != generation { return false; }
                if chunks.is_empty() && completed.is_none() { return true; }
                if let Err(error) = launcher.ai_history.append(&id,&chunks) {completed=Some(Err(error));}
                let running = completed.is_none();
                if let Ok(model) = ai_views::view(&launcher.ai_history,&id,running) {
                    if let Mode::ExtensionView {view,..} = &mut launcher.mode { *view=model; }
                }
                if let Some(result) = completed.take() {
                    launcher.ai_generation.fetch_add(1,Ordering::Relaxed);
                    launcher.status = result.err().map(|error|error.to_string());
                    if let Err(error) = launcher.ai_history.save(&ai_history::path()) {launcher.status=Some(error.to_string());}
                }
                cx.notify(); running
            }).unwrap_or(false);
            if !active || finished {break;}
            Timer::after(Duration::from_millis(50)).await;
        }).detach();
        Ok(())
    }

    fn request_files(&mut self, query: String, cx: &mut Context<Self>) {
        self.file_preview.close();
        use std::sync::atomic::Ordering;
        let generation = self.file_generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.entries.clear();
        self.selected = 0;
        self.status = Some(if query.trim().is_empty() {
            "Search indexed filenames · content: searches indexed contents".into()
        } else {
            "Searching Spotlight…".into()
        });
        if query.trim().is_empty() {
            return;
        }
        let guard = self.file_generation.clone();
        cx.spawn(async move |this, cx| {
            Timer::after(Duration::from_millis(180)).await;
            if guard.load(Ordering::Relaxed) != generation { return; }
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(file_search::search(&query, guard, generation));
            });
            loop {
                match rx.try_recv() {
                    Ok(result) => {
                        let _ = this.update(cx, |launcher, cx| {
                            if launcher.file_generation.load(Ordering::Relaxed) != generation
                                || !matches!(launcher.mode, Mode::FileSearch) { return; }
                            match result {
                                Ok(entries) => {
                                    launcher.status = Some(if entries.is_empty() {
                                        "No indexed matches · check Spotlight indexing and directory access".into()
                                    } else {
                                        format!("{} results (up to 1000) · Return open · ⌘Return reveal in Finder", entries.len())
                                    });
                                    launcher.entries = entries;
                                }
                                Err(error) => launcher.status = Some(crate::i18n::text(&format!("File search failed: {error}"))),
                            }
                            cx.notify();
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        Timer::after(Duration::from_millis(30)).await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }
        }).detach();
    }

    fn request_currency(&mut self, cx: &mut Context<Self>) {
        if !self.currency.begin(&self.query) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(currency::fetch());
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok(result) => {
                    let _ = this.update(cx, |launcher, cx| {
                        launcher.currency.finish(result);
                        if matches!(launcher.mode, Mode::Search)
                            && currency::is_query(&launcher.query)
                        {
                            launcher.status = None;
                            launcher.refresh();
                            cx.notify();
                        }
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    Timer::after(Duration::from_millis(30)).await;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        })
        .detach();
    }

    fn request_entry_icons(&mut self, cx: &mut Context<Self>) {
        let paths = self.entries.iter()
            .filter(|entry| matches!(entry.kind, EntryKind::Application | EntryKind::File))
            .map(|entry| entry.target.clone())
            .filter(|path| !self.entry_icons.contains_key(path))
            .filter(|path| !self.entry_icon_pending.contains(path))
            .collect::<Vec<_>>();
        if paths.is_empty() { return; }
        self.entry_icon_pending.extend(paths.iter().cloned());
        // NSWorkspace can be slow on first use; never resolve icons on the render thread.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for path in paths {
                let icon = resolve_file_icon(&path);
                if tx.send((path, icon)).is_err() { break; }
            }
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok((path, icon)) => {
                    let _ = this.update(cx, |launcher, cx| {
                        launcher.entry_icon_pending.remove(&path);
                        launcher.entry_icons.insert(path, icon);
                        cx.notify();
                    });
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(30)).await; },
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }).detach();
    }

    fn request_remote_image(&mut self, source: String, cx: &mut Context<Self>) {
        if self.image_paths.contains_key(&source)
            || self.image_pending.contains(&source)
            || self.image_paths.len() + self.image_pending.len() >= 32
        {
            return;
        }
        self.image_pending.insert(source.clone());
        let cache_dir = self.image_cache_dir.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn({
            let source = source.clone();
            move || {
                let result = remote_image::load(&source, &cache_dir)
                    .ok()
                    .map(|path| path.to_string_lossy().into_owned());
                let _ = tx.send(result);
            }
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok(path) => {
                    if let Some(this) = this.upgrade() {
                        let _ = this.update(cx, |launcher, cx| {
                            launcher.image_pending.remove(&source);
                            launcher.image_paths.insert(source, path);
                            if let (Some(root), Mode::ExtensionView { view, .. }) =
                                (&launcher.extension_root, &mut launcher.mode)
                            {
                                prepare_extension_icons(
                                    view,
                                    root,
                                    &launcher.image_paths,
                                    &mut Vec::new(),
                                    &launcher.image_cache_dir,
                                );
                                cx.notify();
                            }
                            let mut requests = Vec::new();
                            for (id, session) in &mut launcher.menu_sessions {
                                match session.render(
                                    *id,
                                    &launcher.image_paths,
                                    &launcher.image_cache_dir,
                                ) {
                                    Ok(pending) => requests.extend(pending),
                                    Err(error) => {
                                        launcher.status = Some(crate::i18n::text(&format!("Menu bar failed: {error}")))
                                    }
                                }
                            }
                            for source in requests {
                                launcher.request_remote_image(source, cx);
                            }
                        });
                    }
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    Timer::after(Duration::from_millis(50)).await;
                }
            }
        })
        .detach();
    }

    fn start_menu_session(
        &mut self,
        target: extension::ExtensionTarget,
        launch: Option<serde_json::Value>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let key = serde_json::to_string(&target)?;
        if let Some(id) = self
            .menu_sessions
            .iter()
            .find_map(|(id, session)| (session.target == key).then_some(*id))
        {
            if launch.is_none() {
                return Ok(());
            }
            if let Some(control) = self.menu_controls.lock().unwrap().remove(&id) {
                let _ = control.send(serde_json::json!({"type":"close"}));
            }
            self.menu_sessions.remove(&id);
        }
        self.next_menu_id += 1;
        let id = self.next_menu_id;
        let (control, controls) = std::sync::mpsc::channel();
        self.menu_controls.lock().unwrap().insert(id, control);
        self.menu_sessions.insert(
            id,
            MenuSession {
                target: key,
                root: target.directory.clone(),
                view: None,
                tray: None,
            },
        );
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Err(error) = extension::run_interactive_with_launch(
                &target.directory,
                &target.command,
                controls,
                tx.clone(),
                None,
                launch,
            ) {
                let _ = tx.send(serde_json::json!({"type":"error", "error":error.to_string()}));
            }
        });
        cx.spawn(async move |this, cx| loop {
            loop {
                let event = match rx.try_recv() {
                    Ok(event) => event,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if let Some(this) = this.upgrade() {
                            let _ = this.update(cx, |launcher, cx| {
                                launcher.menu_sessions.remove(&id);
                                launcher.menu_controls.lock().unwrap().remove(&id);
                                cx.notify();
                            });
                        }
                        return;
                    }
                };
                let Some(this) = this.upgrade() else {
                    return;
                };
                let _ =
                    this.update(cx, |launcher, cx| {
                        if event["type"] == "command_metadata_updated" {
                            if matches!(launcher.mode, Mode::Search) {
                                launcher.refresh_search_catalog();
                            }
                        } else if event["type"] == "launch_command" {
                            if let Some(command) = event["name"].as_str() {
                                if let Ok(target) =
                                    serde_json::from_value::<extension::ExtensionTarget>(
                                        event["target"].clone(),
                                    )
                                {
                                    let entry = Entry {
                                        id: format!("extension-launch:{command}"),
                                        kind: EntryKind::Extension,
                                        title: command.to_owned(),
                                        subtitle: "Extension".to_owned(),
                                        target: serde_json::to_string(&target).unwrap_or_default(),
                                    };
                                    let previous =
                                        std::mem::replace(&mut launcher.entries, vec![entry]);
                                    let selected = std::mem::replace(&mut launcher.selected, 0);
                                    let result = launcher
                                        .launch_with_props(Some(event["launch"].clone()), cx);
                                    launcher.entries = previous;
                                    launcher.selected = selected;
                                    if let Err(error) = result {
                                        launcher.status = Some(crate::i18n::text(&format!("Launch failed: {error}")));
                                    }
                                }
                            }
                        } else if let Some(view) = event.get("view") {
                            if view["kind"] == "menu-bar" {
                                if let Some(session) = launcher.menu_sessions.get_mut(&id) {
                                    session.view = Some(view.clone());
                                    match session.render(
                                        id,
                                        &launcher.image_paths,
                                        &launcher.image_cache_dir,
                                    ) {
                                        Ok(requests) => {
                                            for source in requests {
                                                launcher.request_remote_image(source, cx);
                                            }
                                        }
                                        Err(error) => {
                                            launcher.status =
                                                Some(crate::i18n::text(&format!("Menu bar failed: {error}")))
                                        }
                                    }
                                }
                            }
                        } else if event["type"] == "error" {
                            launcher.menu_sessions.remove(&id);
                            launcher.menu_controls.lock().unwrap().remove(&id);
                            launcher.status = Some(crate::i18n::text(&format!(
                                "Menu bar failed: {}",
                                event["error"].as_str().unwrap_or("unknown error")
                            )));
                        }
                        cx.notify();
                    });
            }
            Timer::after(Duration::from_millis(50)).await;
        })
        .detach();
        Ok(())
    }
    fn apply_window_close_options(&mut self, event: &serde_json::Value, cx: &mut Context<Self>) {
        let clear_search = event["clearRootSearch"] == true;
        let pop_to_root = match event["popToRootType"].as_str() {
            Some("suspended") => "suspended",
            Some("immediate") => "immediate",
            _ if self.pop_to_root_suspended => "suspended",
            _ => "immediate",
        };
        if clear_search {
            self.query.clear();
            self.selected = 0;
            self.refresh();
        }
        if pop_to_root != "suspended" {
            if matches!(self.mode, Mode::ExtensionView { .. }) {
                if let Some(control) = self.extension_control.take() {
                    let _ = control.send(serde_json::json!({"type":"close"}));
                }
                self.extension_generation += 1;
                self.extension_depth = 0;
                self.extension_query.clear();
                self.extension_search_revision = 0;
                self.extension_selection_revision = 0;
            }
            let query = self.query.clone();
            self.set_mode(Mode::Search, &query, "Search apps and commands", cx);
        } else if clear_search && matches!(self.mode, Mode::Search) {
            self.input.update(cx, |input, cx| input.set_text("", cx));
        }
    }

    fn close_notification(&mut self, cx: &mut Context<Self>) {
        self.notification_generation += 1;
        self.toast = None;
        if let Some(handle) = self.notification_window.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn show_notification(&mut self, event: serde_json::Value, cx: &mut Context<Self>) {
        self.notification_generation += 1;
        let generation = self.notification_generation;
        if event["type"] == "hud" {
            cx.spawn(async move |this, cx| {
                Timer::after(Duration::from_secs(2)).await;
                if let Some(this) = this.upgrade() {
                    let _ = this.update(cx, |launcher, cx| {
                        if launcher.notification_generation == generation {
                            launcher.close_notification(cx);
                        }
                    });
                }
            })
            .detach();
        }
        if let Some(handle) = self.notification_window {
            if handle
                .update(cx, |notification, _, cx| {
                    notification.event = event.clone();
                    notification.control = self.extension_control.clone();
                    cx.notify();
                })
                .is_ok()
            {
                return;
            }
            self.notification_window = None;
        }
        match Notification::open(event, self.extension_control.clone(), cx) {
            Ok(handle) => self.notification_window = Some(handle),
            Err(error) => self.status = Some(crate::i18n::text(&format!("Notification failed: {error}"))),
        }
    }

    fn notify_form_focus(&self) {
        if let Mode::ExtensionView { view, .. } = &self.mode {
            if view["kind"] == "form" {
                if let (Some(id), Some(control)) = (
                    view["fields"][self.selected]["id"].as_str(),
                    self.extension_control.as_ref(),
                ) {
                    let _ = control.send(serde_json::json!({"type":"focus", "field_id":id}));
                }
            }
        }
    }

    fn notify_item_selection(&mut self) {
        if matches!(self.mode, Mode::EmojiSearch) {
            self.results_scroll.scroll_to_item(emoji_grid_scroll_index(self.selected, self.emoji_local_count, usize::from(self.emoji_preferences.grid_columns), self.emoji_ai_mode));
        } else if matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::ClipboardHistory) {
            self.results_scroll.scroll_to_item(self.selected);
        }
        if let Mode::ExtensionView { view, .. } = &self.mode {
            if view["kind"] == "list" || view["kind"] == "grid" {
                if view["kind"] == "grid" {
                    if let Some(row) = grid_scroll_index(view, self.selected) {
                        self.results_scroll.scroll_to_item(row);
                    }
                } else {
                    self.results_scroll.scroll_to_item(self.selected);
                }
                if let Some(control) = self.extension_control.as_ref() {
                    let item_id = view["items"]
                        .as_array()
                        .and_then(|items| items.get(self.selected))
                        .and_then(|item| item["id"].as_str());
                    let controlled_id = view["selectedItemId"].as_str();
                    let controlled_index = view["selectedIndex"].as_u64();
                    if (controlled_id.is_some() && controlled_id != item_id)
                        || (controlled_id.is_none()
                            && controlled_index
                                .is_some_and(|index| index as usize != self.selected))
                        || (controlled_id.is_none() && controlled_index.is_none())
                    {
                        self.extension_selection_revision =
                            self.extension_selection_revision.saturating_add(1);
                    }
                    let _ = control.send(serde_json::json!({
                        "type":"selection",
                        "item_id":item_id,
                        "selection_revision":self.extension_selection_revision,
                    }));
                }
            }
        }
    }

    fn request_load_more(&self) {
        if let Mode::ExtensionView { view, .. } = &self.mode {
            if view["pagination"]["hasMore"] == true {
                if let Some(control) = &self.extension_control {
                    let _ = control.send(serde_json::json!({"type":"load_more"}));
                }
            }
        }
    }

    fn form_date_action_blocked(&mut self, cx: &mut Context<Self>) -> bool {
        if self.input.read(cx).is_composing() {
            self.status = Some(crate::i18n::text("Finish text composition before running an action").into());
            cx.notify();
            return true;
        }
        if self.invalid_date_drafts.is_empty() {
            return false;
        }
        self.status = Some(crate::i18n::text("Correct the invalid date before running an action").into());
        cx.notify();
        true
    }

    fn show_selected_form_field(&mut self, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.reset_inline_emoji(cx));
        if let Mode::ExtensionView { view, .. } = &self.mode {
            if view["kind"] == "form" {
                self.results_scroll.scroll_to_item(self.selected);
                let field = &view["fields"][self.selected];
                if !editable_form_row(field) {
                    self.input.update(cx, |input, cx| {
                        input.set_masked(false, cx);
                        input.set_multiline(false, cx);
                        input.set_editable(false, cx);
                        input.set_placeholder("", cx);
                        input.set_text("", cx);
                    });
                    self.configure_inline_emoji(cx);
                    return;
                }
                let choice = field["kind"] == "checkbox"
                    || field["kind"] == "dropdown"
                    || field["kind"] == "tagpicker"
                    || field["kind"] == "filepicker";
                let value = self
                    .invalid_date_drafts
                    .get(field["id"].as_str().unwrap_or(""))
                    .map(String::as_str)
                    .unwrap_or_else(|| field["value"].as_str().unwrap_or(""))
                    .to_owned();
                let placeholder = if field["kind"] == "checkbox" {
                    "Space to toggle"
                } else if field["kind"] == "dropdown" {
                    "Space for next option"
                } else if field["kind"] == "tagpicker" {
                    "←/→ select tag · Space toggle"
                } else if field["kind"] == "filepicker" {
                    "Space to choose files"
                } else {
                    field["placeholder"].as_str().unwrap_or("Enter value")
                };
                self.input.update(cx, |input, cx| {
                    input.set_masked(field["kind"] == "password", cx);
                    input.set_multiline(field["kind"] == "textarea", cx);
                    input.set_editable(!choice, cx);
                    input.set_placeholder(&crate::i18n::text(placeholder), cx);
                    input.set_text(if choice { "" } else { &value }, cx);
                });
            }
        }
        self.configure_inline_emoji(cx);
    }

    fn open_form_date_picker(&mut self, cx: &mut Context<Self>) {
        if let Mode::ExtensionView { view, .. } = &self.mode {
            let field = &view["fields"][self.selected];
            if let (Some(id), Some(control)) =
                (field["id"].as_str(), self.extension_control.clone())
            {
                let id = id.to_owned();
                let date_only = field["dateType"] == "date";
                let initial = field["value"]
                    .as_str()
                    .and_then(|value| parse_native_date(value, date_only));
                let receiver = date_picker::prompt_for_date(
                    cx,
                    date_only,
                    initial,
                    field["min"].as_i64(),
                    field["max"].as_i64(),
                );
                cx.spawn(async move |this, cx| match receiver.await {
                    Ok(Ok(Some(ms))) => {
                        let value = format_native_date(ms, date_only);
                        let _ = this.update(cx, |launcher, cx| {
                            launcher.invalid_date_drafts.remove(&id);
                            cx.notify();
                        });
                        let _ = control.send(
                            serde_json::json!({"type":"field", "field_id":id, "value":value}),
                        );
                    }
                    Ok(Ok(None)) => {}
                    result => {
                        if let Some(this) = this.upgrade() {
                            let _ = this.update(cx, |launcher, cx| {
                                launcher.status = Some(crate::i18n::text(&format!("Date picker failed: {result:?}")));
                                cx.notify();
                            });
                        }
                    }
                })
                .detach();
            }
        }
    }

    fn reload_extension_store(&mut self, cx: &mut Context<Self>) {
        self.extension_generation += 1;
        let generation = self.extension_generation;
        let entries = self.store.list();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send((extension_store_ui::view(entries), false));
            let installed = extension_store::installed().map(|packages| {
                packages
                    .into_iter()
                    .map(|p| (p.manifest, p.directory))
                    .collect()
            });
            let catalog = extension_store::catalog();
            let entries = Store::open(&default_db_path()).and_then(|store| store.list());
            let _ = sender.send((
                extension_store_ui::online_view(entries, catalog, installed),
                true,
            ));
        });
        cx.spawn(async move |this, cx| loop {
            match receiver.try_recv() {
                Ok((mut view, complete)) => {
                    let _ = this.update(cx, |launcher, cx| {
                        if launcher.extension_generation != generation || !matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true) { return; }
                        extension_store_ui::filter(&mut view, launcher.input.read(cx).text());
                        launcher.mode = Mode::ExtensionView { title: crate::i18n::text("Extension Store"), view };
                        launcher.selected = 0;
                        launcher.results_scroll.scroll_to_item(0);
                        cx.notify();
                    });
                    if complete { break; }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }).detach();
    }

    fn mutate_store_package(
        &mut self,
        action: String,
        item: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        if self.store_registration_pending {
            self.status = Some(crate::i18n::text("An extension operation is in progress…").into());
            return;
        }
        let Some(window) = cx.active_window() else {
            return;
        };
        let removing = action == "store:remove";
        let title = if removing {
            crate::i18n::text("Remove Extension?")
        } else if action == "store:update" {
            crate::i18n::text("Update Extension?")
        } else {
            crate::i18n::text("Install Extension?")
        };
        let message = if removing {
            crate::i18n::text("Commands will be unregistered. Store-managed package files will be removed; local source folders and saved extension data are preserved. Close running extension commands before continuing.")
        } else {
            crate::i18n::text(&format!("{}\n\nThe registry signature authenticates catalog metadata; it does not establish that extension code is safe. Commands run in a restricted worker but can request actions and data through XCast; file read isolation depends on Node permissions. Background and menu commands may run after installation. Only install extensions you trust.", item["title"].as_str().unwrap_or("Extension")))
        };
        self.store_registration_pending = true;
        let generation = self.extension_generation;
        cx.spawn(async move |this, cx| {
            // The input callback still borrows the window; prompt after it returns.
            let answer = cx.update_window(window, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    &title,
                    Some(&message),
                    &[
                        PromptButton::ok(if removing { crate::i18n::text("Remove") } else { crate::i18n::text("Continue") }),
                        PromptButton::cancel(crate::i18n::text("Cancel")),
                    ],
                    cx,
                )
            });
            let Ok(answer) = answer else {
                let _ = this.update(cx, |launcher, cx| { launcher.store_registration_pending = false; launcher.status = Some(crate::i18n::text("Could not open extension confirmation").into()); cx.notify(); });
                return;
            };
            if answer.await != Ok(0) {
                let _ = this.update(cx, |launcher, cx| { launcher.store_registration_pending = false; cx.notify(); });
                return;
            }
            let valid = this.update(cx, |launcher, cx| {
                let valid = launcher.extension_generation == generation && matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true);
                if valid { launcher.status = Some(crate::i18n::text("Applying extension change…").into()); }
                else { launcher.store_registration_pending = false; }
                cx.notify(); valid
            }).unwrap_or(false);
            if !valid { return; }
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let result = (|| -> Result<String> {
                    let store = Store::open(&default_db_path())?;
                    if removing {
                        let directory = extension::decode_path(&item["storeDirectory"])?;
                        extension_store::remove(&store, &directory)?;
                        Ok("Extension removed · saved data preserved".into())
                    } else {
                        let package = serde_json::from_value(item["storePackage"].clone())?;
                        let count = extension_store::install(&store, &package)?;
                        Ok(format!("Extension installed · Commands: {count}"))
                    }
                })().map_err(|error| format!("{error:#}"));
                let _ = sender.send(result);
            });
            loop {
                match receiver.try_recv() {
                    Ok(result) => {
                        let _ = this.update(cx, |launcher, cx| {
                            launcher.store_registration_pending = false;
                            if matches!(launcher.mode, Mode::Search) { launcher.refresh_search_catalog(); }
                            if matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true) {
                                launcher.status = Some(match result { Ok(message) => message, Err(error) => crate::i18n::text(&format!("Extension change failed: {error}")) });
                                launcher.reload_extension_store(cx);
                            }
                            cx.notify();
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |launcher, cx| { launcher.store_registration_pending = false; launcher.status = Some(crate::i18n::text("Extension operation stopped unexpectedly").into()); cx.notify(); });
                        break;
                    }
                }
            }
        }).detach();
    }

    fn add_local_extension(&mut self, cx: &mut Context<Self>) {
        if self.store_registration_pending {
            self.status = Some(crate::i18n::text("An extension operation is in progress…").into());
            return;
        }
        self.extension_generation += 1;
        let generation = self.extension_generation;
        let Some(window) = cx.active_window() else {
            self.status = Some(crate::i18n::text("Could not open folder picker").into());
            return;
        };
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() { Some(path) => path, None => return },
                Ok(Ok(None)) => return,
                result => {
                    let _ = this.update(cx, |launcher, cx| {
                        if launcher.extension_generation == generation && matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true) {
                            launcher.status = Some(crate::i18n::text(&format!("Folder picker failed: {result:?}"))); cx.notify();
                        }
                    });
                    return;
                }
            };
            let valid = this.update(cx, |launcher, _| launcher.extension_generation == generation && matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true)).unwrap_or(false);
            if !valid { return; }
            let message = crate::i18n::text(&format!("{}\n\nThis local package is unverified. Commands run in a restricted worker but can request actions and data through XCast; file read isolation depends on Node permissions. Background and menu commands may run after restart. Only add extensions you trust.", path.display()));
            let Ok(answer) = cx.update_window(window, |_, window, cx| window.prompt(PromptLevel::Warning, &crate::i18n::text("Add Local Extension?"), Some(&message), &[PromptButton::ok(crate::i18n::text("Add Local Extension")), PromptButton::cancel(crate::i18n::text("Cancel"))], cx)) else { return; };
            if answer.await != Ok(0) { return; }
            let valid = this.update(cx, |launcher, _| launcher.extension_generation == generation && matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true)).unwrap_or(false);
            if !valid { return; }
            let _ = this.update(cx, |launcher, cx| {
                launcher.store_registration_pending = true;
                launcher.status = Some(crate::i18n::text("Adding local extension…").into());
                cx.notify();
            });
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                // shortcut: registration reads have no timeout; add cancellation if selected filesystem reads stall.
                let result = Store::open(&default_db_path()).and_then(|store| extension::register(&store, &path)).map_err(|error| format!("{error:#}"));
                let _ = sender.send(result);
            });
            loop {
                match receiver.try_recv() {
                    Ok(result) => {
                        let _ = this.update(cx, |launcher, cx| {
                            launcher.store_registration_pending = false;
                            if matches!(launcher.mode, Mode::Search) && result.is_ok() {
                                launcher.refresh_search_catalog();
                                cx.notify();
                            }
                            if !matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true) { return; }
                            match result {
                                Ok(count) => {
                                    if launcher.extension_generation == generation {
                                        launcher.input.update(cx, |input, cx| input.set_text("", cx));
                                        launcher.extension_query.clear();
                                    }
                                    launcher.status = Some(crate::i18n::text(&format!("Added local extension · Commands: {count}")));
                                    launcher.reload_extension_store(cx);
                                }
                                Err(error) => launcher.status = Some(crate::i18n::text(&format!("Adding local extension failed: {error}"))),
                            }
                            cx.notify();
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |launcher, cx| {
                            launcher.store_registration_pending = false;
                            if matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true) {
                                launcher.status = Some(crate::i18n::text("Local extension registration stopped unexpectedly").into());
                                cx.notify();
                            }
                        });
                        break;
                    }
                }
            }
        }).detach();
    }

    fn end_remote_extension(&mut self, cx: &mut Context<Self>) {
        if self.remote_permission.is_none() {
            return;
        }
        if let Some(control) = self.extension_control.take() {
            let _ = control.send(serde_json::json!({"type":"close"}));
        }
        self.extension_generation += 1;
        self.close_notification(cx);
        self.set_mode(Mode::Search, "", "Search apps and commands", cx);
        cx.notify();
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_parent = None;
        self.command_settings_parent = None;
        self.remote_permission = None;
        if let Some(control) = self.extension_control.take() {
            let _ = control.send(serde_json::json!({"type":"close"}));
        }
        self.extension_generation += 1;
        self.extension_root = None;
        self.extension_icon = None;
        self.extension_depth = 0;
        self.close_notification(cx);
        self.set_mode(Mode::ExtensionView { title: crate::i18n::text("XCast Settings"), view: settings_view() }, "", "Search settings", cx);
    }

    fn return_to_settings(&mut self, cx: &mut Context<Self>) {
        let parent = self.settings_parent.take();
        self.open_settings(cx);
        if let Some((query, selected)) = parent {
            self.restore_settings_selection(&query, selected, cx);
        }
    }

    fn restore_settings_selection(&mut self, query: &str, selected: usize, cx: &mut Context<Self>) {
        if let Mode::ExtensionView { view, .. } = &mut self.mode {
            crate::saas_ui::filter(view, query);
            self.selected = selected.min(view["items"].as_array().map_or(0, |items| items.len().saturating_sub(1)));
        }
        self.results_scroll.scroll_to_item(self.selected);
        self.input.update(cx, |input, cx| input.set_text(query, cx));
    }

    fn return_to_command_settings(&mut self, cx: &mut Context<Self>) {
        let parent = self.command_settings_parent.take();
        self.open_command_settings(cx);
        if let Some((query, selected)) = parent {
            self.restore_settings_selection(&query, selected, cx);
        }
    }

    fn return_to_search(&mut self, cx: &mut Context<Self>) {
        let (query, selected) = self.search_parent.take().unwrap_or_default();
        self.set_mode(Mode::Search, &query, "Search apps and commands", cx);
        self.query = query;
        self.refresh();
        self.selected = selected.and_then(|id| self.entries.iter().position(|entry| entry.id == id)).unwrap_or(0);
        self.results_scroll.scroll_to_item(self.selected);
    }

    fn navigate_back(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.mode, Mode::ExtensionView { view, .. } if view["pending"] == true && (view["xcastSnippetImport"].is_string() || view["xcastSnippetExport"].is_string() || view["xcastQuicklinkImport"].is_string() || view["xcastQuicklinkExport"].is_string())) {
            self.status = Some("Please wait for the snippet operation to finish".into());
            cx.notify();
            return;
        }
        self.script_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.status = None;
        if self.expansion_request.is_some() {
            self.set_mode(Mode::Search, "", "Search apps and commands", cx);
            cx.hide();
        } else if self.emoji_snippet_return.is_some() && (matches!(self.mode, Mode::Name { .. } | Mode::Value { .. }) || matches!(self.host_form, Some(HostForm::Snippet(_)))) {
            self.return_to_emoji_snippet_parent(cx);
        } else if matches!(self.mode, Mode::ClipboardHistory) && self.clipboard_confirm_clear {
            self.clipboard_confirm_clear = false;
        } else if let Some(HostForm::EmojiKeywords { query, target }) = &self.host_form {
            let (query, target) = (query.clone(), target.clone());
            self.return_to_emoji(&query, &target, cx);
        } else if matches!(self.host_form, Some(HostForm::CommandPreferences(_))) && self.command_settings_parent.is_some() {
            self.return_to_command_settings(cx);
        } else if self.settings_parent.is_some() {
            self.return_to_settings(cx);
        } else if matches!(self.host_form, Some(HostForm::Preferences)) {
            self.open_settings(cx);
        } else if matches!(self.mode, Mode::ExtensionView { .. }) {
            if self.extension_depth > 1 || matches!(&self.mode, Mode::ExtensionView { view, .. } if view["submenuOpen"] == true) {
                if let Some(control) = self.extension_control.as_ref() {
                    let _ = control.send(serde_json::json!({"type":"pop"}));
                }
            } else {
                if let Some(control) = self.extension_control.take() {
                    let _ = control.send(serde_json::json!({"type":"close"}));
                }
                self.extension_generation += 1;
                self.close_notification(cx);
                self.return_to_search(cx);
            }
        } else if matches!(self.mode, Mode::Search) {
            cx.hide();
        } else {
            self.return_to_search(cx);
        }
        cx.notify();
    }

    fn open_command_settings(&mut self, cx: &mut Context<Self>) {
        self.refresh();
        let mut entries = self.search_index.entries().to_vec();
        for id in self.launcher_preferences.keys() {
            if !entries.iter().any(|entry| &entry.id == id) {
                entries.push(Entry { id:id.clone(), kind:EntryKind::Command, title:id.clone(),
                    subtitle:"No longer installed · clear its shortcut here".into(), target:String::new() });
            }
        }
        entries.sort_by(|a,b| a.title.cmp(&b.title));
        let items = entries.iter().map(|entry| {
            let pref = self.launcher_preferences.get(&entry.id).cloned().unwrap_or_default();
            serde_json::json!({"id":entry.id,"title":i18n::entry_title(entry),
                "subtitle":crate::i18n::text(&format!("Alias: {} · Shortcut: {}", if pref.alias.is_empty() {"—"} else {&pref.alias}, if pref.hotkey.is_empty() {"—"} else {&pref.hotkey})),
                "entry":entry, "actions":[{"id":"open","title":crate::i18n::text("Configure Command")}]})
        }).collect::<Vec<_>>();
        self.set_mode(Mode::ExtensionView { title:crate::i18n::text("Command Settings"),
            view:serde_json::json!({"kind":"list","xcastCommandSettings":true,"items":items,"empty":crate::i18n::text("No matching commands")}) }, "", "Search commands", cx);
    }

    fn open_command_preferences(&mut self, entry: Entry, cx: &mut Context<Self>) {
        self.command_settings_parent = matches!(&self.mode, Mode::ExtensionView { view, .. } if view["xcastCommandSettings"] == true)
            .then(|| (self.input.read(cx).text().to_owned(), self.selected));
        let pref = self.launcher_preferences.get(&entry.id).cloned().unwrap_or_default();
        self.set_host_form(HostForm::CommandPreferences(entry.clone()), Mode::ExtensionView {
            title:entry.title, view:serde_json::json!({"kind":"form","xcastLocalSettings":true,
                "fields":[
                    {"id":"alias","kind":"textfield","title":crate::i18n::text("Alias"),"value":pref.alias,"placeholder":crate::i18n::text("A short name to search for this command")},
                    {"id":"hotkey","kind":"textfield","title":crate::i18n::text("Global Shortcut"),"value":pref.hotkey,"placeholder":"Command+Shift+K"},
                    {"kind":"description","title":crate::i18n::text("On this Mac"),"text":crate::i18n::text("Changes apply immediately. Leave a field empty to remove it. Shortcuts in use are rejected without replacing your saved settings.")}
                ],"actions":[{"id":"save","title":crate::i18n::text("Save Command Settings")}]})
        }, &pref.alias, "Alias", cx);
    }

    fn open_general_settings(&mut self, cx: &mut Context<Self>) {
        let appearance = cx.global::<theme::Theme>().appearance.value();
        let behavior = if self.pop_to_root_suspended { "suspended" } else { "immediate" };
        self.set_host_form(HostForm::Preferences, Mode::ExtensionView {
            title: crate::i18n::text("General Settings"),
            view: serde_json::json!({"kind":"form", "xcastLocalSettings":true,
                "fields":[
                    {"id":"appearance", "kind":"dropdown", "title":crate::i18n::text("Appearance"), "value":appearance,
                     "options":[{"value":"system","title":crate::i18n::text("System")},{"value":"dark","title":crate::i18n::text("Dark")},{"value":"light","title":crate::i18n::text("Light")}]},
                    {"id":"behavior", "kind":"dropdown", "title":crate::i18n::text("Return to Search"), "value":behavior,
                     "options":[{"value":"suspended","title":crate::i18n::text("After Suspension")},{"value":"immediate","title":crate::i18n::text("Immediately")}]},
                    {"id":"language","kind":"dropdown","title":crate::i18n::text("Language"),"value":i18n::preference(),
                     "options":[{"value":"system","title":crate::i18n::text("Follow System")},{"value":"en","title":crate::i18n::text("English")},
                     {"value":"zh-CN","title":"简体中文"},{"value":"zh-TW","title":"繁體中文"},{"value":"ja","title":"日本語"}]},
                    {"id":"layout","kind":"dropdown","title":i18n::text("Window Size"),"value":theme::Layout::load(),
                     "options":[{"value":"compact","title":i18n::text("Compact")},{"value":"standard","title":i18n::text("Standard")},{"value":"spacious","title":i18n::text("Spacious")}]},
                    {"kind":"description", "title":crate::i18n::text("Make it yours"), "text":crate::i18n::text("Appearance applies immediately after saving. System follows macOS. Animations respect Reduce Motion in System Settings.")},
                    {"kind":"description", "title":crate::i18n::text("Local by default"), "text":crate::i18n::text("These preferences stay on this Mac. No account is required.")}
                ], "actions":[{"id":"save","title":crate::i18n::text("Save Preferences")}]})
        }, "", "", cx);
        self.extension_icon = None;
    }

    fn set_host_form(
        &mut self,
        form: HostForm,
        mode: Mode,
        text: &str,
        placeholder: &str,
        cx: &mut Context<Self>,
    ) {
        self.remote_permission = None;
        if let Some(control) = self.extension_control.take() {
            let _ = control.send(serde_json::json!({"type":"close"}));
        }
        self.extension_generation += 1;
        self.extension_depth = 0;
        self.extension_root = None;
        self.set_mode(mode, text, placeholder, cx);
        self.host_form = Some(form);
    }

    fn set_mode(&mut self, mode: Mode, text: &str, placeholder: &str, cx: &mut Context<Self>) {
        if abandons_emoji_snippet_draft(&self.mode, &mode) {
            self.emoji_snippet_return = None;
        }
        let changed_surface = std::mem::discriminant(&self.mode) != std::mem::discriminant(&mode)
            || match (&self.mode, &mode) {
                (Mode::Note { id: a, field: af, .. }, Mode::Note { id: b, field: bf, .. }) => a != b || af != bf,
                (Mode::ExtensionView { title: a, view: av }, Mode::ExtensionView { title: b, view: bv }) =>
                    a != b || av["kind"] != bv["kind"] || av["fields"][self.selected]["id"] != bv["fields"][self.selected]["id"],
                _ => false,
            };
        if changed_surface { self.input.update(cx, |input, cx| input.reset_inline_emoji(cx)); }
        self.emoji_menu = None;
        if matches!(self.mode, Mode::EmojiSearch) { self.emoji_generation = self.emoji_generation.wrapping_add(1); self.emoji_ai.clear(); self.emoji_ai_mode = false; self.emoji_ai_displayed = false; }
        self.ai_generation.fetch_add(1, Ordering::Relaxed);
        if matches!(&self.mode, Mode::ExtensionView { view, .. } if view["xcastAi"].is_string()) {
            if let Err(error) = self.ai_history.save(&ai_history::path()) { self.status = Some(error.to_string()); }
        }
        if matches!(self.mode, Mode::Search) && !matches!(mode, Mode::Search) {
            self.search_parent = Some((self.input.read(cx).text().to_owned(), self.entries.get(self.selected).map(|entry| entry.id.clone())));
        }
        if let Some(id) = self.expansion_request.take() {
            let _ = self.text_expander.respond(&id, None);
        }
        if let Some(id) = self.expansion_result.take() {
            let _ = self.text_expander.respond(&id, None);
        }
        if !matches!(&mode, Mode::ExtensionView { .. }) {
            self.remote_permission = None;
        }
        self.host_form = None;
        self.ax_focus = None;
        if !matches!(&mode, Mode::ExtensionView { .. }) || self.extension_control.is_none() {
            self.extension_icon = None;
        }
        if matches!(self.mode, Mode::FileSearch) {
            self.file_preview.close();
            self.file_generation
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let leaving_files = (matches!(self.mode, Mode::FileSearch | Mode::ClipboardHistory)
            || matches!(&self.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true))
            && matches!(mode, Mode::Search);
        if !matches!(&mode, Mode::ExtensionView { view, .. } if view["kind"] == "form") {
            self.invalid_date_drafts.clear();
        }
        if let Mode::ExtensionView { view, .. } = &mode {
            self.invalid_date_drafts.retain(|id, _| {
                view["fields"].as_array().is_some_and(|fields| {
                    fields.iter().any(|field| {
                        field["kind"] == "date" && field["id"].as_str() == Some(id.as_str())
                    })
                })
            });
        }
        if matches!(mode, Mode::Search) {
            self.settings_parent = None;
            self.command_settings_parent = None;
            self.search_parent = None;
        }
        self.mode = mode;
        if self.extension_control.is_none() {
            if let Mode::ExtensionView { view, .. } = &self.mode {
                self.selected = host_view_initial_selection(view);
            }
        }
        self.action_selection = match &self.mode {
            Mode::ExtensionView { view, .. } => extension_initial_action(view, self.selected),
            _ => 0,
        };
        self.action_panel_open = false;
        if leaving_files {
            self.query = text.to_owned();
            self.refresh();
        }
        let masked = matches!(&self.mode, Mode::ExtensionView { view, .. }
            if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "password");
        let choice = matches!(&self.mode, Mode::ExtensionView { view, .. }
            if view["kind"] == "form" && (!editable_form_row(&view["fields"][self.selected])
                || view["fields"][self.selected]["kind"] == "checkbox"
                || view["fields"][self.selected]["kind"] == "dropdown"
                || view["fields"][self.selected]["kind"] == "tagpicker"
                || view["fields"][self.selected]["kind"] == "filepicker"));
        let argument_choice = matches!(&self.mode, Mode::Arguments { fields, selected, .. } if !fields[*selected].options.is_empty());
        let multiline = matches!(
            &self.mode,
            Mode::Note {
                field: NoteField::Body,
                ..
            }
        ) || matches!(&self.mode, Mode::ExtensionView { view, .. }
                if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "textarea");
        let host_placeholder = self.extension_control.is_none();
        let localized_placeholder = if host_placeholder { i18n::text(placeholder) } else { placeholder.to_owned() };
        self.input.update(cx, |input, cx| {
            input.set_compact(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form"));
            input.set_masked(masked, cx);
            input.set_multiline(multiline, cx);
            input.set_editable(!choice && !argument_choice, cx);
            input.set_placeholder(
                &crate::i18n::text(if matches!(&self.mode, Mode::ExtensionView { view, .. }
                    if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "checkbox") {
                    "Space to toggle"
                } else if matches!(&self.mode, Mode::ExtensionView { view, .. }
                    if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "tagpicker") {
                    "←/→ select tag · Space toggle"
                } else if matches!(&self.mode, Mode::ExtensionView { view, .. }
                    if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "filepicker") {
                    "Space to choose files"
                } else if argument_choice {
                    "↑/↓ choose · Backspace clear"
                } else if choice {
                    "Space for next option"
                } else {
                    &localized_placeholder
                }),
                cx,
            );
            let draft = if let Mode::ExtensionView { view, .. } = &self.mode {
                self.invalid_date_drafts.get(view["fields"][self.selected]["id"].as_str().unwrap_or(""))
            } else { None };
            let value = if choice { "" } else { draft.map(String::as_str).unwrap_or(text) };
            if input.text() != value {
                input.set_text(value, cx);
            }
        });
        self.configure_inline_emoji(cx);
        debug_dev_launch(format!(
            "set_mode completed mode={} cx.notify",
            mode_name(&self.mode)
        ));
        cx.notify();
    }

    fn begin_create(&mut self, kind: EntryKind, cx: &mut Context<Self>) {
        self.begin_create_prefilled(kind, String::new(), String::new(), cx);
    }

    fn switch_argument(&mut self, next: usize, cx: &mut Context<Self>) {
        let current = self.input.read(cx).text().to_owned();
        let Mode::Arguments {
            fields,
            values,
            selected,
            ..
        } = &mut self.mode
        else {
            return;
        };
        values[*selected] = current;
        *selected = next.min(fields.len() - 1);
        let text = values[*selected].clone();
        let field = &fields[*selected];
        let choice = !field.options.is_empty();
        let placeholder = if field.placeholder.is_empty() {
            field.name.clone()
        } else {
            field.placeholder.clone()
        };
        self.input.update(cx, |input, cx| {
            input.set_editable(!choice, cx);
            input.set_placeholder(if choice { "↑/↓ choose · Backspace clear" } else { &placeholder }, cx);
            input.set_text(&text, cx);
        });
        cx.notify();
    }

    fn set_argument_choice(&mut self, value: String, cx: &mut Context<Self>) {
        if let Mode::Arguments { fields, values, selected, .. } = &mut self.mode {
            if value.is_empty() || fields[*selected].options.contains(&value) {
                values[*selected] = value.clone();
                self.input.update(cx, |input, cx| input.set_text(&value, cx));
                cx.notify();
            }
        }
    }

    fn expansion_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.text_expander.status.clone();
        let events = self.text_expander.take_requests();
        if before != self.text_expander.status && matches!(self.mode, Mode::TextExpansion) {
            self.status = Some(crate::i18n::text(&self.text_expander.status));
            cx.notify();
        }
        for event in events {
            let Some(id) = event["request_id"].as_str() else { continue; };
            if event["completed"] == true || event["cancelled"] == true {
                if self.expansion_result.as_deref() == Some(id) {
                    self.expansion_result = None;
                    if event["completed"] == true {
                        if let Some(status) = event["status"].as_str() {
                            self.status = Some(crate::i18n::text(status));
                            self.show_notification(serde_json::json!({"type":"hud", "title":crate::i18n::text(status)}), cx);
                        }
                    }
                    if event["cancelled"] == true {
                        self.status = Some(crate::i18n::text("Text Expansion cancelled; original text kept").into());
                        self.show_notification(serde_json::json!({"type":"hud", "title":crate::i18n::text("Text Expansion cancelled; original text kept")}), cx);
                    }
                }
            }
            if event["cancelled"] == true {
                if self.expansion_request.as_deref() == Some(id) {
                    self.expansion_request = None;
                    self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                    self.status = Some(crate::i18n::text("Text Expansion cancelled; original text kept").into());
                    cx.hide();
                }
                continue;
            }
            let Some(template) = event["template"].as_str() else { continue; };
            let start = (|| -> Result<()> {
                if uuid::Uuid::parse_str(id).is_err()
                    || template.encode_utf16().count() > 16_384
                    || !matches!(self.mode, Mode::Search)
                    || window.is_window_active()
                    || self.expansion_result.is_some()
                { bail!("launcher is busy"); }
                let keyword = event["keyword"].as_str().context("missing snippet keyword")?;
                let revision = event["revision"].as_str().context("missing snippet revision")?;
                let prepared = expansion_snapshot(self.store.snippet_expansions()?, keyword, revision, template)?;
                let fields = prepared.arguments()?;
                if fields.is_empty() {
                    let text = text_expansion::render_positioned(&prepared, &[])?;
                    self.text_expander.respond(id, Some(&text))?;
                    self.expansion_result = Some(id.to_owned());
                    return Ok(());
                }
                let placeholder = if fields[0].placeholder.is_empty() {
                    fields[0].name.clone()
                } else { fields[0].placeholder.clone() };
                let values = vec![String::new(); fields.len()];
                self.set_mode(Mode::Arguments {
                    entry: Entry { id: format!("text-expansion:{id}"), kind: EntryKind::Snippet,
                        title: "Expand Snippet".into(), subtitle: String::new(), target: template.into() },
                    fields, values, selected: 0, launch: None, snippet: Some(prepared), selection: None,
                }, "", &placeholder, cx);
                self.expansion_request = Some(id.to_owned());
                self.status = Some(crate::i18n::text("Enter values to expand · Escape keeps the original text").into());
                cx.activate(true);
                window.activate_window();
                window.focus(&self.input.read(cx).focus_handle(cx));
                Ok(())
            })();
            if let Err(error) = start {
                let _ = self.text_expander.respond(id, None);
                self.status = Some(crate::i18n::text(&format!("Text Expansion cancelled: {error}")));
                self.show_notification(serde_json::json!({"type":"hud", "title":crate::i18n::text(&format!("Text Expansion cancelled: {error}"))}), cx);
            }
        }
        if self.expansion_request.is_some() && !self.text_expander.running() {
            self.expansion_request = None;
            self.set_mode(Mode::Search, "", "Search apps and commands", cx);
            self.status = Some(crate::i18n::text("Text Expansion helper stopped; original text kept").into());
            cx.hide();
        }
        if self.expansion_result.is_some() && !self.text_expander.running() {
            self.expansion_result = None;
            self.show_notification(serde_json::json!({"type":"hud", "title":crate::i18n::text("Text Expansion helper stopped; check the original text")}), cx);
        }
    }

    fn submit_arguments(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let Mode::Arguments {
            entry,
            fields,
            values,
            selected,
            launch,
            snippet,
            selection,
            ..
        } = &self.mode
        else {
            return Ok(());
        };
        let selection = selection.clone();
        let mut entry = entry.clone();
        let mut values = values.clone();
        let launch = launch.clone();
        let snippet = snippet.clone();
        values[*selected] = self.input.read(cx).text().to_owned();
        if let Some((index, error)) =
            fields
                .iter()
                .zip(&values)
                .enumerate()
                .find_map(|(index, (field, value))| {
                    field
                        .resolved_value(value)
                        .err()
                        .map(|error| (index, error))
                })
        {
            self.switch_argument(index, cx);
            return Err(error);
        }
        if let Some(id) = self.expansion_request.clone() {
            let text = text_expansion::render_positioned(snippet.as_ref().context("snippet snapshot unavailable")?, &values)?;
            self.text_expander.respond(&id, Some(&text))?;
            self.expansion_request = None;
            self.set_mode(Mode::Search, "", "Search apps and commands", cx);
            self.expansion_result = Some(id);
            self.query.clear();
            self.refresh();
            cx.hide();
            return Ok(());
        }
        if entry.kind == EntryKind::ScriptCommand {
            let entry = entry.clone();
            let script = script_commands::load(&self.store, &entry)?;
            self.set_mode(Mode::Search, "", "Search apps and commands", cx);
            self.query.clear();
            self.refresh();
            return self.start_script(script, values, cx);
        }
        if entry.kind == EntryKind::Extension {
            let arguments = fields
                .iter()
                .zip(&values)
                .map(|(field, value)| {
                    (field.name.clone(), serde_json::Value::String(value.clone()))
                })
                .collect::<serde_json::Map<_, _>>();
            let mut launch = launch.unwrap_or_else(|| {
                serde_json::json!({
                    "type": "userInitiated",
                    "context": {},
                })
            });
            launch["arguments"] = serde_json::Value::Object(arguments);
            self.execute_entry(entry, Some(launch), cx)?;
            self.set_mode(Mode::Search, "", "Search apps and commands", cx);
            self.query.clear();
            self.refresh();
            return Ok(());
        }
        entry.target = if let Some(snippet) = &snippet {
            if entry.kind == EntryKind::Quicklink {
                text_expansion::render_quicklink(snippet, &values, selection.as_deref())?
            } else {
                text_expansion::render_prepared(snippet, &values, true)?
            }
        } else { argument_target(&entry, &values)? };
        // Execute the resolved copy, leaving the saved template intact.
        self.execute_entry(entry, launch, cx)?;
        self.set_mode(Mode::Search, "", "Search apps and commands", cx);
        self.query.clear();
        self.refresh();
        Ok(())
    }

    fn begin_note(&mut self, entry: Option<Entry>, cx: &mut Context<Self>) {
        let (id, title, body) = entry.map_or((None, String::new(), String::new()), |entry| {
            (Some(entry.id), entry.title, entry.target)
        });
        self.set_mode(
            Mode::Note {
                id,
                title: title.clone(),
                body,
                field: NoteField::Title,
            },
            &title,
            "Note title",
            cx,
        );
        self.status = None;
    }

    fn switch_note_field(&mut self, field: NoteField, cx: &mut Context<Self>) {
        let current = self.input.read(cx).text().to_owned();
        if let Mode::Note {
            id,
            title,
            body,
            field: active,
        } = &self.mode
        {
            let (mut title, mut body) = (title.clone(), body.clone());
            match active {
                NoteField::Title => title = current,
                NoteField::Body => body = current,
            }
            let text = if field == NoteField::Title {
                &title
            } else {
                &body
            }
            .clone();
            self.set_mode(
                Mode::Note {
                    id: id.clone(),
                    title,
                    body,
                    field,
                },
                &text,
                if field == NoteField::Title {
                    "Note title"
                } else {
                    "Note body"
                },
                cx,
            );
        }
    }

    fn save_note(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let current = self.input.read(cx).text().to_owned();
        let Mode::Note {
            id,
            title,
            body,
            field,
        } = &self.mode
        else {
            return Ok(());
        };
        let (mut title, mut body) = (title.clone(), body.clone());
        match field {
            NoteField::Title => title = current,
            NoteField::Body => body = current,
        }
        let title = title.trim().to_owned();
        if title.is_empty() {
            bail!("Note title is required");
        }
        if body.len() > 1024 * 1024 {
            bail!("Note body exceeds 1 MiB");
        }
        self.store.upsert(&Entry {
            id: id
                .clone()
                .unwrap_or_else(|| format!("note:{}", uuid::Uuid::new_v4())),
            kind: EntryKind::Note,
            title,
            subtitle: note_preview(&body),
            target: body,
        })?;
        self.set_mode(Mode::Search, "", "Search apps and commands", cx);
        self.refresh();
        Ok(())
    }

    fn begin_create_prefilled(
        &mut self,
        kind: EntryKind,
        name: String,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.begin_create_prefilled_with_metadata(kind, name, value, None, None, None, cx);
    }

    fn begin_create_prefilled_with_metadata(
        &mut self,
        kind: EntryKind,
        name: String,
        value: String,
        icon: Option<String>,
        application: Option<String>,
        keyword: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if kind == EntryKind::Snippet {
            self.open_snippet_form(None, name, value, keyword.unwrap_or_default(), cx);
            return;
        }
        let placeholder = if kind == EntryKind::Quicklink {
            "Quicklink name"
        } else {
            "Snippet name"
        };
        self.set_mode(
            Mode::Name {
                kind,
                id: None,
                existing_target: value,
                quicklink_icon: icon,
                quicklink_application: application,
                snippet_keyword: keyword,
            },
            &name,
            placeholder,
            cx,
        );
        self.status = None;
    }

    fn open_snippet_form(&mut self, id: Option<String>, name: String, body: String, keyword: String, cx: &mut Context<Self>) {
        let editing = id.is_some();
        self.set_host_form(HostForm::Snippet(id), Mode::ExtensionView {
            title: i18n::text(if editing { "Edit Snippet" } else { "Create Snippet" }),
            view: serde_json::json!({"kind":"form", "xcastSnippet":true, "fields":[
                {"id":"name", "kind":"textfield", "title":i18n::text("Name"), "value":name},
                {"id":"body", "kind":"textarea", "title":i18n::text("Text"), "value":body},
                {"id":"keyword", "kind":"textfield", "title":i18n::text("Keyword"), "value":keyword}
            ], "actions":[{"id":"save", "title":i18n::text("Save Snippet")}]}),
        }, &name, "Name", cx);
        self.selected = usize::from(editing);
        self.show_selected_form_field(cx);
        if !editing {
            self.input.update(cx, |input, cx| {
                let length = input.text().encode_utf16().count();
                input.set_accessible_selection(0, length, cx);
            });
        }
        self.status = None;
    }

    fn begin_edit(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return;
        };
        if entry.kind == EntryKind::Note {
            self.begin_note(Some(entry), cx);
            return;
        }
        if entry.kind == EntryKind::Snippet {
            match self.store.content_document(&entry.id).and_then(|document| {
                let document = document.context("Snippet not found")?;
                let inactive = crate::sharing::keyword_inactive(&self.store, &document)?;
                Ok((document.metadata.snippet_keyword, inactive))
            }) {
                Ok((keyword, inactive)) => {
                    self.open_snippet_form(Some(entry.id), entry.title, entry.target, keyword, cx);
                    if inactive {
                        self.status = Some("Keyword inactive because it is already in use · Choose another keyword".into());
                    }
                }
                Err(error) => self.status = Some(error.to_string()),
            }
            return;
        }
        if !matches!(entry.kind, EntryKind::Quicklink | EntryKind::Snippet) {
            self.status = Some(crate::i18n::text("Select a Quicklink, Snippet or Note to edit").into());
            return;
        }
        self.set_mode(
            Mode::Name {
                kind: entry.kind,
                id: Some(entry.id.clone()),
                existing_target: entry.target,
                quicklink_icon: if entry.kind == EntryKind::Quicklink {
                    self.store
                        .quicklink_metadata(&entry.id)
                        .ok()
                        .flatten()
                        .and_then(|m| m.0)
                } else {
                    None
                },
                quicklink_application: if entry.kind == EntryKind::Quicklink {
                    self.store
                        .quicklink_metadata(&entry.id)
                        .ok()
                        .flatten()
                        .and_then(|m| m.1)
                } else {
                    None
                },
                snippet_keyword: if entry.kind == EntryKind::Snippet {
                    self.store.snippet_keyword(&entry.id).ok().flatten()
                } else {
                    None
                },
            },
            &entry.title,
            "Edit name",
            cx,
        );
        self.status = None;
    }

    fn begin_snippet_import(&mut self, cx: &mut Context<Self>) {
        let token = uuid::Uuid::new_v4().to_string();
        self.set_mode(Mode::ExtensionView { title: "Import Snippets".into(), view: serde_json::json!({"kind":"detail", "xcastSnippetLoading":token, "markdown":"Choose a snippet JSON file to review before importing."}) }, "", "Escape to cancel", cx);
        let receiver = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose".into()) });
        cx.spawn(async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                _ => { let _ = this.update(cx, |l, cx| { if matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastSnippetLoading"] == token) { l.status = Some("Could not open file picker".into()); cx.notify(); } }); return; }
            };
            let Some(path) = path else { let _ = this.update(cx, |l, cx| { if matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastSnippetLoading"] == token) { l.navigate_back(cx); } }); return; };
            let current = this.update(cx, |l, _| matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastSnippetLoading"] == token)).unwrap_or(false);
            if !current { return; }
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || { let _ = tx.send(xcast_core::snippet_json::read(&path)); });
            loop {
                match rx.try_recv() {
                    Ok(result) => { let _ = this.update(cx, |l, cx| {
                        if !matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastSnippetLoading"] == token) { return; }
                        match result {
                            Ok(items) => { l.set_mode(Mode::ExtensionView { title:"Review Snippets".into(), view:snippet_json::review(&items, &token) }, "", "Review each item · Confirm Import or Cancel", cx); l.status = Some(format!("{} snippets ready to import", items.len())); }
                            Err(error) => l.status = Some(format!("Could not read snippets: {error:#}")),
                        }
                        cx.notify();
                    }); break; }
                    Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                    Err(_) => break,
                }
            }
        }).detach();
    }

    fn begin_snippet_export(&mut self, cx: &mut Context<Self>) {
        self.set_mode(Mode::ExtensionView { title:"Export Snippets".into(), view:serde_json::json!({"kind":"detail", "xcastSnippetExport":uuid::Uuid::new_v4().to_string(), "markdown":"Exports unencrypted JSON containing only name, text and requested keyword. Tagged snippets cannot be exported in this format. This is not a full backup; local expansion settings are excluded.", "actions":[{"id":"choose", "title":"Choose Save Location"}, {"id":"cancel", "title":"Cancel"}]}) }, "", "Escape to cancel", cx);
    }

    fn begin_quicklink_import(&mut self, cx: &mut Context<Self>) {
        let token = uuid::Uuid::new_v4().to_string();
        self.set_mode(Mode::ExtensionView { title: "Import Quicklinks".into(), view: serde_json::json!({"kind":"detail", "xcastQuicklinkLoading":token, "markdown":"Choose a Quicklink JSON file to review before importing."}) }, "", "Escape to cancel", cx);
        let receiver = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose".into()) });
        cx.spawn(async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                _ => { let _ = this.update(cx, |l, cx| { if matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastQuicklinkLoading"] == token) { l.status = Some("Could not open file picker".into()); cx.notify(); } }); return; }
            };
            let Some(path) = path else { let _ = this.update(cx, |l, cx| { if matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastQuicklinkLoading"] == token) { l.navigate_back(cx); } }); return; };
            let current = this.update(cx, |l, _| matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastQuicklinkLoading"] == token)).unwrap_or(false);
            if !current { return; }
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || { let _ = tx.send(xcast_core::quicklink_json::read(&path)); });
            loop {
                match rx.try_recv() {
                    Ok(result) => { let _ = this.update(cx, |l, cx| {
                        if !matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastQuicklinkLoading"] == token) { return; }
                        match result {
                            Ok(items) => { l.set_mode(Mode::ExtensionView { title:"Review Quicklinks".into(), view:quicklink_json::review(&items, &token) }, "", "Review each item · Confirm Import or Cancel", cx); l.status = Some(format!("{} quicklinks ready · Paths, deeplinks and unsupported placeholders may not launch", items.len())); }
                            Err(error) => l.status = Some(format!("Could not read quicklinks: {error:#}")),
                        }
                        cx.notify();
                    }); break; }
                    Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                    Err(_) => break,
                }
            }
        }).detach();
    }

    fn begin_quicklink_export(&mut self, cx: &mut Context<Self>) {
        self.set_mode(Mode::ExtensionView { title:"Export Quicklinks".into(), view:serde_json::json!({"kind":"detail", "xcastQuicklinkExport":uuid::Uuid::new_v4().to_string(), "markdown":"Exports unencrypted JSON with name, link, icon and application. Tagged Quicklinks or custom subtitles cannot be exported. Alias, hotkey and provenance are excluded; icon and application are device-local.", "actions":[{"id":"choose", "title":"Choose Save Location"}, {"id":"cancel", "title":"Cancel"}]}) }, "", "Escape to cancel", cx);
    }

    fn begin_delete(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return;
        };
        if !matches!(
            entry.kind,
            EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note | EntryKind::Extension
        ) {
            self.status = Some(crate::i18n::text("Select a Quicklink, Snippet, Note or Extension to delete").into());
            return;
        }
        self.set_mode(
            Mode::ConfirmDelete {
                id: entry.id,
                title: entry.title,
            },
            "",
            "Press Return to delete, Escape to cancel",
            cx,
        );
        self.status = None;
    }

    fn submit_extension_shortcut(&mut self, id: &str, cx: &mut Context<Self>) -> Result<()> {
        let Mode::ExtensionView { view, .. } = &self.mode else {
            return Ok(());
        };
        let actions = extension_actions(view, self.selected);
        let Some(index) = actions
            .as_array()
            .and_then(|actions| actions.iter().position(|action| action["id"] == id))
        else {
            return Ok(());
        };
        // Use the same date dialog, host actions and dismissal as click/Return.
        self.submit_with_action(index, cx)
    }

    fn submit(&mut self, cx: &mut Context<Self>) -> Result<()> {
        self.submit_with_action(self.action_selection, cx)
    }

    fn submit_with_action(
        &mut self,
        action_selection: usize,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.action_panel_open && matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch) {
            return self.submit_launcher_action(action_selection, cx);
        }
        if self.form_date_action_blocked(cx) {
            return Ok(());
        }
        if let Mode::Arguments {
            fields, selected, ..
        } = &self.mode
        {
            if *selected + 1 < fields.len() {
                self.switch_argument(*selected + 1, cx);
                return Ok(());
            }
            return self.submit_arguments(cx);
        }
        if let Mode::Note { field, .. } = &self.mode {
            if *field == NoteField::Title {
                self.switch_note_field(NoteField::Body, cx);
                return Ok(());
            }
            return self.save_note(cx);
        }
        let raw_value = self.input.read(cx).text().to_owned();
        let value = raw_value.trim().to_owned();
        match &self.mode {
            Mode::TextExpansion => return self.expansion_action("save", cx),
            Mode::SnippetKeyword { id, .. } => {
                self.store.set_snippet_keyword(id, &value)?;
                self.text_expander.retry();
                self.text_expander
                    .sync(&self.store, &Self::expansion_data())?;
                self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                self.query.clear();
                self.refresh();
                self.status = Some(
                    "Keyword saved locally. Search Text Expansion to enable or manage permissions."
                        .into(),
                );
            }
            Mode::EmojiSearch => return self.emoji_action(emoji_primary_action(self.emoji_preferences.primary_action, false), None, cx),
            Mode::Search | Mode::FileSearch => return self.launch(cx),
            Mode::ClipboardHistory => return self.clipboard_action(ClipboardAction::Paste, cx),
            Mode::ExtensionView { view, .. } => {
                if view["xcastSnippetImport"].is_string() {
                    if view["pending"] == true { return Ok(()); }
                    let action = extension_actions(view, self.selected).get(action_selection).and_then(|a| a["id"].as_str()).unwrap_or("");
                    if action == "cancel" { self.navigate_back(cx); return Ok(()); }
                    if action == "confirm" {
                        let token = view["xcastSnippetImport"].as_str().unwrap_or_default().to_owned();
                        let documents = view["documents"].clone();
                        if let Mode::ExtensionView { view, .. } = &mut self.mode { view["pending"] = true.into(); }
                        self.status = Some("Importing snippets…".into());
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let result = (|| -> Result<_> {
                                let items: Vec<xcast_core::snippet_json::SnippetJson> = serde_json::from_value(documents)?;
                                Store::open(&default_db_path())?.import_snippets(&items)
                            })();
                            let _ = tx.send(result);
                        });
                        cx.spawn(async move |this, cx| loop { match rx.try_recv() {
                            Ok(result) => { let _ = this.update(cx, |l, cx| {
                                if !matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastSnippetImport"] == token) { return; }
                                match result {
                                    Ok(result) => {
                                        l.set_mode(Mode::Search, "", "Search apps and commands", cx);
                                        l.refresh();
                                        l.status = Some(format!("Imported {} snippets · {} keywords inactive due to duplicates", result.imported, result.inactive_keywords));
                                    }
                                    Err(error) => {
                                        if let Mode::ExtensionView { view, .. } = &mut l.mode { view["pending"] = false.into(); }
                                        l.status = Some(format!("Import failed: {error:#}"));
                                    }
                                }
                                cx.notify();
                            }); break; }
                            Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; }
                            Err(_) => break,
                        }}).detach();
                    }
                    return Ok(());
                }
                if view["xcastSnippetExport"].is_string() {
                    if view["pending"] == true { return Ok(()); }
                    let action = extension_actions(view, self.selected).get(action_selection).and_then(|a| a["id"].as_str()).unwrap_or("");
                    if action == "cancel" { self.navigate_back(cx); return Ok(()); }
                    if action != "choose" { return Ok(()); }
                    let token = view["xcastSnippetExport"].as_str().unwrap_or_default().to_owned();
                    if let Mode::ExtensionView { view, .. } = &mut self.mode { view["pending"] = true.into(); }
                    let directory = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
                    let receiver = cx.prompt_for_new_path(&directory, Some("snippets.json"));
                    cx.spawn(async move |this, cx| {
                        let result = receiver.await;
                        let current = this.update(cx, |l, _| matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastSnippetExport"] == token)).unwrap_or(false);
                        if !current { return; }
                        let path = match result {
                            Ok(Ok(Some(path))) => path,
                            other => { let _ = this.update(cx, |l, cx| { if let Mode::ExtensionView { view, .. } = &mut l.mode { if view["xcastSnippetExport"] == token {
                                view["pending"] = false.into();
                                if !matches!(other, Ok(Ok(None))) { l.status = Some("Could not open save picker".into()); }
                                cx.notify();
                            } } }); return; }
                        };
                        let _ = this.update(cx, |l, cx| { if matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastSnippetExport"] == token) { l.status = Some("Exporting snippets…".into()); cx.notify(); } });
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let result = (|| -> Result<usize> {
                                let items = Store::open(&default_db_path())?.export_snippets()?;
                                xcast_core::snippet_json::write(&path, &items)?;
                                Ok(items.len())
                            })();
                            let _ = tx.send(result);
                        });
                        loop { match rx.try_recv() {
                            Ok(result) => { let _ = this.update(cx, |l, cx| { if let Mode::ExtensionView { view, .. } = &mut l.mode { if view["xcastSnippetExport"] == token {
                                view["pending"] = false.into();
                                l.status = Some(match result { Ok(count) => format!("Exported {count} snippets as unencrypted JSON"), Err(error) => format!("Export failed: {error:#}") }); cx.notify();
                            } }}); break; },
                            Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                            Err(_) => break,
                        }}
                    }).detach();
                    return Ok(());
                }
                if view["xcastQuicklinkImport"].is_string() {
                    if view["pending"] == true { return Ok(()); }
                    let action = extension_actions(view, self.selected).get(action_selection).and_then(|a| a["id"].as_str()).unwrap_or("");
                    if action == "cancel" { self.navigate_back(cx); return Ok(()); }
                    if action == "confirm" {
                        let token = view["xcastQuicklinkImport"].as_str().unwrap_or_default().to_owned();
                        let documents = view["documents"].clone();
                        if let Mode::ExtensionView { view, .. } = &mut self.mode { view["pending"] = true.into(); }
                        self.status = Some("Importing quicklinks…".into());
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let result = (|| -> Result<_> {
                                let items: Vec<xcast_core::quicklink_json::QuicklinkJson> = serde_json::from_value(documents)?;
                                Store::open(&default_db_path())?.import_quicklinks(&items)
                            })();
                            let _ = tx.send(result);
                        });
                        cx.spawn(async move |this, cx| loop { match rx.try_recv() {
                            Ok(result) => { let _ = this.update(cx, |l, cx| {
                                if !matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastQuicklinkImport"] == token) { return; }
                                match result {
                                    Ok(result) => {
                                        l.set_mode(Mode::Search, "", "Search apps and commands", cx);
                                        l.refresh();
                                        l.status = Some(format!("Imported {} quicklinks · {} duplicates skipped", result.imported, result.skipped_duplicates));
                                    }
                                    Err(error) => {
                                        if let Mode::ExtensionView { view, .. } = &mut l.mode { view["pending"] = false.into(); }
                                        l.status = Some(format!("Import failed: {error:#}"));
                                    }
                                }
                                cx.notify();
                            }); break; }
                            Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; }
                            Err(_) => break,
                        }}).detach();
                    }
                    return Ok(());
                }
                if view["xcastQuicklinkExport"].is_string() {
                    if view["pending"] == true { return Ok(()); }
                    let action = extension_actions(view, self.selected).get(action_selection).and_then(|a| a["id"].as_str()).unwrap_or("");
                    if action == "cancel" { self.navigate_back(cx); return Ok(()); }
                    if action != "choose" { return Ok(()); }
                    let token = view["xcastQuicklinkExport"].as_str().unwrap_or_default().to_owned();
                    if let Mode::ExtensionView { view, .. } = &mut self.mode { view["pending"] = true.into(); }
                    let directory = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
                    let receiver = cx.prompt_for_new_path(&directory, Some("quicklinks.json"));
                    cx.spawn(async move |this, cx| {
                        let result = receiver.await;
                        let current = this.update(cx, |l, _| matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastQuicklinkExport"] == token)).unwrap_or(false);
                        if !current { return; }
                        let path = match result {
                            Ok(Ok(Some(path))) => path,
                            other => { let _ = this.update(cx, |l, cx| { if let Mode::ExtensionView { view, .. } = &mut l.mode { if view["xcastQuicklinkExport"] == token {
                                view["pending"] = false.into();
                                if !matches!(other, Ok(Ok(None))) { l.status = Some("Could not open save picker".into()); }
                                cx.notify();
                            } } }); return; }
                        };
                        let _ = this.update(cx, |l, cx| { if matches!(&l.mode, Mode::ExtensionView { view, .. } if view["xcastQuicklinkExport"] == token) { l.status = Some("Exporting quicklinks…".into()); cx.notify(); } });
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let result = (|| -> Result<usize> {
                                let items = Store::open(&default_db_path())?.export_quicklinks()?;
                                xcast_core::quicklink_json::write(&path, &items)?;
                                Ok(items.len())
                            })();
                            let _ = tx.send(result);
                        });
                        loop { match rx.try_recv() {
                            Ok(result) => { let _ = this.update(cx, |l, cx| { if let Mode::ExtensionView { view, .. } = &mut l.mode { if view["xcastQuicklinkExport"] == token {
                                view["pending"] = false.into();
                                l.status = Some(match result { Ok(count) => format!("Exported {count} quicklinks as unencrypted JSON"), Err(error) => format!("Export failed: {error:#}") }); cx.notify();
                            } }}); break; },
                            Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                            Err(_) => break,
                        }}
                    }).detach();
                    return Ok(());
                }
                if let Some(HostForm::Snippet(id)) = &self.host_form {
                    let field = |index: usize| if self.selected == index { raw_value.as_str() } else { view["fields"][index]["value"].as_str().unwrap_or("") };
                    let name = field(0).trim();
                    let body = field(1);
                    let keyword = field(2);
                    if name.is_empty() { bail!("Name is required"); }
                    if body.trim().is_empty() { bail!("Value is required"); }
                    let id = id.clone().unwrap_or_else(new_emoji_snippet_id);
                    self.store.upsert_snippet_with_keyword(&Entry { id, kind: EntryKind::Snippet, title: name.to_owned(), subtitle: "Copy snippet".into(), target: body.to_owned() }, keyword)?;
                    if self.emoji_snippet_return.is_some() { self.return_to_emoji_snippet_parent(cx); }
                    else { self.set_mode(Mode::Search, "", "Search apps and commands", cx); self.refresh(); }
                    return Ok(());
                }
                if let Some(HostForm::EmojiKeywords { query, target }) = &self.host_form {
                    let (query, target) = (query.clone(), target.clone());
                    let cancel = extension_actions(view, self.selected).get(action_selection).and_then(|action| action["id"].as_str()) == Some("cancel");
                    if !cancel {
                        let keywords = raw_value.trim();
                        let mut preferences = self.store.emoji_preferences()?;
                        if keywords.is_empty() { preferences.custom_keywords.remove(&target); }
                        else { preferences.custom_keywords.insert(target.clone(), keywords.to_owned()); }
                        self.store.set_emoji_preferences(&preferences)?;
                        self.emoji_preferences = preferences;
                        self.emoji_preferences_error = None;
                    }
                    self.return_to_emoji(&query, &target, cx);
                    return Ok(());
                }
                if matches!(self.host_form, Some(HostForm::Cloud)) {
                    cloud::Settings {url:view["fields"][0]["value"].as_str().unwrap_or("").trim().into(),
                        store_public_key:view["fields"][1]["value"].as_str().unwrap_or("").trim().into()}.save()?;
                    self.return_to_settings(cx);
                    self.status = Some(crate::i18n::text("Cloud connection saved on this Mac").into());
                    return Ok(());
                }
                if matches!(self.host_form, Some(HostForm::Preferences)) {
                    let appearance: theme::Appearance = serde_json::from_value(view["fields"][0]["value"].clone()).context("Invalid appearance")?;
                    let suspended = match view["fields"][1]["value"].as_str() {
                        Some("suspended") => true,
                        Some("immediate") => false,
                        _ => bail!("Invalid window behavior"),
                    };
                    let language = view["fields"][2]["value"].as_str().context("Invalid language")?.to_owned();
                    let layout: theme::Layout = serde_json::from_value(view["fields"][3]["value"].clone()).context("Invalid window size")?;
                    layout.save()?;
                    self.pending_layout = Some(layout);
                    i18n::save(&language)?;
                    window_lifecycle::menus(cx);
                    save_pop_to_root_suspended(&pop_to_root_settings_path(), suspended)?;
                    appearance.save(&appearance_settings_path())?;
                    self.pop_to_root_suspended = suspended;
                    cx.global_mut::<theme::Theme>().appearance = appearance;
                    self.return_to_settings(cx);
                    self.status = Some(crate::i18n::text("Preferences saved on this Mac").into());
                    cx.refresh_windows();
                    return Ok(());
                }
                if self.extension_control.is_none() && view["xcastOAuthAccounts"] == true {
                    let id = view["items"][self.selected]["id"].as_str().context("Select an authorization")?.to_owned();
                    self.status = Some(i18n::text("Disconnecting authorization…").into());
                    cx.spawn(async move |this,cx| {
                        let result = cx.background_executor().spawn(async move { oauth_accounts::disconnect(&id) }).await;
                        let _ = this.update(cx, |launcher,cx| {
                            launcher.status = result.err().map(|e|e.to_string());
                            if let Ok(model) = oauth_accounts::view() {
                                if matches!(&launcher.mode,Mode::ExtensionView {view,..} if view["xcastOAuthAccounts"] == true) {
                                    launcher.set_mode(Mode::ExtensionView {title:i18n::text("Extension Authorizations"),view:model}, "", "",cx);
                                }
                            }
                            cx.notify();
                        });
                    }).detach();
                    return Ok(());
                }
                if self.extension_control.is_none() && view["xcastCalculatorHistory"] == true {
                    let actions = extension_actions(&view, self.selected);
                    match actions[action_selection]["id"].as_str().unwrap_or("") {
                        "copy-calculation" => {
                            let entry: Entry = serde_json::from_value(view["items"][self.selected]["calculation"].clone())?;
                            self.execute_entry_inner(entry, None, cx)?;
                            self.status = Some(i18n::text("Copied to clipboard"));
                        },
                        "delete-calculation" => self.store.delete_calculation(Some(view["items"][self.selected]["id"].as_str().context("Select a calculation")?))?,
                        "clear-calculations" => self.store.delete_calculation(None)?,
                        _ => {},
                    }
                    self.open_calculator_history(cx)?;
                    return Ok(());
                }
                if self.extension_control.is_none() && view["xcastLocalAI"] == true {
                    let action = extension_actions(view,self.selected).get(action_selection).and_then(|a|a["id"].as_str()).unwrap_or("").to_owned();
                    let mut model = view.clone();
                    if model["kind"] == "form" && host_text_editable_form_row(&model["fields"][self.selected]) {
                        model["fields"][self.selected]["value"] = raw_value.clone().into();
                    }
                    return self.provider_action(model,&action,cx);
                }
                if self.extension_control.is_none() && (view["xcastAi"].is_string() || view["xcastAiHistory"] == true) {
                    let actions = extension_actions(&view, self.selected);
                    let action = actions[action_selection]["id"].as_str().unwrap_or("");
                    let id = view["xcastAi"].as_str().or_else(|| view["items"][self.selected]["id"].as_str()).unwrap_or("").to_owned();
                    match action {
                        "new-ai" => return self.execute_entry_inner(Entry {id:"xcast:ai-commands".into(), kind:EntryKind::Command,title:String::new(),subtitle:String::new(),target:String::new()},None,cx),
                        "open-ai" | "stop-ai" => {
                            self.status = None;
                            self.set_mode(Mode::ExtensionView {title:i18n::text(if self.ai_history.get(&id)?.protocol.is_empty() {"SaaS AI"} else {"AI Commands"}),view:ai_views::view(&self.ai_history,&id,false)?}, "", "Escape to return",cx);
                        },
                        "retry-ai" => {
                            if !self.ai_history.get(&id)?.protocol.is_empty() {core_ai::check_conversation(&ai_views::settings(&serde_json::Value::Null)?,self.ai_history.get(&id)?)?;}
                            let original = self.ai_history.get(&id)?.messages.clone();
                            let prompt = self.ai_history.retry(&id)?;
                            if let Err(error) = self.send_ai(id.clone(), prompt, cx) {self.ai_history.get_mut(&id)?.messages = original; return Err(error);}
                        },
                        "continue-ai" => {
                            let chat = self.ai_history.get(&id)?;
                            if !chat.protocol.is_empty() {
                                let mut form = ai_views::form(&core_ai::load()?);
                                form["conversationId"] = id.into();
                                ai_views::attach(&mut form,chat.documents.clone());
                                ai_views::set_field(&mut form,"tools",chat.tools.into());
                                self.set_mode(Mode::ExtensionView {title:i18n::text("Continue Conversation…"),view:form},"","",cx);
                                return Ok(());
                            }
                            let team = chat.team.clone();
                            let name = if chat.team_name.is_empty() { i18n::text("Team AI") } else { chat.team_name.clone() };
                            let mut form = crate::saas_ui::ai_form_models(&serde_json::json!([{"id":team,"name":name}]), &serde_json::json!([]), &chat.model);
                            form["conversationId"] = id.into();
                            self.set_mode(Mode::ExtensionView {title:i18n::text("Continue Conversation…"),view:form}, "", "Prompt",cx);
                        },
                        "copy-ai" | "paste-ai" => {
                            let answer = self.ai_history.get(&id)?.messages.iter().rev().find(|m|m.role == "assistant" && !m.content.is_empty()).context("No AI answer available")?.content.clone();
                            clipboard::request(&serde_json::json!({"method":"write","text":answer}))?;
                            self.status = Some(i18n::text("Copied to clipboard"));
                            if action == "paste-ai" {
                                cx.hide();
                                cx.spawn(async move |this,cx| {
                                    Timer::after(Duration::from_millis(50)).await;
                                    let result = cx.background_executor().spawn(async {clipboard::paste()}).await;
                                    let _ = this.update(cx,|launcher,cx|{launcher.status=result.err().map(|e|e.to_string());cx.notify();});
                                }).detach();
                            }
                        },
                        "private-ai" | "clear-ai" => {
                            // Leaving the active conversation cancels its stream before the next update.
                            if action == "private-ai" {
                                if self.ai_history.is_private() {
                                    let key = crypto::Key::local_history(&ai_history::path().to_string_lossy(), true)?;
                                    self.ai_history.set_key(key);
                                }
                                self.ai_history.toggle_private(&ai_history::path())?;
                            }
                            else { self.ai_history.clear(&ai_history::path())?; }
                            self.set_mode(Mode::ExtensionView {title:i18n::text("Conversations"),view:ai_views::list(&self.ai_history)}, "", "",cx);
                        },
                        "delete-ai" | "ai-history" => {
                            if action == "delete-ai" {
                                self.ai_history.conversations.retain(|chat|chat.id != id);
                                self.ai_history.save(&ai_history::path())?;
                            }
                            self.set_mode(Mode::ExtensionView {title:i18n::text("Conversations"),view:ai_views::list(&self.ai_history)}, "", "",cx);
                        },
                        _ => {},
                    }
                    return Ok(());
                }
                if self.extension_control.is_none() && view["xcastFileSettings"] == true {
                    let actions = extension_actions(&view, self.selected);
                    let action = actions[action_selection]["id"].as_str().unwrap_or("");
                    if action == "reset-roots" {
                        file_search::save_roots(vec![PathBuf::from(std::env::var_os("HOME").context("Home directory unavailable")?)])?;
                        self.set_mode(Mode::ExtensionView { title:i18n::text("File Search"), view:file_search::settings_view() }, "", "Escape to return", cx);
                    } else if action == "choose-roots" {
                        let receiver = cx.prompt_for_paths(PathPromptOptions { files:false, directories:true, multiple:true, prompt:Some(i18n::text("Choose").into()) });
                        cx.spawn(async move |this, cx| {
                            let result = match receiver.await { Ok(Ok(Some(paths))) => file_search::save_roots(paths), Ok(Ok(None)) => return, _ => Err(anyhow::anyhow!("Could not open folder picker")) };
                            let _ = this.update(cx, |launcher, cx| {
                                if !matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastFileSettings"] == true) { return; }
                                match result {
                                    Ok(()) => launcher.set_mode(Mode::ExtensionView { title:i18n::text("File Search"), view:file_search::settings_view() }, "", "Escape to return", cx),
                                    Err(error) => launcher.status = Some(error.to_string()),
                                }
                                cx.notify();
                            });
                        }).detach();
                    } else if action == "check-index" {
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || { let _ = tx.send(file_search::diagnostics()); });
                        self.status = Some(i18n::text("Checking Spotlight indexing…"));
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(result) => {
                                    let _ = this.update(cx, |launcher, cx| {
                                        if !matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastFileSettings"] == true) { return; }
                                        match result {
                                            Ok(text) => { if let Mode::ExtensionView { view, .. } = &mut launcher.mode { view["markdown"] = text.into(); } launcher.status = None; },
                                            Err(error) => launcher.status = Some(error.to_string()),
                                        }
                                        cx.notify();
                                    }); break;
                                },
                                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                                Err(_) => break,
                            }
                        }).detach();
                    }
                    return Ok(());
                }
                if self.extension_control.is_none() && view["xcastSettings"] == true {
                    let Some(item) = view["items"].as_array().and_then(|items| items.get(self.selected)) else { return Ok(()); };
                    let id = item["id"].as_str().unwrap_or_default().to_owned();
                    self.settings_parent = Some((self.input.read(cx).text().to_owned(), self.selected));
                    if id == "commands" { self.open_command_settings(cx); return Ok(()); }
                    if id == "cloud" {
                        let config = cloud::load();
                        self.set_host_form(HostForm::Cloud, Mode::ExtensionView {
                            title:crate::i18n::text("Cloud Services"), view:serde_json::json!({"kind":"form","xcastLocalSettings":true,
                            "fields":[{"id":"url","kind":"textfield","title":crate::i18n::text("Cloud URL"),"value":config.url},
                            {"id":"key","kind":"textfield","title":crate::i18n::text("Catalog Public Key"),"value":config.store_public_key},
                            {"kind":"description","title":crate::i18n::text("Optional cloud services"),"text":crate::i18n::text("Use the connection file from the Docker setup. Leave both fields empty to disconnect. Local features work without an account. Environment overrides take precedence.")}],
                            "actions":[{"id":"save","title":crate::i18n::text("Save Cloud Connection")}]})}, "", "", cx);
                        return Ok(());
                    }
                    if id == "files" {
                        self.set_mode(Mode::ExtensionView { title:i18n::text("File Search"), view:file_search::settings_view() }, "", "Escape to return", cx);
                        return Ok(());
                    }
                    if id == "general" {
                        self.open_general_settings(cx);
                        return Ok(());
                    }
                    let entry = Entry { id, kind: EntryKind::Command, title:item["title"].as_str().unwrap_or_default().into(), subtitle:String::new(), target:String::new() };
                    return self.execute_entry_inner(entry, None, cx);
                }
                if let Some(HostForm::CommandPreferences(entry)) = &self.host_form {
                    let preference = xcast_core::LauncherPreference {
                        alias:view["fields"][0]["value"].as_str().unwrap_or("").trim().to_owned(),
                        hotkey:view["fields"][1]["value"].as_str().unwrap_or("").trim().to_owned(),
                    };
                    let registry = self.hotkeys.as_mut().context("Global shortcuts are unavailable")?;
                    registry.set_command(&self.store, &entry.id, &preference)?;
                    self.launcher_preferences = self.store.launcher_preferences()?;
                    if self.command_settings_parent.is_some() { self.return_to_command_settings(cx); }
                    else { self.return_to_search(cx); }
                    self.status = Some(crate::i18n::text("Command settings saved on this Mac").into());
                    return Ok(());
                }
                if view["xcastCommandSettings"] == true {
                    if let Some(value) = view["items"].as_array().and_then(|items| items.get(self.selected)) {
                        let entry = serde_json::from_value(value["entry"].clone())?;
                        self.open_command_preferences(entry, cx);
                    }
                    return Ok(());
                }
                if let Some(HostForm::DockerInstall(id)) = &self.host_form {
                    let id = id.clone();
                    let name = view["fields"][0]["value"].as_str().unwrap_or("").to_owned();
                    let image = view["fields"][1]["value"].as_str().unwrap_or("").to_owned();
                    return self.docker_container_operation("install", id, name, image, cx);
                }
                if let Some(HostForm::DockerUpgrade(id)) = &self.host_form {
                    let id = id.clone();
                    let image = view["fields"][0]["value"].as_str().unwrap_or("").to_owned();
                    return self.docker_container_operation("upgrade", id, String::new(), image, cx);
                }
                if let Some(HostForm::DockerRollback(id)) = &self.host_form {
                    return self.docker_container_operation("rollback", id.clone(), String::new(), String::new(), cx);
                }
                if let Some(HostForm::DockerDeleteVolume(id, volume)) = &self.host_form {
                    return self.docker_container_operation("delete-volume", id.clone(), String::new(), volume.clone(), cx);
                }
                if let Some(HostForm::Docker(id)) = &self.host_form {
                    let id = id.clone();
                    let url = view["fields"][0]["value"].as_str().unwrap_or("");
                    let token = view["fields"][1]["value"].as_str().unwrap_or("");
                    let name = view["fields"][2]["value"].as_str().unwrap_or("");
                    remote_extensions::save_runtime(&id, name, url, token)?;
                    self.query.clear();
                    self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                    self.discover_remote_runtime(Some(id), cx);
                    return Ok(());
                }
                if matches!(self.host_form, Some(HostForm::Hotkey)) {
                    self.hotkeys.as_mut().context("Global shortcuts are unavailable")?.set_launcher(
                        view["fields"][0]["value"].as_str().unwrap_or(""))?;
                    if self.settings_parent.is_some() { self.return_to_settings(cx); }
                    else { self.set_mode(Mode::Search, "", "Search apps and commands", cx); }
                    self.status = Some(crate::i18n::text("Launcher shortcut is active").into());
                    return Ok(());
                }
                if matches!(self.host_form, Some(HostForm::Clipboard)) {
                    let value = view["fields"][0]["value"].as_str().unwrap_or("");
                    let mut settings = self.store.clipboard_settings()?;
                    settings.excluded_apps = value
                        .split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                        .collect();
                    self.store.set_clipboard_settings(&settings)?;
                    self.start_clipboard()?;
                    self.set_mode(Mode::ClipboardHistory, "", "Search clipboard history", cx);
                    self.refresh_clipboard("")?;
                    self.status = Some(crate::i18n::text("Clipboard application exclusions saved locally").into());
                    return Ok(());
                }
                if let Some(HostForm::Script(entry)) = &self.host_form {
                    let values = view["fields"]
                        .as_array()
                        .context("Script fields missing")?
                        .iter()
                        .map(|field| field["value"].as_str().unwrap_or("").to_owned())
                        .collect();
                    let script = script_commands::load(&self.store, &entry)?;
                    self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                    return self.start_script(script, values, cx);
                }
                if self.extension_control.is_none() && view["xcastDockerVolumes"] == true {
                    let id = view["runtimeId"].as_str().context("runtime ID missing")?.to_owned();
                    if let Some(volume) = view["items"].as_array().and_then(|items| items.get(self.selected)).and_then(|item| item["id"].as_str()).map(str::to_owned) {
                        self.docker_delete_volume_form(id, volume, cx);
                    }
                    cx.notify();
                    return Ok(());
                }
                if self.extension_control.is_none() && view["xcastDockerDiagnostic"] == true {
                    let actions = extension_actions(view,self.selected);
                    match actions.get(action_selection).and_then(|action|action["id"].as_str()).unwrap_or("") {
                        "retry-docker-diagnostic" => self.docker_diagnostics(cx),
                        "open-docker" => {Command::new("/usr/bin/open").args(["-a","Docker"]).spawn()?;},
                        "docker-download" => {Command::new("/usr/bin/open").arg("https://www.docker.com/products/docker-desktop/").spawn()?;},
                        "docker-connections" => self.docker_runtime_list(cx)?,
                        _ => {},
                    }
                    return Ok(());
                }
                                                if view["xcastDockerList"] == true {
                    let action = extension_actions(view, self.selected)
                        .get(action_selection)
                        .and_then(|value| value["id"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    let id = view["items"]
                        .as_array()
                        .and_then(|items| items.get(self.selected))
                        .and_then(|item| item["id"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    match action.as_str() {
                        "add" => self.docker_runtime_form(None, cx)?,
                        "install" => self.docker_install_form(None, cx),
                        "diagnostics" => self.docker_diagnostics(cx),
                        "retry-install" => {
                            let runtime = remote_extensions::runtimes()?.into_iter().find(|runtime| runtime.id == id && runtime.pending_image.is_some()).context("pending installation not found")?;
                            self.docker_install_form(Some(runtime), cx);
                        }
                        "edit" => self.docker_runtime_form(Some(&id), cx)?,
                        "upgrade" => self.docker_upgrade_form(id, cx),
                        "rollback" => self.docker_rollback_form(id, cx),
                        "recover" => self.docker_container_operation("recover", id, String::new(), String::new(), cx)?,
                        "retained-volumes" => self.docker_retained_volumes(id, cx)?,
                        "refresh" => {
                            self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                            self.discover_remote_runtime(Some(id), cx);
                        }
                        "remove" => {
                            remote_extensions::remove_runtime(&id, || {
                                remove_remote_extension_entries(&self.store, &id)
                            })?;
                            self.docker_runtime_list(cx)?;
                            self.status = Some(crate::i18n::text("Docker connection removed").into());
                        }
                        _ => {}
                    }
                    cx.notify();
                    return Ok(());
                }
                if view["xcastStore"] == true {
                    let action = extension_actions(view, self.selected)
                        .get(action_selection)
                        .and_then(|v| v["id"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    let item = view["items"]
                        .as_array()
                        .and_then(|items| items.get(self.selected))
                        .cloned()
                        .unwrap_or_default();
                    let directory = view["items"]
                        .as_array()
                        .and_then(|items| items.get(self.selected))
                        .and_then(|item| item.get("storeDirectory"))
                        .cloned();
                    self.action_panel_open = false;
                    self.action_selection = 0;
                    match action.as_str() {
                        "store:add-local" => self.add_local_extension(cx),
                        "store:container-install" => {
                            let package: xcast_core::ContainerPackageManifest = serde_json::from_value(item["containerPackage"].clone())?;
                            package.validate()?;
                            if package.min_xcast_version.cmp_precedence(&env!("CARGO_PKG_VERSION").parse()?).is_gt() {
                                bail!("This extension requires a newer XCast version");
                            }
                            extension_safety::bind_container(&package)?;
                            let runtime = remote_extensions::Runtime::pending(&package);
                            if let Some(mut existing) = remote_extensions::runtimes()?.into_iter().find(|r| r.id == runtime.id) {
                                if existing.pending_image.is_some() {
                                    existing.pending_image = Some(package.image.clone());
                                    self.docker_install_form(Some(existing), cx);
                                } else {
                                    self.docker_upgrade_image_form(existing.id, &package.image, cx);
                                }
                            } else {
                                self.docker_install_form(Some(runtime), cx);
                            }
                        }
                        "store:install" | "store:update" | "store:remove" => {
                            self.mutate_store_package(action, item, cx)
                        }
                        "store:refresh" => {
                            self.status = None;
                            self.reload_extension_store(cx);
                        }
                        "store:show-folder" => {
                            if let Some(directory) = directory {
                                Command::new("/usr/bin/open")
                                    .arg("-R")
                                    .arg(extension::decode_path(&directory)?)
                                    .spawn()?;
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                    return Ok(());
                }
                if view["xcastMcp"] == true {
                    let action = extension_actions(view, self.selected)
                        .get(action_selection)
                        .and_then(|v| v["id"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    let selected_name = view["items"]
                        .as_array()
                        .and_then(|items| items.get(self.selected))
                        .and_then(|item| item["id"].as_str())
                        .map(str::to_owned);
                    let selected_source = view["items"]
                        .as_array()
                        .and_then(|items| items.get(self.selected))
                        .and_then(|item| item["source"].as_str())
                        .map(PathBuf::from);
                    let db_path = default_db_path();
                    let data = db_path.parent().context("XCast data directory")?;
                    if action == "remove" {
                        let Some(name) = selected_name else {
                            return Ok(());
                        };
                        let Some(source) = selected_source else {
                            return Ok(());
                        };
                        let removed = mcp_remove_source(&source, &name)?;
                        self.status = Some(format!("Removed {removed} MCP server(s)"));
                        self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                        self.refresh();
                        return Ok(());
                    }
                    if action == "export" {
                        let mut configs: BTreeMap<String, (PathBuf, serde_json::Value)> =
                            BTreeMap::new();
                        for (source, server) in mcp_servers(data)? {
                            let name =
                                server["name"].as_str().context("MCP server name missing")?;
                            if let Some((previous, _)) = configs.get(name) {
                                bail!(
                                    "duplicate MCP server name '{name}' in {} and {}",
                                    previous.display(),
                                    source.display()
                                );
                            }
                            configs
                                .insert(name.to_owned(), (source, mcp_standard_config(&server)?));
                        }
                        let configs = configs
                            .into_iter()
                            .map(|(name, (_, config))| (name, config))
                            .collect::<BTreeMap<_, _>>();
                        self.set_mode(Mode::ExtensionView { title: crate::i18n::text("MCP Export"), view: serde_json::json!({
                            "kind":"detail", "xcastMcp":true,
                            "markdown": serde_json::to_string_pretty(&serde_json::json!({"mcpServers":configs}))?
                        }) }, "", "Escape to return", cx);
                        return Ok(());
                    }
                    return Ok(());
                }
                if view["xcastSaas"].is_string() {
                    let action = extension_actions(view, self.selected)
                        .get(action_selection)
                        .and_then(|v| v["id"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    self.action_panel_open = false;
                    self.action_selection = 0;
                    self.action_query.clear();
                    cx.notify();
                    if view["xcastSaas"] == "sync" {
                        match action.as_str() {
                            "sync-now" => self.request_private_sync(cx),
                            "encryption-settings" => {
                                let key_id = self.store.encryption_key_id()?;
                                self.set_mode(
                                    Mode::ExtensionView {
                                        title: crate::i18n::text("Private Sync Encryption"),
                                        view: crate::saas_ui::encryption(key_id.as_deref()),
                                    },
                                    "",
                                    "Escape to return",
                                    cx,
                                );
                            }
                            "enable-sync" | "disable-sync" => {
                                let enabled = action == "enable-sync";
                                self.store.set_sync_enabled(enabled)?;
                                if enabled {
                                    self.sync_next = None;
                                }
                                self.refresh_private_sync(cx);
                            }
                            _ => {}
                        }
                        return Ok(());
                    }
                    if view["xcastSaas"] == "encryption" {
                        match action.as_str() {
                            "export-key-file" => {
                                let directory = PathBuf::from(std::env::var_os("HOME").context("Home directory unavailable")?);
                                let receiver = cx.prompt_for_new_path(&directory, Some("XCast-recovery-key.txt"));
                                cx.spawn(async move |this, cx| {
                                    if let Ok(Ok(Some(path))) = receiver.await {
                                        let _ = this.update(cx, |launcher, cx| {
                                            if let Some(path) = path.to_str() {
                                                launcher.request_private_sync_operation("export-file", Some(path.into()), cx);
                                            } else {
                                                launcher.status = Some(i18n::text("Recovery key path must be valid UTF-8"));
                                                cx.notify();
                                            }
                                        });
                                    }
                                }).detach();
                            }
                            "enable-encryption-form" | "import-key-form" => {
                                let import = action == "import-key-form";
                                let fields = if import {
                                    serde_json::json!([{"id":"recovery","kind":"password","title":crate::i18n::text("Recovery Key"),"value":""}])
                                } else {
                                    serde_json::json!([{"kind":"description","title":crate::i18n::text("Enable E2EE permanently"),"text":crate::i18n::text("Existing server data will be encrypted. Older clients must upgrade. Use Export Recovery Key… in Encryption Settings to save a private backup. Password reset cannot recover it. Local data, sharing and AI remain outside E2EE.")}])
                                };
                                self.set_mode(Mode::ExtensionView {title:crate::i18n::text("Private Sync Encryption"),view:serde_json::json!({"kind":"form","xcastSaas":"encryption","fields":fields,"actions":[{"id":if import {"import-key"} else {"enable-encryption"},"title":if import {"Import and Sync"} else {"Enable E2EE"}},{"id":"back-sync","title":crate::i18n::text("Cancel")}]})},"","Recovery Key",cx);
                            }
                            "enable-encryption" | "import-key" => {
                                let recovery =
                                    view["fields"][0]["value"].as_str().map(str::to_owned);
                                self.open_private_sync(cx)?;
                                self.request_private_sync_operation(
                                    if action == "import-key" {
                                        "import"
                                    } else {
                                        "enable"
                                    },
                                    recovery,
                                    cx,
                                );
                            }
                            "back-sync" => self.open_private_sync(cx)?,
                            _ => {}
                        }
                        return Ok(());
                    }
                    if action == "sessions" {
                        self.open_saas_resource(
                            "Device Sessions",
                            vec!["v1".into(), "sessions".into()],
                            "sessions",
                            cx,
                        );
                        return Ok(());
                    }
                    if view["xcastSaas"] == "sessions" && action == "rename-session" {
                        self.set_mode(Mode::ExtensionView{title:crate::i18n::text("Rename This Device"),view:serde_json::json!({"kind":"form","xcastSaas":"session-rename","fields":[{"id":"name","kind":"textfield","title":crate::i18n::text("Device Name"),"value":""}],"actions":[{"id":"save-session-name","title":crate::i18n::text("Save Device Name")},{"id":"sessions","title":crate::i18n::text("Cancel")}]})},"","Device Name",cx);
                        return Ok(());
                    }
                    if (view["xcastSaas"] == "sessions"
                        && (action == "revoke-others" || action.starts_with("revoke-session:")))
                        || (view["xcastSaas"] == "session-rename" && action == "save-session-name")
                    {
                        let name = view["fields"][0]["value"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned();
                        let (tx, rx) = std::sync::mpsc::channel();
                        self.status = Some(crate::i18n::text("Updating sessions…").into());
                        std::thread::spawn(move || {
                            let result = (|| {
                                let (method, parts, body) = if action == "save-session-name" {
                                    (
                                        reqwest::Method::PATCH,
                                        vec!["v1", "sessions", "current"],
                                        Some(serde_json::json!({"device_name":name})),
                                    )
                                } else {
                                    (
                                        reqwest::Method::DELETE,
                                        vec![
                                            "v1",
                                            "sessions",
                                            action
                                                .strip_prefix("revoke-session:")
                                                .unwrap_or("others"),
                                        ],
                                        None,
                                    )
                                };
                                crate::saas::mutate_json(method, &parts, body)?;
                                crate::saas::get_json(&["v1", "sessions"])
                            })();
                            let _ = tx.send(result);
                        });
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(result) => {
                                    let _ = this.update(cx, |l, cx| match result {
                                        Ok(value) => {
                                            l.set_mode(
                                                Mode::ExtensionView {
                                                    title: crate::i18n::text("Device Sessions"),
                                                    view: crate::saas_ui::sessions(&value),
                                                },
                                                "",
                                                "Escape to return",
                                                cx,
                                            );
                                            l.status = None;
                                        }
                                        Err(e) => {
                                            l.status = Some(e.to_string());
                                            cx.notify();
                                        }
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "account" && action == "login" {
                        let fields = view["fields"].as_array().cloned().unwrap_or_default();
                        let email = fields
                            .first()
                            .and_then(|v| v["value"].as_str())
                            .unwrap_or("")
                            .to_owned();
                        let password = fields
                            .get(1)
                            .and_then(|v| v["value"].as_str())
                            .unwrap_or("")
                            .to_owned();
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let r = crate::saas::login_with_password(&email, &password);
                            let _ = tx.send(r);
                        });
                        self.status = Some(crate::i18n::text("Signing in…").into());
                        cx.spawn(async move |this,cx| loop { match rx.try_recv() {
                            Ok(Ok(()))=>{let _=this.update(cx,|l,cx|{l.set_mode(Mode::ExtensionView{title:crate::i18n::text("SaaS Account"),view:serde_json::json!({"kind":"detail","markdown":crate::i18n::text("Signed in successfully.")})},"","Escape to return",cx);l.status=None;});break;},
                            Ok(Err(e))=>{let _=this.update(cx,|l,cx|{l.status=Some(e.to_string());cx.notify();});break;},Err(std::sync::mpsc::TryRecvError::Empty)=>{Timer::after(Duration::from_millis(40)).await;},Err(_)=>break,
                        }}).detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "account"
                        && matches!(action.as_str(), "register" | "forgot" | "verify" | "reset")
                    {
                        let (title, fields, submit) = match action.as_str() {
                            "register" => (
                                "Register",
                                serde_json::json!([{"id":"email","kind":"textfield","title":crate::i18n::text("Email"),"value":""},{"id":"password","kind":"password","title":crate::i18n::text("Password"),"value":""}]),
                                "register-submit",
                            ),
                            "forgot" => (
                                "Forgot password",
                                serde_json::json!([{"id":"email","kind":"textfield","title":crate::i18n::text("Email"),"value":""}]),
                                "forgot-submit",
                            ),
                            "verify" => (
                                "Verify email",
                                serde_json::json!([{"id":"token","kind":"textfield","title":crate::i18n::text("Verification token"),"value":""}]),
                                "verify-submit",
                            ),
                            _ => (
                                "Reset password",
                                serde_json::json!([{"id":"token","kind":"textfield","title":crate::i18n::text("Reset token"),"value":""},{"id":"password","kind":"password","title":crate::i18n::text("New password"),"value":""}]),
                                "reset-submit",
                            ),
                        };
                        self.set_mode(Mode::ExtensionView { title:title.into(), view:serde_json::json!({"kind":"form","xcastSaas":"account-auth","authAction":action,"fields":fields,"actions":[{"id":submit,"title":crate::i18n::text("Submit")}]}) }, "", "Input", cx);
                        return Ok(());
                    }
                    if view["xcastSaas"] == "account-auth" && action.ends_with("-submit") {
                        let a = view["authAction"].as_str().unwrap_or("").to_owned();
                        let f = view["fields"].as_array().cloned().unwrap_or_default();
                        let first = |i: usize| {
                            f.get(i)
                                .and_then(|v| v["value"].as_str())
                                .unwrap_or("")
                                .to_owned()
                        };
                        let (path, body) = match a.as_str() {
                            "register" => (
                                vec!["v1", "auth", "register"],
                                serde_json::json!({"email":first(0),"password":first(1)}),
                            ),
                            "forgot" => (
                                vec!["v1", "auth", "forgot-password"],
                                serde_json::json!({"email":first(0)}),
                            ),
                            "verify" => (
                                vec!["v1", "auth", "verify"],
                                serde_json::json!({"token":first(0)}),
                            ),
                            _ => (
                                vec!["v1", "auth", "reset-password"],
                                serde_json::json!({"token":first(0),"password":first(1)}),
                            ),
                        };
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let r = crate::saas::auth_post_json(&path, body);
                            let _ = tx.send(r);
                        });
                        self.status = Some(crate::i18n::text("Submitting…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(_)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.status = Some(crate::i18n::text("Request completed").into());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Ok(Err(e)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.status = Some(e.to_string());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if action == "logout" {
                        self.store.set_sync_enabled(false)?;
                        let (tx, rx) = std::sync::mpsc::channel();
                        self.status = Some(crate::i18n::text("Signing out…").into());
                        std::thread::spawn(move || {
                            let result = Store::open(&default_db_path())
                                .and_then(|store| crate::saas::logout(&store));
                            let _ = tx.send(result);
                        });
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(result) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: crate::i18n::text("SaaS Account"),
                                                view: crate::saas_ui::account_login(),
                                            },
                                            "",
                                            "Email",
                                            cx,
                                        );
                                        l.status = Some(match result {
                                            Ok(()) => "Logged out".into(),
                                            Err(e) => e.to_string(),
                                        });
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "teams" && action == "create-team" {
                        self.set_mode(Mode::ExtensionView { title:crate::i18n::text("Create team"), view:serde_json::json!({"kind":"form","xcastSaas":"create-team","fields":[{"id":"name","kind":"textfield","title":crate::i18n::text("Team name"),"value":""}],"actions":[{"id":"submit","title":crate::i18n::text("Create")}]}) }, "", "Team name", cx);
                        return Ok(());
                    }
                    if let Some(team) = action.strip_prefix("shared:") {
                        self.open_saas_resource(
                            "Team Shared Items",
                            vec!["v2".into(), "teams".into(), team.into(), "shared".into()],
                            "shared",
                            cx,
                        );
                        return Ok(());
                    }
                    if action == "sync-shared" {
                        if self.sharing_pending {
                            self.status = Some(crate::i18n::text("A sharing request is in progress…").into());
                            return Ok(());
                        }
                        let sources = self.store.shared_import_sources()?;
                        self.sharing_pending = true;
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let _ = tx.send(crate::sharing::prepare_sync(sources));
                        });
                        self.status = Some(crate::i18n::text("Checking revoked shares…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(result) => {
                                    let _ = this.update(cx, |launcher, cx| {
                                        launcher.sharing_pending = false;
                                        launcher.status = Some(match result.and_then(|plan| crate::sharing::apply_sync(&launcher.store, plan)) {
                                            Ok(result) => format!("Revocation sync: {} removed · {} edited copies kept", result.removed, result.preserved),
                                            Err(error) => error.to_string(),
                                        });
                                        if matches!(launcher.mode, Mode::Search) { launcher.refresh_search_catalog(); }
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                                Err(_) => {
                                    let _ = this.update(cx, |launcher, cx| {
                                        launcher.sharing_pending = false;
                                        launcher.status = Some(crate::i18n::text("Sharing request stopped unexpectedly").into());
                                        cx.notify();
                                    });
                                    break;
                                }
                            }
                        }).detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "shared" && action == "share-new" {
                        let team = view["xcastTeam"].as_str().context("team missing")?;
                        let form = crate::saas_ui::share_form(team, &self.store.list()?);
                        self.set_mode(
                            Mode::ExtensionView {
                                title: crate::i18n::text("Share Quicklink or Snippet"),
                                view: form,
                            },
                            "",
                            "Choose an item to share",
                            cx,
                        );
                        return Ok(());
                    }
                    if (view["xcastSaas"] == "share-form" && action == "publish-shared")
                        || (view["xcastSaas"] == "shared" && action.starts_with("import-shared:"))
                        || (view["xcastSaas"] == "shared" && action.starts_with("remove-shared:"))
                    {
                        if self.sharing_pending {
                            self.status = Some(crate::i18n::text("A sharing request is in progress…").into());
                            return Ok(());
                        }
                        let team = view["xcastTeam"]
                            .as_str()
                            .context("team missing")?
                            .to_owned();
                        let local = if action == "publish-shared" {
                            let id = view["fields"][0]["value"].as_str().unwrap_or_default();
                            Some(
                                self.store
                                    .content_document(id)?
                                    .context("choose a local Quicklink or Snippet first")?,
                            )
                        } else {
                            None
                        };
                        let share_id = action
                            .strip_prefix("import-shared:")
                            .or_else(|| action.strip_prefix("remove-shared:"))
                            .unwrap_or_default()
                            .to_owned();
                        let removing = action.starts_with("remove-shared:");
                        let request_team = team.clone();
                        self.sharing_pending = true;
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let result = if let Some(document) = local {
                                crate::sharing::publish(&request_team, &document).map(|_| None)
                            } else if removing {
                                crate::sharing::remove(&request_team, &share_id).map(|_| None)
                            } else {
                                crate::sharing::fetch_tracked(&request_team, &share_id).map(Some)
                            };
                            let _ = tx.send(result);
                        });
                        self.status = Some(crate::i18n::text("Sharing request in progress…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(result) => {
                                    let _ = this.update(cx, |launcher, cx| {
                                        launcher.sharing_pending = false;
                                        launcher.status = Some(
                                            match result.and_then(|entry| {
                                                entry
                                                    .map(|(document, source)| {
                                                        launcher.store.import_shared_content_document(&source, &team, document)
                                                    })
                                                    .transpose()
                                            }) {
                                                Ok(Some(document)) => {
                                                    match crate::sharing::keyword_inactive(&launcher.store, &document) {
                                                        Ok(true) => format!("Imported {} · Keyword inactive because it is already in use", document.entry.title),
                                                        Ok(false) => format!("Imported {}", document.entry.title),
                                                        Err(error) => format!("Imported {} · Could not check keyword: {error}", document.entry.title),
                                                    }
                                                }
                                                Ok(None) if removing => "Shared copy removed · Refresh to reload".into(),
                                                Ok(None) => "Copy shared with team · Back to shared items to view".into(),
                                                Err(error) => error.to_string(),
                                            },
                                        );
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => {
                                    let _ = this.update(cx, |launcher, cx| {
                                        launcher.sharing_pending = false;
                                        launcher.status = Some(crate::i18n::text("Sharing request stopped unexpectedly").into());
                                        cx.notify();
                                    });
                                    break;
                                }
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "create-team" && action == "submit" {
                        let name = view["fields"]
                            .get(0)
                            .and_then(|v| v["value"].as_str())
                            .unwrap_or("")
                            .to_owned();
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let r = crate::saas::post_json_body(
                                &["v1", "teams"],
                                serde_json::json!({"name":name}),
                            )
                            .and_then(|_| crate::saas::get_json(&["v1", "teams"]));
                            let _ = tx.send(r);
                        });
                        self.status = Some(crate::i18n::text("Creating team…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: crate::i18n::text("SaaS Teams"),
                                                view: crate::saas_ui::teams(&value),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                        l.status = Some(crate::i18n::text("Team created").into());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Ok(Err(e)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.status = Some(e.to_string());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if let Some(team) = action.strip_prefix("billing:") {
                        let team = team.to_owned();
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn({
                            let team = team.clone();
                            move || {
                                let r = crate::saas::get_json(&["v1", "teams", &team, "entitlements"]);
                                let _ = tx.send(r);
                            }
                        });
                        self.status = Some(crate::i18n::text("Loading billing…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: crate::i18n::text("Team billing"),
                                                view: crate::saas_ui::billing(&team, &value),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                        l.status = None;
                                    });
                                    break;
                                }
                                Ok(Err(e)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: crate::i18n::text("Team billing"),
                                                view: crate::saas_ui::offline(
                                                    "Team billing",
                                                    &e.to_string(),
                                                ),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if let Some(team) = action.strip_prefix("members:") {
                        let team = team.to_owned();
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn({
                            let team = team.clone();
                            move || {
                                let r = crate::saas::get_json(&["v1", "teams", &team, "members"]);
                                let _ = tx.send(r);
                            }
                        });
                        self.status = Some(crate::i18n::text("Loading members…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(v)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: crate::i18n::text("Team members"),
                                                view: crate::saas_ui::members(&team, &v),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                        l.status = None;
                                    });
                                    break;
                                }
                                Ok(Err(e)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.status = Some(e.to_string());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "billing"
                        && (action == "checkout" || action == "portal")
                    {
                        let team = view["xcastTeam"].as_str().unwrap_or_default().to_owned();
                        let endpoint = if action == "checkout" {
                            "checkout"
                        } else {
                            "portal"
                        };
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let r = crate::saas::post_json(&["v1", "teams", &team, endpoint]);
                            let _ = tx.send(r);
                        });
                        self.status = Some(crate::i18n::text("Opening billing…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, _| {
                                        if let Some(url) = value["url"].as_str() {
                                            let _ = Command::new("open").arg(url).spawn();
                                            l.status = Some(crate::i18n::text("Billing page opened").into());
                                        } else {
                                            l.status = Some(crate::i18n::text("Billing response received").into());
                                        }
                                    });
                                    break;
                                }
                                Ok(Err(e)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.status = Some(e.to_string());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "members" && action == "add-member" {
                        let team = view["xcastTeam"].as_str().unwrap_or_default();
                        self.set_mode(Mode::ExtensionView { title: crate::i18n::text("Add member"), view: serde_json::json!({"kind":"form","xcastSaas":"add-member","xcastTeam":team,"fields":[{"id":"email","kind":"textfield","title":crate::i18n::text("Email"),"value":""},{"id":"role","kind":"textfield","title":crate::i18n::text("Role"),"value":"member"}],"actions":[{"id":"submit-member","title":crate::i18n::text("Add")}]}) }, "", "Email", cx);
                        return Ok(());
                    }
                    if view["xcastSaas"] == "members"
                        && (action.starts_with("remove:")
                            || action.starts_with("role-admin:")
                            || action.starts_with("role-member:"))
                    {
                        let team = view["xcastTeam"].as_str().unwrap_or_default().to_owned();
                        let parts = action.split(':').collect::<Vec<_>>();
                        let member = parts.get(1).copied().unwrap_or_default().to_owned();
                        let (method, body) = if parts[0] == "remove" {
                            (reqwest::Method::DELETE, None)
                        } else {
                            (
                                reqwest::Method::PATCH,
                                Some(
                                    serde_json::json!({"role":if parts[0]=="role-admin"{"admin"}else{"member"}}),
                                ),
                            )
                        };
                        let (tx, rx) = std::sync::mpsc::channel();
                        let request_team = team.clone();
                        std::thread::spawn(move || {
                            let r = crate::saas::mutate_json(
                                method,
                                &["v1", "teams", &request_team, "members", &member],
                                body,
                            )
                            .and_then(|_| {
                                crate::saas::get_json(&["v1", "teams", &request_team, "members"])
                            });
                            let _ = tx.send(r);
                        });
                        self.status = Some(crate::i18n::text("Updating member…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: crate::i18n::text("Team members"),
                                                view: crate::saas_ui::members(&team, &value),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                        l.status = Some(crate::i18n::text("Member updated").into());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Ok(Err(e)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.status = Some(e.to_string());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "add-member" && action == "submit-member" {
                        let team = view["xcastTeam"].as_str().unwrap_or_default().to_owned();
                        let f = view["fields"].as_array().cloned().unwrap_or_default();
                        let email = f
                            .first()
                            .and_then(|v| v["value"].as_str())
                            .unwrap_or("")
                            .to_owned();
                        let role = f
                            .get(1)
                            .and_then(|v| v["value"].as_str())
                            .unwrap_or("member")
                            .to_owned();
                        let (tx, rx) = std::sync::mpsc::channel();
                        let request_team = team.clone();
                        std::thread::spawn(move || {
                            let r = crate::saas::post_json_body(
                                &["v1", "teams", &request_team, "members"],
                                serde_json::json!({"email":email,"role":role}),
                            )
                            .and_then(|_| {
                                crate::saas::get_json(&["v1", "teams", &request_team, "members"])
                            });
                            let _ = tx.send(r);
                        });
                        self.status = Some(crate::i18n::text("Adding member…").into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: crate::i18n::text("Team members"),
                                                view: crate::saas_ui::members(&team, &value),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                        l.status = Some(crate::i18n::text("Member added").into());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Ok(Err(e)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.status = Some(e.to_string());
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    Timer::after(Duration::from_millis(40)).await;
                                }
                                Err(_) => break,
                            }
                        })
                        .detach();
                        return Ok(());
                    }
                    if view["xcastSaas"] == "ai" && action == "send" {
                        let prompt = view["fields"][1]["value"].as_str().unwrap_or("").to_owned();
                        anyhow::ensure!(!prompt.trim().is_empty() && prompt.len() <= 50_000, "AI prompt must contain 1–50000 bytes");
                        let id = if let Some(id) = view["conversationId"].as_str() { id.to_owned() }
                            else {
                                let field = &view["fields"][0];
                                let team = field["value"].as_str().unwrap_or("");
                                let name = field["options"].as_array().and_then(|options| options.iter().find(|option| option["value"] == team))
                                    .and_then(|option| option["title"].as_str()).unwrap_or("");
                                self.ai_history.start(team, name, crate::saas::base_url()?.to_string())?
                            };
                        let model = view["fields"][2]["value"].as_str().unwrap_or("");
                        anyhow::ensure!(model.len() <= 256 && !model.chars().any(char::is_control), "Invalid AI model");
                        self.ai_history.get_mut(&id)?.model = model.to_owned();
                        self.send_ai(id, prompt, cx)?;
                        return Ok(());
                    }
                }
                if view["developerHub"] == true {
                    let fields = view["fields"]
                        .as_array()
                        .context("developer tool form missing")?;
                    let tool_field = fields.first().context("tool field missing")?;
                    let selected = tool_field["value"]
                        .as_str()
                        .context("select a tool or resource provider")?
                        .to_owned();
                    let selected_option = tool_field["options"]
                        .as_array()
                        .and_then(|items| items.iter().find(|item| item["value"] == selected))
                        .context("selected developer entry missing")?;
                    let entry_kind = selected_option["entryKind"]
                        .as_str()
                        .unwrap_or("tool")
                        .to_owned();
                    let entry_name = selected_option["entryName"]
                        .as_str()
                        .unwrap_or(&selected)
                        .to_owned();
                    let input_text = fields
                        .get(1)
                        .and_then(|field| field["value"].as_str())
                        .unwrap_or("{}")
                        .to_owned();
                    let directory = selected_option["directory"]
                        .as_str()
                        .context("developer entry directory missing")?
                        .to_owned();
                    let title = format!(
                        "{} result · {selected}",
                        if entry_kind == "resource" {
                            "Resource"
                        } else {
                            "Tool"
                        }
                    );
                    let (tx, rx) = std::sync::mpsc::channel();
                    let selected_for_worker = entry_name.clone();
                    std::thread::spawn(move || {
                        let result = if entry_kind == "resource" {
                            crate::extension::run_resource_value(
                                Path::new(&directory),
                                input_text.trim(),
                            )
                        } else {
                            let input: serde_json::Value = match serde_json::from_str(&input_text) {
                                Ok(value) => value,
                                Err(error) => {
                                    let _ = tx.send(Err(error.into()));
                                    return;
                                }
                            };
                            if !input.is_object() {
                                let _ = tx
                                    .send(Err(anyhow::anyhow!("tool input must be a JSON object")));
                                return;
                            }
                            crate::extension::run_tool_value(
                                Path::new(&directory),
                                &selected_for_worker,
                                input,
                            )
                        };
                        let _ = tx.send(result);
                    });
                    self.status = Some(crate::i18n::text(&format!("Running {selected}…")));
                    cx.spawn(async move |this, cx| loop {
                        match rx.try_recv() {
                            Ok(Ok(value)) => { let _ = this.update(cx, |launcher, cx| { launcher.set_mode(Mode::ExtensionView { title: title.clone(), view: serde_json::json!({"kind":"detail", "markdown": serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())}) }, "", "Esc to return", cx); launcher.status = None; }); break; }
                            Ok(Err(error)) => { let _ = this.update(cx, |launcher, _| launcher.status = Some(error.to_string())); break; }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                            Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(50)).await; }
                        }
                    }).detach();
                    return Ok(());
                }
                let action = &extension_actions(view, self.selected)[action_selection];
                let Some(id) = action["id"].as_str() else {
                    return Ok(());
                };
                // Submenus deliberately keep the action panel open while the
                // worker publishes the nested snapshot. Every other action
                // follows Raycast's one-shot behavior and dismisses it.
                let keep_action_panel_open = action["submenu"] == true;
                if let Some(picker) = action["native_date_picker"].as_object() {
                    let date_only = picker["type"] == "date";
                    let initial = None;
                    let min = picker["min"]
                        .as_str()
                        .and_then(|value| parse_native_date(value, date_only));
                    let max = picker["max"]
                        .as_str()
                        .and_then(|value| parse_native_date(value, date_only));
                    let receiver = date_picker::prompt_for_date(cx, date_only, initial, min, max);
                    let action_id = id.to_owned();
                    let control = self
                        .extension_control
                        .clone()
                        .context("extension session closed")?;
                    cx.spawn(async move |this, cx| {
                        if let Ok(Ok(Some(ms))) = receiver.await {
                            let value = format_native_date(ms, date_only);
                            let _ = control.send(serde_json::json!({
                                "type": "action",
                                "action_id": action_id,
                                "event_type": "pick-date",
                                "date": value,
                            }));
                        }
                        let _ = this.update(cx, |launcher, cx| {
                            launcher.action_panel_open = false;
                            cx.notify();
                        });
                    })
                    .detach();
                    return Ok(());
                }
                self.extension_control
                    .as_ref()
                    .context("extension session closed")?
                    .send(serde_json::json!({"type":"action", "action_id":id}))
                    .map_err(|_| anyhow::anyhow!("extension session closed"))?;
                if !keep_action_panel_open {
                    self.action_panel_open = false;
                }
                return Ok(());
            }
            Mode::Name {
                kind,
                id,
                existing_target,
                quicklink_icon,
                quicklink_application,
                snippet_keyword,
            } => {
                if value.is_empty() {
                    bail!("Name is required");
                }
                let kind = *kind;
                let id = id.clone();
                let existing_target = existing_target.clone();
                let placeholder = if kind == EntryKind::Quicklink {
                    "https://example.com"
                } else {
                    "Snippet text"
                };
                self.set_mode(
                    Mode::Value {
                        kind,
                        id,
                        name: value,
                        quicklink_icon: quicklink_icon.clone(),
                        quicklink_application: quicklink_application.clone(),
                        snippet_keyword: snippet_keyword.clone(),
                    },
                    &existing_target,
                    placeholder,
                    cx,
                );
            }
            Mode::Value {
                kind,
                id,
                name,
                quicklink_icon,
                quicklink_application,
                snippet_keyword,
            } => {
                if value.is_empty() {
                    bail!("Value is required");
                }
                let value = if *kind == EntryKind::Snippet {
                    raw_value
                } else {
                    value
                };
                if *kind == EntryKind::Quicklink
                    && !(value.starts_with("https://") || value.starts_with("http://"))
                {
                    bail!("Quicklink URL must start with https:// or http://");
                }
                if *kind == EntryKind::Quicklink {
                    xcast_core::parse_quicklink_arguments(&value)?;
                }
                let kind = *kind;
                let name = name.clone();
                let id = id.clone().unwrap_or_else(|| {
                    if kind == EntryKind::Snippet && self.emoji_snippet_return.is_some() {
                        return new_emoji_snippet_id();
                    }
                    format!(
                        "{}:{name}",
                        if kind == EntryKind::Quicklink {
                            "link"
                        } else {
                            "snippet"
                        }
                    )
                });
                let subtitle = if kind == EntryKind::Quicklink {
                    value.clone()
                } else {
                    "Copy snippet".into()
                };
                let entry_id = id.clone();
                self.store.upsert(&Entry {
                    id: entry_id.clone(),
                    kind,
                    title: name,
                    subtitle,
                    target: value,
                })?;
                if kind == EntryKind::Quicklink {
                    self.store.set_quicklink_metadata(
                        &entry_id,
                        quicklink_icon.as_deref(),
                        quicklink_application.as_deref(),
                    )?;
                } else if kind == EntryKind::Snippet {
                    if let Some(keyword) = snippet_keyword.as_deref() {
                        self.store.set_snippet_keyword(&entry_id, keyword)?;
                    }
                }
                if self.emoji_snippet_return.is_some() {
                    self.return_to_emoji_snippet_parent(cx);
                } else {
                    self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                    self.refresh();
                }
            }
            Mode::ConfirmDelete { id, .. } => {
                if let Some(hotkeys) = &mut self.hotkeys {
                    hotkeys.delete_command(&self.store, id)?;
                } else {
                    self.store.delete(id)?;
                }
                self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                self.refresh();
            }
            Mode::Note { .. } | Mode::Arguments { .. } => unreachable!(),
        }
        Ok(())
    }

    fn refresh_search_catalog(&mut self) {
        let selected_id = self.entries.get(self.selected).map(|entry| entry.id.clone());
        let previous = self.selected;
        self.refresh();
        self.reconcile_command_shortcuts();
        self.selected = launcher_search::selection_after_refresh(&self.entries, selected_id.as_deref(), previous);
        self.results_scroll.scroll_to_item(self.selected);
    }

    fn reconcile_command_shortcuts(&mut self) {
        if let Some(hotkeys) = &mut self.hotkeys {
            match hotkeys.reconcile_cleared_commands(&self.store) {
                Ok(errors) if !errors.is_empty() => {
                    self.status = Some(format!("Could not release command shortcuts: {}", errors.join(", ")));
                }
                Err(error) => self.status = Some(format!("Could not reconcile command shortcuts: {error}")),
                _ => {}
            }
        }
    }

    fn refresh(&mut self) {
        if let Ok(usage) = self.store.launcher_usage() {self.launcher_usage = usage;}
        if let Ok(preferences) = self.store.launcher_preferences() {self.launcher_preferences = preferences;}
        match self.store.list() {
            Ok(entries) => self.entries = entries,
            Err(error) => {
                self.entries.clear();
                self.status = Some(crate::i18n::text(&format!("Search failed: {error}")));
            }
        }
        {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:diagnostics".into(),
                    kind: EntryKind::Command,
                    title: "Developer Diagnostics".into(),
                    subtitle: "Extension exceptions and memory snapshots".into(),
                    target: String::new(),
                },
            );
        }
        {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:developer-tools".into(),
                    kind: EntryKind::Command,
                    title: "Developer Tools".into(),
                    subtitle: "Run installed Raycast AI tools with confirmation".into(),
                    target: String::new(),
                },
            );
        }
        {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:extension-store".into(),
                    kind: EntryKind::Command,
                    title: "Browse Extension Store".into(),
                    subtitle: "Discover, install and manage extensions".into(),
                    target: String::new(),
                },
            );
        }
        {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:mcp-servers".into(),
                    kind: EntryKind::Command,
                    title: "MCP Servers".into(),
                    subtitle: "Manage installed MCP server configurations".into(),
                    target: String::new(),
                },
            );
        }
        {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:clipboard-history".into(),
                    kind: EntryKind::Command,
                    title: "Clipboard History".into(),
                    subtitle: "Local history · copy, paste, pin and manage retention".into(),
                    target: String::new(),
                },
            );
        }
        self.entries.insert(0, Entry { id: "xcast:emoji-symbols".into(), kind: EntryKind::Command, title: "Search Emoji & Symbols".into(), subtitle: "Offline catalog · copy or paste".into(), target: String::new() });
        self.entries.insert(0, Entry { id: "xcast:quicklink-import".into(), kind: EntryKind::Command, title: "Import Quicklinks".into(), subtitle: "Review a Quicklink JSON file before importing".into(), target: String::new() });
        self.entries.insert(0, Entry { id: "xcast:quicklink-export".into(), kind: EntryKind::Command, title: "Export Quicklinks".into(), subtitle: "Export unencrypted Quicklink JSON".into(), target: String::new() });
        self.entries.insert(0, Entry { id: "xcast:snippet-import".into(), kind: EntryKind::Command, title: "Import Snippets".into(), subtitle: "Review a snippet JSON file before importing".into(), target: String::new() });
        self.entries.insert(0, Entry { id: "xcast:snippet-export".into(), kind: EntryKind::Command, title: "Export Snippets".into(), subtitle: "Export unencrypted snippet JSON".into(), target: String::new() });
        {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:search-files".into(),
                    kind: EntryKind::Command,
                    title: "Search Files".into(),
                    subtitle: "Search Spotlight · filenames or indexed contents".into(),
                    target: String::new(),
                },
            );
        }
        {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:text-expansion".into(),
                    kind: EntryKind::Command,
                    title: "Text Expansion".into(),
                    subtitle: "Snippet keywords · permissions and excluded applications".into(),
                    target: String::new(),
                },
            );
        }
        {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:window-behavior".into(),
                    kind: EntryKind::Command,
                    title: "Window Behavior".into(),
                    subtitle: crate::i18n::text(&format!(
                        "Default pop to root: {}",
                        if self.pop_to_root_suspended {
                            "Suspended"
                        } else {
                            "Immediate"
                        }
                    )),
                    target: String::new(),
                },
            );
        }
        let saas_entries = [
            ("xcast:ai-commands", "AI Commands", "Ask, summarize, translate and rewrite with your configured provider"),
            ("xcast:calculator-history", "Calculator History", "Recent results · copy and manage calculations"),
            ("xcast:settings", "XCast Settings", "Preferences · appearance · shortcuts · ⌘,"),
            (
                "xcast:launcher-shortcut",
                "Launcher Shortcut",
                "Change the global shortcut immediately",
            ),
            (
                "xcast:docker-extensions",
                "Docker Extensions",
                "Connect to an independent extension runtime",
            ),
            ("xcast:docker-diagnostics", "Docker Diagnostics", "Check Docker and find recovery steps"),
            (
                "xcast:docker-refresh",
                "Refresh Docker Extensions",
                "Discover commands from your configured runtime",
            ),
            (
                "xcast:automatic-updates",
                "Automatic Updates",
                "Check for signed updates and manage automatic installation",
            ),
            (
                "xcast:device-sessions",
                "Device Sessions",
                "Named login sessions, expiry and revocation",
            ),
            (
                "xcast:private-sync",
                "Private Sync",
                "Sync Quicklinks, Snippets, Notes, favorites and aliases; background sync is opt-in",
            ),
            (
                "xcast:sharing",
                "Shared Items",
                "Share Quicklinks and Snippets with a team",
            ),
            (
                "xcast:saas-account",
                "SaaS Account",
                "Account, session and sign out",
            ),
            ("xcast:saas-teams", "SaaS Teams", "Teams and members"),
            (
                "xcast:saas-billing",
                "SaaS Billing",
                "Plan, usage and entitlements",
            ),
            ("xcast:saas-ai", "SaaS AI", "Ask team AI"),
            ("xcast:oauth-accounts", "Extension Authorizations", "Connections · disconnect · retry revocation"),
        ];
        for (id, title, subtitle) in saas_entries.into_iter().rev() {
            {
                self.entries.insert(
                    0,
                    Entry {
                        id: id.into(),
                        kind: EntryKind::Command,
                        title: title.into(),
                        subtitle: subtitle.into(),
                        target: String::new(),
                    },
                );
            }
        }
        self.search_index.update(std::mem::take(&mut self.entries));
        self.entries = self.search_index.search(&self.query, usize::MAX, &self.launcher_usage, &self.launcher_preferences);
        for entry in i18n::search_entries(self.search_index.entries(), &self.query) {
            if !self.entries.iter().any(|item| item.id == entry.id) { self.entries.push(entry); }
        }
        if self.query.trim().is_empty() {
            rank_launcher_entries(&mut self.entries, &self.launcher_usage);
        } else if let Some(entry) = xcast_core::calculator_entry(&self.query) {
            self.entries = vec![entry];
        } else if self.query.trim().starts_with('=') {
            self.entries.clear();
        }
        if currency::is_query(&self.query) {
            let (entry, message) = self.currency.result(&self.query);
            self.entries = entry.into_iter().collect();
            self.status = message;
        }
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
    }

    fn launch(&mut self, cx: &mut Context<Self>) -> Result<()> {
        self.launch_with_props(None, cx)
    }

    fn launch_deeplink(
        &mut self,
        request: deeplink::Request,
        cx: &mut Context<Self>,
    ) -> Result<bool> {
        let entry = deeplink::resolve(&self.store, &request)?;
        match request {
            deeplink::Request::Script { arguments, .. } => {
                let script = script_commands::load(&self.store, &entry)?;
                if !arguments.is_empty() || script.fields.is_empty() {
                    self.start_script(script, arguments, cx)?;
                } else {
                    let previous = std::mem::replace(&mut self.entries, vec![entry]);
                    let selected = std::mem::replace(&mut self.selected, 0);
                    let result = self.launch_with_props(None, cx);
                    self.entries = previous;
                    self.selected = selected;
                    result?;
                }
                Ok(true)
            }
            deeplink::Request::Extension { launch, .. } => {
                let target: extension::ExtensionTarget = serde_json::from_str(&entry.target)?;
                let manifest: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(target.directory.join("package.json"))?)?;
                if manifest["commands"].as_array().is_some_and(|commands| {
                    commands
                        .iter()
                        .any(|c| c["name"] == target.command && c["mode"] == "menu-bar")
                }) {
                    let activate = launch["type"] != "background";
                    self.start_menu_session(target, Some(launch), cx)?;
                    return Ok(activate);
                }
                if launch["type"] == "background" {
                    std::thread::spawn(move || {
                        if let Err(error) =
                            extension::run_with_launch(&target.directory, &target.command, launch)
                        {
                            eprintln!("background deeplink command failed: {error:#}");
                        }
                    });
                    return Ok(false);
                }
                self.execute_entry(entry, Some(launch), cx)?;
                Ok(true)
            }
        }
    }

    fn launch_with_props(
        &mut self,
        launch: Option<serde_json::Value>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(mut entry) = self.entries.get(self.selected).cloned() else {
            return Ok(());
        };
        let snippet = if matches!(entry.kind, EntryKind::Snippet | EntryKind::Quicklink) {
            Some(self.store.prepare_snippet(&entry.target)?)
        } else { None };
        if matches!(self.mode, Mode::FileSearch) && entry.kind == EntryKind::File {
            self.run_file_action(PathBuf::from(&entry.target), file_actions::FileAction::Open, cx);
            return Ok(());
        }
        self.script_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if entry.kind == EntryKind::ScriptCommand {
            let script = script_commands::load(&self.store, &entry)?;
            if !script.fields.is_empty() {
                self.set_host_form(
                    HostForm::Script(entry.clone()),
                    Mode::ExtensionView {
                        title: entry.title.clone(),
                        view: script_commands::argument_form(&script),
                    },
                    "",
                    "Script argument",
                    cx,
                );
                self.show_selected_form_field(cx);
                self.status = Some(crate::i18n::text("Passwords are hidden here; scripts receive arguments through their process command line.").into());
                return Ok(());
            }
        }
        if matches!(
            entry.kind,
            EntryKind::Quicklink | EntryKind::Snippet | EntryKind::ScriptCommand
        ) {
            let fields = if entry.kind == EntryKind::ScriptCommand {
                script_commands::load(&self.store, &entry)?.fields
            } else if entry.kind == EntryKind::Quicklink {
                snippet.as_ref().context("quicklink snapshot unavailable")?.quicklink_arguments()?
            } else {
                snippet.as_ref().context("snippet snapshot unavailable")?.arguments()?
            };
            if !fields.is_empty() {
                let values = vec![String::new(); fields.len()];
                let placeholder = if fields[0].placeholder.is_empty() {
                    fields[0].name.clone()
                } else {
                    fields[0].placeholder.clone()
                };
                self.status = None;
                self.set_mode(
                    Mode::Arguments {
                        entry,
                        fields,
                        values,
                        selected: 0,
                        launch,
                        snippet,
                        selection: self.selected_text.clone(),
                    },
                    "",
                    &placeholder,
                    cx,
                );
                return Ok(());
            }
        }
        if entry.kind == EntryKind::Extension && !entry.id.starts_with("remote-extension:") {
            let target: extension::ExtensionTarget = serde_json::from_str(&entry.target)?;
            let fields = extension_arguments(&target)?;
            if !fields.is_empty() {
                let values = vec![String::new(); fields.len()];
                let placeholder = if fields[0].placeholder.is_empty() {
                    fields[0].name.clone()
                } else {
                    fields[0].placeholder.clone()
                };
                self.status = None;
                self.set_mode(
                    Mode::Arguments {
                        entry,
                        fields,
                        values,
                        selected: 0,
                        launch,
                        snippet: None,
                        selection: None,
                    },
                    "",
                    &placeholder,
                    cx,
                );
                return Ok(());
            }
        }
        #[cfg(target_os = "macos")]
        if entry.kind == EntryKind::Snippet {
            entry.target = text_expansion::render_prepared(snippet.as_ref().context("snippet snapshot unavailable")?, &[], true)?;
        }
        if entry.kind == EntryKind::Quicklink {
            entry.target = text_expansion::render_quicklink(snippet.as_ref().context("quicklink snapshot unavailable")?, &[], self.selected_text.as_deref())?;
        }
        self.execute_entry(entry, launch, cx)
    }

    fn start_script(
        &mut self,
        script: script_commands::Script,
        values: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if script.needs_confirmation {
            let window = cx
                .active_window()
                .context("No window available for script confirmation")?;
            let expected = self.script_generation.load(Ordering::Relaxed);
            let message = crate::i18n::text(&format!("Run {}?\n\nThis local script can use its registered filesystem and network permissions.", script.entry.title));
            cx.spawn(async move |this, cx| {
                let Ok(answer) = cx.update_window(window, |_, window, cx| {
                    window.prompt(
                        PromptLevel::Warning,
                        &crate::i18n::text("Run Script?"),
                        Some(&message),
                        &[
                            PromptButton::ok(crate::i18n::text("Run Script")),
                            PromptButton::cancel(crate::i18n::text("Cancel")),
                        ],
                        cx,
                    )
                }) else {
                    return;
                };
                if answer.await != Ok(0) {
                    return;
                }
                let _ = this.update(cx, |launcher, cx| {
                    if launcher.script_generation.load(Ordering::Relaxed) != expected {
                        return;
                    }
                    if let Err(error) = launcher.run_script(script, values, true, cx) {
                        launcher.status = Some(error.to_string());
                        cx.notify();
                    }
                });
            })
            .detach();
            return Ok(());
        }
        self.run_script(script, values, false, cx)
    }

    fn run_script(
        &mut self,
        script: script_commands::Script,
        values: Vec<String>,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use std::sync::atomic::Ordering;
        if let Some(control) = self.extension_control.take() {
            let _ = control.send(serde_json::json!({"type":"close"}));
        }
        self.extension_generation += 1;
        let title = script.entry.title.clone();
        let mode = script.mode;
        let refresh = script.automatic_refresh_interval();
        let expected = self.script_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let generation = self.script_generation.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.status = Some(crate::i18n::text(&format!("Running {title}… · Esc cancels")));
        std::thread::spawn(move || loop {
            let result = script_commands::run(
                script.clone(),
                values.clone(),
                generation.clone(),
                expected,
                confirmed,
            );
            let failed = result.is_err();
            if tx.send(result).is_err() || failed {
                break;
            }
            let Some(interval) = refresh else {
                break;
            };
            let deadline = std::time::Instant::now() + interval;
            while std::time::Instant::now() < deadline {
                if generation.load(Ordering::Relaxed) != expected {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok(result) => {
                    let _ = this.update(cx, |launcher, cx| {
                        if launcher.script_generation.load(Ordering::Relaxed) != expected { return; }
                        launcher.status = None;
                        match result {
                            Ok(output) if mode == script_commands::OutputMode::Full => {
                                // A dynamic fence keeps script output literal, including backticks and markdown links.
                                let fence = "`".repeat(output.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
                                launcher.extension_depth = 1;
                                launcher.set_mode(Mode::ExtensionView { title: title.clone(), view: serde_json::json!({"kind":"detail", "markdown":format!("{fence}text\n{output}\n{fence}")}) }, "", "Script output", cx);
                            }
                            Ok(output) if mode != script_commands::OutputMode::Silent => {
                                let line = if mode == script_commands::OutputMode::Inline { output.lines().next() } else { output.lines().last() }.unwrap_or("");
                                launcher.show_notification(serde_json::json!({"type":"hud", "title":line.chars().take(1000).collect::<String>()}), cx);
                                launcher.status = Some(line.chars().take(1000).collect());
                            }
                            Ok(_) => {},
                            Err(error) => launcher.status = Some(error.to_string()),
                        }
                        cx.notify();
                    });
                    if refresh.is_none() { break; }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(25)).await; },
            }
        }).detach();
        cx.notify();
        Ok(())
    }

    fn open_saas_resource(
        &mut self,
        title: &str,
        segments: Vec<String>,
        kind: &'static str,
        cx: &mut Context<Self>,
    ) {
        let title = title.to_owned();
        let team = segments.get(2).cloned().unwrap_or_default();
        self.status = Some(crate::i18n::text(&format!("Loading {title}…")));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let parts = segments
                .iter()
                .map(|segment| segment.as_str())
                .collect::<Vec<_>>();
            let result = if kind == "shared" {
                crate::sharing::list(parts.get(2).copied().unwrap_or_default()).and_then(crate::sharing::view_rows)
            } else { crate::saas::get_json(&parts) };
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| loop {
            match rx.try_recv() {
                Ok(Ok(value)) => {
                    let view = match kind {
                        "account" => crate::saas_ui::account(value),
                        "sessions" => crate::saas_ui::sessions(&value),
                        "teams" => crate::saas_ui::teams(&value),
                        "sharing" => crate::saas_ui::sharing_teams(&value),
                        "shared" => crate::saas_ui::shared(&team, &value),
                        _ => crate::saas_ui::billing("", &value),
                    };
                    let _ = this.update(cx, |launcher, cx| {
                        launcher.set_mode(
                            Mode::ExtensionView {
                                title: title.clone(),
                                view,
                            },
                            "",
                            "Escape to return",
                            cx,
                        );
                        launcher.status = None;
                    });
                    break;
                }
                Ok(Err(error)) => {
                    let _ = this.update(cx, |launcher, cx| {
                        launcher.set_mode(
                            Mode::ExtensionView {
                                title: title.clone(),
                                view: if kind == "account" {
                                    crate::saas_ui::account_login()
                                } else {
                                    crate::saas_ui::offline(&title, &error.to_string())
                                },
                            },
                            "",
                            "Escape to return",
                            cx,
                        );
                        launcher.status = None;
                    });
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    Timer::after(Duration::from_millis(40)).await;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        })
        .detach();
    }

    fn execute_entry(
        &mut self,
        entry: Entry,
        launch: Option<serde_json::Value>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let id = entry.id.clone();
        self.execute_entry_inner(entry, launch, cx)?;
        if self.store.record_launcher_use(&id).is_ok() {
            if let Ok(usage) = self.store.launcher_usage() { self.launcher_usage = usage; }
        }
        Ok(())
    }

    fn execute_entry_inner(
        &mut self,
        entry: Entry,
        launch: Option<serde_json::Value>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if entry.id == "xcast:settings" {
            self.open_settings(cx);
            return Ok(());
        }
        if entry.id == "xcast:launcher-shortcut" {
            let value = launcher_hotkey::settings_text().unwrap_or_else(|_| "Alt+Space".into());
            self.set_host_form(
                HostForm::Hotkey,
                Mode::ExtensionView {
                    title: crate::i18n::text("Launcher Shortcut"),
                    view: serde_json::json!({"kind":"form","xcastLocalSettings":true,
                    "fields":[{"id":"hotkey","kind":"textfield","title":crate::i18n::text("Shortcut"), "value":value,
                        "placeholder":"Alt+Space or Command+Shift+K"}],
                    "actions":[{"id":"save","title":crate::i18n::text("Save Shortcut")}]}),
                },
                &value,
                "Shortcut",
                cx,
            );
            self.status = Some(crate::i18n::text("Changes apply immediately. Shortcuts already in use will be rejected.").into());
            return Ok(());
        }
        if entry.id == "xcast:docker-extensions" {
            self.docker_runtime_list(cx)?;
            return Ok(());
        }
        if entry.id == "xcast:docker-diagnostics" { self.docker_diagnostics(cx); return Ok(()); }
        if entry.id == "xcast:docker-refresh" {
            self.discover_remote_extensions(cx);
            return Ok(());
        }
        if entry.id == "xcast:automatic-updates" {
            return updater::settings();
        }
        if entry.id == "xcast:private-sync" {
            return self.open_private_sync(cx);
        }
        if entry.id == "xcast:device-sessions" {
            self.open_saas_resource(
                "Device Sessions",
                vec!["v1".into(), "sessions".into()],
                "sessions",
                cx,
            );
            return Ok(());
        }
        if entry.id == "xcast:saas-account" {
            self.open_saas_resource(
                "SaaS Account",
                vec!["v1".into(), "account".into()],
                "account",
                cx,
            );
            return Ok(());
        }
        if entry.id == "xcast:saas-teams" {
            self.open_saas_resource("SaaS Teams", vec!["v1".into(), "teams".into()], "teams", cx);
            return Ok(());
        }
        if entry.id == "xcast:sharing" {
            self.open_saas_resource(
                "Shared Items",
                vec!["v1".into(), "teams".into()],
                "sharing",
                cx,
            );
            return Ok(());
        }
        if entry.id == "xcast:saas-billing" {
            self.open_saas_resource(
                "SaaS Billing",
                vec!["v1".into(), "teams".into()],
                "teams",
                cx,
            );
            return Ok(());
        }
        if entry.id == "xcast:oauth-accounts" {
            self.set_mode(Mode::ExtensionView {title:i18n::text("Extension Authorizations"),view:oauth_accounts::view()?}, "", "", cx);
            return Ok(());
        }
        if entry.id == "xcast:calculator-history" { return self.open_calculator_history(cx); }
        if entry.id == "xcast:ai-commands" {
            self.set_mode(Mode::ExtensionView {title:i18n::text("AI Commands"),view:ai_views::form(&core_ai::load()?)},"","",cx);
            return Ok(());
        }
        if entry.id == "xcast:saas-ai" {
            self.set_mode(Mode::ExtensionView { title:i18n::text("Conversations"), view:ai_views::list(&self.ai_history) }, "", "", cx);
            return Ok(());
        }
        if entry.id == "xcast:saas-ai-new" {
            let generation = self.ai_generation.fetch_add(1, Ordering::Relaxed) + 1;
            let title = "SaaS AI".to_owned();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let result = crate::saas::get_json(&["v1", "teams"]).map(|teams| {
                    let models = crate::saas::get_json(&["v1", "ai", "models"]).unwrap_or_default();
                    serde_json::json!({"teams":teams,"models":models["models"]})
                });
                let _ = tx.send(result);
            });
            self.status = Some(crate::i18n::text("Loading SaaS AI…").into());
            cx.spawn(async move |this, cx| loop {
                match rx.try_recv() {
                    Ok(Ok(value)) => {
                        let _ = this.update(cx, |launcher, cx| {
                            if launcher.ai_generation.load(Ordering::Relaxed) != generation { return; }
                            launcher.set_mode(
                                Mode::ExtensionView {
                                    title: title.clone(),
                                    view: crate::saas_ui::ai_form_models(&value["teams"], &value["models"], ""),
                                },
                                "",
                                "Prompt",
                                cx,
                            );
                            launcher.status = None;
                        });
                        break;
                    }
                    Ok(Err(error)) => {
                        let _ = this.update(cx, |launcher, cx| {
                            if launcher.ai_generation.load(Ordering::Relaxed) != generation { return; }
                            launcher.set_mode(
                                Mode::ExtensionView {
                                    title: title.clone(),
                                    view: crate::saas_ui::offline(&title, &error.to_string()),
                                },
                                "",
                                "Escape to return",
                                cx,
                            );
                            launcher.status = None;
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        Timer::after(Duration::from_millis(40)).await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            })
            .detach();
            return Ok(());
        }
        if entry.id == "xcast:window-behavior" {
            self.pop_to_root_suspended = !self.pop_to_root_suspended;
            save_pop_to_root_suspended(&pop_to_root_settings_path(), self.pop_to_root_suspended)?;
            self.status = Some(crate::i18n::text(&format!(
                "Default pop to root: {}",
                if self.pop_to_root_suspended {
                    "Suspended"
                } else {
                    "Immediate"
                }
            )));
            self.refresh();
            cx.notify();
            return Ok(());
        }
        if entry.id == "xcast:quicklink-import" { self.begin_quicklink_import(cx); return Ok(()); }
        if entry.id == "xcast:quicklink-export" { self.begin_quicklink_export(cx); return Ok(()); }
        if entry.id == "xcast:snippet-import" { self.begin_snippet_import(cx); return Ok(()); }
        if entry.id == "xcast:snippet-export" { self.begin_snippet_export(cx); return Ok(()); }
        if entry.id == "xcast:text-expansion" {
            let settings = self.store.text_expansion_settings()?;
            self.set_mode(
                Mode::TextExpansion,
                &settings.excluded_apps.join(", "),
                "Excluded application bundle IDs, separated by commas",
                cx,
            );
            self.status = Some(crate::i18n::text(&self.text_expander.status));
            return Ok(());
        }
        if entry.id == "xcast:clipboard-history" {
            self.clipboard_confirm_clear = false;
            self.set_mode(
                Mode::ClipboardHistory,
                "",
                "Search clipboard text, file or source app",
                cx,
            );
            self.selected = 0;
            self.refresh_clipboard("")?;
            self.status = Some(if self.clipboard_settings.enabled {
                "Local only · marked sensitive/temporary content is skipped".into()
            } else {
                "Capture is off. Enable to record future copies locally; unmarked secrets may be saved.".into()
            });
            return Ok(());
        }
        if entry.id == "xcast:emoji-symbols" {
            self.emoji_category = None;
            self.set_mode(Mode::EmojiSearch, "", "Search emoji and symbols", cx);
            self.refresh_emoji("", cx);
            return Ok(());
        }
        if entry.id == "xcast:search-files" {
            self.set_mode(
                Mode::FileSearch,
                "",
                "Filename · content: indexed contents",
                cx,
            );
            self.request_files(String::new(), cx);
            return Ok(());
        }
        if entry.id == "xcast:diagnostics" {
            let path = default_db_path().with_file_name("diagnostics.jsonl");
            let records = match std::fs::read_to_string(path) {
                Ok(value) => value,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(error) => return Err(error.into()),
            };
            let items: Vec<_> = records.lines().rev().take(100).filter_map(|line| {
                let record: serde_json::Value = serde_json::from_str(line).ok()?;
                Some(serde_json::json!({"title": format!("{} · {}", record["kind"].as_str().unwrap_or("event"),
                    record["command"].as_str().unwrap_or("extension")),
                    "subtitle":record["detail"].as_str().unwrap_or("")}))
            }).collect();
            self.extension_depth = 1;
            self.set_mode(Mode::ExtensionView { title: crate::i18n::text("Developer Diagnostics"),
                view: serde_json::json!({"kind":"list", "items":items, "empty":crate::i18n::text("No diagnostics recorded")}) },
                "", "Escape to return to search", cx);
            return Ok(());
        }
        if entry.id == "xcast:developer-tools" {
            let mut options = Vec::new();
            let mut extension_directories = HashSet::new();
            let mut option_values = HashSet::new();
            for installed in self.store.list()? {
                if installed.kind != EntryKind::Extension {
                    continue;
                }
                let Ok(target) =
                    serde_json::from_str::<extension::ExtensionTarget>(&installed.target)
                else {
                    continue;
                };
                let Ok(directory) = target.directory.canonicalize() else {
                    continue;
                };
                if !extension_directories.insert(directory.clone()) {
                    continue;
                }
                let Ok(bytes) = std::fs::read(target.directory.join("package.json")) else {
                    continue;
                };
                let Ok(package) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                    continue;
                };
                for tool in package["tools"].as_array().into_iter().flatten() {
                    let Some(name) = tool["name"].as_str() else {
                        continue;
                    };
                    let mut value = name.to_owned();
                    let mut suffix = 2;
                    while !option_values.insert(value.clone()) {
                        value = format!("{name} · {suffix}");
                        suffix += 1;
                    }
                    options.push(serde_json::json!({"title": format!("Tool · {} · {}", tool["title"].as_str().unwrap_or(name), package["name"].as_str().unwrap_or("extension")), "value": value, "entryName": name, "entryKind":"tool", "directory": directory}));
                }
                if let Some(provider) = package["resourceProvider"].as_str() {
                    let mut value = provider.to_owned();
                    let mut suffix = 2;
                    while !option_values.insert(value.clone()) {
                        value = format!("{provider} · {suffix}");
                        suffix += 1;
                    }
                    options.push(serde_json::json!({"title": format!("Resource Provider · {} · {}", provider, package["name"].as_str().unwrap_or("extension")), "value": value, "entryName": provider, "entryKind":"resource", "directory": directory}));
                }
            }
            if options.is_empty() {
                self.status = Some(crate::i18n::text("No installed extension tools found").into());
                return Ok(());
            }
            let first = options[0]["value"].as_str().unwrap_or_default();
            self.extension_depth = 1;
            self.set_mode(Mode::ExtensionView { title: crate::i18n::text("Developer Tools"), view: serde_json::json!({
                "kind":"form", "developerHub":true, "actions":[{"id":"run","title":crate::i18n::text("Run")}], "fields":[
                    {"id":"tool", "kind":"dropdown", "title":crate::i18n::text("Tool or resource"), "value":first, "options":options},
                    {"id":"input", "kind":"textarea", "title":crate::i18n::text("JSON input or resource URI"), "value":"{}", "placeholder":"{} or resource://…"}
                ]}),
            }, "{}", "Tool JSON input", cx);
            return Ok(());
        }
        if entry.id == "xcast:extension-store" {
            self.extension_depth = 1;
            self.extension_query.clear();
            self.set_mode(
                Mode::ExtensionView {
                    title: crate::i18n::text("Extension Store"),
                    view: serde_json::json!({"kind":"list", "xcastStore":true,
                        "items":[], "empty":crate::i18n::text("Loading extensions…")}),
                },
                "",
                "Search extensions…",
                cx,
            );
            self.status = None;
            self.results_scroll.scroll_to_item(0);
            self.reload_extension_store(cx);
            return Ok(());
        }
        if entry.id == "xcast:mcp-servers" {
            let db_path = default_db_path();
            let data = db_path.parent().context("XCast data directory")?;
            let items = mcp_servers(data)?
                .into_iter()
                .map(|(source, server)| {
                    let name = server["name"].as_str().unwrap_or("Unnamed");
                    let transport = server["transport"].as_str().unwrap_or("unknown");
                    serde_json::json!({
                        "id": name,
                        "title": name,
                        "subtitle": format!("{transport} · {}", source.parent().unwrap_or(data).display()),
                        "source": source,
                        "actions": [{"id":"export", "title":crate::i18n::text("Export Standard Config")}, {"id":"remove", "title":crate::i18n::text("Remove")}]
                    })
                })
                .collect::<Vec<_>>();
            self.extension_depth = 1;
            self.set_mode(
                Mode::ExtensionView {
                    title: crate::i18n::text("MCP Servers"),
                    view: serde_json::json!({
                        "kind":"list", "xcastMcp":true, "items":items,
                        "actions":[{"id":"export", "title":crate::i18n::text("Export Standard Config")}],
                        "empty":crate::i18n::text("No MCP servers installed")
                    }),
                },
                "",
                "Escape to return to search",
                cx,
            );
            return Ok(());
        }
        match entry.kind {
            EntryKind::Note => {
                self.begin_note(Some(entry.clone()), cx);
                return Ok(());
            }
            EntryKind::Application | EntryKind::File => {
                Command::new("/usr/bin/open").arg(&entry.target).spawn()?;
            }
            EntryKind::Quicklink => open_quicklink(&self.store, &entry)?,
            EntryKind::Snippet | EntryKind::Calculator => {
                let mut child = Command::new("pbcopy")
                    .stdin(std::process::Stdio::piped())
                    .spawn()?;
                use std::io::Write;
                child
                    .stdin
                    .take()
                    .context("pbcopy stdin")?
                    .write_all(entry.target.as_bytes())?;
                let status = child.wait()?;
                if !status.success() {
                    bail!("clipboard copy failed: {status}");
                }
                if entry.kind == EntryKind::Calculator { self.store.record_calculation(&entry)?; }
            }
            EntryKind::ScriptCommand => {
                let script = script_commands::load(&self.store, &entry)?;
                return self.start_script(script, Vec::new(), cx);
            }
            EntryKind::Command => {
                // Commands intentionally run as an executable path with no shell interpolation.
                Command::new(&entry.target).spawn()?;
            }
            EntryKind::Extension => {
                let remote =
                    serde_json::from_str::<remote_extensions::RemoteTarget>(&entry.target).ok();
                let target: extension::ExtensionTarget = if let Some(remote) = &remote {
                    extension::ExtensionTarget {
                        directory: PathBuf::new(),
                        command: remote.command.clone(),
                    }
                } else {
                    serde_json::from_str(&entry.target)?
                };
                let manifest: serde_json::Value = if remote.is_some() {
                    serde_json::json!({})
                } else {
                    serde_json::from_slice(&std::fs::read(target.directory.join("package.json"))?)?
                };
                if manifest["commands"].as_array().is_some_and(|commands| {
                    commands.iter().any(|command| {
                        command["name"] == target.command && command["mode"] == "menu-bar"
                    })
                }) {
                    self.start_menu_session(target, launch, cx)?;
                    self.status = Some(crate::i18n::text("Menu bar command running").into());
                    return Ok(());
                }
                let title = entry.title.clone();
                self.status = Some(crate::i18n::text(&format!("Running {title}…")));
                self.toast = None;
                self.close_notification(cx);
                if let Some(control) = self.extension_control.take() {
                    let _ = control.send(serde_json::json!({"type":"close"}));
                }
                self.extension_generation += 1;
                self.extension_depth = 0;
                self.extension_query.clear();
                self.extension_selection_revision = 0;
                let generation = self.extension_generation;
                let (control_tx, control_rx) = std::sync::mpsc::channel();
                self.extension_control = Some(control_tx);
                self.remote_permission = remote
                    .as_ref()
                    .map(|_| "Checking host permissions".to_owned());
                self.extension_root = remote.is_none().then(|| target.directory.clone());
                self.extension_icon = manifest["commands"]
                    .as_array()
                    .and_then(|commands| {
                        commands
                            .iter()
                            .find(|command| command["name"] == target.command)
                    })
                    .and_then(|command| command["icon"].as_str())
                    .or_else(|| manifest["icon"].as_str())
                    .and_then(|source| resolve_extension_icon(&target.directory, source))
                    .map(PathBuf::from);
                let (tx, rx) = std::sync::mpsc::channel();
                let selected_text = self.selected_text.clone();
                let mut fallback_text = launch
                    .as_ref()
                    .and_then(|value| value["fallbackText"].as_str())
                    .map(str::to_owned);
                std::thread::spawn(move || {
                    let result = if let Some(remote) = remote {
                        (|| {
                            let client = remote_extensions::client_for_target(&remote)?;
                            let extension = client
                                .extensions()?
                                .into_iter()
                                .find(|extension| extension.id == remote.remote_extension_id)
                                .context("Docker extension is no longer available")?;
                            let args = launch
                                .as_ref()
                                .map(|launch| launch["arguments"].clone())
                                .unwrap_or_else(|| serde_json::json!({}));
                            remote_extensions::run_interactive(
                                client,
                                extension,
                                &remote.command,
                                args,
                                control_rx,
                                tx.clone(),
                            )
                        })()
                    } else {
                        extension::run_interactive_with_launch(
                            &target.directory,
                            &target.command,
                            control_rx,
                            tx.clone(),
                            selected_text,
                            launch,
                        )
                    };
                    if let Err(error) = result {
                        let _ =
                            tx.send(serde_json::json!({"type":"error", "terminal":true, "error":error.to_string()}));
                    }
                });
                cx.spawn(async move |this, cx| loop {
                    match rx.try_recv() {
                        Ok(event) => {
                            debug_dev_launch(format!("rx event={} generation={} expected={generation}", event["type"].as_str().unwrap_or("<none>"), event.get("generation").and_then(|v| v.as_u64()).unwrap_or(0)));
                            if let Some(this) = this.upgrade() {
                                let update_result = this.update(cx, |launcher, cx| {
                                    debug_dev_launch(format!("event update before mode={} launcher_generation={}", mode_name(&launcher.mode), launcher.extension_generation));
                                    if launcher.extension_generation != generation {
                                        debug_dev_launch("event dropped by generation filter");
                                        return;
                                    }
                                    if event["type"] == "xcast_permission_state" {
                                        if launcher.remote_permission.is_some() {
                                            launcher.remote_permission = event["state"].as_str().map(str::to_owned);
                                            cx.notify();
                                        }
                                    } else if event["type"] == "command_metadata_updated" {
                                        if matches!(launcher.mode, Mode::Search) {
                                            launcher.refresh_search_catalog();
                                        }
                                    } else if event["type"] == "create_entry" {
                                        let kind = match event["kind"].as_str() {
                                            Some("quicklink") => Some(EntryKind::Quicklink),
                                            Some("snippet") => Some(EntryKind::Snippet),
                                            _ => None,
                                        };
                                        if let (Some(kind), Some(name), Some(value)) =
                                            (kind, event["name"].as_str(), event["value"].as_str())
                                        {
                                            if name.len() <= 4096 && value.len() <= 1_048_576 {
                                                if let Some(control) =
                                                    launcher.extension_control.take()
                                                {
                                                    let _ = control
                                                        .send(serde_json::json!({"type":"close"}));
                                                }
                                                launcher.begin_create_prefilled_with_metadata(
                                                    kind,
                                                    name.to_owned(),
                                                    value.to_owned(),
                                                    event["icon"].as_str().map(str::to_owned),
                                                    event["application"].as_str().map(str::to_owned),
                                                    event["keyword"].as_str().map(str::to_owned),
                                                    cx,
                                                );
                                            }
                                        }
                                    } else if event["type"] == "launch_command" {
                                        if let (Ok(target), Some(command)) =
                                            (serde_json::from_value::<extension::ExtensionTarget>(event["target"].clone()), event["name"].as_str()) {
                                            let entry = Entry {
                                                id: format!("extension-launch:{command}"),
                                                kind: EntryKind::Extension,
                                                title: command.to_owned(),
                                                subtitle: "Extension".to_owned(),
                                                target: serde_json::to_string(&target)
                                                    .unwrap_or_default(),
                                            };
                                            let previous = std::mem::replace(
                                                &mut launcher.entries,
                                                vec![entry],
                                            );
                                            let selected =
                                                std::mem::replace(&mut launcher.selected, 0);
                                            let result = launcher.launch_with_props(
                                                Some(event["launch"].clone()),
                                                cx,
                                            );
                                            launcher.entries = previous;
                                            launcher.selected = selected;
                                            if let Err(error) = result {
                                                launcher.status =
                                                    Some(crate::i18n::text(&format!("Launch failed: {error}")));
                                            }
                                        }
                                    } else if let Some(mut view) = event.get("view").cloned() {
                                        let fallback = fallback_text.take();
                                        let mut image_requests = Vec::new();
                                        if let Some(root) = launcher.extension_root.as_ref() {
                                            prepare_extension_icons(
                                                &mut view,
                                                root,
                                                &launcher.image_paths,
                                                &mut image_requests,
                                                &launcher.image_cache_dir,
                                            );
                                        }
                                        for source in image_requests {
                                            launcher.request_remote_image(source, cx);
                                        }
                                    let is_form = view["kind"] == "form";
                                        let item_count = if is_form {
                                            view["fields"].as_array().map_or(0, Vec::len)
                                        } else {
                                            view["items"].as_array().map_or(0, Vec::len)
                                        };
                                        let preserve_selection =
                                            matches!(&launcher.mode, Mode::ExtensionView { view: previous, .. }
                                                if previous["kind"] == view["kind"])
                                                && launcher.extension_depth
                                                    == event["depth"].as_u64().unwrap_or(1)
                                                        as usize;
                                        let previous_selection = launcher.selected;
                                        let controlled_selection = !is_form
                                            && (view.get("selectedIndex").is_some()
                                                || view.get("selectedItemId").is_some())
                                            && should_apply_selection_revision(
                                                launcher.extension_selection_revision,
                                                event["selectionRevision"].as_u64().unwrap_or(0),
                                            );
                                        if controlled_selection {
                                            launcher.extension_selection_revision = event
                                                ["selectionRevision"]
                                                .as_u64()
                                                .unwrap_or(launcher.extension_selection_revision);
                                        }
                                        let snapshot_search_revision =
                                            event["searchRevision"].as_u64().unwrap_or(0);
                                        let authoritative_search_snapshot =
                                            view["searchText"].is_string()
                                                && should_apply_search_revision(
                                                    launcher.extension_search_revision,
                                                    snapshot_search_revision,
                                                );
                                        if let Some(search_text) = view["searchText"].as_str() {
                                            // A controlled React searchText is authoritative even
                                            // when the snapshot keeps the current extension depth.
                                            let search_text = search_text.to_owned();
                                            if authoritative_search_snapshot {
                                                launcher.extension_query = search_text;
                                            }
                                        } else if !preserve_selection {
                                            launcher.extension_query = fallback.clone().unwrap_or_default();
                                        }
                                        let selected = if preserve_selection && !controlled_selection {
                                            previous_selection.min(item_count.saturating_sub(1))
                                        } else if is_form {
                                            view["fields"]
                                                .as_array()
                                                .and_then(|fields| {
                                                    fields.iter().position(|field| {
                                                        field["autoFocus"] == true
                                                    })
                                                })
                                                .unwrap_or(0)
                                        } else {
                                            extension_selected_index(&view, item_count)
                                        };
                                        let selected = if is_form {
                                            fallback.as_ref().and_then(|_| view["fields"].as_array()?.iter().position(|field|
                                                matches!(field["kind"].as_str(), Some("text" | "textarea" | "password"))))
                                                .unwrap_or_else(|| nearest_form_row(&view, selected).unwrap_or(0))
                                        } else {
                                            selected
                                        };
                                        let (search_text, placeholder) = if is_form {
                                            let field = &view["fields"][selected];
                                            let text = if !editable_form_row(field)
                                                || field["kind"] == "checkbox"
                                                || field["kind"] == "dropdown"
                                                || field["kind"] == "tagpicker"
                                                || field["kind"] == "filepicker"
                                            {
                                                String::new()
                                            } else if preserve_selection {
                                                launcher.input.read(cx).text().to_owned()
                                            } else {
                                                fallback.clone().unwrap_or_else(|| field["value"].as_str().unwrap_or("").to_owned())
                                            };
                                            (
                                                text,
                                                field["placeholder"]
                                                    .as_str()
                                                    .unwrap_or("Enter value")
                                                    .to_owned(),
                                            )
                                        } else {
                                            (
                                                view["searchText"]
                                                    .as_str()
                                                    .filter(|_| authoritative_search_snapshot)
                                                    .map(str::to_owned)
                                                    .unwrap_or_else(|| launcher.extension_query.clone()),
                                                view["searchBarPlaceholder"]
                                                    .as_str()
                                                    .unwrap_or("Search...")
                                                    .to_owned(),
                                            )
                                        };
                                        if launcher.extension_depth != event["depth"].as_u64().unwrap_or(1) as usize {
                                            launcher.invalid_date_drafts.clear();
                                        }
                                        launcher.extension_depth =
                                            event["depth"].as_u64().unwrap_or(1) as usize;
                                        launcher.selected = selected;
                                        let initial_action = extension_initial_action(&view, selected);
                                        // Keep the native panel visible while a submenu snapshot is
                                        // reconciled. A normal action snapshot (or mode change) closes it.
                                        let preserve_action_panel = launcher.action_panel_open
                                            && view["submenuOpen"] == true;
                                        let same_action_scope = matches!(&launcher.mode,
                                            Mode::ExtensionView { view: previous, .. } if previous["submenuPath"] == view["submenuPath"]);
                                        let previous_action = launcher.action_selection;
                                        if !preserve_action_panel || !same_action_scope {
                                            launcher.action_query.clear();
                                            launcher.action_input.update(cx, |input, cx| input.set_text("", cx));
                                        }
                                        launcher.action_input.update(cx, |input, cx| {
                                            input.set_placeholder(if view["submenuOpen"] == true {
                                                "Search..."
                                            } else {
                                                "Search for actions..."
                                            }, cx);
                                        });
                                        if !preserve_selection {
                                            launcher.tag_option_selection = 0;
                                        }
                                        launcher.set_mode(
                                            Mode::ExtensionView {
                                                title: title.clone(),
                                                view,
                                            },
                                            &search_text,
                                            &placeholder,
                                            cx,
                                        );
                                        launcher.action_panel_open = preserve_action_panel;
                                        launcher.notify_item_selection();
                                        if let (Some(text), Some(control)) = (fallback, launcher.extension_control.as_ref()) {
                                            if let Mode::ExtensionView { view, .. } = &launcher.mode {
                                                if view["kind"] == "list" || view["kind"] == "grid" {
                                                    launcher.extension_search_revision = launcher.extension_search_revision.saturating_add(1);
                                                    let revision = launcher.extension_search_revision;
                                                    let _ = control.send(serde_json::json!({"type":"search", "text":text, "search_revision":revision}));
                                                } else if view["kind"] == "form" && matches!(view["fields"][selected]["kind"].as_str(), Some("text" | "textarea" | "password")) {
                                                    let _ = control.send(serde_json::json!({"type":"field", "field_id":view["fields"][selected]["id"], "value":text}));
                                                }
                                            }
                                        }
                                        launcher.action_selection = initial_action;
                                        if launcher.action_panel_open {
                                            if let Mode::ExtensionView { view, .. } = &launcher.mode {
                                                let actions = extension_actions(view, launcher.selected);
                                                let indices = filtered_action_indices(&actions, &launcher.action_query);
                                                launcher.action_selection = if same_action_scope && indices.contains(&previous_action) { previous_action }
                                                    else if indices.contains(&initial_action) { initial_action } else { indices.first().copied().unwrap_or(0) };
                                                launcher.action_panel_scroll.scroll_to_item(action_panel_scroll_index(
                                                    &actions, launcher.action_selection, &launcher.action_query,
                                                ));
                                            }
                                        }
                                        launcher.status = None;
                                        debug_dev_launch(format!("event view applied mode={} notify", mode_name(&launcher.mode)));
                                    } else if event["type"] == "search_clear_request" {
                                        if matches!(&launcher.mode, Mode::ExtensionView { view, .. }
                                            if view["kind"] == "list" || view["kind"] == "grid")
                                        {
                            launcher.extension_query.clear();
                                            launcher
                                                .input
                                                .update(cx, |input, cx| input.set_text("", cx));
                                            if event["forceScrollToTop"] != false {
                                                launcher.selected = 0;
                                                launcher.results_scroll.scroll_to_item(0);
                                            }
                                        }
                                    } else if event["type"] == "field_reset" {
                                        if let Some(id) = event["field_id"].as_str() { launcher.invalid_date_drafts.remove(id); }
                                        if let Mode::ExtensionView { view, .. } = &launcher.mode {
                                            if view["kind"] == "form"
                                                && view["fields"][launcher.selected]["id"]
                                                    == event["field_id"]
                                            {
                                                launcher.show_selected_form_field(cx);
                                            }
                                        }
                                    } else if event["type"] == "focus_request" {
                                        if let Mode::ExtensionView { view, .. } = &launcher.mode {
                                            if view["kind"] == "form" {
                                                if let Some(index) =
                                                    view["fields"].as_array().and_then(|fields| {
                                                        fields.iter().position(|field| {
                                                            field["id"] == event["field_id"]
                                                        })
                                                    })
                                                {
                                                    launcher.selected = index;
                                                    launcher.show_selected_form_field(cx);
                                                }
                                            }
                                        }
                                    } else if event["type"] == "toast_hide" {
                                        if launcher
                                            .toast
                                            .as_ref()
                                            .is_some_and(|toast| toast["id"] == event["id"])
                                            || (event["id"].is_null()
                                                && launcher.status.as_deref()
                                                    == event["display"].as_str())
                                        {
                                            launcher.status = None;
                                            launcher.toast = None;
                                            launcher.close_notification(cx);
                                        }
                                    } else if event["type"] == "toast" {
                                        launcher.status =
                                            event["display"].as_str().map(str::to_owned);
                                        launcher.toast = Some(event.clone());
                                        launcher.show_notification(event.clone(), cx);
                                    } else if event["type"] == "window_closed" {
                                        launcher.apply_window_close_options(&event, cx);
                                    } else if event["type"] == "hud" {
                                        launcher.apply_window_close_options(&event, cx);
                                        launcher.show_notification(event.clone(), cx);
                                        launcher.toast = None;
                                        launcher.status =
                                            event["title"].as_str().map(str::to_owned);
                                    } else if event["type"] == "error" || event["ok"] == false {
                                        if event["terminal"] == true {
                                            launcher.extension_control = None;
                                            launcher.extension_generation += 1;
                                            launcher.extension_root = None;
                                            launcher.extension_depth = 0;
                                            launcher.close_notification(cx);
                                            launcher.toast = None;
                                            launcher.set_mode(Mode::Search, "", "Search apps and commands", cx);
                                        }
                                        launcher.status = Some(crate::i18n::text(&format!(
                                            "Extension failed: {}",
                                            event["error"].as_str().unwrap_or("unknown error")
                                        )));
                                    } else if let Some(message) = event["title"].as_str() {
                                        launcher.status = Some(message.to_owned());
                                    } else if event["type"] == "result"
                                        && matches!(launcher.mode, Mode::Search)
                                    {
                                        launcher.status = Some(crate::i18n::text("Extension completed").into());
                                    }
                                    cx.notify();
                                });
                                if let Err(error) = update_result { debug_dev_launch(format!("this.update failed: {error}")); }
                            }
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            let _ = this.update(cx, |launcher, cx| {
                                if launcher.extension_generation == generation && launcher.remote_permission.is_some() {
                                    launcher.remote_permission = None;
                                    launcher.extension_control = None;
                                    cx.notify();
                                }
                            });
                            break;
                        },
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            Timer::after(Duration::from_millis(50)).await;
                        }
                    }
                })
                .detach();
            }
        }
        Ok(())
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(layout) = self.pending_layout.take() {
            let (width, height) = layout.dimensions();
            window.resize(size(px(width), px(height)));
        }
        let colors = theme::palette(cx);
        if self.action_panel_open != self.action_panel_was_open {
            let input = if self.action_panel_open {
                &self.action_input
            } else {
                &self.input
            };
            window.focus(&input.read(cx).focus_handle(cx));
            self.action_panel_was_open = self.action_panel_open;
        }
        self.input.update(cx, |input, _| input.refresh_inline_emoji(window));
        let mode_label = self.mode_label();
        self.update_accessibility(&mode_label, true, cx);
        if matches!(self.mode, Mode::Search | Mode::FileSearch) {
            self.request_entry_icons(cx);
        }
        let rows = self.entries.iter().enumerate()
            .filter(|_| matches!(self.mode, Mode::Search | Mode::FileSearch))
            .map(|(index, entry)| {
                let selected = index == self.selected;
                let (symbol, kind) = if matches!(self.mode, Mode::EmojiSearch) { ("text-16", "Emoji or Symbol") } else { match entry.kind {
                    EntryKind::Application => ("app-window-16", "Application"),
                    EntryKind::Quicklink => ("link-16", "Quicklink"),
                    EntryKind::Snippet => ("text-16", "Snippet"),
                    EntryKind::Note => ("pencil-16", "Note"),
                    EntryKind::Command => ("terminal-16", "Command"),
                    EntryKind::Extension => ("box-16", "Extension"),
                    EntryKind::Calculator => ("calculator-16", "Calculator"),
                    EntryKind::File => ("text-16", "File"),
                    EntryKind::ScriptCommand => ("code-16", "Script"),
                }};
                let icon = self.entry_icons.get(&entry.target).cloned().flatten()
                    .or_else(|| (entry.kind == EntryKind::Quicklink)
                        .then(|| self.store.quicklink_metadata(&entry.id).ok().flatten())
                        .flatten().and_then(|(icon, _)| resolve_quicklink_icon(icon.as_deref())))
                    .or_else(|| resolve_quicklink_icon(Some(symbol)));
                let section = launcher_section(entry, &self.launcher_usage);
                let show_section = matches!(self.mode, Mode::Search) && self.query.trim().is_empty()
                    && (index == 0 || launcher_section(&self.entries[index - 1], &self.launcher_usage) != section);
                div().flex_shrink_0().when(show_section, |row| row.child(
                    div().px_4().pt_3().pb_1().text_size(px(12.)).font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(colors.muted).child(i18n::text(section))))
                .child(div().id(("launcher-entry", index)).relative()
                    .child(accessibility::frame(format!("entry:{}", entry.id)))
                    .flex().items_center().gap_3().mx_2().px_3().h(px(40.)).flex_shrink_0()
                    .rounded(px(9.)).text_size(px(13.))
                    .tooltip({ let label = format!("{}\n{}", i18n::entry_title(entry), i18n::entry_subtitle(entry)); move |_, cx| cx.new(|_| ExtensionTooltip(label.clone())).into() })
                    .when(selected, |row| row.bg(colors.surface))
                    .hover(|row| row.bg(colors.hover))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        this.selected = index;
                        cx.notify();
                    }))
                    .when(matches!(self.mode, Mode::EmojiSearch), |row| row.child(div().w(px(26.)).text_size(px(20.)).child(entry.target.clone())))
                    .when_some(icon.filter(|_| !matches!(self.mode, Mode::EmojiSearch)), |row, path| row.child(themed_icon(path, colors).size(px(22.)).flex_shrink_0()))
                    .child(div().min_w_0().flex_1().flex().items_center().gap_2()
                        .child(div().min_w_0().overflow_hidden().text_ellipsis()
                            .font_weight(gpui::FontWeight::MEDIUM).child(i18n::entry_title(entry)))
                        .when(!entry.subtitle.is_empty() && entry.subtitle != kind, |row| row.child(
                            div().min_w_0().overflow_hidden().text_ellipsis().text_color(colors.muted)
                                .child(i18n::entry_subtitle(entry)))))
                    .when_some(self.launcher_preferences.get(&entry.id).filter(|pref| !pref.alias.is_empty()), |row, pref| row.child(
                        div().max_w(px(88.)).overflow_hidden().text_ellipsis().text_size(px(12.)).text_color(colors.muted).child(pref.alias.clone())))
                    .when_some(self.launcher_preferences.get(&entry.id).filter(|pref| !pref.hotkey.is_empty()), |row, pref| row.child(
                        div().max_w(px(150.)).overflow_hidden().text_ellipsis().text_size(px(11.)).text_color(colors.muted).child(pref.hotkey.clone())))
                    .when((matches!(self.mode, Mode::EmojiSearch) && self.emoji_preferences.favorites.contains(&entry.target)) || self.launcher_usage.get(&entry.id).is_some_and(|usage| usage.favorite), |row| row.child(
                        div().text_color(colors.muted).text_size(px(12.)).child("★")))
                    .child(div().flex_shrink_0().text_size(px(12.)).text_color(colors.muted).child(i18n::text(kind))))
            }).collect::<Vec<_>>();
        let emoji_rows = if matches!(self.mode, Mode::EmojiSearch) {
            let columns = usize::from(self.emoji_preferences.grid_columns);
            let mut rows = Vec::new();
            for (start, end, title) in [(0, self.emoji_local_count, "Results"), (self.emoji_local_count, self.entries.len(), "AI Results")] {
                if start == end && (title == "Results" || !self.emoji_ai_mode) { continue; }
                if self.emoji_ai_mode {
                    let label = if start == end { i18n::text(title) } else { format!("{} {}", i18n::text(title), end - start) };
                    rows.push(div().relative().child(accessibility::frame(if title == "Results" { "emoji-results-heading" } else { "emoji-ai-results-heading" })).px_4().py_1().text_size(px(12.)).text_color(colors.muted).child(label));
                }
                for (row_index, entries) in self.entries[start..end].chunks(columns).enumerate() {
                    let cells = entries.iter().enumerate().map(|(column, entry)| {
                        let index = start + row_index * columns + column;
                        div().id(("emoji-cell", index)).relative().child(accessibility::frame(format!("entry:{}", entry.id)))
                            .flex_1().h(px(48.)).flex().items_center().justify_center().rounded(px(8.))
                            .when(index == self.selected, |cell| cell.bg(colors.surface))
                            .hover(|cell| cell.bg(colors.hover))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| { this.selected = index; this.notify_item_selection(); cx.notify(); }))
                            .child(div().flex_1().min_w_0().text_center().text_size(px(25.)).child(entry.target.clone()))
                            .when(self.emoji_preferences.favorites.contains(&entry.target), |cell| cell.child(div().text_size(px(10.)).text_color(colors.muted).child("★")))
                    }).collect::<Vec<_>>();
                    rows.push(div().flex().px_2().flex_shrink_0().children(cells).children((entries.len()..columns).map(|_| div().flex_1())));
                }
                if title == "AI Results" && self.emoji_ai.loading() {
                    let selected = self.emoji_loading_selected();
                    rows.push(div().flex().px_2().flex_shrink_0().child(
                        div().id("emoji-ai-loading").relative().child(accessibility::frame("emoji-ai-loading"))
                            .flex_1().min_w_0().h(px(48.)).flex().items_center().justify_center().rounded(px(8.))
                            .when(selected, |cell| cell.bg(colors.surface))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| { this.selected = this.entries.len(); this.notify_item_selection(); cx.notify(); }))
                            .child(div().text_size(px(20.)).text_color(colors.muted).child("…"))
                    ).children((1..columns).map(|_| div().flex_1())));
                }
            }
            rows
        } else { Vec::new() };
        let emoji_toolbar = matches!(self.mode, Mode::EmojiSearch).then(|| {
            div().flex().flex_col().px_4().py_2().text_size(px(12.)).text_color(colors.muted)
                .child(div().flex().items_center().gap_3()
                    .child(div().id("emoji-category").flex_shrink_0().relative().child(accessibility::frame("emoji-category"))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.emoji_open_menu(EmojiMenu::Category, cx)))
                        .child(format!("{}: {} ▾", i18n::text("Category"), self.emoji_category.clone().unwrap_or_else(|| i18n::text("All Categories")))))
                    .child(div().id("emoji-columns").ml_3().flex_shrink_0().relative().child(accessibility::frame("emoji-columns"))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.emoji_open_menu(EmojiMenu::Columns, cx)))
                        .child(format!("{}: {} ▾", i18n::text("Grid Columns"), self.emoji_preferences.grid_columns)))
                    .when_some(self.entries.get(self.selected), |row, entry| row.child(div().ml_auto().min_w_0().overflow_hidden().text_ellipsis().child(format!("{} · {}{}", entry.title, entry.subtitle, if self.emoji_preferences.favorites.contains(&entry.target) { " · ★" } else { "" })))))
                .child(div().flex().items_center().gap_3().pt_1()
                    .child(div().id("emoji-ai-toggle").relative().child(accessibility::frame("emoji-ai-toggle"))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            if let Err(error) = this.toggle_emoji_ai(false, cx) { this.status = Some(format!("Emoji preferences could not be saved: {error}")); cx.notify(); }
                        }))
                        .child(i18n::text(if self.emoji_preferences.ai_results { "Disable AI Suggestions" } else { "Enable AI Suggestions (sends searches to your configured AI provider)" })))
                    .when(self.emoji_preferences.ai_results, |row| row.child(div().id("emoji-ai-save-toggle").relative().child(accessibility::frame("emoji-ai-save-toggle"))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            if let Err(error) = this.toggle_emoji_ai(true, cx) { this.status = Some(format!("Emoji preferences could not be saved: {error}")); cx.notify(); }
                        }))
                        .child(i18n::text(if self.emoji_preferences.save_ai_keywords { "Save AI-generated keywords: On" } else { "Save AI-generated keywords: Off" })))))
        });
        let clipboard_toolbar = matches!(self.mode, Mode::ClipboardHistory).then(|| {
            let settings = &self.clipboard_settings;
            let actions = [
                (
                    if settings.enabled {
                        "Pause capture ⌘E".into()
                    } else {
                        "Enable capture ⌘E".into()
                    },
                    ClipboardAction::Toggle,
                    "toggle",
                ),
                (
                    format!(
                        "{} days / {} items ⌘R",
                        settings.max_age_days, settings.max_count
                    ),
                    ClipboardAction::Retention,
                    "retention",
                ),
            ];
            div()
                .flex()
                .flex_col()
                .px_4()
                .pb_2()
                .gap_1()
                .child(
                    div()
                        .relative()
                        .child(accessibility::frame("clipboard-action:exclusions"))
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(colors.surface)
                        .text_sm()
                        .cursor_pointer()
                        .child(crate::i18n::text("Application exclusions…"))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.edit_clipboard_exclusions(cx)),
                        ),
                )
                .child(div().flex().gap_2().children(actions.into_iter().map(
                    |(label, action, id)| {
                        div()
                            .relative()
                            .child(accessibility::frame(format!("clipboard-action:{id}")))
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(colors.surface)
                            .text_sm()
                            .cursor_pointer()
                            .child(i18n::text(&label))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Err(error) = this.clipboard_action(action, cx) {
                                        this.status = Some(error.to_string());
                                    }
                                    cx.notify();
                                }),
                            )
                    },
                )))
                .child(
                    div().flex().gap_2().children(
                        [
                            ("Paste", ClipboardAction::Paste, "paste"),
                            ("Copy", ClipboardAction::Copy, "copy"),
                            (
                                if self
                                    .clipboard_items
                                    .get(self.selected)
                                    .is_some_and(|item| item.pinned)
                                {
                                    "Unpin"
                                } else {
                                    "Pin"
                                },
                                ClipboardAction::Pin,
                                "pin",
                            ),
                            ("Delete", ClipboardAction::Delete, "delete"),
                            (
                                if self.clipboard_confirm_clear {
                                    "Confirm clear"
                                } else {
                                    "Clear all"
                                },
                                ClipboardAction::Clear,
                                "clear",
                            ),
                        ]
                        .into_iter()
                        .map(|(label, action, id)| {
                            div()
                                .relative()
                                .child(accessibility::frame(format!("clipboard-action:{id}")))
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .bg(colors.surface)
                                .text_sm()
                                .cursor_pointer()
                                .child(i18n::text(&label))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if let Err(error) = this.clipboard_action(action, cx) {
                                            this.status = Some(error.to_string());
                                        }
                                        cx.notify();
                                    }),
                                )
                        }),
                    ),
                )
        });
        let expansion_panel = matches!(self.mode, Mode::TextExpansion).then(|| {
            let mut buttons = Vec::new();
            for (label, action) in [("Grant permissions", "grant"), ("Enable / retry", "enable"), ("Pause", "pause"), ("Save exclusions", "save")] {
                buttons.push(div().relative().child(accessibility::frame(format!("expansion:{action}"))).px_2().py_1().bg(colors.surface).rounded_md().child(i18n::text(&label))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        if let Err(error) = this.expansion_action(action, cx) { this.status = Some(error.to_string()); }
                        cx.notify();
                    })));
            }
            div().flex().flex_col().gap_2().px_4().py_2().text_color(colors.muted).text_sm()
                .child(crate::i18n::text("Expands snippet keywords in other apps after Space, Tab or Return. Select a snippet and press ⌘⇧K to assign its keyword."))
                .child(crate::i18n::text("Requires Accessibility (replace typed text) and Input Monitoring (match keywords). Grant only when you want system-wide expansion. Keywords and settings stay local."))
                .child(crate::i18n::text("Excluded apps and detected password fields are skipped. Password detection is best effort; browser password fields may not be exposed. Terminals and password managers are excluded by default."))
                .child(div().flex().flex_wrap().gap_2().children(buttons))
        });
        let snippet_expansion_panel = if let Mode::SnippetKeyword { id, .. } = &self.mode {
            let enabled = self.store.snippet_expansion_enabled(id).ok().flatten();
            Some(
                div().px_4().py_2().text_sm().child(
                    div()
                        .relative()
                        .child(accessibility::frame("snippet:toggle-expansion"))
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(colors.surface)
                        .cursor_pointer()
                        .child(i18n::text(match enabled {
                            Some(true) => "Pause this snippet’s expansion",
                            Some(false) => "Enable this snippet’s expansion",
                            None => "Save a keyword before enabling expansion",
                        }))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Err(error) = this.toggle_snippet_expansion(cx) {
                                    this.status = Some(error.to_string());
                                    cx.notify();
                                }
                            }),
                        ),
                ),
            )
        } else {
            None
        };
        let clipboard_rows = self
            .clipboard_items
            .iter()
            .enumerate()
            .filter(|_| matches!(self.mode, Mode::ClipboardHistory))
            .map(|(index, item)| {
                let title: String = item
                    .text
                    .as_deref()
                    .or(item.file_path.as_deref())
                    .unwrap_or(if item.png_base64.is_some() {
                        "Image (PNG)"
                    } else {
                        "HTML content"
                    })
                    .replace(['\n', '\r'], " ")
                    .chars()
                    .take(100)
                    .collect();
                let subtitle = format!(
                    "{}{} · {}",
                    if item.pinned { "Pinned · " } else { "" },
                    item.source_app.as_deref().unwrap_or("Unknown source"),
                    if item.file_paths.len() > 1 {
                        "Multiple files"
                    } else if item.file_path.is_some() {
                        "File"
                    } else if item.png_base64.is_some() {
                        "PNG image"
                    } else if item.html.is_some() {
                        "HTML + text"
                    } else {
                        "Text"
                    }
                );
                div()
                    .relative()
                    .child(accessibility::frame(format!("clipboard:{index}")))
                    .flex()
                    .flex_col()
                    .px_4()
                    .py_2()
                    .bg(if index == self.selected {
                        colors.surface
                    } else {
                        colors.background
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.selected = index;
                            cx.notify();
                        }),
                    )
                    .child(div().text_base().text_color(colors.text).child(title))
                    .child(div().text_sm().text_color(colors.muted).child(subtitle))
            })
            .collect::<Vec<_>>();
        let note_rows = if let Mode::Note {
            title, body, field, ..
        } = &self.mode
        {
            [
                (NoteField::Title, "Title", title.as_str()),
                (NoteField::Body, "Body", body.as_str()),
            ]
            .into_iter()
            .map(|(row_field, label, value)| {
                let value = if *field == row_field {
                    self.input.read(cx).text()
                } else {
                    value
                };
                let preview: String = value.chars().take(120).collect();
                div()
                    .relative()
                    .child(accessibility::frame(if row_field == NoteField::Title {
                        "note:title"
                    } else {
                        "note:body"
                    }))
                    .px_4()
                    .py_2()
                    .bg(if *field == row_field {
                        colors.surface
                    } else {
                        colors.background
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.switch_note_field(row_field, cx)),
                    )
                    .child(format!("{label}: {preview}"))
            })
            .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let argument_rows = if let Mode::Arguments {
            fields,
            values,
            selected,
            ..
        } = &self.mode
        {
            fields
                .iter()
                .enumerate()
                .map(|(index, field)| {
                    let value = if index == *selected {
                        self.input.read(cx).text()
                    } else {
                        &values[index]
                    };
                    let preview: String = value.chars().take(100).collect();
                    let preview = if value.is_empty() {
                        field.default.as_ref().map_or(preview.clone(), |default| {
                            format!(
                                "{} (default)",
                                default.chars().take(100).collect::<String>()
                            )
                        })
                    } else {
                        preview
                    };
                    div()
                        .relative()
                        .child(accessibility::frame(format!("argument:{index}")))
                        .px_4()
                        .py_2()
                        .bg(if index == *selected {
                            colors.surface
                        } else {
                            colors.background
                        })
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| this.switch_argument(index, cx)),
                        )
                        .child(format!("{}: {}", field.name, preview))
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let argument_choices = if let Mode::Arguments { fields, selected, .. } = &self.mode {
            let value = self.input.read(cx).text();
            fields[*selected].options.iter().enumerate().map(|(index, option)| {
                let selected = value == option;
                let choice = option.clone();
                div().relative().child(accessibility::frame(format!("argument-option:{index}")))
                    .px_4().py_2().bg(if selected { colors.selected } else { colors.background })
                    .child(option.clone())
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        this.set_argument_choice(choice.clone(), cx);
                    }))
            }).collect::<Vec<_>>()
        } else { Vec::new() };
        let list_detail = match &self.mode {
            Mode::ExtensionView { view, .. }
                if view["kind"] == "list" && view["isShowingDetail"] == true =>
            {
                view["items"].as_array().and_then(|items| {
                    items.get(self.selected).map(|item| {
                        div()
                            .relative()
                            .child(accessibility::frame("item-detail"))
                            .id((
                                gpui::ElementId::from("extension-list-detail-scroll"),
                                item["id"].as_str().unwrap_or_default().to_owned(),
                            ))
                            .w(gpui::relative(0.62))
                            .flex_shrink_0()
                            .min_w_0()
                            .overflow_y_scroll()
                            .overflow_x_hidden()
                            .flex()
                            .flex_col()
                            .track_scroll(&self.detail_scroll)
                            .children(extension_detail_rows(
                                &item["detail"],
                                "item-detail-control",
                                self.ax_focus.as_deref(),
                                &self.detail_scroll,
                                self.extension_control.as_ref(),
                                cx,
                            ))
                    })
                })
            }
            _ => None,
        };
        let mut extension_rows = match &self.mode {
            Mode::ExtensionView { view, .. } if view["kind"] == "detail" => {
                vec![div()
                    .text_size(px(13.)).line_height(px(20.))
                    .relative()
                    .child(accessibility::frame("detail"))
                    .children(extension_detail_rows(
                        view,
                        "detail-control",
                        self.ax_focus.as_deref(),
                        &self.results_scroll,
                        self.extension_control.as_ref(),
                        cx,
                    ))]
            }
            Mode::ExtensionView { view, .. } if view["kind"] == "form" => {
                let rows: Vec<_> = view["fields"]
                    .as_array()
                    .map(|fields| {
                        fields
                            .iter()
                            .enumerate()
                            .map(|(index, field)| {
                                if field["kind"] == "separator" {
                                    return div().relative().child(accessibility::frame(format!("field:{index}")))
                                        .mx_4().my_2().h(px(1.)).bg(colors.divider);
                                }
                                if field["kind"] == "description" {
                                    return div().relative().child(accessibility::frame(format!("field:{index}")))
                                        .flex()
                                        .flex_col()
                                        .pl(px(194.))
                                        .pr_4()
                                        .py_2()
                                        .when_some(field["title"].as_str().filter(|title| !title.is_empty()), |row, title| row.child(title.to_owned()))
                                        .child(div().text_color(colors.muted).text_sm().child(
                                            field["text"].as_str().unwrap_or_default().to_owned(),
                                        ));
                                }
                                let selected_option = if field["kind"] == "dropdown" {
                                    field["options"].as_array().and_then(|options| {
                                        options.iter().find(|option| option["value"] == field["value"])
                                    })
                                } else {
                                    None
                                };
                                let selected_icon_path = selected_option
                                    .and_then(|option| option["icon_path"].as_str())
                                    .map(ToOwned::to_owned);
                                let markdown_preview = (field["kind"] == "textarea"
                                    && field["enableMarkdown"] == true)
                                    .then(|| {
                                        extension_detail_rows(
                                            &serde_json::json!({
                                                "kind": "detail",
                                                "markdown": field["value"].as_str().unwrap_or_default()
                                            }),
                                            &format!("preview-control:{index}"),
                                            self.ax_focus.as_deref(),
                                            &self.results_scroll,
                                            self.extension_control.as_ref(),
                                            cx,
                                        )
                                    });
                                let value = if field["kind"] == "checkbox" {
                                    format!("{}  {}", if field["value"] == true { "☑" } else { "☐" }, field["label"].as_str().unwrap_or_default())
                                } else if field["kind"] == "dropdown" {
                                    let selected = field["value"].as_str().unwrap_or("");
                                    selected_option
                                        .and_then(|option| option["title"].as_str())
                                        .unwrap_or(selected)
                                        .to_owned()
                                } else if field["kind"] == "tagpicker" {
                                    let selected = field["value"].as_array();
                                    field["options"]
                                        .as_array()
                                        .map(|options| {
                                            options
                                                .iter()
                                                .enumerate()
                                                .map(|(option_index, option)| {
                                                    let value = &option["value"];
                                                    let checked = selected.is_some_and(|values| {
                                                        values.contains(value)
                                                    });
                                                    let marker = if option_index
                                                        == self.tag_option_selection
                                                        && index == self.selected
                                                    {
                                                        "▸"
                                                    } else {
                                                        " "
                                                    };
                                                    let check = if checked { "☑" } else { "☐" };
                                                    format!(
                                                        "{marker}{check} {}",
                                                        option["title"]
                                                            .as_str()
                                                            .unwrap_or_default()
                                                    )
                                                })
                                                .collect::<Vec<_>>()
                                                .join("  ")
                                        })
                                        .unwrap_or_default()
                                } else if field["kind"] == "filepicker" {
                                    field["value"]
                                        .as_array()
                                        .map(|paths| {
                                            paths
                                                .iter()
                                                .filter_map(|path| extension::decode_path(path).ok())
                                                .map(|path| path.to_string_lossy().into_owned())
                                                .collect::<Vec<_>>()
                                                .join(", ")
                                        })
                                        .unwrap_or_default()
                                } else if field["kind"] == "password" {
                                    "••••••••".to_owned()
                                } else {
                                    self.invalid_date_drafts.get(field["id"].as_str().unwrap_or(""))
                                        .cloned().unwrap_or_else(|| field["value"].as_str().unwrap_or("").to_owned())
                                };
                                div().relative().child(accessibility::frame(format!("field:{index}")))
                                    .flex()
                                    .flex_col()
                                    .mx_4()
                                    .px_3()
                                    .py_2()
                                    .min_h(px(56.))
                                    .rounded_md()
                                    .text_size(px(13.))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.selected = index;
                                            this.show_selected_form_field(cx);
                                            this.notify_form_focus();
                                            cx.notify();
                                        }),
                                    )
                                    .child(div().flex().items_center().gap_6().child(div().w(px(142.)).flex_shrink_0().text_right().text_color(colors.muted).child(field["title"].as_str().unwrap_or_default().to_owned()))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_1()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .px_2()
                                            .py_1()
                                            .when(field["kind"] != "textarea", |control| control.h(px(34.)).py_0())
                                            .rounded(px(6.))
                                            .when(field["kind"] == "date", |control| control.rounded(px(12.)))
                                            .border_1()
                                            .border_color(if index == self.selected { colors.focus } else { colors.border })
                                            .bg(colors.input)
                                            .text_color(colors.text)
                                            .text_sm()
                                            .when_some(selected_icon_path, |row, path| {
                                                row.child(themed_icon(path, colors).size(px(16.)))
                                            })
                                            .when(index == self.selected && host_text_editable_form_row(field), |row| row.child(div().flex_1().min_w_0().child(self.input.clone())))
                                            .when(index != self.selected || !host_text_editable_form_row(field), |row| row.child(div().flex_1().min_w_0().child(value)))
                                            .when(field["kind"] == "date", |row| row.child(
                                                div().id(("form-calendar", index)).relative().child(accessibility::frame(format!("date:{index}"))).px_2().py_1().rounded_md().cursor_pointer()
                                                    .text_size(px(12.)).text_color(colors.muted).hover(|button| button.bg(colors.surface))
                                                    .child(crate::i18n::text("Calendar"))
                                                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                                        this.selected = index;
                                                        this.show_selected_form_field(cx);
                                                        this.open_form_date_picker(cx);
                                                    }))
                                            )),
                                    ))
                                    .when_some(markdown_preview, |row, preview| {
                                        row.children(preview)
                                    })
                                    .when_some(field["info"].as_str(), |row, info| {
                                        row.child(
                                            div()
                                                .pl(px(166.)).pt_1().text_color(colors.muted)
                                                .text_size(px(12.))
                                                .child(info.to_owned()),
                                        )
                                    })
                                    .when_some(self.invalid_date_drafts.get(field["id"].as_str().unwrap_or("")).map(|_| "Enter a valid date within the allowed range").or_else(|| field["error"].as_str()), |row, error| {
                                        row.child(
                                            div()
                                                .pl(px(166.)).pt_1().text_color(colors.danger)
                                                .text_size(px(12.))
                                                .child(error.to_owned()),
                                        )
                                    })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                rows
            }
            Mode::ExtensionView { view, .. } => view["items"]
                .as_array()
                .map(|items| {
                    if items.is_empty() {
                        return vec![div()
                            .relative()
                            .child(accessibility::frame("empty"))
                            .px_4()
                            .py_2()
                            .text_color(colors.muted)
                            .flex().flex_1().min_h(px(220.)).items_center().justify_center().gap_3()
                            .text_size(px(13.)).text_center()
                            .flex_col()
                            .when_some(view["emptyIcon"]["icon_path"].as_str(), |row, path| {
                                row.child(
                                    themed_icon(path, colors)
                                        .size(px(48.))
                                        .when(view["emptyIcon"]["icon_mask"] == "circle", |image| {
                                            image.rounded_full()
                                        })
                                        .when(
                                            view["emptyIcon"]["icon_mask"] == "roundedRectangle",
                                            |image| image.rounded_md(),
                                        ),
                                )
                            })
                            .child(view["empty"].as_str().unwrap_or("No Results").to_owned())
                            .when_some(view["emptyDescription"].as_str(), |row, description| {
                                row.child(description.to_owned())
                            })];
                    }
                    let is_grid = view["kind"] == "grid";
                    let mut rows: Vec<_> = items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| {
                            let columns = grid_item_columns(view, item);
                            let card_width = (726. / columns as f32 - 8.).max(60.);
                            let (content_width, content_height, content_fit) =
                                grid_content_layout(view, item, card_width);
                            let accessory_data = item["accessory_data"]
                                .as_array()
                                .cloned()
                                .unwrap_or_default();
                            let mut accessory_icon =
                                item["accessory_icon_path"].as_str().map(|path| {
                                    themed_icon(path, colors)
                                        .id(("extension-accessory-icon", index))
                                        .size(px(16.))
                                        .when(is_grid, |image| image.flex_shrink_0())
                                        .when_some(
                                            item["accessory_icon_tooltip"].as_str(),
                                            |image, text| {
                                                let text = text.to_owned();
                                                image.tooltip(move |_, cx| {
                                                    cx.new(|_| ExtensionTooltip(text.clone()))
                                                        .into()
                                                })
                                            },
                                        )
                                });
                            div()
                                .relative()
                                .child(accessibility::frame(format!("item:{index}")))
                                .flex()
                                .flex_col()
                                .when(is_grid, |card| {
                                    card.w(px(card_width)).flex_shrink_0().gap_1().mx_1().mb_1()
                                })
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if this.selected != index {
                                            this.selected = index;
                                            this.action_selection = 0;
                                            this.notify_item_selection();
                                        }
                                        cx.notify();
                                    }),
                                )
                                .when(
                                    !is_grid
                                        && item["section"].is_number()
                                        && (index == 0
                                            || items[index - 1]["section"] != item["section"]),
                                    |row| {
                                        row.child(
                                            div()
                                                .flex()
                                                .gap_2()
                                                .px_4()
                                                .pt_2()
                                                .pb_2()
                                                .text_color(colors.muted)
                                                .text_sm()
                                                .child(
                                                    item["sectionTitle"]
                                                        .as_str()
                                                        .unwrap_or_default()
                                                        .to_owned(),
                                                )
                                                .child(
                                                    item["sectionSubtitle"]
                                                        .as_str()
                                                        .unwrap_or_default()
                                                        .to_owned(),
                                                ),
                                        )
                                    },
                                )
                                .child(
                                    div()
                                        .flex()
                                        .when(is_grid, |row| {
                                            row.flex_col()
                                                .gap_1()
                                                .text_size(px(13.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                        })
                                        .when(!is_grid, |row| {
                                            row.items_center()
                                                .gap_2()
                                                .mx_2()
                                                .px_3()
                                                .h(px(38.))
                                                .rounded(px(9.))
                                                .text_size(px(13.))
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .when(index == self.selected, |row| {
                                                    row.bg(colors.surface)
                                                })
                                        })
                                        .when(is_grid, |card| {
                                            card.child(
                                                div()
                                                    .flex()
                                                    .w_full()
                                                    .h(px(
                                                        card_width / grid_aspect_ratio(view, item)
                                                    ))
                                                    .flex_shrink_0()
                                                    .rounded(px(12.))
                                                    .border_2()
                                                    .border_color(if index == self.selected {
                                                        colors.focus
                                                    } else {
                                                        colors.card
                                                    })
                                                    .bg(colors.card)
                                                    .justify_center()
                                                    .items_center()
                                                    .when_some(
                                                        item["content_path"].as_str(),
                                                        |row, path| {
                                                            row.child(
                                                                themed_image(path, colors, content_fit)
                                                                    .id((
                                                                        "extension-content",
                                                                        index,
                                                                    ))
                                                                    .w(px(content_width))
                                                                    .h(px(content_height))
                                                                    .when(
                                                                        item["content_mask"]
                                                                            == "circle",
                                                                        |image| {
                                                                            image.rounded_full()
                                                                        },
                                                                    )
                                                                    .when(
                                                                        item["content_mask"]
                                                                            == "roundedRectangle",
                                                                        |image| image.rounded_md(),
                                                                    )
                                                                    .when_some(
                                                                        item["content_tooltip"]
                                                                            .as_str(),
                                                                        |image, text| {
                                                                            let text =
                                                                                text.to_owned();
                                                                            image.tooltip(
                                                                                move |_, cx| {
                                                                                    cx.new(|_| {
                                                                            ExtensionTooltip(
                                                                                text.clone(),
                                                                            )
                                                                        })
                                                                        .into()
                                                                                },
                                                                            )
                                                                        },
                                                                    ),
                                                            )
                                                        },
                                                    )
                                                    .when_some(
                                                        item["content_color"]
                                                            .as_str()
                                                            .and_then(grid_color_rgba)
                                                            .filter(|_| is_grid),
                                                        |row, color| {
                                                            row.child(
                                                                div()
                                                                    .id((
                                                                        "extension-content-color",
                                                                        index,
                                                                    ))
                                                                    .w(px(content_width))
                                                                    .h(px(content_height))
                                                                    .rounded_md()
                                                                    .bg(extension_rgba(color))
                                                                    .when_some(
                                                                        item["content_tooltip"]
                                                                            .as_str(),
                                                                        |image, text| {
                                                                            let text =
                                                                                text.to_owned();
                                                                            image.tooltip(
                                                                                move |_, cx| {
                                                                                    cx.new(|_| {
                                                                            ExtensionTooltip(
                                                                                text.clone(),
                                                                            )
                                                                        })
                                                                        .into()
                                                                                },
                                                                            )
                                                                        },
                                                                    ),
                                                            )
                                                        },
                                                    ),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .when(is_grid, |row| row.w_full().gap_1())
                                                .when(!is_grid, |row| row.gap_2().min_w_0())
                                                .when(
                                                    !is_grid && view["isShowingDetail"] == true,
                                                    |row| row.flex_1(),
                                                )
                                                .when_some(
                                                    item["icon_path"].as_str(),
                                                    |row, path| {
                                                        row.child(
                                                            themed_icon(path, colors)
                                                                .id(("extension-icon", index))
                                                                .size(px(20.))
                                                                .flex_shrink_0()
                                                                .when(
                                                                    item["icon_mask"] == "circle",
                                                                    |image| image.rounded_full(),
                                                                )
                                                                .when(
                                                                    item["icon_mask"]
                                                                        == "roundedRectangle",
                                                                    |image| image.rounded_md(),
                                                                )
                                                                .when_some(
                                                                    item["icon_tooltip"].as_str(),
                                                                    |image, text| {
                                                                        let text = text.to_owned();
                                                                        image.tooltip(
                                                                            move |_, cx| {
                                                                                cx.new(|_| {
                                                                    ExtensionTooltip(text.clone())
                                                                })
                                                                .into()
                                                                            },
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                    },
                                                )
                                                .child(
                                                    div()
                                                        .id(("extension-title", index))
                                                        .when(
                                                            is_grid
                                                                || view["isShowingDetail"] == true,
                                                            |label| {
                                                                label
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .line_clamp(1)
                                                                    .whitespace_normal()
                                                                    .text_ellipsis()
                                                            },
                                                        )
                                                        .when_some(
                                                            item["titleTooltip"].as_str(),
                                                            |label, text| {
                                                                let text = text.to_owned();
                                                                label.tooltip(move |_, cx| {
                                                                    cx.new(|_| {
                                                                        ExtensionTooltip(
                                                                            text.clone(),
                                                                        )
                                                                    })
                                                                    .into()
                                                                })
                                                            },
                                                        )
                                                        .child(
                                                            item["title"]
                                                                .as_str()
                                                                .unwrap_or_default()
                                                                .to_owned(),
                                                        ),
                                                )
                                                .children(if is_grid {
                                                    accessory_icon.take()
                                                } else {
                                                    None
                                                }),
                                        )
                                        .children(accessory_icon)
                                        .child(
                                            div()
                                                .id(("extension-subtitle", index))
                                                .font_weight(gpui::FontWeight::NORMAL)
                                                .text_color(colors.muted)
                                                .text_size(px(13.))
                                                .when(!is_grid, |label| {
                                                    label
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .text_ellipsis()
                                                })
                                                .when(is_grid, |label| {
                                                    label
                                                        .w_full()
                                                        .line_clamp(1)
                                                        .whitespace_normal()
                                                        .text_ellipsis()
                                                })
                                                .when_some(
                                                    item["subtitleTooltip"].as_str(),
                                                    |label, text| {
                                                        let text = text.to_owned();
                                                        label.tooltip(move |_, cx| {
                                                            cx.new(|_| {
                                                                ExtensionTooltip(text.clone())
                                                            })
                                                            .into()
                                                        })
                                                    },
                                                )
                                                .child(
                                                    item["subtitle"]
                                                        .as_str()
                                                        .unwrap_or_default()
                                                        .to_owned(),
                                                ),
                                        )
                                        .when_some(
                                            item["accessories"]
                                                .as_array()
                                                .filter(|_| accessory_data.is_empty()),
                                            |row, accessories| {
                                                row.child(
                                                    div()
                                                        .text_color(colors.muted)
                                                        .text_sm()
                                                        .child(
                                                            accessories
                                                                .iter()
                                                                .filter_map(|accessory| {
                                                                    accessory.as_str()
                                                                })
                                                                .collect::<Vec<_>>()
                                                                .join(" · "),
                                                        ),
                                                )
                                            },
                                        )
                                        .when(!is_grid && !accessory_data.is_empty(), |row| {
                                            row.child(
                                                div()
                                                    .flex()
                                                    .flex_shrink_0()
                                                    .when(
                                                        view["isShowingDetail"] == true,
                                                        |group| {
                                                            group
                                                                .max_w(gpui::relative(0.3))
                                                                .overflow_hidden()
                                                        },
                                                    )
                                                    .items_center()
                                                    .gap_2()
                                                    .children(
                                                        accessory_data.iter().enumerate().map(
                                                            |(accessory_index, accessory)| {
                                                                let tooltip = accessory["tooltip"]
                                                                    .as_str()
                                                                    .map(str::to_owned);
                                                                let tag =
                                                                    accessory["tag"].as_object();
                                                                let text = accessory["text"]
                                                                    .as_str()
                                                                    .or_else(|| {
                                                                        accessory["date"].as_str()
                                                                    });
                                                                let color = accessory["color"]
                                                                    .as_str()
                                                                    .and_then(grid_color_rgba)
                                                                    .or_else(|| {
                                                                        tag.and_then(|tag| {
                                                                            tag["color"].as_str()
                                                                        })
                                                                        .and_then(grid_color_rgba)
                                                                    });
                                                                let text_color = color.map(extension_rgba).unwrap_or(colors.muted);
                                                                let tag_color = color.map(extension_rgba).unwrap_or(colors.surface);
                                                                div()
                                                                    // GPUI supports nested ElementId pairs, but not a
                                                                    // three-item tuple. Keep the row and accessory indices
                                                                    // distinct without relying on a lossy string id.
                                                                    .id((
                                                                        "extension-accessory",
                                                                        (index as u64) * 1_000_000
                                                                            + accessory_index
                                                                                as u64,
                                                                    ))
                                                                    .flex()
                                                                    .flex_shrink_0()
                                                                    .items_center()
                                                                    .gap_1()
                                                                    .when_some(
                                                                        tooltip,
                                                                        |label, text| {
                                                                            let text = text.clone();
                                                                            label.tooltip(
                                                                                move |_, cx| {
                                                                                    cx.new(|_| {
                                                                        ExtensionTooltip(
                                                                            text.clone(),
                                                                        )
                                                                    })
                                                                    .into()
                                                                                },
                                                                            )
                                                                        },
                                                                    )
                                                                    .when_some(
                                                                        accessory["icon_path"]
                                                                            .as_str(),
                                                                        |label, path| {
                                                                            label.child(
                                                                themed_icon(path, colors)
                                                                    .size(px(14.)),
                                                            )
                                                                        },
                                                                    )
                                                                    .when_some(
                                                                        text,
                                                                        |label, text| {
                                                                            label
                                                                                .text_color(
                                                                                    text_color,
                                                                                )
                                                                                .child(
                                                                                    text.to_owned(),
                                                                                )
                                                                        },
                                                                    )
                                                                    .when_some(
                                                                        tag.and_then(|tag| {
                                                                            tag["value"].as_str()
                                                                        }),
                                                                        |label, value| {
                                                                            label
                                                                                .px_1()
                                                                                .rounded_sm()
                                                                                .bg(tag_color)
                                                                                .child(
                                                                                    value
                                                                                        .to_owned(),
                                                                                )
                                                                        },
                                                                    )
                                                            },
                                                        ),
                                                    ),
                                            )
                                        }),
                                )
                        })
                        .collect();
                    if is_grid {
                        let mut groups = Vec::new();
                        let mut offset = 0;
                        while offset < items.len() {
                            let section = &items[offset]["section"];
                            let end = (offset + 1..items.len())
                                .find(|&index| items[index]["section"] != *section)
                                .unwrap_or(items.len());
                            if section.is_number() {
                                groups.push(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .px_4()
                                        .pt_2()
                                        .text_color(colors.muted)
                                        .text_sm()
                                        .child(
                                            items[offset]["sectionTitle"]
                                                .as_str()
                                                .unwrap_or_default()
                                                .to_owned(),
                                        )
                                        .child(
                                            items[offset]["sectionSubtitle"]
                                                .as_str()
                                                .unwrap_or_default()
                                                .to_owned(),
                                        ),
                                );
                            }
                            let columns = grid_item_columns(view, &items[offset]);
                            let mut remaining = end - offset;
                            while remaining > 0 {
                                let count = remaining.min(columns);
                                groups.push(div().flex().px_3().children(rows.drain(..count)));
                                remaining -= count;
                            }
                            offset = end;
                        }
                        if view["pagination"]["hasMore"] == true {
                            groups.push(
                                div()
                                    .relative()
                                    .child(accessibility::frame("load-more"))
                                    .px_4()
                                    .py_2()
                                    .text_color(colors.muted)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, _| this.request_load_more()),
                                    )
                                    .child(crate::i18n::text("Load more")),
                            );
                        }
                        return groups;
                    }
                    if view["pagination"]["hasMore"] == true {
                        rows.push(
                            div()
                                .relative()
                                .child(accessibility::frame("load-more"))
                                .px_4()
                                .py_2()
                                .text_color(colors.muted)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, _| this.request_load_more()),
                                )
                                .child(crate::i18n::text("Load more")),
                        );
                    }
                    rows
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if matches!(&self.mode, Mode::ExtensionView { view, .. } if view["isLoading"] == true) {
            extension_rows.insert(
                0,
                div()
                    .relative()
                    .child(accessibility::frame("loading"))
                    .px_4()
                    .py_2()
                    .text_color(colors.muted)
                    .child(crate::i18n::text("Loading…")),
            );
        }
        let action_search_empty = self.action_panel_open
            && matches!(&self.mode, Mode::ExtensionView { view, .. }
                if filtered_action_indices(&extension_actions(view, self.selected), &self.action_query).is_empty());
        let action_hint = if action_search_empty {
            "No matching actions · Esc: close actions".to_owned()
        } else if let Mode::ExtensionView { view, .. } = &self.mode {
            let actions = extension_actions(view, self.selected);
            let action = actions
                .as_array()
                .and_then(|items| items.get(self.action_selection));
            let title = action
                .and_then(|item| item["title"].as_str())
                .unwrap_or("No action");
            if view["kind"] == "form" && !self.action_panel_open {
                format!("{title} · ⌘↵")
            } else {
                format!("{title} · ↵")
            }
        } else if matches!(self.mode, Mode::Arguments { .. }) {
            "Tab / Shift Tab switch · Return next/run · ⌘ Return run · Esc cancel".to_owned()
        } else if matches!(self.mode, Mode::ClipboardHistory) {
            "Return paste · ⌘ Return copy · ⌘P pin · ⌘D delete · Esc back".to_owned()
        } else if matches!(self.mode, Mode::TextExpansion) {
            "Return save exclusions · ⌘E enable/retry · ⌘P pause · Esc back".to_owned()
        } else if matches!(self.mode, Mode::SnippetKeyword { .. }) {
            "Return save keyword · empty removes keyword · Esc cancel".to_owned()
        } else if matches!(self.mode, Mode::EmojiSearch) {
            "↑ / ↓ select · Return copy · ⌘ Return paste · Esc back".to_owned()
        } else if matches!(self.mode, Mode::FileSearch) {
            "↑ / ↓ select · Return open · ⌘ Return reveal · Esc back".to_owned()
        } else {
            if matches!(self.mode, Mode::Note { .. }) {
                "Tab switch field · Return next/new line · ⌘ Return save · Esc back".to_owned()
            } else {
                "⌥ Space show · ⌘L link · ⌘S snippet · ⌘N note · ⌘⇧K keyword · ⌘E edit · ⌘D delete · Esc back"
                    .to_owned()
            }
        };
        let action_hint = i18n::text(&action_hint);
        let action_icon = if action_search_empty {
            None
        } else if let Mode::ExtensionView { view, .. } = &self.mode {
            extension_actions(view, self.selected)
                .as_array()
                .and_then(|actions| actions.get(self.action_selection))
                .and_then(|action| {
                    action["icon_path"].as_str().map(|path| {
                        (
                            std::path::PathBuf::from(path),
                            action["icon_mask"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                })
        } else {
            None
        };
        let action_is_destructive = if action_search_empty {
            false
        } else if let Mode::ExtensionView { view, .. } = &self.mode {
            extension_actions(view, self.selected)
                .as_array()
                .and_then(|actions| actions.get(self.action_selection))
                .is_some_and(|action| action["style"] == "destructive")
        } else {
            false
        };
        let dropdown_row = if let Mode::ExtensionView { view, .. } = &self.mode {
            let dropdown = &view["searchBarAccessory"];
            dropdown["options"].as_array().and_then(|options| {
                let current = dropdown["value"].as_str().unwrap_or_default();
                let position = options.iter().position(|option| option["value"] == current);
                let selected = options.get(position.unwrap_or(0))?;
                let initial_selected = position.unwrap_or(0);
                let title = selected["title"].as_str().unwrap_or_default().to_owned();
                Some(
                    div()
                        .relative()
                        .child(accessibility::frame("search-options"))
                        .px_4()
                        .py_2()
                        .text_color(colors.muted)
                        .text_sm()
                        .child(crate::i18n::text(&format!("Filter: {title}  ▾")))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.open_dropdown_popup(
                                    DropdownPopup::Search {
                                        selected: initial_selected,
                                    },
                                    cx,
                                );
                                cx.notify();
                            }),
                        ),
                )
            })
        } else {
            None
        };
        let link_row = if let Mode::ExtensionView { view, .. } = &self.mode {
            if view["kind"] == "form" {
                view["searchBarAccessory"]["text"].as_str().map(|label| {
                    div()
                        .relative()
                        .child(accessibility::frame("form-link"))
                        .px_4()
                        .py_2()
                        .text_color(colors.link)
                        .child(label.to_owned())
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Some(control) = this.extension_control.as_ref() {
                                    let _ = control.send(serde_json::json!({"type":"link"}));
                                }
                                cx.notify();
                            }),
                        )
                })
            } else {
                None
            }
        } else {
            None
        };
        let dropdown_popup_rows = if let Some(popup) = self.dropdown_popup {
            let indices = self.filtered_dropdown_indices(popup, cx);
            let selected = match popup {
                DropdownPopup::Form { selected, .. }
                | DropdownPopup::Tag { selected, .. }
                | DropdownPopup::Search { selected } => {
                    selected.min(indices.len().saturating_sub(1))
                }
            };
            self.dropdown_options(popup)
                .map(|options| {
                    indices
                        .into_iter()
                        .enumerate()
                        .filter_map(|(visible, index)| {
                            let option = options.get(index)?;
                            let title = option["title"].as_str().unwrap_or_default().to_owned();
                            let subtitle = option["keywords"]
                                .as_array()
                                .map(|keywords| {
                                    keywords
                                        .iter()
                                        .filter_map(|value| value.as_str())
                                        .collect::<Vec<_>>()
                                        .join(" · ")
                                })
                                .unwrap_or_default();
                            let icon_path = option["icon_path"].as_str().map(str::to_owned);
                            let target = match popup {
                                DropdownPopup::Form { field, .. } => DropdownPopup::Form {
                                    field,
                                    selected: visible,
                                },
                                DropdownPopup::Tag { field, .. } => DropdownPopup::Tag {
                                    field,
                                    selected: visible,
                                },
                                DropdownPopup::Search { .. } => {
                                    DropdownPopup::Search { selected: visible }
                                }
                            };
                            Some(
                                div()
                                    .relative()
                                    .child(accessibility::frame(format!("option:{visible}")))
                                    .px_4()
                                    .py_2()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .bg(if visible == selected {
                                        colors.surface
                                    } else {
                                        colors.background
                                    })
                                    .when_some(icon_path, |row, path| {
                                        row.child(themed_icon(path, colors).size(px(16.)))
                                    })
                                    .child(div().flex().flex_col().child(title).when(
                                        !subtitle.is_empty(),
                                        |row| {
                                            row.child(
                                                div()
                                                    .text_sm()
                                                    .text_color(colors.muted)
                                                    .child(subtitle),
                                            )
                                        },
                                    ))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.dropdown_popup = Some(target);
                                            this.choose_dropdown_popup(cx);
                                            cx.notify();
                                        }),
                                    ),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let panel_view = match &self.mode {
            Mode::ExtensionView { view, .. } => Some(view.clone()),
            Mode::Search | Mode::FileSearch | Mode::EmojiSearch => Some(serde_json::json!({"kind":"launcher", "actionPanelTitle":match self.emoji_menu { Some(EmojiMenu::CopyTone) => i18n::text("Copy with Skin Tone"), Some(EmojiMenu::PasteTone) => i18n::text("Paste with Skin Tone"), _ => self.entries.get(self.selected).map(|entry| entry.title.clone()).unwrap_or_else(|| "Actions".into()) }})),
            _ => None,
        };
        let action_panel = if self.action_panel_open {
            if let Some(view) = panel_view.as_ref() {
                let actions = self.current_actions();
                let title = view["submenuPath"]
                    .as_array()
                    .and_then(|path| path.last())
                    .and_then(|title| title.as_str())
                    .or_else(|| {
                        view["items"]
                            .as_array()
                            .and_then(|items| items.get(self.selected))
                            .and_then(|item| item["actionPanelTitle"].as_str())
                    })
                    .or_else(|| view["actionPanelTitle"].as_str())
                    .unwrap_or("Actions")
                    .to_owned();
                let indices = filtered_action_indices(&actions, &self.action_query);
                let empty = indices.is_empty();
                let (rows, _) = indices
                    .into_iter()
                    .map(|index| (index, actions[index].clone()))
                    .fold(
                        (Vec::new(), None::<String>),
                        |(mut rows, previous_section), (index, action)| {
                            let section = action["section_title"].as_str().unwrap_or_default();
                            let section_changed =
                                !section.is_empty() && previous_section.as_deref() != Some(section);
                            if section_changed {
                                rows.push(
                                    div()
                                        .pt_2()
                                        .pb_1()
                                        .text_sm()
                                        .text_color(colors.muted)
                                        .child(section.to_owned()),
                                );
                            }
                            let selected = index == self.action_selection;
                            let mut item_title =
                                action["title"].as_str().unwrap_or("Action").to_owned();
                            let destructive = action["style"] == "destructive";
                            let shortcut = (view["kind"] != "launcher").then(|| extension_default_action_modifiers(view, index)).flatten()
                                .map(|modifiers| match (modifiers.platform, modifiers.shift) {
                                    (true, true) => "⌘⇧↵".to_owned(),
                                    (true, false) => "⌘↵".to_owned(),
                                    _ => "↵".to_owned(),
                                })
                                .or_else(|| action_shortcut_label(&action["shortcut"]));
                            let submenu = action["submenu"] == true;
                            if submenu && !item_title.ends_with("...") && !item_title.ends_with('…')
                            {
                                item_title.push_str("...");
                            }
                            let icon = action["icon_path"].as_str().map(PathBuf::from);
                            rows.push(
                                div()
                                    .relative()
                                    .child(accessibility::frame(format!("action:{index}")))
                                    .px_2()
                                    .h(px(36.))
                                    .rounded(px(7.))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .bg(if selected { colors.selected } else { colors.surface })
                                    .hover(|row| row.bg(colors.selected))
                                    .text_color(if destructive { colors.danger } else { colors.text })
                                    .when_some(icon, |row, path| row.child(themed_icon(path, colors).size(px(16.))))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(item_title),
                                    )
                                    .when_some(shortcut, |row, shortcut| {
                                        row.child(shortcut_badges(&shortcut, colors).flex_shrink_0())
                                    })
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.action_selection = index;
                                            this.status = None;
                                            if let Err(error) = this.submit(cx) {
                                                this.status =
                                                    Some(crate::i18n::text(&format!("Action failed: {error}")));
                                            }
                                            cx.notify();
                                        }),
                                    ),
                            );
                            (
                                rows,
                                if section.is_empty() {
                                    previous_section
                                } else {
                                    Some(section.to_owned())
                                },
                            )
                        },
                    );
                Some(
                    div()
                        .id("action-panel")
                        .absolute()
                        .right_2()
                        .bottom(px(52.))
                        .w(px(320.))
                        .max_w_full()
                        .max_h(px(320.))
                        .text_size(px(13.))
                        .px_2()
                        .pb_2()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(colors.border)
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .occlude()
                        .on_mouse_down_out(cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                            if event.position.y >= window.viewport_size().height - px(44.) {
                                return;
                            }
                            this.action_panel_open = false;
                            cx.notify();
                        }))
                        .bg(colors.surface)
                        .child(
                            div()
                                .id("action-panel-scroll")
                                .min_h_0()
                                .pt_2()
                                // Keyboard scrolling aligns to viewport bounds, including padding.
                                .mb_1()
                                .overflow_y_scroll()
                                .track_scroll(&self.action_panel_scroll)
                                .child(
                                    div()
                                        .px_2()
                                        .pb_1()
                                        .text_size(px(12.))
                                        .text_color(colors.muted)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(
                                            if view["submenuOpen"] == true
                                                && !title.ends_with("...")
                                                && !title.ends_with('…')
                                            {
                                                format!("{title}...")
                                            } else {
                                                title
                                            },
                                        ),
                                )
                                .children(rows)
                                .when(empty, |panel| {
                                    panel.child(
                                        div()
                                            .p_3()
                                            .text_color(colors.muted)
                                            .child(crate::i18n::text("No matching actions")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .mt_1()
                                .border_t_1()
                                .border_color(colors.border)
                                .relative()
                                .child(accessibility::frame("input"))
                                .child(self.action_input.clone()),
                        ),
                )
            } else {
                None
            }
        } else {
            None
        };
        let action_panel = action_panel.map(|panel| {
            if theme::reduce_motion() {
                panel.into_any_element()
            } else {
                use gpui::AnimationExt;
                panel.with_animation("action-panel-appear", gpui::Animation::new(Duration::from_millis(120)),
                    |panel, delta| panel.opacity(0.65 + 0.35 * delta)).into_any_element()
            }
        });
        let toast_buttons = self.toast.as_ref().and_then(|toast| {
            let id = toast["id"].as_str()?.to_owned();
            let mut buttons = Vec::new();
            for slot in ["primary", "secondary"] {
                if let Some(title) = toast[format!("{slot}Action")]["title"].as_str() {
                    let toast_id = id.clone();
                    let label = title.to_owned();
                    buttons.push(
                        div().relative().child(accessibility::frame(format!("toast:{slot}"))).px_2().py_1().bg(colors.surface).rounded_md()
                            .child(label)
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                if this.toast.as_ref().is_some_and(|toast| toast["id"] == toast_id) {
                                    if let Some(control) = this.extension_control.as_ref() {
                                        let _ = control.send(serde_json::json!({"type":"toast_action", "toast_id":toast_id, "slot":slot}));
                                    }
                                }
                                cx.notify();
                            })),
                    );
                }
            }
            Some(buttons)
        });
        div()
            .id("launcher")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.handle_key(event, cx)))
            .flex()
            .flex_col()
            .relative()
            .size_full()
            .bg(colors.window)
            .border_1().border_color(colors.divider).rounded(px(14.)).overflow_hidden()
            .text_color(colors.text)
            .when(list_detail.is_some(), |root| root.child(
                div().absolute().left(gpui::relative(0.38)).top(px(64.)).bottom(px(45.))
                    .w(px(1.)).bg(colors.divider)
            ))
            // Views without a visible input still need a focus target for action shortcuts.
            .when(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "detail"
                || (view["kind"] == "form" && !host_text_editable_form_row(&view["fields"][self.selected]))), |root| root.child(
                    div().absolute().size(px(0.)).overflow_hidden().child(self.input.clone())
            ))
            .when(!matches!(&self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch | Mode::ExtensionView { .. }), |root| root.child(
                div()
                    .px_4()
                    .pt_3()
                    .text_color(if action_is_destructive { colors.danger } else { colors.muted })
                    .text_sm()
                    .relative().child(accessibility::frame("heading")).child(mode_label.clone()),
            ))
            .child(div().relative().flex_shrink_0().flex().items_center().px_4()
                .border_b_1().border_color(colors.subtle_divider)
                .when(matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch), |header| header.child(accessibility::frame("heading")))
                .when(!matches!(&self.mode, Mode::Search), |header| header.child(
                    div().id("launcher-back").relative().child(accessibility::frame("back")).w(px(30.)).h(px(30.)).flex().items_center().rounded_md().cursor_pointer()
                        .hover(|button| button.bg(colors.surface))
                        .tooltip(|_, cx| cx.new(|_| ExtensionTooltip(i18n::text("Back · Esc"))).into())
                        .child(themed_icon(extension::bridge_root().join("icons/chevron-left-16.svg"), colors)
                            .size(px(18.)).ml(px(-2.)).opacity(0.75))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            this.navigate_back(cx);
                        }))
                ))
                .when(!matches!(&self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch | Mode::ExtensionView { .. }), |header| header.py_2())
                .when(matches!(&self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch) || matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "list" || view["kind"] == "grid"), |header| header.h(px(64.)))
                .when(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form" || view["kind"] == "detail"), |header| header.h(px(45.)).py_0())
                .when(!matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form" || view["kind"] == "detail"), |header| header.child(div().relative().child(accessibility::frame("input")).flex_1().child(self.input.clone())))
                .when(self.remote_permission.is_some(), |header| header.child(
                    div().relative().child(accessibility::frame("end-extension")).px_2().text_sm().cursor_pointer().child(crate::i18n::text("End Extension"))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.end_remote_extension(cx)))
                )))
            .when_some(self.remote_permission.clone(), |view, state| view.child(
                div().px_4().pb_2().text_sm().text_color(colors.muted).child(state)
            ))
            .when_some(emoji_toolbar, |view, row| view.child(row))
            .when_some(clipboard_toolbar, |view, row| view.child(row))
            .when_some(snippet_expansion_panel, |view, row| view.child(row))
            .when_some(expansion_panel, |view, panel| view.child(panel))
            .when_some(dropdown_row, |view, row| view.child(row))
            .children(dropdown_popup_rows)
            .when_some(link_row, |view, row| view.child(row))
            .when(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true), |view| view.child(
                div().px_4().pb_2().text_sm().text_color(colors.muted)
                    .child(crate::i18n::text("Signed catalog · Review trust before installing · No account needed"))
            ))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("launcher-results-scroll")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(list_detail.is_some(), |list| list.overflow_x_hidden())
                            .track_scroll(&self.results_scroll)
                            .flex()
                            .flex_col()
                            .children(rows)
                            .children(emoji_rows)
                            .when(self.entries.is_empty() && matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch) && !(matches!(self.mode, Mode::EmojiSearch) && self.emoji_ai.loading()), |list| list.child(
                                div().flex().flex_1().flex_col().items_center().justify_center().gap_2().text_size(px(13.))
                                    .child(div().font_weight(gpui::FontWeight::MEDIUM).child(crate::i18n::text(if matches!(self.mode, Mode::EmojiSearch) && self.emoji_ai.loading() { "Loading AI suggestions…" } else { "No results" })))
                                    .when(!matches!(self.mode, Mode::EmojiSearch) || !self.emoji_ai.loading(), |empty| empty.child(div().text_color(colors.muted).child(crate::i18n::text("Try a different name or keyword."))))))
                            .children(clipboard_rows)
                            .children(note_rows)
                            .children(argument_rows)
                            .children(argument_choices)
                            .children(extension_rows),
                    )
                    .children(list_detail),
            )
            .child(
                div()
                    .px_4()
                    .text_color(if self.toast.as_ref().is_some_and(|toast| toast["style"] == "FAILURE" || toast["style"] == "failure") { colors.danger } else { colors.muted })
                    .text_sm()
                    .relative().child(accessibility::frame("status"))
                    .when_some(self.status.clone().filter(|status| !status.is_empty()), |row, status| row.py_1().child(i18n::text(&status))),
            )
            .when_some(toast_buttons, |view, buttons| {
                view.child(div().flex().gap_2().px_4().children(buttons))
            })
            .child(
                div()
                    .mt_auto().flex_shrink_0().h(px(44.))
                    .border_t_1().border_color(colors.subtle_divider)
                    .bg(colors.wash)
                    .px_3()
                    .text_color(colors.muted)
                    .text_sm()
                    .when(matches!(&self.mode, Mode::ExtensionView { .. }), |row| row.px_2().text_size(px(12.)).font_weight(gpui::FontWeight::MEDIUM))
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(matches!(&self.mode, Mode::ExtensionView { .. }), |row| row.child(
                        div().flex_1().min_w_0().flex().child(
                            div().max_w(px(300.)).h(px(28.)).flex().items_center().gap_2().px_2().rounded(px(6.))
                                .bg(colors.badge).text_color(colors.secondary)
                                .when_some(self.extension_icon.clone(), |pill, path| pill.child(themed_icon(path, colors).size(px(18.)).flex_shrink_0()))
                                .child(div().min_w_0().overflow_hidden().text_ellipsis().child(match &self.mode {
                                    Mode::ExtensionView { title, .. } => title.clone(),
                                    _ => mode_label.clone(),
                                }))
                        )
                    ))
                    .when(!matches!(&self.mode, Mode::ExtensionView { .. }), |row| row
                        .child(div().id("launcher-shortcuts").flex_1().min_w_0().text_size(px(12.))
                            .tooltip({let hint = action_hint.clone(); move |_, cx| cx.new(|_| ExtensionTooltip(hint.clone())).into()})
                            .when(matches!(self.mode, Mode::Search), |label| label.child(
                                div().id("settings-button").relative().child(accessibility::frame("settings"))
                                    .flex().items_center().gap_2().h(px(28.)).px_2().rounded_md().cursor_pointer()
                                    .hover(|button| button.bg(colors.surface))
                                    .when_some(resolve_quicklink_icon(Some("cog-16")), |button, path| button.child(themed_icon(path, colors).size(px(14.))))
                                    .child("XCast")
                                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.open_settings(cx)))
                            ))
                            .when(!matches!(self.mode, Mode::Search), |label| label.child(mode_label.clone())))
                        .when((!matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch) || !self.entries.is_empty()) && !(matches!(self.mode, Mode::EmojiSearch) && self.emoji_loading_selected()), |row| row.child(div().id("launcher-submit").relative().child(accessibility::frame("submit"))
                            .flex().items_center().gap_2().h(px(30.)).px_2().rounded_md().cursor_pointer()
                            .hover(|button| button.bg(colors.surface))
                            .text_size(px(12.)).text_color(colors.text)
                            .child(i18n::text(match &self.mode {
                                Mode::Search => match self.entries.get(self.selected).map(|entry| entry.kind) {
                                    Some(EntryKind::Calculator) => "Copy Result",
                                    Some(EntryKind::Snippet) => "Copy Snippet",
                                    Some(EntryKind::Note) => "Edit Note",
                                    Some(EntryKind::Command | EntryKind::ScriptCommand) => "Run Command",
                                    _ => "Open",
                                },
                                Mode::FileSearch => "Open File",
                                Mode::EmojiSearch => if self.emoji_preferences.primary_action == xcast_core::emoji_symbols::EmojiPrimaryAction::Copy { "Copy to Clipboard" } else { "Paste into Previous Application" },
                                Mode::ClipboardHistory => "Paste",
                                Mode::Note { .. } => "Save Note",
                                Mode::ConfirmDelete { .. } => "Delete",
                                Mode::Arguments { .. } => "Continue",
                                _ => "Save",
                            }))
                            .child(shortcut_badges(if matches!(self.mode, Mode::Note { .. }) { "⌘↵" } else { "↵" }, colors))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                let result = if matches!(this.mode, Mode::Note { .. }) { this.save_note(cx) } else { this.submit(cx) };
                                if let Err(error) = result { this.status = Some(crate::i18n::text(&format!("Action failed: {error}"))); }
                                cx.notify();
                            })))))
                    .when(matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch) && !self.entries.is_empty(), |row| row.child(
                        div().id("launcher-actions").relative().child(accessibility::frame("actions"))
                            .border_l_1().border_color(colors.divider).pl_3().flex().items_center().gap_2()
                            .h(px(28.)).cursor_pointer().text_size(px(12.)).child(crate::i18n::text("Actions")).child(shortcut_badges("⌘K", colors))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.toggle_action_panel(cx)))
                    ))
                    .when(matches!(&self.mode, Mode::ExtensionView { .. }), |row| row.child(
                        div().flex().items_center().gap(px(6.)).h(px(28.)).px_2().rounded(px(6.))
                        .bg(colors.badge)
                        .when(!action_search_empty && matches!(&self.mode, Mode::ExtensionView { view, .. }
                            if extension_actions(view, self.selected).as_array().is_some_and(|actions| !actions.is_empty())), |row| row.child(
                        div().id("extension-submit").relative().child(accessibility::frame("submit"))
                        .flex().items_center().gap(px(6.)).h(px(28.)).px_2().rounded_md().cursor_pointer()
                        .hover(|button| button.bg(colors.surface))
                        .when_some(action_icon, |row, (path, mask)| {
                            row.child(themed_icon(path, colors).size(px(16.))
                                .when(mask == "circle", |image| image.rounded_full())
                                .when(mask == "roundedRectangle", |image| image.rounded_md()))
                        })
                        .child(div().min_w_0().max_w(px(240.)).overflow_hidden().text_ellipsis().font_weight(gpui::FontWeight::SEMIBOLD).text_color(colors.text).child(action_hint.rsplit_once(" · ").map(|(title, _)| title).unwrap_or(&action_hint).to_owned()))
                        .child(shortcut_badges(action_hint.rsplit_once(" · ").map(|(_, keys)| keys).unwrap_or(""), colors))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            this.status = None;
                            if let Err(error) = this.submit(cx) {
                                this.status = Some(i18n::text(&format!("Action failed: {error}")));
                            }
                            cx.notify();
                        }))
                        ).child(div().w(px(1.)).h(px(20.)).bg(colors.border)))
                        .when(matches!(&self.mode, Mode::ExtensionView { view, .. }
                            if extension_actions(view, self.selected).as_array().is_some_and(|actions| !actions.is_empty())), |row| row.child(div().id("footer-actions").relative().child(accessibility::frame("actions")).flex().items_center().gap_2().py_1().rounded_md().cursor_pointer().text_color(colors.muted)
                            .hover(|button| button.bg(colors.surface)).child(crate::i18n::text("Actions")).child(shortcut_badges("⌘K", colors))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                this.toggle_action_panel(cx);
                            })))))),
            )
            .when_some(action_panel, |view, panel| view.child(panel))
    }
}

fn schedule_interval(value: &serde_json::Value) -> Option<u64> {
    let text = value.as_str()?.trim().to_ascii_lowercase();
    let (number, multiplier) = text.split_at(text.len().checked_sub(1)?);
    let number = number.parse::<u64>().ok()?;
    let multiplier = match multiplier {
        "s" => 1,
        "m" => 60,
        "h" => 60 * 60,
        "d" => 24 * 60 * 60,
        _ => return None,
    };
    let seconds = number.checked_mul(multiplier)?;
    (seconds >= 60).then_some(seconds)
}

fn scheduled_extension_targets(
    store: &Store,
) -> Result<Vec<(extension_schedule::CommandSpec, PathBuf)>> {
    let mut targets = HashMap::<String, (extension_schedule::CommandSpec, PathBuf)>::new();
    for entry in store.list()? {
        if entry.kind != EntryKind::Extension {
            continue;
        }
        let target: extension::ExtensionTarget = match serde_json::from_str(&entry.target) {
            Ok(target) => target,
            Err(_) => continue,
        };
        let directory = match target.directory.canonicalize() {
            Ok(directory) => directory,
            Err(_) => continue,
        };
        let manifest_bytes = match std::fs::read(directory.join("package.json")) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        let manifest: serde_json::Value = match serde_json::from_slice(&manifest_bytes) {
            Ok(manifest) => manifest,
            Err(_) => continue,
        };
        if manifest["platforms"].as_array().is_some_and(|platforms| {
            !platforms
                .iter()
                .any(|platform| platform.as_str() == Some("macOS"))
        }) {
            continue;
        }
        let Some(command) = manifest["commands"].as_array().and_then(|commands| {
            commands
                .iter()
                .find(|command| command["name"] == target.command)
        }) else {
            continue;
        };
        let Some(interval_seconds) = schedule_interval(&command["interval"]) else {
            continue;
        };
        if command["mode"] == "view" {
            continue;
        }
        let extension_id = directory.to_string_lossy().into_owned();
        let spec = extension_schedule::CommandSpec {
            extension: extension_id.clone(),
            command: target.command.clone(),
            interval_seconds,
            enabled: true,
            disabled_by_default: command["disabledByDefault"].as_bool().unwrap_or(false),
        };
        targets.insert(
            format!("{extension_id}\0{}", target.command),
            (spec, directory),
        );
    }
    Ok(targets.into_values().collect())
}

fn start_extension_scheduler(data_directory: &Path) -> Result<Arc<AtomicBool>> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let path = data_directory.join("extension-schedules.json");
    let catalog = Arc::new(Mutex::new(extension_schedule::ScheduleCatalog::load(path)?));
    let catalog_thread = Arc::clone(&catalog);
    std::thread::Builder::new()
        .name("xcast-extension-scheduler".into())
        .spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                let targets = match Store::open(&default_db_path())
                    .and_then(|store| scheduled_extension_targets(&store))
                {
                    Ok(targets) => targets,
                    Err(error) => {
                        eprintln!("extension scheduler discovery failed: {error}");
                        Vec::new()
                    }
                };
                let specs: Vec<_> = targets.iter().map(|(spec, _)| spec.clone()).collect();
                if let Ok(mut catalog) = catalog_thread.lock() {
                    match catalog.sync_and_claim(&specs, std::time::SystemTime::now()) {
                        Ok(due) => {
                            for command in due {
                                let Some((_, directory)) = targets.iter().find(|(spec, _)| {
                                    spec.extension == command.extension
                                        && spec.command == command.command
                                }) else {
                                    continue;
                                };
                                let directory = directory.clone();
                                let catalog = Arc::clone(&catalog_thread);
                                std::thread::spawn(move || {
                                    let launch = serde_json::json!({
                                        "type": "background",
                                        "arguments": {},
                                        "context": {},
                                    });
                                    let result = extension::run_with_launch(
                                        &directory,
                                        &command.command,
                                        launch,
                                    );
                                    if let Err(error) = result {
                                        eprintln!(
                                            "background extension {} failed: {error}",
                                            command.command
                                        );
                                    }
                                    if let Ok(mut catalog) = catalog.lock() {
                                        let _ = catalog.finish(
                                            &command.extension,
                                            &command.command,
                                            std::time::SystemTime::now(),
                                        );
                                    }
                                });
                            }
                        }
                        Err(error) => eprintln!("extension scheduler sync failed: {error}"),
                    }
                }
                for _ in 0..15 {
                    if stop_thread.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        })?;
    Ok(stop)
}

fn main() -> Result<()> {
    i18n::initialize();
    let mut os_args = std::env::args_os().skip(1);
    if os_args.next().as_deref() == Some(std::ffi::OsStr::new("__quick-look-monitor")) {
        let path = os_args.next().context("Quick Look path required")?;
        if os_args.next().is_some() {
            bail!("invalid Quick Look monitor arguments");
        }
        return extension::quick_look_monitor(&path);
    }
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|arg| arg == "oauth-callback") {
        if args.len() != 2 {
            bail!("usage: oauth-callback CALLBACK_URL");
        }
        oauth::forward(
            default_db_path().parent().context("XCast data directory")?,
            &args[1],
        )?;
        println!("OAuth callback delivered.");
        return Ok(());
    }
    let store = Store::open(&default_db_path())?;
    extension_store::recover(&store)?;
    {
        use std::os::unix::fs::PermissionsExt;
        let data = default_db_path()
            .parent()
            .context("XCast data directory")?
            .to_owned();
        std::fs::set_permissions(data, std::fs::Permissions::from_mode(0o700))?;
    }
    if args.first().is_some_and(|arg| arg == "mcp-servers") {
        let db_path = default_db_path();
        let data = db_path.parent().context("XCast data directory")?;
        return mcp_command(data, &args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "browser-install") {
        browser_bridge::install_chrome_host()?;
        println!(
            "Chrome native messaging host installed. Load browser/chrome as an unpacked Chrome extension."
        );
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "extension-store") {
        match args.get(1).map(String::as_str) {
            Some("catalog" | "search") if args.len() == 2 || (args[1] == "search" && args.len() == 3) => {
                let mut index = extension_store::catalog()?;
                if let Some(query) = args.get(2) {
                    let query = query.to_lowercase();
                    index.packages.retain(|package| package.name.to_lowercase().contains(&query));
                    index.containers.retain(|package| package.name.to_lowercase().contains(&query));
                }
                println!("{}", serde_json::to_string_pretty(&index)?);
            }
            Some("installed") if args.len() == 2 => {
                let installed = extension_store::installed()?.into_iter().map(|p| serde_json::json!({"manifest":p.manifest,"directory":p.directory})).collect::<Vec<_>>();
                println!("{}", serde_json::to_string_pretty(&installed)?);
            }
            Some("install" | "update") if args.len() == 3 => {
                let package = extension_store::catalog()?.packages.into_iter().find(|package| package.name == args[2]).context("extension not found in signed catalog")?;
                let count = extension_store::install(&store, &package)?;
                println!("Installed {} {} · Commands: {count}", package.name, package.version);
            }
            Some("remove") if args.len() == 3 => {
                let package = extension_store::installed()?.into_iter().find(|package| package.manifest.name == args[2]).context("installed Store extension not found")?;
                extension_store::remove(&store, &package.directory)?;
                println!("Removed extension; saved data preserved.");
            }
            Some("unregister") if args.len() == 3 => {
                extension_store::remove(&store, Path::new(&args[2]))?;
                println!("Unregistered extension; local source and saved data preserved.");
            }
            _ => bail!("usage: extension-store catalog|search [QUERY]|installed|install NAME|update NAME|remove NAME|unregister DIRECTORY"),
        }
        return Ok(());
    }
    browser_bridge::start(default_db_path().parent().context("XCast data directory")?)?;
    if let Some(command) = args.first().map(String::as_str) {
        match command {
            "docker-extensions" => {
                match args.get(1).map(String::as_str) {
                    Some("configure") if args.len() == 3 => {
                        use std::io::Read;
                        let mut token = String::new();
                        std::io::stdin().take(4097).read_to_string(&mut token)?;
                        remote_extensions::save_config(&args[2], token.trim_end_matches(['\r', '\n']))?;
                        println!("Extension runtime configured locally.");
                    }
                    Some("refresh") if args.len() == 2 => {
                        let runtimes = remote_extensions::runtimes()?;
                        if runtimes.is_empty() { bail!("extension runtime is not configured"); }
                        let mut count = 0;
                        let mut failures = Vec::new();
                        for runtime in runtimes {
                            match register_remote_extensions(&store, &runtime) {
                                Ok(found) => count += found,
                                Err(error) => failures.push(format!("{}: {error}", runtime.name)),
                            }
                        }
                        println!("Discovered {count} Docker extension commands.");
                        if !failures.is_empty() { bail!("{}", failures.join("; ")); }
                    }
                    Some("list") if args.len() == 2 => {
                        let mut entries = Vec::new();
                        for runtime in remote_extensions::runtimes()? {
                            entries.extend(remote_extension_entries(&runtime, &remote_extensions::client_for(&runtime.id)?)?);
                        }
                        println!("{}", serde_json::to_string_pretty(&entries)?);
                    }
                    Some("connections") if args.len() == 2 => {
                        let entries: Vec<_> = remote_extensions::runtimes()?.into_iter()
                            .map(|runtime| serde_json::json!({"id":runtime.id,"name":runtime.name,"url":runtime.url})).collect();
                        println!("{}", serde_json::to_string_pretty(&entries)?);
                    }
                    Some("add") if args.len() == 4 => {
                        use std::io::Read;
                        let mut token = String::new();
                        std::io::stdin().take(4097).read_to_string(&mut token)?;
                        let id = uuid::Uuid::new_v4().to_string();
                        remote_extensions::save_runtime(&id, &args[2], &args[3], token.trim_end_matches(['\r', '\n']))?;
                        println!("{id}");
                    }
                    Some("edit") if args.len() == 5 => {
                        use std::io::Read;
                        let mut token = String::new();
                        std::io::stdin().take(4097).read_to_string(&mut token)?;
                        remote_extensions::save_runtime(&args[2], &args[3], &args[4], token.trim_end_matches(['\r', '\n']))?;
                        println!("Extension runtime updated.");
                    }
                    Some("remove") if args.len() == 3 => {
                        remote_extensions::remove_runtime(&args[2], || remove_remote_extension_entries(&store, &args[2]))?;
                        println!("Extension runtime removed.");
                    }
                    _ => bail!("usage: docker-extensions configure URL < TOKEN | add NAME URL < TOKEN | edit ID NAME URL < TOKEN | remove ID | connections | refresh | list"),
                }
                return Ok(());
            }
            "applications-refresh" if args.len() == 1 => {
                println!("Indexed {} applications", app_catalog::refresh(&store)?);
                return Ok(());
            }
            "launcher-shortcut" if args.len() == 2 => {
                launcher_hotkey::save_hotkey(&args[1])?;
                println!("Launcher shortcut saved. Restart XCast to apply it.");
                return Ok(());
            }
            "snippet-expansion" if args.len() == 3 => {
                let enabled = match args[2].as_str() { "enable" => true, "disable" => false, _ => bail!("expected enable or disable") };
                store.set_snippet_expansion_enabled(&args[1], enabled)?;
                println!("Snippet expansion {}", if enabled { "enabled" } else { "disabled" });
                return Ok(());
            }
            "add-link" if args.len() == 3 => {
                let target = &args[2];
                if !(target.starts_with("https://") || target.starts_with("http://")) {
                    bail!("quicklink must start with https:// or http://");
                }
                xcast_core::parse_quicklink_arguments(target)?;
                store.upsert(&Entry {
                    id: format!("link:{}", args[1]),
                    kind: EntryKind::Quicklink,
                    title: args[1].clone(),
                    subtitle: target.clone(),
                    target: target.clone(),
                })?;
                return Ok(());
            }
            "add-snippet" if args.len() == 3 => {
                store.upsert(&Entry {
                    id: format!("snippet:{}", args[1]),
                    kind: EntryKind::Snippet,
                    title: args[1].clone(),
                    subtitle: "Copy snippet".into(),
                    target: args[2].clone(),
                })?;
                return Ok(());
            }
            "snippet-keyword" if args.len() == 3 => {
                store.set_snippet_keyword(&args[1], &args[2])?;
                return Ok(());
            }
            "text-expansion" if args.len() >= 2 => {
                let mut settings = store.text_expansion_settings()?;
                match args[1].as_str() {
                    "status" if args.len() == 2 => {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "settings": settings, "keywordCount": store.snippet_expansions()?.len(),
                                "permissions": text_expansion::permissions(&Launcher::expansion_data())?,
                            }))?
                        );
                        return Ok(());
                    }
                    "enable" if args.len() == 2 => {
                        if store.snippet_expansions()?.is_empty() {
                            bail!("assign a snippet keyword first");
                        }
                        settings.enabled = true;
                    }
                    "disable" if args.len() == 2 => settings.enabled = false,
                    "exclude" => settings.excluded_apps = args[2..].to_vec(),
                    _ => {
                        bail!("usage: text-expansion status|enable|disable|exclude [BUNDLE_ID ...]")
                    }
                }
                store.set_text_expansion_settings(&settings)?;
                println!(
                    "Saved local Text Expansion settings; a running launcher reloads them automatically."
                );
                return Ok(());
            }
            "add-note" if args.len() == 3 => {
                let title = args[1].trim();
                if title.is_empty() {
                    bail!("note title is required");
                }
                store.upsert(&Entry {
                    id: format!("note:{}", uuid::Uuid::new_v4()),
                    kind: EntryKind::Note,
                    title: title.into(),
                    subtitle: note_preview(&args[2]),
                    target: args[2].clone(),
                })?;
                return Ok(());
            }
            "search" if args.len() == 2 => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&store.search(&args[1], 20)?)?
                );
                return Ok(());
            }
            "list" if args.len() == 1 => {
                println!("{}", serde_json::to_string_pretty(&store.list()?)?);
                return Ok(());
            }
            "delete" if args.len() == 2 => {
                let id = &args[1];
                if !id.starts_with("link:")
                    && !id.starts_with("snippet:")
                    && !id.starts_with("note:")
                    && !id.starts_with("extension:")
                {
                    bail!(
                        "only Quicklinks, Snippets, Notes and Extensions can be deleted manually"
                    );
                }
                store.delete(id)?;
                return Ok(());
            }
            "sync" if args.len() == 1 => {
                return sync::run(&store, &default_db_path());
            }
            "sync" if args.len() == 2 => {
                match args[1].as_str() {
                    "enable" => store.set_sync_enabled(true)?,
                    "disable" => store.set_sync_enabled(false)?,
                    "status" => {},
                    _ => bail!("usage: xcast-desktop sync [enable|disable|status]"),
                }
                println!("Background private sync: {} (runs while XCast is open)", if store.sync_enabled()? { "enabled" } else { "disabled" });
                return Ok(());
            }
            "encryption" if args.len() == 2 => {
                let mut recovery=String::new();
                if args[1] == "import" { std::io::Read::read_to_string(&mut std::io::stdin(), &mut recovery)?; }
                return sync::encryption(&store,&default_db_path(),&args[1],Some(&recovery));
            }
            "sessions" => return saas::sessions(&args[1..]),
            "sharing" => return sharing::run(&store, &args[1..]),
            "snippets" => return snippet_json::run(&store, &args[1..]),
            "quicklinks" => return quicklink_json::run(&store, &args[1..]),
            "login" if args.len() == 2 => return saas::login(&args[1]),
            "register" if args.len() == 2 => return saas::register(&args[1]),
            "verify-email" if args.len() == 1 => return saas::verify_email_stdin(),
            "forgot-password" if args.len() == 2 => return saas::forgot_password(&args[1]),
            "reset-password" if args.len() == 1 => return saas::reset_password_stdin(),
            "logout" if args.len() == 1 => return saas::logout(&store),
            "account" if args.len() == 1 => return saas::get(&["v1", "account"]),
            "teams" if args.len() == 1 => return saas::get(&["v1", "teams"]),
            "billing" if args.len() == 2 => {
                return saas::get(&["v1", "teams", &args[1], "billing"]);
            }
            "entitlements" if args.len() == 2 => return saas::entitlements(&args[1]),
            "ai-provider" => return ai_views::cli(&args[1..]),
            "ai" if args.len() == 2 => return saas::chat(&args[1]),
            "diagnostics" if args.len() == 1 => {
                let path = default_db_path().with_file_name("diagnostics.jsonl");
                match std::fs::read_to_string(&path) {
                    Ok(records) => print!("{records}"),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
                return Ok(());
            }
            "extension-run" if args.len() == 3 => {
                return extension::run(Path::new(&args[1]), &args[2]);
            }
            "extension-tool" if args.len() == 4 => {
                let input: serde_json::Value =
                    serde_json::from_str(&args[3]).context("tool input must be valid JSON")?;
                if !input.is_object() {
                    bail!("tool input must be a JSON object");
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&extension::run_tool_value(
                        Path::new(&args[1]),
                        &args[2],
                        input
                    )?)?
                );
                return Ok(());
            }
            "extension-resource" if args.len() == 3 => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&extension::run_resource_value(
                        Path::new(&args[1]),
                        &args[2]
                    )?)?
                );
                return Ok(());
            }
            "extension-schedule"
                if args.len() == 4 && matches!(args[1].as_str(), "enable" | "disable") =>
            {
                let directory = Path::new(&args[2]).canonicalize()?;
                let extension_id = directory.to_string_lossy().into_owned();
                let schedule_path = default_db_path()
                    .parent()
                    .context("XCast data directory")?
                    .join("extension-schedules.json");
                let mut catalog = extension_schedule::ScheduleCatalog::load(schedule_path)?;
                catalog.set_enabled(&extension_id, &args[3], args[1].as_str() == "enable")?;
                println!(
                    "Saved local schedule state for {} {}",
                    extension_id, args[3]
                );
                return Ok(());
            }
            "script-commands-add" if args.len() == 2 => {
                println!(
                    "Registered {} scripts",
                    script_commands::register(&store, Path::new(&args[1]))?
                );
                return Ok(());
            }
            "extension-add" if args.len() == 2 => {
                println!(
                    "Registered {} commands",
                    extension::register(&store, Path::new(&args[1]))?
                );
                return Ok(());
            }
            _ => bail!(
                "usage: xcast-desktop [applications-refresh | docker-extensions configure URL < TOKEN | docker-extensions refresh|list | launcher-shortcut COMBINATION | snippet-expansion ID enable|disable | add-link NAME URL | add-snippet NAME TEXT | snippet-keyword ID KEYWORD | text-expansion status|enable|disable|exclude [BUNDLE_ID ...] | add-note TITLE BODY | search QUERY | list | delete ID | sync [enable|disable|status] | sharing publish TEAM_ID LOCAL_ID | sharing list TEAM_ID | sharing import TEAM_ID SHARE_ID | sharing remove TEAM_ID SHARE_ID | sharing sync | login EMAIL < PASSWORD | logout | account | teams | billing TEAM_ID | entitlements TEAM_ID | ai TEAM_ID < PROMPT | diagnostics | script-commands-add FOLDER | extension-add DIRECTORY | extension-run DIRECTORY COMMAND | extension-tool DIRECTORY TOOL JSON | extension-schedule enable|disable DIRECTORY COMMAND]"
            ),
        }
    }
    for folder in store.script_folders()? {
        if let Err(error) = script_commands::register(&store, Path::new(&folder)) {
            eprintln!("Script folder {}: {error}", folder);
        }
    }
    let scheduler_stop =
        start_extension_scheduler(default_db_path().parent().context("XCast data directory")?)?;
    let startup_menu_targets: Vec<_> = store
        .list()?
        .into_iter()
        .filter_map(|entry| {
            if entry.kind != EntryKind::Extension {
                return None;
            }
            let target: extension::ExtensionTarget = serde_json::from_str(&entry.target).ok()?;
            let manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(target.directory.join("package.json")).ok()?)
                    .ok()?;
            manifest["commands"]
                .as_array()?
                .iter()
                .any(|command| command["name"] == target.command && command["mode"] == "menu-bar")
                .then_some(target)
        })
        .collect();
    let (app_scan_tx, app_scan_rx) = std::sync::mpsc::channel();
    let app_scan_stop = scheduler_stop.clone();
    std::thread::spawn(move || {
        while !app_scan_stop.load(Ordering::Relaxed) {
            let result = Store::open(&default_db_path())
                .and_then(|store| app_catalog::refresh(&store))
                .map_err(|error| error.to_string());
            if app_scan_tx.send(result).is_err() {
                break;
            }
            for _ in 0..600 {
                if app_scan_stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
    let initial_target_pid = extension::capture_frontmost_pid();
    clipboard::set_paste_target_pid(initial_target_pid);
    let initial_selected_text = extension::capture_selected_text();
    oauth::start(default_db_path().parent().context("XCast data directory")?)?;
    extension_safety::start_monitor();
    let application = Application::new().with_assets(theme::BuiltinIcons(extension::bridge_root().join("icons")));
    let reopen_view = std::rc::Rc::new(std::cell::Cell::new(None));
    let reopen_handle = reopen_view.clone();
    application.on_reopen(move |cx| {
        if let Some(view) = reopen_handle.get() { window_lifecycle::show(view, cx); }
    });
    let (oauth_wake_tx, oauth_wake_rx) = std::sync::mpsc::channel();
    application.on_open_urls(move |urls| {
        for url in urls {
            if deeplink::is_command_url(&url) {
                match deeplink::parse(&url) {
                    Ok(request) => {
                        let _ = oauth_wake_tx.send(Some(request));
                    }
                    Err(_) => eprintln!("Command deeplink rejected: invalid request"),
                }
            } else if oauth::deliver(&url).is_ok() {
                let _ = oauth_wake_tx.send(None);
            } else {
                // Callback URLs may contain codes. Never log their contents.
                eprintln!("OAuth callback rejected: no matching request or invalid callback");
            }
        }
    });
    application.run(move |cx: &mut App| {
        input::bind_keys(cx);
        cx.set_global(theme::Theme { appearance: theme::Appearance::load(&appearance_settings_path()), system: gpui::WindowAppearance::Dark });
        if let Err(error) = updater::start() {
            eprintln!("Automatic updates unavailable: {error}");
        }
        let default_hotkey = HotKey::new(Some(Modifiers::ALT), Code::Space);
        let mut hotkey_warning = None;
        let mut hotkey = launcher_hotkey::load_hotkey().unwrap_or_else(|error| {
            hotkey_warning = Some(format!("Invalid launcher shortcut; using Alt+Space: {error}"));
            default_hotkey
        });
        let hotkey_manager = GlobalHotKeyManager::new().and_then(|manager| {
            if let Err(error) = manager.register(hotkey) {
                if hotkey == default_hotkey { return Err(error); }
                hotkey_warning = Some("Configured shortcut could not be registered; using Alt+Space".into());
                manager.register(default_hotkey)?;
                hotkey = default_hotkey;
            }
            Ok(manager)
        });
        let view = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        { let (width,height) = theme::Layout::load().dimensions(); size(px(width), px(height)) },
                        cx,
                    ))),
                    window_min_size: Some(size(px(640.), px(400.))),
                    titlebar: None,
                    window_background: WindowBackgroundAppearance::Blurred,
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("XCast");
                    let input = cx.new(|cx| {
                        let mut input = TextInput::new(cx);
                        input.set_inline_emoji_frame(|id| accessibility::frame(id).into_any_element());
                        input
                    });
                    let action_input = cx.new(|cx| {
                        let mut input = TextInput::new(cx);
                        input.set_compact(true);
                        input.set_placeholder(&crate::i18n::text("Search for actions..."), cx);
                        input
                    });
                    cx.global_mut::<theme::Theme>().system = window.appearance();
                    cx.new(|cx| {
                        cx.observe_window_appearance(window, |_, window, cx| {
                            cx.global_mut::<theme::Theme>().system = window.appearance();
                            cx.refresh_windows();
                        }).detach();
                        let mut launcher = Launcher {
                            ai_command_draft: None,
                            host_form: None,
                            query: String::new(),
                            selected: 0,
                            entries: Vec::new(),
                            status: hotkey_warning,
                            ax_focus: None,
                            toast: None,
                            notification_window: None,
                            notification_generation: 0,
                            launcher_usage: store.launcher_usage().unwrap_or_default(),
                            launcher_preferences: store.launcher_preferences().unwrap_or_default(),
                            search_index: Default::default(),
                            hotkeys: hotkey_manager.ok().map(|manager| launcher_hotkey::Registry::from_registered(manager, hotkey)),
                            settings_parent: None,
                            command_settings_parent: None,
                            search_parent: None,
                            emoji_preferences_error: store.emoji_preferences().err().map(|error| error.to_string()),
                            emoji_preferences: store.emoji_preferences().unwrap_or_default(),
                            store,
                            input,
                            action_input,
                            action_query: String::new(),
                            action_panel_was_open: false,
                            results_scroll: ScrollHandle::new(),
                            detail_scroll: ScrollHandle::new(),
                            action_panel_scroll: ScrollHandle::new(),
                            mode: Mode::Search,
                            extension_control: None,
                            remote_permission: None,
                            extension_root: None,
                            extension_icon: None,
                            extension_generation: 0,
                            store_registration_pending: false,
                            sharing_pending: false,
                            sync_pending: false,
                            sync_message: "No sync attempted in this session.".into(),
                            sync_next: None,
                            extension_depth: 0,
                            extension_query: String::new(),
                            invalid_date_drafts: HashMap::new(),
                            extension_search_revision: 0,
                            extension_selection_revision: 0,
                            action_selection: 0,
                            action_panel_open: false,
                            app_action_pending: false,
                            emoji_menu: None,
                            emoji_category: None,
                            emoji_action_pending: false,
                            emoji_generation: 0,
                            emoji_watch_epoch: 0,
                            emoji_ai: Default::default(),
                            emoji_ai_mode: false,
                            emoji_ai_displayed: false,
                            emoji_local_count: 0,
                            emoji_snippet_return: None,
                            tag_option_selection: 0,
                            dropdown_popup: None,
                            selected_text: initial_selected_text,
                            menu_sessions: HashMap::new(),
                            menu_controls: Arc::new(Mutex::new(HashMap::new())),
                            next_menu_id: 0,
                            entry_icons: HashMap::new(),
                            entry_icon_pending: HashSet::new(),
                            image_paths: HashMap::new(),
                            image_pending: HashSet::new(),
                            image_cache_dir: std::env::temp_dir().join(format!(
                                "xcast-images-{}",
                                uuid::Uuid::new_v4()
                            )),
                            currency: currency::Currency::new(default_db_path().with_file_name("currency-rates.json")),
                            pending_layout: None,
                        ai_history: ai_views::load_history_preserving_errors(&ai_history::path()),
                            ai_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                            file_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                            file_preview: file_actions::Preview::new(),
                            script_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                            container_operation: false,
                            clipboard_watcher: None,
                            clipboard_items: Vec::new(),
                            clipboard_settings: xcast_core::ClipboardSettings::default(),
                            clipboard_confirm_clear: false,
                            clipboard_query: String::new(),
                            text_expander: text_expansion::Expander::default(),
                            expansion_request: None,
                            expansion_result: None,
                            pop_to_root_suspended: load_pop_to_root_suspended(
                                &pop_to_root_settings_path(),
                            ),
                        };
                        if let Err(error) = launcher.start_clipboard() { launcher.status = Some(error.to_string()); }
                        if let Err(error) = launcher.text_expander.sync(&launcher.store, &Launcher::expansion_data()) { launcher.status = Some(error.to_string()); }
                        cx.subscribe(&launcher.input, |launcher: &mut Launcher, _, event: &input::InlineEmojiAccepted, cx| {
                            launcher.record_emoji_use(&event.0);
                            launcher.configure_inline_emoji(cx);
                        }).detach();
                        launcher.configure_inline_emoji(cx);
                        if let Some(hotkeys) = launcher.hotkeys.as_mut() {
                            let errors = hotkeys.restore_commands(&launcher.store);
                            if !errors.is_empty() { launcher.status = Some(crate::i18n::text(&format!("Some command shortcuts could not be registered: {}", errors.join("; ")))); }
                        }
                        launcher.refresh();
                        launcher
                    })
                },
            )
            .expect("open launcher window");
        reopen_view.set(Some(view));
        window_lifecycle::install(view, cx);
        let input_entity = view.read(cx).expect("read launcher").input.clone();
        let observer_view = view.clone();
        let shortcut_view = view.entity(cx).expect("read launcher entity");
        let shortcut_window = view;
        let shortcut_input = input_entity.clone();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != shortcut_window.into() || !window.is_window_active() {
                return;
            }
            if window_lifecycle::reserved(&event.keystroke) { return; }
            let composing = shortcut_input.read(cx).is_composing();
            let handled = shortcut_view
                .update(cx, |launcher, cx| {
                    if composing || (launcher.action_panel_open && launcher.action_input.read(cx).is_composing()) {
                        return false;
                    }
                    if !launcher.action_panel_open && launcher.dropdown_popup.is_none()
                        && launcher.input.read(cx).focus_handle(cx).is_focused(window)
                        && !event.keystroke.modifiers.platform && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.control && !event.keystroke.modifiers.shift
                    {
                        let handled = launcher.input.update(cx, |input, cx|
                            input.inline_emoji_key(&event.keystroke.key, window, cx).is_some());
                        if handled { return true; }
                    }
                    if event.keystroke.modifiers.platform && !event.keystroke.modifiers.shift
                        && !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control
                        && event.keystroke.key == ","
                    {
                        launcher.open_settings(cx);
                        return true;
                    }
                    if matches!(launcher.mode, Mode::EmojiSearch) && !launcher.action_panel_open
                        && launcher.input.read(cx).focus_handle(cx).is_focused(window)
                        && emoji_enter_shortcut(&event.keystroke, launcher.emoji_preferences.primary_action).is_some()
                    {
                        let action = emoji_enter_shortcut(&event.keystroke, launcher.emoji_preferences.primary_action).unwrap();
                        if let Err(error) = launcher.emoji_action(action, None, cx) { launcher.status = Some(format!("Action failed: {error}")); }
                        cx.notify(); return true;
                    }
                    if matches!(launcher.mode, Mode::EmojiSearch) && !launcher.action_panel_open
                        && launcher.input.read(cx).focus_handle(cx).is_focused(window)
                        && event.keystroke.modifiers.platform && !event.keystroke.modifiers.shift
                        && !event.keystroke.modifiers.alt && event.keystroke.modifiers.control
                        && event.keystroke.key == "c"
                    {
                        if let Err(error) = launcher.copy_emoji_section(cx) { launcher.status = Some(format!("Action failed: {error}")); }
                        cx.notify(); return true;
                    }
                    if matches!(launcher.mode, Mode::EmojiSearch) && !launcher.action_panel_open
                        && launcher.input.read(cx).focus_handle(cx).is_focused(window)
                        && event.keystroke.modifiers.platform && !event.keystroke.modifiers.shift
                        && !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control
                        && event.keystroke.key == "s"
                    {
                        if let Err(error) = launcher.begin_emoji_snippet(cx) { launcher.status = Some(format!("Action failed: {error}")); }
                        cx.notify(); return true;
                    }
                    if matches!(launcher.mode, Mode::EmojiSearch) && !launcher.action_panel_open
                        && launcher.emoji_preferences.ai_results && !launcher.query.trim().is_empty()
                        && launcher.input.read(cx).focus_handle(cx).is_focused(window)
                        && !launcher.input.read(cx).is_composing()
                        && !event.keystroke.modifiers.platform && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.control && !event.keystroke.modifiers.shift
                        && event.keystroke.key == "tab"
                    {
                        if launcher.emoji_ai_mode { launcher.emoji_ai.clear(); }
                        launcher.emoji_ai_mode = true;
                        let query = launcher.query.clone();
                        launcher.refresh_emoji(&query, cx);
                        cx.notify(); return true;
                    }
                    if matches!(launcher.mode, Mode::EmojiSearch) && !launcher.action_panel_open
                        && launcher.input.read(cx).focus_handle(cx).is_focused(window)
                        && !event.keystroke.modifiers.platform && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.control && !event.keystroke.modifiers.shift
                        && matches!(event.keystroke.key.as_str(), "left" | "right" | "up" | "down")
                    {
                        launcher.emoji_move_selection(&event.keystroke.key);
                        cx.notify(); return true;
                    }
                    if matches!(launcher.mode, Mode::EmojiSearch) && !launcher.action_panel_open && !launcher.entries.is_empty()
                        && event.keystroke.modifiers.platform && !event.keystroke.modifiers.shift
                        && !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control && event.keystroke.key == "e"
                    {
                        if let Err(error) = launcher.open_emoji_keywords(cx) { launcher.status = Some(format!("Emoji preferences could not be loaded: {error}")); }
                        cx.notify(); return true;
                    }
                    // macOS can interpret Command-period as cancel before the input's
                    // bubbling key handler sees it. Handle the picker shortcut here.
                    if matches!(launcher.mode, Mode::EmojiSearch) && !launcher.action_panel_open && is_emoji_pin_shortcut(&event.keystroke) {
                        if let Err(error) = launcher.emoji_toggle_pin(cx) {
                            launcher.status = Some(format!("Emoji preferences could not be saved: {error}"));
                        }
                        cx.notify();
                        return true;
                    }
                    if matches!(launcher.mode, Mode::EmojiSearch) && !launcher.action_panel_open && event.keystroke.modifiers.platform && !event.keystroke.modifiers.alt && !event.keystroke.modifiers.control {
                        let columns = match event.keystroke.key.as_str() {
                            "-" if !event.keystroke.modifiers.shift => Some(launcher.emoji_preferences.grid_columns.saturating_sub(1)),
                            "+" => Some(launcher.emoji_preferences.grid_columns.saturating_add(1)),
                            "=" if event.keystroke.modifiers.shift => Some(launcher.emoji_preferences.grid_columns.saturating_add(1)),
                            "0" if !event.keystroke.modifiers.shift => Some(8),
                            _ => None,
                        };
                        if let Some(columns) = columns {
                            if let Err(error) = launcher.emoji_set_columns(columns, cx) { launcher.status = Some(format!("Emoji preferences could not be saved: {error}")); }
                            cx.notify(); return true;
                        }
                    }
                    let Mode::ExtensionView { view, .. } = &launcher.mode else {
                        return false;
                    };
                    let Some(id) = extension_shortcut_action(view, launcher.selected, &event.keystroke, launcher.action_panel_open)
                    else {
                        return false;
                    };
                    let id = id.to_owned();
                    if let Err(error) = launcher.submit_extension_shortcut(&id, cx) {
                        launcher.status = Some(crate::i18n::text(&format!("Action failed: {error}")));
                    }
                    cx.notify();
                    true
                });
            if handled {
                cx.stop_propagation();
            }
        }).detach();
        let action_input_entity = view.read(cx).expect("read launcher").action_input.clone();
        let action_observer_view = view;
        cx.observe(&action_input_entity, move |input, cx| {
            let query = input.read(cx).text().to_owned();
            let _ = action_observer_view.update(cx, |launcher, _, cx| {
                if launcher.action_query == query { return; }
                launcher.action_query = query;
                {
                    let actions = launcher.current_actions();
                    launcher.action_selection = filtered_action_indices(&actions, &launcher.action_query).first().copied().unwrap_or(0);
                    launcher.action_panel_scroll.scroll_to_item(action_panel_scroll_index(
                        &actions, launcher.action_selection, &launcher.action_query));
                }
                cx.notify();
            });
        }).detach();
        cx.observe(&input_entity, move |input, cx| {
            let query = input.read(cx).text().to_owned();
            let user_edited = input.read(cx).user_edited();
            let composing = input.read(cx).is_composing();
            let _ = observer_view.update(cx, |launcher, _, cx| {
                if matches!(launcher.mode, Mode::Search) {
                    if currency::is_query(&launcher.query) { launcher.status = None; }
                    if launcher.query != query {
                        launcher.selected = 0;
                        launcher.results_scroll.scroll_to_item(0);
                    }
                    launcher.query = query;
                    launcher.refresh();
                    launcher.request_currency(cx);
                } else if matches!(launcher.mode, Mode::ClipboardHistory) {
                    if let Err(error) = launcher.refresh_clipboard(&query) { launcher.status = Some(error.to_string()); }
                } else if matches!(launcher.mode, Mode::FileSearch) {
                    launcher.request_files(query, cx);
                } else if matches!(launcher.mode, Mode::EmojiSearch) {
                    launcher.refresh_emoji(&query, cx);
                    cx.notify();
                } else if matches!(launcher.mode, Mode::ExtensionView { .. }) {
                    if launcher.dropdown_popup.is_some() && !query.trim().is_empty() {
                        launcher.dropdown_popup = launcher.dropdown_popup.map(|popup| match popup {
                            DropdownPopup::Form { field, .. } => DropdownPopup::Form { field, selected: 0 },
                            DropdownPopup::Tag { field, .. } => DropdownPopup::Tag { field, selected: 0 },
                            DropdownPopup::Search { .. } => DropdownPopup::Search { selected: 0 },
                        });
                        return;
                    }
                    if let Mode::ExtensionView { view, .. } = &mut launcher.mode {
                        if view["xcastStore"] == true {
                            if composing { return; }
                            extension_store_ui::filter(view, &query);
                            launcher.selected = 0;
                            launcher.action_selection = 0;
                            launcher.results_scroll.scroll_to_item(0);
                        } else if (view["xcastSaas"].is_string() || view["xcastDockerVolumes"] == true || view["xcastSettings"] == true || view["xcastCommandSettings"] == true) && view["kind"] == "list" {
                            if composing { return; }
                            crate::saas_ui::filter(view, &query);
                            launcher.selected = if user_edited { 0 } else {
                                launcher.selected.min(view["items"].as_array().map_or(0, |items| items.len().saturating_sub(1)))
                            };
                            launcher.action_selection = 0;
                            launcher.results_scroll.scroll_to_item(launcher.selected);
                        } else if view["kind"] == "form" {
                            let field = &view["fields"][launcher.selected];
                            if !host_text_editable_form_row(field) { return; }
                            if field["kind"] == "date" {
                                if composing || !user_edited { return; }
                                if let Some(id) = field["id"].as_str() {
                                    if !date_text_edit_ready(field, &query, user_edited) {
                                        launcher.invalid_date_drafts.insert(id.to_owned(), query);
                                        cx.notify();
                                        return;
                                    }
                                    launcher.invalid_date_drafts.remove(id);
                                }
                            }
                            if let Some(id) = field["id"].as_str() {
                                if field["value"].as_str() != Some(query.as_str()) {
                                    if let Some(control) = launcher.extension_control.as_ref() {
                                        let _ = control.send(serde_json::json!({"type":"field", "field_id":id, "value":query}));
                                    } else {
                                        update_host_form_field(view, launcher.selected, serde_json::Value::String(query));
                                    }
                                }
                            }
                        } else if launcher.extension_query != query {
                            launcher.extension_query = query.clone();
                            if let Some(control) = launcher.extension_control.as_ref() {
                                launcher.extension_search_revision = launcher.extension_search_revision.saturating_add(1);
                                let revision = launcher.extension_search_revision;
                                let _ = control.send(serde_json::json!({"type":"search", "text":query, "search_revision":revision}));
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        let clipboard_view = view;
        cx.spawn(async move |cx| {
          let mut last_sync_check = std::time::Instant::now() - Duration::from_secs(1);
          let mut last_prune = std::time::Instant::now();
          let mut last_expansion_sync = std::time::Instant::now();
          loop {
            Timer::after(Duration::from_millis(150)).await;
            if clipboard_view.update(cx, |launcher, window, cx| {
                while let Ok(result) = app_scan_rx.try_recv() {
                    if result.is_ok() {
                        launcher.entry_icons.retain(|source, icon| icon.as_ref()
                            .is_some_and(|icon| file_icon::is_current(source, icon)));
                    }
                    match result {
                        Ok(_) if matches!(launcher.mode, Mode::Search) => launcher.refresh_search_catalog(),
                        Ok(_) => {},
                        Err(error) => launcher.status = Some(crate::i18n::text(&format!("Application index refresh failed: {error}"))),
                    }
                    cx.notify();
                }
                launcher.accessibility_events(window, cx);
                let mut changed = false;
                let mut message = None;
                if last_sync_check.elapsed() >= Duration::from_secs(1) {
                    if launcher.store.sync_enabled().unwrap_or(false)
                        && launcher.sync_next.is_none_or(|next| std::time::Instant::now() >= next) {
                        launcher.request_private_sync(cx);
                    }
                    launcher.refresh_private_sync(cx);
                    last_sync_check = std::time::Instant::now();
                }
                if last_expansion_sync.elapsed() >= Duration::from_millis(500) {
                    let result = launcher.text_expander.sync(&launcher.store, &Launcher::expansion_data());
                    if matches!(launcher.mode, Mode::TextExpansion) {
                        match result {
                            Ok(true) => { launcher.status = Some(crate::i18n::text(&launcher.text_expander.status)); cx.notify(); }
                            Err(error) => { launcher.status = Some(error.to_string()); cx.notify(); }
                            _ => {},
                        }
                    }
                    last_expansion_sync = std::time::Instant::now();
                }
                launcher.expansion_events(window, cx);
                if last_prune.elapsed() >= Duration::from_secs(60) {
                    if let Err(error) = launcher.store.prune_clipboard(
                        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64
                    ) { message = Some(error.to_string()); }
                    changed = true;
                    last_prune = std::time::Instant::now();
                }
                if let Some(watcher) = &launcher.clipboard_watcher {
                    while let Ok(event) = watcher.events.try_recv() {
                        match event {
                            clipboard::WatchEvent::Changed => changed = true,
                            clipboard::WatchEvent::Status(value) => message = Some(value),
                        }
                    }
                }
                if matches!(launcher.mode, Mode::ClipboardHistory) && (changed || message.is_some()) {
                    let query = launcher.input.read(cx).text().to_owned();
                    if let Err(error) = launcher.refresh_clipboard(&query) { message = Some(error.to_string()); }
                    if let Some(message) = message { launcher.status = Some(message); }
                    cx.notify();
                }
                // Publish after input observers synchronize filtering and form values.
                cx.defer_in(window, |launcher, _, cx| {
                    launcher.update_accessibility(&launcher.mode_label(), false, cx);
                });
            }).is_err() { break; }
          }
        }).detach();
        view.update(cx, |launcher, window, cx| {
            #[cfg(debug_assertions)]
            if let Ok(command) = std::env::var("XCAST_DEV_LAUNCH") {
                debug_dev_launch(format!("startup hook command={command} mode={} entries={}", mode_name(&launcher.mode), launcher.entries.len()));
                launcher.query = command.clone();
                launcher.refresh();
                debug_dev_launch(format!("startup refresh entries={} selected={}", launcher.entries.len(), launcher.selected));
                if let Some(index) = launcher
                    .entries
                    .iter()
                    .position(|entry| entry.kind == EntryKind::Extension && entry.title == command)
                {
                    launcher.selected = index;
                    debug_dev_launch(format!("startup launching index={index} title={command}"));
                    if let Err(error) = launcher.launch_with_props(None, cx) {
                        launcher.status = Some(crate::i18n::text(&format!("Launch failed: {error}")));
                        debug_dev_launch(format!("startup launch failed: {error}"));
                    }
                }
            }
            for target in startup_menu_targets {
                if let Err(error) = launcher.start_menu_session(target, None, cx) {
                    launcher.status = Some(crate::i18n::text(&format!("Menu bar failed: {error}")));
                }
            }
            let menu_controls = launcher.menu_controls.clone();
            window.spawn(cx, async move |cx| loop {
                while let Ok(request) = oauth_wake_rx.try_recv() {
                    if let Some(request) = &request {
                        let confirmation = cx.update(|window, cx| {
                            let view = window.root::<Launcher>().flatten()?;
                            let entry = match deeplink::resolve(&view.read(cx).store, request) {
                                Ok(entry) => entry,
                                Err(error) => {
                                    view.update(cx, |launcher, cx| {
                                        launcher.status = Some(crate::i18n::text(&format!("Deeplink failed: {error}")));
                                        cx.notify();
                                    });
                                    cx.activate(true);
                                    window.activate_window();
                                    return None;
                                }
                            };
                            cx.activate(true);
                            window.activate_window();
                            Some(window.prompt(PromptLevel::Info, &crate::i18n::text("Run command from link?"),
                                Some(&crate::i18n::text(&format!("Run \"{}\" in XCast? Only continue if you trust the source of this link.", entry.title))),
                                &[PromptButton::ok(crate::i18n::text("Run Command")), PromptButton::cancel(crate::i18n::text("Cancel"))], cx))
                        });
                        // Serialize native prompts and fail closed if the window or sheet closes.
                        let Ok(Some(answer)) = confirmation else { continue; };
                        if answer.await != Ok(0) { continue; }
                    }
                    let _ = cx.update(|window, cx| {
                        // This window is already borrowed by cx.update. Update its
                        // root entity directly instead of borrowing the window again.
                        let activate = window.root::<Launcher>().flatten().map(|view| view.update(cx, |launcher, cx| {
                            let activate = match request {
                                Some(request) => match launcher.launch_deeplink(request, cx) {
                                    Ok(activate) => activate,
                                    Err(error) => { launcher.status = Some(crate::i18n::text(&format!("Deeplink failed: {error}"))); true }
                                },
                                None => true,
                            };
                            cx.notify();
                            activate
                        })).unwrap_or(false);
                        if activate { cx.activate(true); window.activate_window(); }
                    });
                }
                while let Ok(event) = MenuEvent::receiver().try_recv() {
                    if let Some((id, action_id)) = event.id().as_ref()
                        .strip_prefix("xcast:")
                        .and_then(|value| value.split_once(':'))
                        .and_then(|(id, action_id)| id.parse::<u64>().ok().map(|id| (id, action_id)))
                    {
                        if let Some(control) = menu_controls.lock().unwrap().get(&id) {
                            let _ = control.send(menu_action_message(action_id, menu_event_type()));
                        }
                    }
                }
                Timer::after(Duration::from_millis(50)).await;
            }).detach();
            window.focus(&launcher.input.read(cx).focus_handle(cx));
            window.spawn(cx, async move |cx| {
                loop {
                    Timer::after(Duration::from_millis(50)).await;
                    while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                        if event.state != HotKeyState::Pressed { continue; }
                        let target_pid = extension::capture_frontmost_pid();
                        clipboard::set_paste_target_pid(target_pid);
                        let selected_text = extension::capture_selected_text();
                        let _ = cx.update(|window, cx| {
                            let focus = window.root::<Launcher>().flatten().and_then(|view| view.update(cx, |launcher, cx| {
                                let Some(registry) = launcher.hotkeys.as_ref() else { return None; };
                                let command = registry.command(event.id);
                                if !registry.is_launcher(event.id) && command.is_none() { return None; }
                                launcher.selected_text = selected_text;
                                if let Some(id) = command {
                                    if !can_dispatch_command_shortcut(&launcher.mode, launcher.action_panel_open) {
                                        launcher.status = Some(crate::i18n::text("Finish editing before running a shortcut"));
                                        cx.notify();
                                        return None;
                                    }
                                    launcher.set_mode(Mode::Search, "", "Search apps and commands", cx);
                                    launcher.refresh();
                                    let entry = launcher.store.get(&id).ok().flatten().or_else(|| launcher.search_index.entries().iter().find(|entry| entry.id == id).cloned());
                                    if let Some(entry) = entry {
                                        launcher.entries = vec![entry]; launcher.selected = 0;
                                        match launcher.launch(cx) {
                                            Ok(()) if matches!(launcher.mode, Mode::Search) => return None,
                                            Ok(()) => {},
                                            Err(error) => launcher.status = Some(crate::i18n::text(&format!("Command failed: {error}"))),
                                        }
                                    } else { launcher.status = Some(crate::i18n::text("This command is no longer installed. Remove its shortcut in Command Settings.").into()); }
                                }
                                let input = if launcher.action_panel_open { &launcher.action_input } else { &launcher.input };
                                cx.notify();
                                Some(input.read(cx).focus_handle(cx))
                            }));
                            if let Some(focus) = focus {
                                cx.activate(true); window.activate_window(); window.focus(&focus);
                            }
                        });
                    }
                }
            }).detach();
        })
        .expect("focus launcher");
        cx.activate(true);
    });
    scheduler_stop.store(true, Ordering::Relaxed);
    Ok(())
}
