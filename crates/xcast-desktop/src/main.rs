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
    hash::{Hash, Hasher},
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
    EntryKind, Store,
};
mod browser_bridge;
mod clipboard;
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
mod extension_store_ui;
mod file_picker;
mod file_search;
mod input;
mod markdown;
mod notification;
mod oauth;
mod remote_image;
mod saas;
mod saas_ui;
mod script_commands;
mod session;
mod sharing;
mod sync;
mod text_expansion;
mod tinted_image;
use input::TextInput;
use notification::Notification;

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

struct ExtensionTooltip(String);

impl Render for ExtensionTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(rgb(0x313644))
            .text_color(rgb(0xffffff))
            .text_sm()
            .child(self.0.clone())
    }
}

enum Mode {
    Search,
    FileSearch,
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
    if view["kind"] != "form" || (view["developerHub"] != true && !view["xcastSaas"].is_string()) {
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

fn mode_name(mode: &Mode) -> &'static str {
    match mode {
        Mode::Search => "Search",
        Mode::FileSearch => "FileSearch",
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

fn argument_target(entry: &Entry, values: &[String]) -> Result<String> {
    let fields = parse_arguments(&entry.target)?;
    if fields.len() != values.len() {
        bail!("Argument count mismatch");
    }
    let values = if entry.kind == EntryKind::Quicklink {
        const COMPONENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'.')
            .remove(b'_')
            .remove(b'~');
        values
            .iter()
            .zip(&fields)
            .map(|(value, field)| {
                Ok(
                    percent_encoding::utf8_percent_encode(field.resolved_value(value)?, COMPONENT)
                        .to_string(),
                )
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        values.to_vec()
    };
    substitute_arguments(&entry.target, &values)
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
            })
        })
        .collect()
}

fn open_quicklink(store: &Store, entry: &Entry) -> Result<()> {
    let application = store
        .quicklink_metadata(&entry.id)?
        .and_then(|(_, application)| application)
        .filter(|application| !application.is_empty());
    if application
        .as_deref()
        .is_some_and(|application| application.len() > 1024 || application.contains('\0'))
    {
        bail!("invalid Quicklink application metadata");
    }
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

fn shortcut_badges(label: &str) -> gpui::Div {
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
                .border_color(rgba(0xffffff38))
                .text_size(px(12.))
                .text_color(rgb(0xc7c7c7))
                .child(key)
        }))
}

fn extension_default_action_modifiers(
    view: &serde_json::Value,
    index: usize,
) -> Option<gpui::Modifiers> {
    if index > 1 || view["submenuOpen"] == true {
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

/// Resolve Raycast's `{ fileIcon: path }` without treating `path` as an image.
/// macOS owns the file-type/thumbnail mapping through NSWorkspace. The
/// resulting PNG is cached in a private temp directory and only that derived
/// image is handed to GPUI.
fn resolve_file_icon(source: &str) -> Option<String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = source;
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        let path = Path::new(source);
        if !path.is_absolute() || !path.exists() {
            return None;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut hasher);
        let cache = std::env::temp_dir().join("xcast-file-icons");
        let output = cache.join(format!("{:016x}.png", hasher.finish()));
        if output.is_file() {
            return Some(output.to_string_lossy().into_owned());
        }
        std::fs::create_dir_all(&cache).ok()?;
        let script = r#"
ObjC.import('AppKit'); ObjC.import('Foundation');
function run(argv) {
  const input = $.NSString.stringWithString(argv[0]);
  const output = $.NSString.stringWithString(argv[1]);
  const image = $.NSWorkspace.sharedWorkspace.iconForFile(input);
  if (!image) return 1;
  const rep = $.NSBitmapImageRep.alloc.initWithData(image.TIFFRepresentation);
  if (!rep) return 1;
  const data = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}));
  if (!data) return 1;
  return data.writeToFileAtomically(output, true) ? 0 : 1;
}
"#;
        let status = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", script, source, output.to_str()?])
            .status()
            .ok()?;
        if status.success() && output.is_file() {
            Some(output.to_string_lossy().into_owned())
        } else {
            None
        }
    }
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
    let width = (card_width - 36. - inset * 2.).clamp(20., 160.);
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
        "raycast-primary-text" => Some(0xf2f4f8),
        "raycast-secondary-text" => Some(0x9da5b5),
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
    fn empty_menu_sections_do_not_contribute_separators() {
        let items = serde_json::json!([
            {"kind":"section", "items":[{"kind":"section", "items":[]}]},
            {"kind":"item", "title":"First"},
            {"kind":"section", "items":[]},
            {"kind":"section", "title":"Heading", "items":[]},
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
    fn menu_bar_loading_title_is_visible_and_restores() {
        assert_eq!(menu_bar_title(&json!({"title":"Sync"})), "Sync");
        assert_eq!(
            menu_bar_title(&json!({"title":"Sync", "isLoading":true})),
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
    fn snippet_arguments_keep_whitespace_and_placeholder_text_literal() {
        let entry = xcast_core::Entry {
            id: "snippet:test".into(),
            kind: xcast_core::EntryKind::Snippet,
            title: "Test".into(),
            subtitle: String::new(),
            target: "  {argument}\n{argument default=\"fallback\"}".into(),
        };
        assert_eq!(
            super::argument_target(&entry, &["{argument} & 🍵".into(), "".into()]).unwrap(),
            "  {argument} & 🍵\nfallback"
        );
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
                {"text":"Denied", "icon":"missing.png", "icon_fallback":"../../../../etc/passwd"}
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
    control: Option<&std::sync::mpsc::Sender<serde_json::Value>>,
    cx: &mut Context<Launcher>,
) -> Vec<gpui::Div> {
    use markdown::{Block, BlockKind};
    let mut lines: Vec<Block> = Vec::new();
    let mut metadata_rows = Vec::new();
    if let Some(markdown) = detail["markdown"].as_str() {
        lines.extend(markdown::blocks(markdown));
    }
    if let Some(metadata) = detail["metadata"].as_array() {
        for (row_index, row) in metadata.iter().enumerate() {
            if row["kind"] == "separator" {
                metadata_rows.push(div().mx_4().my_2().h(px(1.)).bg(rgb(0x596170)));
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
                            .and_then(grid_color_rgba)
                            .unwrap_or([0xb0, 0xb0, 0xb0, 0xff]);
                        let action = item
                            .and_then(|item| item["action"].as_str())
                            .map(str::to_owned);
                        let chip = div()
                            .id(("metadata-tag", index as u64))
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .h(px(20.))
                            .rounded(px(5.))
                            .text_color(extension_rgba(color))
                            .bg(extension_rgba([color[0], color[1], color[2], 0x33]))
                            .when_some(
                                item.and_then(|item| item["icon_path"].as_str()),
                                |chip, path| {
                                    chip.child(
                                        img(std::path::PathBuf::from(path))
                                            .size(px(16.))
                                            .when(
                                                item.is_some_and(|item| {
                                                    item["icon_mask"] == "circle"
                                                }),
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
                        .when(row_index % 2 == 0, |row| row.bg(rgb(0x202020)))
                        .text_size(px(11.))
                        .child(
                            div()
                                .w(gpui::relative(0.3))
                                .flex_shrink_0()
                                .text_color(rgb(0xa0a0a0))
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
                    .unwrap_or([0xf2, 0xf4, 0xf8, 0xff]);
                let mut value = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .text_color(extension_rgba(color));
                if let Some(path) = row["icon_path"].as_str() {
                    value = value.child(
                        img(std::path::PathBuf::from(path))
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
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .child(text.clone())
                        .tooltip(move |_, cx| cx.new(|_| ExtensionTooltip(text.clone())).into()),
                );
                if let (Some(target), Some(control)) = (target, control.cloned()) {
                    value = value
                        .child("↗")
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(0xe1e1e1))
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
                        .when(row_index % 2 == 0, |row| row.bg(rgb(0x202020)))
                        .text_size(px(11.))
                        .child(
                            div()
                                .w(gpui::relative(0.3))
                                .flex_shrink_0()
                                .text_color(rgb(0xa0a0a0))
                                .child(title.to_owned()),
                        )
                        .child(value),
                );
            }
        }
    }
    let mut rendered = lines
        .into_iter()
        .map(|block| {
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
                        .text_color(rgb(0x9da5b5))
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
                                background_color: span.code.then_some(rgb(0x414859).into()),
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
                        for link in cell_links {
                            let start = link.start.min(cell.len());
                            let end = link.end.min(cell.len()).max(start);
                            if cursor < start {
                                cell_content = cell_content
                                    .child(gpui::StyledText::new(cell[cursor..start].to_owned()));
                            }
                            let target = link.target;
                            let piece = cell[start..end].to_owned();
                            let control_for_link = control.cloned();
                            let child = div()
                                .text_color(rgb(0x91b9ff))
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
                            .border_color(rgb(0x485064))
                            .when(header, |cell| {
                                cell.font_weight(gpui::FontWeight::BOLD).bg(rgb(0x313644))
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
                        background_color: span.code.then_some(rgb(0x414859).into()),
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
                for link in &block.links {
                    let start = link.start.min(block.text.len());
                    let end = link.end.min(block.text.len()).max(start);
                    if cursor < start {
                        content = content
                            .child(gpui::StyledText::new(block.text[cursor..start].to_owned()));
                    }
                    let target = link.target.clone();
                    let piece = block.text[start..end].to_owned();
                    let control_for_link = control.cloned();
                    let child = div()
                        .text_color(rgb(0x91b9ff))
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
                return div().px_4().py_2().text_color(rgb(0xf2f4f8)).child(content);
            }
            let row = div()
                .px_4()
                .py_2()
                .when(matches!(block.kind, BlockKind::Code), |row| {
                    row.bg(rgb(0x313644)).font_family("Menlo")
                })
                .when(matches!(block.kind, BlockKind::Heading(_)), |row| {
                    row.font_weight(gpui::FontWeight::BOLD).text_lg()
                })
                .when(matches!(block.kind, BlockKind::Heading(1)), |row| {
                    row.text_size(px(27.5))
                })
                .text_color(rgb(if target.is_some() {
                    0x91b9ff
                } else if matches!(block.kind, BlockKind::Quote | BlockKind::Rule) {
                    0x9da5b5
                } else {
                    0xf2f4f8
                }))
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

struct Launcher {
    query: String,
    selected: usize,
    entries: Vec<Entry>,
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
    action_panel_scroll: ScrollHandle,
    mode: Mode,
    extension_control: Option<std::sync::mpsc::Sender<serde_json::Value>>,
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
    tag_option_selection: usize,
    dropdown_popup: Option<DropdownPopup>,
    selected_text: Option<String>,
    menu_sessions: HashMap<u64, MenuSession>,
    menu_controls: Arc<Mutex<HashMap<u64, std::sync::mpsc::Sender<serde_json::Value>>>>,
    next_menu_id: u64,
    image_paths: HashMap<String, Option<String>>,
    image_pending: HashSet<String>,
    image_cache_dir: std::path::PathBuf,
    currency: currency::Currency,
    file_generation: Arc<std::sync::atomic::AtomicU64>,
    script_generation: Arc<std::sync::atomic::AtomicU64>,
    clipboard_watcher: Option<clipboard::Watcher>,
    clipboard_items: Vec<xcast_core::ClipboardItem>,
    clipboard_settings: xcast_core::ClipboardSettings,
    clipboard_confirm_clear: bool,
    clipboard_query: String,
    text_expander: text_expansion::Expander,
    pop_to_root_suspended: bool,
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
        self.script_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.file_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(&self.image_cache_dir);
    }
}

impl Launcher {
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
                title: "Private Sync".into(),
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
        self.sync_message = "Synchronizing…".into();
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
                            launcher.refresh();
                            cx.notify();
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
                            "Sync worker stopped. Local changes are retained.".into();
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
            input.set_placeholder("Filter options", cx);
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
                .update(cx, |input, cx| input.set_placeholder("Search", cx));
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
        let keyword = self.store.snippet_keyword(&entry.id)?.unwrap_or_default();
        self.set_mode(
            Mode::SnippetKeyword {
                id: entry.id.clone(),
                title: entry.title.clone(),
            },
            &keyword,
            "Keyword, e.g. ;signature (empty removes it)",
            cx,
        );
        self.status =
            Some("Local only · 2–64 ASCII characters · followed by Space, Tab or Return".into());
        Ok(())
    }

    fn expansion_action(&mut self, action: &str, cx: &mut Context<Self>) -> Result<()> {
        let mut settings = self.store.text_expansion_settings()?;
        match action {
            "grant" => {
                if self.store.snippet_expansions()?.is_empty() {
                    bail!("Assign a snippet keyword (⌘K) first");
                }
                text_expansion::request_permissions(&Self::expansion_data())?;
                self.status = Some("Grant Accessibility and Input Monitoring in System Settings, then click Enable / retry.".into());
                return Ok(());
            }
            "enable" => {
                if self.store.snippet_expansions()?.is_empty() {
                    bail!("Assign a snippet keyword (⌘K) first");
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
        self.status = Some(self.text_expander.status.clone());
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

    fn clipboard_action(&mut self, action: ClipboardAction, cx: &mut Context<Self>) -> Result<()> {
        match action {
            ClipboardAction::Toggle => {
                let mut settings = self.clipboard_settings.clone();
                settings.enabled = !settings.enabled;
                self.store.set_clipboard_settings(&settings)?;
                self.start_clipboard()?;
                self.status = Some(if settings.enabled {
                    "Starting clipboard capture · local only".into()
                } else {
                    "Capture paused. Saved history remains until deleted or expired.".into()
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
                self.status = Some("Retention updated · pinned items are exempt".into());
            }
            ClipboardAction::Clear if !self.clipboard_confirm_clear => {
                self.clipboard_confirm_clear = true;
                self.status = Some("Clear all saved history, including pinned items? Click Confirm clear or press ⌘⇧D again. Esc cancels.".into());
            }
            ClipboardAction::Clear => {
                self.store.clear_clipboard_history()?;
                self.clipboard_confirm_clear = false;
                self.status =
                    Some("Saved history cleared. The system clipboard is unchanged.".into());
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
                            self.status = Some("Pasting…".into());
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
                            self.status = Some("Copied to clipboard".into());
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

    fn request_files(&mut self, query: String, cx: &mut Context<Self>) {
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
                                        format!("{} results (up to 80) · Return open · ⌘Return reveal in Finder", entries.len())
                                    });
                                    launcher.entries = entries;
                                }
                                Err(error) => launcher.status = Some(format!("File search failed: {error}")),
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
                                        launcher.status = Some(format!("Menu bar failed: {error}"))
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
                                launcher.refresh();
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
                                        launcher.status = Some(format!("Launch failed: {error}"));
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
                                                Some(format!("Menu bar failed: {error}"))
                                        }
                                    }
                                }
                            }
                        } else if event["type"] == "error" {
                            launcher.menu_sessions.remove(&id);
                            launcher.menu_controls.lock().unwrap().remove(&id);
                            launcher.status = Some(format!(
                                "Menu bar failed: {}",
                                event["error"].as_str().unwrap_or("unknown error")
                            ));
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
            Err(error) => self.status = Some(format!("Notification failed: {error}")),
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
        if matches!(self.mode, Mode::FileSearch | Mode::ClipboardHistory) {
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
            self.status = Some("Finish text composition before running an action".into());
            cx.notify();
            return true;
        }
        if self.invalid_date_drafts.is_empty() {
            return false;
        }
        self.status = Some("Correct the invalid date before running an action".into());
        cx.notify();
        true
    }

    fn show_selected_form_field(&mut self, cx: &mut Context<Self>) {
        if let Mode::ExtensionView { view, .. } = &self.mode {
            if view["kind"] == "form" {
                let field = &view["fields"][self.selected];
                if !editable_form_row(field) {
                    self.input.update(cx, |input, cx| {
                        input.set_masked(false, cx);
                        input.set_multiline(false, cx);
                        input.set_editable(false, cx);
                        input.set_placeholder("", cx);
                        input.set_text("", cx);
                    });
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
                    input.set_placeholder(placeholder, cx);
                    input.set_text(if choice { "" } else { &value }, cx);
                });
            }
        }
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
                                launcher.status = Some(format!("Date picker failed: {result:?}"));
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
                        launcher.mode = Mode::ExtensionView { title: "Extension Store".into(), view };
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
            self.status = Some("An extension operation is in progress…".into());
            return;
        }
        let Some(window) = cx.active_window() else {
            return;
        };
        let removing = action == "store:remove";
        let title = if removing {
            "Remove Extension?"
        } else if action == "store:update" {
            "Update Extension?"
        } else {
            "Install Extension?"
        };
        let message = if removing {
            "Commands will be unregistered. Store-managed package files will be removed; local source folders and saved extension data are preserved. Close running extension commands before continuing.".to_owned()
        } else {
            format!("{}\n\nThe registry signature authenticates catalog metadata; it does not establish that extension code is safe. Commands run in a restricted worker but can request actions and data through XCast; file read isolation depends on Node permissions. Background and menu commands may run after installation. Only install extensions you trust.", item["title"].as_str().unwrap_or("Extension"))
        };
        self.store_registration_pending = true;
        let generation = self.extension_generation;
        cx.spawn(async move |this, cx| {
            // The input callback still borrows the window; prompt after it returns.
            let answer = cx.update_window(window, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    title,
                    Some(&message),
                    &[
                        PromptButton::ok(if removing { "Remove" } else { "Continue" }),
                        PromptButton::cancel("Cancel"),
                    ],
                    cx,
                )
            });
            let Ok(answer) = answer else {
                let _ = this.update(cx, |launcher, cx| { launcher.store_registration_pending = false; launcher.status = Some("Could not open extension confirmation".into()); cx.notify(); });
                return;
            };
            if answer.await != Ok(0) {
                let _ = this.update(cx, |launcher, cx| { launcher.store_registration_pending = false; cx.notify(); });
                return;
            }
            let valid = this.update(cx, |launcher, cx| {
                let valid = launcher.extension_generation == generation && matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true);
                if valid { launcher.status = Some("Applying extension change…".into()); }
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
                            if matches!(launcher.mode, Mode::Search) { launcher.refresh(); }
                            if matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true) {
                                launcher.status = Some(match result { Ok(message) => message, Err(error) => format!("Extension change failed: {error}") });
                                launcher.reload_extension_store(cx);
                            }
                            cx.notify();
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |launcher, cx| { launcher.store_registration_pending = false; launcher.status = Some("Extension operation stopped unexpectedly".into()); cx.notify(); });
                        break;
                    }
                }
            }
        }).detach();
    }

    fn add_local_extension(&mut self, cx: &mut Context<Self>) {
        if self.store_registration_pending {
            self.status = Some("An extension operation is in progress…".into());
            return;
        }
        self.extension_generation += 1;
        let generation = self.extension_generation;
        let Some(window) = cx.active_window() else {
            self.status = Some("Could not open folder picker".into());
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
                            launcher.status = Some(format!("Folder picker failed: {result:?}")); cx.notify();
                        }
                    });
                    return;
                }
            };
            let valid = this.update(cx, |launcher, _| launcher.extension_generation == generation && matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true)).unwrap_or(false);
            if !valid { return; }
            let message = format!("{}\n\nThis local package is unverified. Commands run in a restricted worker but can request actions and data through XCast; file read isolation depends on Node permissions. Background and menu commands may run after restart. Only add extensions you trust.", path.display());
            let Ok(answer) = cx.update_window(window, |_, window, cx| window.prompt(PromptLevel::Warning, "Add Local Extension?", Some(&message), &[PromptButton::ok("Add Local Extension"), PromptButton::cancel("Cancel")], cx)) else { return; };
            if answer.await != Ok(0) { return; }
            let valid = this.update(cx, |launcher, _| launcher.extension_generation == generation && matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true)).unwrap_or(false);
            if !valid { return; }
            let _ = this.update(cx, |launcher, cx| {
                launcher.store_registration_pending = true;
                launcher.status = Some("Adding local extension…".into());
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
                                launcher.refresh();
                                cx.notify();
                            }
                            if !matches!(&launcher.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true) { return; }
                            match result {
                                Ok(count) => {
                                    if launcher.extension_generation == generation {
                                        launcher.input.update(cx, |input, cx| input.set_text("", cx));
                                        launcher.extension_query.clear();
                                    }
                                    launcher.status = Some(format!("Added local extension · Commands: {count}"));
                                    launcher.reload_extension_store(cx);
                                }
                                Err(error) => launcher.status = Some(format!("Adding local extension failed: {error}")),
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
                                launcher.status = Some("Local extension registration stopped unexpectedly".into());
                                cx.notify();
                            }
                        });
                        break;
                    }
                }
            }
        }).detach();
    }

    fn set_mode(&mut self, mode: Mode, text: &str, placeholder: &str, cx: &mut Context<Self>) {
        if !matches!(&mode, Mode::ExtensionView { .. }) || self.extension_control.is_none() {
            self.extension_icon = None;
        }
        if matches!(self.mode, Mode::FileSearch) {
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
        let multiline = matches!(
            &self.mode,
            Mode::Note {
                field: NoteField::Body,
                ..
            }
        ) || matches!(&self.mode, Mode::ExtensionView { view, .. }
                if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "textarea");
        self.input.update(cx, |input, cx| {
            input.set_compact(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form"));
            input.set_extension_search(matches!(&self.mode, Mode::ExtensionView { view, .. }
                if view["kind"] == "list" || view["kind"] == "grid"), cx);
            input.set_masked(masked, cx);
            input.set_multiline(multiline, cx);
            input.set_editable(!choice, cx);
            input.set_placeholder(
                if matches!(&self.mode, Mode::ExtensionView { view, .. }
                    if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "checkbox") {
                    "Space to toggle"
                } else if matches!(&self.mode, Mode::ExtensionView { view, .. }
                    if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "tagpicker") {
                    "←/→ select tag · Space toggle"
                } else if matches!(&self.mode, Mode::ExtensionView { view, .. }
                    if view["kind"] == "form" && view["fields"][self.selected]["kind"] == "filepicker") {
                    "Space to choose files"
                } else if choice {
                    "Space for next option"
                } else {
                    placeholder
                },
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
        let placeholder = if field.placeholder.is_empty() {
            field.name.clone()
        } else {
            field.placeholder.clone()
        };
        self.input.update(cx, |input, cx| {
            input.set_placeholder(&placeholder, cx);
            input.set_text(&text, cx);
        });
        cx.notify();
    }

    fn submit_arguments(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let Mode::Arguments {
            entry,
            fields,
            values,
            selected,
            launch,
            ..
        } = &self.mode
        else {
            return Ok(());
        };
        let mut entry = entry.clone();
        let mut values = values.clone();
        let launch = launch.clone();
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
        entry.target = argument_target(&entry, &values)?;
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

    fn begin_edit(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return;
        };
        if entry.kind == EntryKind::Note {
            self.begin_note(Some(entry), cx);
            return;
        }
        if !matches!(entry.kind, EntryKind::Quicklink | EntryKind::Snippet) {
            self.status = Some("Select a Quicklink, Snippet or Note to edit".into());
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

    fn begin_delete(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return;
        };
        if !matches!(
            entry.kind,
            EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note | EntryKind::Extension
        ) {
            self.status = Some("Select a Quicklink, Snippet, Note or Extension to delete".into());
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
            Mode::Search | Mode::FileSearch => return self.launch(cx),
            Mode::ClipboardHistory => return self.clipboard_action(ClipboardAction::Paste, cx),
            Mode::ExtensionView { view, .. } => {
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
                        self.set_mode(Mode::ExtensionView { title: "MCP Export".into(), view: serde_json::json!({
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
                                        title: "Private Sync Encryption".into(),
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
                            "enable-encryption-form" | "import-key-form" => {
                                let import = action == "import-key-form";
                                let fields = if import {
                                    serde_json::json!([{"id":"recovery","kind":"password","title":"Recovery Key","value":""}])
                                } else {
                                    serde_json::json!([{"kind":"description","title":"Enable E2EE permanently","text":"Existing server data will be encrypted. Older clients must upgrade. Export and privately back up the recovery key with xcast-desktop encryption export. Password reset cannot recover it. Local data, sharing and AI remain outside E2EE."}])
                                };
                                self.set_mode(Mode::ExtensionView {title:"Private Sync Encryption".into(),view:serde_json::json!({"kind":"form","xcastSaas":"encryption","fields":fields,"actions":[{"id":if import {"import-key"} else {"enable-encryption"},"title":if import {"Import and Sync"} else {"Enable E2EE"}},{"id":"back-sync","title":"Cancel"}]})},"","Recovery Key",cx);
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
                        self.set_mode(Mode::ExtensionView{title:"Rename This Device".into(),view:serde_json::json!({"kind":"form","xcastSaas":"session-rename","fields":[{"id":"name","kind":"textfield","title":"Device Name","value":""}],"actions":[{"id":"save-session-name","title":"Save Device Name"},{"id":"sessions","title":"Cancel"}]})},"","Device Name",cx);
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
                        self.status = Some("Updating sessions…".into());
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
                                                    title: "Device Sessions".into(),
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
                        self.status = Some("Signing in…".into());
                        cx.spawn(async move |this,cx| loop { match rx.try_recv() {
                            Ok(Ok(()))=>{let _=this.update(cx,|l,cx|{l.set_mode(Mode::ExtensionView{title:"SaaS Account".into(),view:serde_json::json!({"kind":"detail","markdown":"Signed in successfully."})},"","Escape to return",cx);l.status=None;});break;},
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
                                serde_json::json!([{"id":"email","kind":"textfield","title":"Email","value":""},{"id":"password","kind":"password","title":"Password","value":""}]),
                                "register-submit",
                            ),
                            "forgot" => (
                                "Forgot password",
                                serde_json::json!([{"id":"email","kind":"textfield","title":"Email","value":""}]),
                                "forgot-submit",
                            ),
                            "verify" => (
                                "Verify email",
                                serde_json::json!([{"id":"token","kind":"textfield","title":"Verification token","value":""}]),
                                "verify-submit",
                            ),
                            _ => (
                                "Reset password",
                                serde_json::json!([{"id":"token","kind":"textfield","title":"Reset token","value":""},{"id":"password","kind":"password","title":"New password","value":""}]),
                                "reset-submit",
                            ),
                        };
                        self.set_mode(Mode::ExtensionView { title:title.into(), view:serde_json::json!({"kind":"form","xcastSaas":"account-auth","authAction":action,"fields":fields,"actions":[{"id":submit,"title":"Submit"}]}) }, "", "Input", cx);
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
                        self.status = Some("Submitting…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(_)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.status = Some("Request completed".into());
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
                        self.status = Some("Signing out…".into());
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
                                                title: "SaaS Account".into(),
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
                        self.set_mode(Mode::ExtensionView { title:"Create team".into(), view:serde_json::json!({"kind":"form","xcastSaas":"create-team","fields":[{"id":"name","kind":"textfield","title":"Team name","value":""}],"actions":[{"id":"submit","title":"Create"}]}) }, "", "Team name", cx);
                        return Ok(());
                    }
                    if let Some(team) = action.strip_prefix("shared:") {
                        self.open_saas_resource(
                            "Team Shared Items",
                            vec!["v1".into(), "teams".into(), team.into(), "shared".into()],
                            "shared",
                            cx,
                        );
                        return Ok(());
                    }
                    if action == "sync-shared" {
                        if self.sharing_pending {
                            self.status = Some("A sharing request is in progress…".into());
                            return Ok(());
                        }
                        let sources = self.store.shared_import_sources()?;
                        self.sharing_pending = true;
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let _ = tx.send(crate::sharing::prepare_sync(sources));
                        });
                        self.status = Some("Checking revoked shares…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(result) => {
                                    let _ = this.update(cx, |launcher, cx| {
                                        launcher.sharing_pending = false;
                                        launcher.status = Some(match result.and_then(|plan| crate::sharing::apply_sync(&launcher.store, plan)) {
                                            Ok(result) => format!("Revocation sync: {} removed · {} edited copies kept", result.removed, result.preserved),
                                            Err(error) => error.to_string(),
                                        });
                                        launcher.refresh();
                                        cx.notify();
                                    });
                                    break;
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => { Timer::after(Duration::from_millis(40)).await; },
                                Err(_) => {
                                    let _ = this.update(cx, |launcher, cx| {
                                        launcher.sharing_pending = false;
                                        launcher.status = Some("Sharing request stopped unexpectedly".into());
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
                                title: "Share Quicklink or Snippet".into(),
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
                            self.status = Some("A sharing request is in progress…".into());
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
                                    .get(id)?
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
                            let result = if let Some(entry) = local {
                                crate::sharing::publish(&request_team, &entry).map(|_| None)
                            } else if removing {
                                crate::saas::mutate_json(
                                    reqwest::Method::DELETE,
                                    &["v1", "teams", &request_team, "shared", &share_id],
                                    None,
                                )
                                .map(|_| None)
                            } else {
                                crate::sharing::fetch_tracked(&request_team, &share_id).map(Some)
                            };
                            let _ = tx.send(result);
                        });
                        self.status = Some("Sharing request in progress…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(result) => {
                                    let _ = this.update(cx, |launcher, cx| {
                                        launcher.sharing_pending = false;
                                        launcher.status = Some(
                                            match result.and_then(|entry| {
                                                entry
                                                    .map(|(entry, source)| {
                                                        launcher.store.import_shared(&source, &team, entry)
                                                    })
                                                    .transpose()
                                            }) {
                                                Ok(Some(entry)) => {
                                                    format!("Imported {}", entry.title)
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
                                        launcher.status = Some("Sharing request stopped unexpectedly".into());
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
                        self.status = Some("Creating team…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: "SaaS Teams".into(),
                                                view: crate::saas_ui::teams(&value),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                        l.status = Some("Team created".into());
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
                                let r = crate::saas::get_json(&["v1", "teams", &team, "billing"]);
                                let _ = tx.send(r);
                            }
                        });
                        self.status = Some("Loading billing…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: "Team billing".into(),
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
                                                title: "Team billing".into(),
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
                        self.status = Some("Loading members…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(v)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: "Team members".into(),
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
                        self.status = Some("Opening billing…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, _| {
                                        if let Some(url) = value["url"].as_str() {
                                            let _ = Command::new("open").arg(url).spawn();
                                            l.status = Some("Billing page opened".into());
                                        } else {
                                            l.status = Some("Billing response received".into());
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
                        self.set_mode(Mode::ExtensionView { title: "Add member".into(), view: serde_json::json!({"kind":"form","xcastSaas":"add-member","xcastTeam":team,"fields":[{"id":"email","kind":"textfield","title":"Email","value":""},{"id":"role","kind":"textfield","title":"Role","value":"member"}],"actions":[{"id":"submit-member","title":"Add"}]}) }, "", "Email", cx);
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
                        self.status = Some("Updating member…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: "Team members".into(),
                                                view: crate::saas_ui::members(&team, &value),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                        l.status = Some("Member updated".into());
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
                        self.status = Some("Adding member…".into());
                        cx.spawn(async move |this, cx| loop {
                            match rx.try_recv() {
                                Ok(Ok(value)) => {
                                    let _ = this.update(cx, |l, cx| {
                                        l.set_mode(
                                            Mode::ExtensionView {
                                                title: "Team members".into(),
                                                view: crate::saas_ui::members(&team, &value),
                                            },
                                            "",
                                            "Escape to return",
                                            cx,
                                        );
                                        l.status = Some("Member added".into());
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
                        let team = view["fields"]
                            .as_array()
                            .and_then(|f| f.first())
                            .and_then(|f| f["value"].as_str())
                            .unwrap_or_default()
                            .to_owned();
                        let prompt = view["fields"]
                            .as_array()
                            .and_then(|f| f.get(1))
                            .and_then(|f| f["value"].as_str())
                            .unwrap_or_default()
                            .to_owned();
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let r = crate::saas::chat_text(&team, &prompt);
                            let _ = tx.send(r);
                        });
                        self.status = Some("Asking team AI…".into());
                        cx.spawn(async move |this,cx| loop { match rx.try_recv() {
                            Ok(Ok(text))=>{let _=this.update(cx,|l,cx|{l.set_mode(Mode::ExtensionView{title:"SaaS AI result".into(),view:serde_json::json!({"kind":"detail","markdown":text})},"","Escape to return",cx);l.status=None;});break;},
                            Ok(Err(e))=>{let _=this.update(cx,|l,_|l.status=Some(e.to_string()));break;}, Err(std::sync::mpsc::TryRecvError::Empty)=>{Timer::after(Duration::from_millis(40)).await;},Err(_)=>break,
                        }}).detach();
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
                    self.status = Some(format!("Running {selected}…"));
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
                let kind = *kind;
                let name = name.clone();
                let id = id.clone().unwrap_or_else(|| {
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
                self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                self.refresh();
            }
            Mode::ConfirmDelete { id, .. } => {
                self.store.delete(id)?;
                self.set_mode(Mode::Search, "", "Search apps and commands", cx);
                self.refresh();
            }
            Mode::Note { .. } | Mode::Arguments { .. } => unreachable!(),
        }
        Ok(())
    }

    fn refresh(&mut self) {
        match self.store.search(&self.query, 8) {
            Ok(entries) => self.entries = entries,
            Err(error) => {
                self.entries.clear();
                self.status = Some(format!("Search failed: {error}"));
            }
        }
        if currency::is_query(&self.query) {
            let (entry, message) = self.currency.result(&self.query);
            self.entries = entry.into_iter().collect();
            self.status = message;
        }
        if self.query.is_empty() || "developer diagnostics".contains(&self.query.to_lowercase()) {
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
        if self.query.is_empty() || "developer tools".contains(&self.query.to_lowercase()) {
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
        if self.query.is_empty() || "browse extension store".contains(&self.query.to_lowercase()) {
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
        if self.query.is_empty() || "mcp servers".contains(&self.query.to_lowercase()) {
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
        if self.query.is_empty() || "clipboard history".contains(&self.query.to_lowercase()) {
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
        if self.query.is_empty() || "search files".contains(&self.query.to_lowercase()) {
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
        if self.query.is_empty() || "text expansion".contains(&self.query.to_lowercase()) {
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
        if self.query.is_empty() || "window behavior".contains(&self.query.to_lowercase()) {
            self.entries.insert(
                0,
                Entry {
                    id: "xcast:window-behavior".into(),
                    kind: EntryKind::Command,
                    title: "Window Behavior".into(),
                    subtitle: format!(
                        "Default pop to root: {}",
                        if self.pop_to_root_suspended {
                            "Suspended"
                        } else {
                            "Immediate"
                        }
                    ),
                    target: String::new(),
                },
            );
        }
        let saas_entries = [
            (
                "xcast:device-sessions",
                "Device Sessions",
                "Named login sessions, expiry and revocation",
            ),
            (
                "xcast:private-sync",
                "Private Sync",
                "Sync Quicklinks, Snippets and Notes; background sync is opt-in",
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
        ];
        for (id, title, subtitle) in saas_entries.into_iter().rev() {
            if self.query.is_empty() || title.to_lowercase().contains(&self.query.to_lowercase()) {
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
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return Ok(());
        };
        self.script_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if matches!(
            entry.kind,
            EntryKind::Quicklink | EntryKind::Snippet | EntryKind::ScriptCommand
        ) {
            let fields = if entry.kind == EntryKind::ScriptCommand {
                script_commands::load(&self.store, &entry)?.fields
            } else {
                parse_arguments(&entry.target)?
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
                    },
                    "",
                    &placeholder,
                    cx,
                );
                return Ok(());
            }
        }
        if entry.kind == EntryKind::Extension {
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
                    },
                    "",
                    &placeholder,
                    cx,
                );
                return Ok(());
            }
        }
        self.execute_entry(entry, launch, cx)
    }

    fn start_script(
        &mut self,
        script: script_commands::Script,
        values: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use std::sync::atomic::Ordering;
        if let Some(control) = self.extension_control.take() {
            let _ = control.send(serde_json::json!({"type":"close"}));
        }
        self.extension_generation += 1;
        let title = script.entry.title.clone();
        let mode = script.mode;
        let expected = self.script_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let generation = self.script_generation.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.status = Some(format!("Running {title}… · Esc cancels"));
        std::thread::spawn(move || {
            let _ = tx.send(script_commands::run(script, values, generation, expected));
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
                    break;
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
        self.status = Some(format!("Loading {title}…"));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let parts = segments
                .iter()
                .map(|segment| segment.as_str())
                .collect::<Vec<_>>();
            let result = crate::saas::get_json(&parts);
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
                        launcher.selected = 0;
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
        if entry.id == "xcast:saas-ai" {
            let title = "SaaS AI".to_owned();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let result = crate::saas::get_json(&["v1", "teams"]);
                let _ = tx.send(result);
            });
            self.status = Some("Loading SaaS AI…".into());
            cx.spawn(async move |this, cx| loop {
                match rx.try_recv() {
                    Ok(Ok(value)) => {
                        let _ = this.update(cx, |launcher, cx| {
                            launcher.set_mode(
                                Mode::ExtensionView {
                                    title: title.clone(),
                                    view: crate::saas_ui::ai_form(&value),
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
            self.status = Some(format!(
                "Default pop to root: {}",
                if self.pop_to_root_suspended {
                    "Suspended"
                } else {
                    "Immediate"
                }
            ));
            self.refresh();
            cx.notify();
            return Ok(());
        }
        if entry.id == "xcast:text-expansion" {
            let settings = self.store.text_expansion_settings()?;
            self.set_mode(
                Mode::TextExpansion,
                &settings.excluded_apps.join(", "),
                "Excluded application bundle IDs, separated by commas",
                cx,
            );
            self.status = Some(self.text_expander.status.clone());
            return Ok(());
        }
        if entry.id == "xcast:clipboard-history" {
            self.selected = 0;
            self.clipboard_confirm_clear = false;
            self.set_mode(
                Mode::ClipboardHistory,
                "",
                "Search clipboard text, file or source app",
                cx,
            );
            self.refresh_clipboard("")?;
            self.status = Some(if self.clipboard_settings.enabled {
                "Local only · marked sensitive/temporary content is skipped".into()
            } else {
                "Capture is off. Enable to record future copies locally; unmarked secrets may be saved.".into()
            });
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
            self.selected = 0;
            self.extension_depth = 1;
            self.set_mode(Mode::ExtensionView { title: "Developer Diagnostics".into(),
                view: serde_json::json!({"kind":"list", "items":items, "empty":"No diagnostics recorded"}) },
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
                self.status = Some("No installed extension tools found".into());
                return Ok(());
            }
            let first = options[0]["value"].as_str().unwrap_or_default();
            self.extension_depth = 1;
            self.set_mode(Mode::ExtensionView { title: "Developer Tools".into(), view: serde_json::json!({
                "kind":"form", "developerHub":true, "fields":[
                    {"id":"tool", "kind":"dropdown", "title":"Tool or resource", "value":first, "options":options},
                    {"id":"input", "kind":"textarea", "title":"JSON input or resource URI", "value":"{}", "placeholder":"{} or resource://…"}
                ]}),
            }, "{}", "Tool JSON input", cx);
            return Ok(());
        }
        if entry.id == "xcast:extension-store" {
            self.extension_depth = 1;
            self.extension_query.clear();
            self.selected = 0;
            self.set_mode(
                Mode::ExtensionView {
                    title: "Extension Store".into(),
                    view: serde_json::json!({"kind":"list", "xcastStore":true,
                        "items":[], "empty":"Loading extensions…"}),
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
                        "actions": [{"id":"export", "title":"Export Standard Config"}, {"id":"remove", "title":"Remove"}]
                    })
                })
                .collect::<Vec<_>>();
            self.extension_depth = 1;
            self.set_mode(
                Mode::ExtensionView {
                    title: "MCP Servers".into(),
                    view: serde_json::json!({
                        "kind":"list", "xcastMcp":true, "items":items,
                        "actions":[{"id":"export", "title":"Export Standard Config"}],
                        "empty":"No MCP servers installed"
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
                let target: extension::ExtensionTarget = serde_json::from_str(&entry.target)?;
                let manifest: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(target.directory.join("package.json"))?)?;
                if manifest["commands"].as_array().is_some_and(|commands| {
                    commands.iter().any(|command| {
                        command["name"] == target.command && command["mode"] == "menu-bar"
                    })
                }) {
                    self.start_menu_session(target, launch, cx)?;
                    self.status = Some("Menu bar command running".into());
                    return Ok(());
                }
                let title = entry.title.clone();
                self.status = Some(format!("Running {title}…"));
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
                self.extension_root = Some(target.directory.clone());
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
                    if let Err(error) = extension::run_interactive_with_launch(
                        &target.directory,
                        &target.command,
                        control_rx,
                        tx.clone(),
                        selected_text,
                        launch,
                    ) {
                        let _ =
                            tx.send(serde_json::json!({"type":"error", "error":error.to_string()}));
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
                                    if event["type"] == "command_metadata_updated" {
                                        if matches!(launcher.mode, Mode::Search) {
                                            launcher.refresh();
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
                                                    Some(format!("Launch failed: {error}"));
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
                                        launcher.status = Some(format!(
                                            "Extension failed: {}",
                                            event["error"].as_str().unwrap_or("unknown error")
                                        ));
                                    } else if let Some(message) = event["title"].as_str() {
                                        launcher.status = Some(message.to_owned());
                                    } else if event["type"] == "result"
                                        && matches!(launcher.mode, Mode::Search)
                                    {
                                        launcher.status = Some("Extension completed".into());
                                    }
                                    cx.notify();
                                });
                                if let Err(error) = update_result { debug_dev_launch(format!("this.update failed: {error}")); }
                            }
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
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
        if self.action_panel_open != self.action_panel_was_open {
            let input = if self.action_panel_open {
                &self.action_input
            } else {
                &self.input
            };
            window.focus(&input.read(cx).focus_handle(cx));
            self.action_panel_was_open = self.action_panel_open;
        }
        let mode_label = match &self.mode {
            Mode::Search => "Search".to_owned(),
            Mode::FileSearch => "Search Files · Spotlight".to_owned(),
            Mode::ClipboardHistory => "Clipboard History · local only".to_owned(),
            Mode::TextExpansion => "Text Expansion · excluded applications".to_owned(),
            Mode::SnippetKeyword { title, .. } => format!("Snippet keyword · {title}"),
            Mode::Arguments {
                entry,
                fields,
                selected,
                ..
            } => format!(
                "{} · argument {}/{} · {}",
                entry.title,
                selected + 1,
                fields.len(),
                fields[*selected].name
            ),
            Mode::Note { id, field, .. } => format!(
                "{} Note · {}",
                if id.is_some() { "Edit" } else { "New" },
                if *field == NoteField::Title {
                    "title"
                } else {
                    "body"
                }
            ),
            Mode::ExtensionView { title, view } => extension_heading(title, view),
            Mode::Name { kind, id, .. } => format!(
                "{} {} · name",
                if id.is_some() { "Edit" } else { "New" },
                if *kind == EntryKind::Quicklink {
                    "Quicklink"
                } else {
                    "Snippet"
                }
            ),
            Mode::Value { kind, id, .. } => format!(
                "{} {} · {}",
                if id.is_some() { "Edit" } else { "New" },
                if *kind == EntryKind::Quicklink {
                    "Quicklink"
                } else {
                    "Snippet"
                },
                if *kind == EntryKind::Quicklink {
                    "URL"
                } else {
                    "text"
                }
            ),
            Mode::ConfirmDelete { title, .. } => format!("Delete {title}?"),
        };
        let rows = self
            .entries
            .iter()
            .enumerate()
            .filter(|_| matches!(self.mode, Mode::Search | Mode::FileSearch))
            .map(|(index, entry)| {
                let selected = index == self.selected;
                let icon = (entry.kind == EntryKind::Quicklink)
                    .then(|| self.store.quicklink_metadata(&entry.id).ok().flatten())
                    .flatten()
                    .and_then(|(icon, _)| resolve_quicklink_icon(icon.as_deref()));
                let title = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_some(icon, |row, path| {
                        row.child(img(std::path::PathBuf::from(path)).size(px(20.)))
                    })
                    .child(entry.title.clone());
                div()
                    .flex()
                    .flex_col()
                    .px_4()
                    .py_2()
                    .bg(rgb(if selected { 0x313644 } else { 0x20232c }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.selected = index;
                            cx.notify();
                        }),
                    )
                    .child(title.text_color(rgb(0xf2f4f8)).text_base())
                    .child(
                        div()
                            .text_color(rgb(0x9da5b5))
                            .text_sm()
                            .child(entry.subtitle.clone()),
                    )
            })
            .collect::<Vec<_>>();
        let clipboard_toolbar =
            matches!(self.mode, Mode::ClipboardHistory).then(|| {
                let settings = &self.clipboard_settings;
                let actions = [
                    (
                        if settings.enabled {
                            "Pause capture ⌘E".into()
                        } else {
                            "Enable capture ⌘E".into()
                        },
                        ClipboardAction::Toggle,
                    ),
                    (
                        format!(
                            "{} days / {} items ⌘R",
                            settings.max_age_days, settings.max_count
                        ),
                        ClipboardAction::Retention,
                    ),
                ];
                div()
                    .flex()
                    .flex_col()
                    .px_4()
                    .pb_2()
                    .gap_1()
                    .child(div().flex().gap_2().children(actions.into_iter().map(
                        |(label, action)| {
                            div()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .bg(rgb(0x313644))
                                .text_sm()
                                .cursor_pointer()
                                .child(label)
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
                                ("Paste", ClipboardAction::Paste),
                                ("Copy", ClipboardAction::Copy),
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
                                ),
                                ("Delete", ClipboardAction::Delete),
                                (
                                    if self.clipboard_confirm_clear {
                                        "Confirm clear"
                                    } else {
                                        "Clear all"
                                    },
                                    ClipboardAction::Clear,
                                ),
                            ]
                            .into_iter()
                            .map(|(label, action)| {
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .bg(rgb(0x313644))
                                    .text_sm()
                                    .cursor_pointer()
                                    .child(label)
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
                buttons.push(div().px_2().py_1().bg(rgb(0x313644)).rounded_md().child(label)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        if let Err(error) = this.expansion_action(action, cx) { this.status = Some(error.to_string()); }
                        cx.notify();
                    })));
            }
            div().flex().flex_col().gap_2().px_4().py_2().text_color(rgb(0xc7d5ee)).text_sm()
                .child("Expands snippet keywords in other apps after Space, Tab or Return. Select a snippet and press ⌘K to assign its keyword.")
                .child("Requires Accessibility (replace typed text) and Input Monitoring (match keywords). Grant only when you want system-wide expansion. Keywords and settings stay local.")
                .child("Excluded apps and detected password fields are skipped. Password detection is best effort; browser password fields may not be exposed. Terminals and password managers are excluded by default.")
                .child(div().flex().flex_wrap().gap_2().children(buttons))
        });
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
                    .unwrap_or("HTML content")
                    .replace(['\n', '\r'], " ")
                    .chars()
                    .take(100)
                    .collect();
                let subtitle = format!(
                    "{}{} · {}",
                    if item.pinned { "Pinned · " } else { "" },
                    item.source_app.as_deref().unwrap_or("Unknown source"),
                    if item.file_path.is_some() {
                        "File"
                    } else if item.html.is_some() {
                        "HTML + text"
                    } else {
                        "Text"
                    }
                );
                div()
                    .flex()
                    .flex_col()
                    .px_4()
                    .py_2()
                    .bg(rgb(if index == self.selected {
                        0x313644
                    } else {
                        0x20232c
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.selected = index;
                            cx.notify();
                        }),
                    )
                    .child(div().text_base().text_color(rgb(0xf2f4f8)).child(title))
                    .child(div().text_sm().text_color(rgb(0x9da5b5)).child(subtitle))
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
                    .px_4()
                    .py_2()
                    .bg(rgb(if *field == row_field {
                        0x313644
                    } else {
                        0x20232c
                    }))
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
                        .px_4()
                        .py_2()
                        .bg(rgb(if index == *selected {
                            0x313644
                        } else {
                            0x20232c
                        }))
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
        let list_detail = match &self.mode {
            Mode::ExtensionView { view, .. }
                if view["kind"] == "list" && view["isShowingDetail"] == true =>
            {
                view["items"].as_array().and_then(|items| {
                    items.get(self.selected).map(|item| {
                        div()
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
                            .children(extension_detail_rows(
                                &item["detail"],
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
                extension_detail_rows(view, self.extension_control.as_ref(), cx)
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
                                    return div()
                                        .px_4()
                                        .py_2()
                                        .text_color(rgb(0x596170))
                                        .child("────────────────────────────");
                                }
                                if field["kind"] == "description" {
                                    return div()
                                        .flex()
                                        .flex_col()
                                        .pl(px(194.))
                                        .pr_4()
                                        .py_2()
                                        .when_some(field["title"].as_str().filter(|title| !title.is_empty()), |row, title| row.child(title.to_owned()))
                                        .child(div().text_color(rgb(0xb0b0b0)).text_sm().child(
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
                                            self.extension_control.as_ref(),
                                            cx,
                                        )
                                    });
                                let value = if field["kind"] == "checkbox" {
                                    if field["value"] == true { "☑" } else { "☐" }.to_owned()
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
                                div()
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
                                    .child(div().flex().items_center().gap_6().child(div().w(px(142.)).flex_shrink_0().text_right().text_color(rgb(0xb0b0b0)).child(field["title"].as_str().unwrap_or_default().to_owned()))
                                    .child(
                                        div()
                                            .flex()
                                            .w(px(362.))
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .px_2()
                                            .py_1()
                                            .when(field["kind"] != "textarea", |control| control.h(px(34.)).py_0())
                                            .rounded(px(6.))
                                            .when(field["kind"] == "date", |control| control.rounded(px(12.)))
                                            .border_1()
                                            .border_color(rgb(if index == self.selected { 0x777777 } else { 0x454545 }))
                                            .bg(rgb(0x202020))
                                            .text_color(rgb(0xe1e1e1))
                                            .text_sm()
                                            .when_some(selected_icon_path, |row, path| {
                                                row.child(img(PathBuf::from(path)).size(px(16.)))
                                            })
                                            .when(index == self.selected && host_text_editable_form_row(field), |row| row.child(div().flex_1().min_w_0().child(self.input.clone())))
                                            .when(index != self.selected || !host_text_editable_form_row(field), |row| row.child(div().flex_1().min_w_0().child(value)))
                                            .when(field["kind"] == "date", |row| row.child(
                                                div().id(("form-calendar", index)).px_2().py_1().rounded_md().cursor_pointer()
                                                    .text_size(px(12.)).text_color(rgb(0xb0b0b0)).hover(|button| button.bg(rgb(0x343434)))
                                                    .child("Calendar")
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
                                                .text_color(rgb(0x9da5b5))
                                                .text_sm()
                                                .child(info.to_owned()),
                                        )
                                    })
                                    .when_some(self.invalid_date_drafts.get(field["id"].as_str().unwrap_or("")).map(|_| "Enter a valid date within the allowed range").or_else(|| field["error"].as_str()), |row, error| {
                                        row.child(
                                            div()
                                                .text_color(rgb(0xff6b6b))
                                                .text_sm()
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
                            .px_4()
                            .py_2()
                            .text_color(rgb(0x9da5b5))
                            .flex()
                            .flex_col()
                            .when_some(view["emptyIcon"]["icon_path"].as_str(), |row, path| {
                                row.child(
                                    img(PathBuf::from(path))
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
                                    img(std::path::PathBuf::from(path))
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
                                                .text_color(rgb(0x9da5b5))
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
                                                .rounded_md()
                                                .text_size(px(13.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .when(index == self.selected, |row| {
                                                    row.bg(rgb(0x343434))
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
                                                    .border_color(rgb(if index == self.selected {
                                                        0xcccccc
                                                    } else {
                                                        0x242424
                                                    }))
                                                    .bg(rgb(0x242424))
                                                    .justify_center()
                                                    .items_center()
                                                    .when_some(
                                                        item["content_path"].as_str(),
                                                        |row, path| {
                                                            row.child(
                                                                img(std::path::PathBuf::from(path))
                                                                    .id((
                                                                        "extension-content",
                                                                        index,
                                                                    ))
                                                                    .w(px(content_width))
                                                                    .h(px(content_height))
                                                                    .object_fit(content_fit)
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
                                                            img(std::path::PathBuf::from(path))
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
                                                .text_color(rgb(0x9da5b5))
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
                                                        .text_color(rgb(0x9da5b5))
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
                                                                let text_color = color.unwrap_or([
                                                                    0x9d, 0xa5, 0xb5, 0xff,
                                                                ]);
                                                                let tag_color = color.unwrap_or([
                                                                    0x3b, 0x41, 0x50, 0xff,
                                                                ]);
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
                                                                img(std::path::PathBuf::from(path))
                                                                    .size(px(14.)),
                                                            )
                                                                        },
                                                                    )
                                                                    .when_some(
                                                                        text,
                                                                        |label, text| {
                                                                            label
                                                                                .text_color(
                                                                                    extension_rgba(
                                                                                        text_color,
                                                                                    ),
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
                                                                                .bg(extension_rgba(
                                                                                    tag_color,
                                                                                ))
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
                                        .text_color(rgb(0x9da5b5))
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
                                    .px_4()
                                    .py_2()
                                    .text_color(rgb(0x9da5b5))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, _| this.request_load_more()),
                                    )
                                    .child("Load more"),
                            );
                        }
                        return groups;
                    }
                    if view["pagination"]["hasMore"] == true {
                        rows.push(
                            div()
                                .px_4()
                                .py_2()
                                .text_color(rgb(0x9da5b5))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, _| this.request_load_more()),
                                )
                                .child("Load more"),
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
                    .px_4()
                    .py_2()
                    .text_color(rgb(0x9da5b5))
                    .child("Loading…"),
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
        } else if matches!(self.mode, Mode::FileSearch) {
            "↑ / ↓ select · Return open · ⌘ Return reveal · Esc back".to_owned()
        } else {
            if matches!(self.mode, Mode::Note { .. }) {
                "Tab switch field · Return next/new line · ⌘ Return save · Esc back".to_owned()
            } else {
                "⌥ Space show · ⌘L link · ⌘S snippet · ⌘N note · ⌘K keyword · ⌘E edit · ⌘D delete · Esc back"
                    .to_owned()
            }
        };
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
                        .px_4()
                        .py_2()
                        .text_color(rgb(0x9da5b5))
                        .text_sm()
                        .child(format!("Filter: {title}  ▾"))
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
                        .px_4()
                        .py_2()
                        .text_color(rgb(0x91b9ff))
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
                                    .px_4()
                                    .py_2()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .bg(rgb(if visible == selected {
                                        0x313644
                                    } else {
                                        0x20232c
                                    }))
                                    .when_some(icon_path, |row, path| {
                                        row.child(img(PathBuf::from(path)).size(px(16.)))
                                    })
                                    .child(div().flex().flex_col().child(title).when(
                                        !subtitle.is_empty(),
                                        |row| {
                                            row.child(
                                                div()
                                                    .text_sm()
                                                    .text_color(rgb(0x9da5b5))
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
        let action_panel = if self.action_panel_open {
            if let Mode::ExtensionView { view, .. } = &self.mode {
                let actions = extension_actions(view, self.selected);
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
                                        .text_color(rgb(0x9da5b5))
                                        .child(section.to_owned()),
                                );
                            }
                            let selected = index == self.action_selection;
                            let mut item_title =
                                action["title"].as_str().unwrap_or("Action").to_owned();
                            let destructive = action["style"] == "destructive";
                            let shortcut = extension_default_action_modifiers(view, index)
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
                                    .px_2()
                                    .h(px(36.))
                                    .rounded(px(7.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .bg(rgb(if selected { 0x535353 } else { 0x3b3b3b }))
                                    .hover(|row| row.bg(rgb(0x535353)))
                                    .text_color(rgb(if destructive { 0xff7777 } else { 0xf2f4f8 }))
                                    .when_some(icon, |row, path| row.child(img(path).size(px(16.))))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(item_title),
                                    )
                                    .when_some(shortcut, |row, shortcut| {
                                        row.child(shortcut_badges(&shortcut).flex_shrink_0())
                                    })
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.action_selection = index;
                                            this.status = None;
                                            if let Err(error) = this.submit(cx) {
                                                this.status =
                                                    Some(format!("Action failed: {error}"));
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
                        .bottom(px(8.))
                        .w(px(350.))
                        .max_w_full()
                        .max_h(px(280.))
                        .text_size(px(13.))
                        .px_2()
                        .pb_2()
                        .rounded(px(18.))
                        .border_1()
                        .border_color(rgb(0x454545))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .occlude()
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.action_panel_open = false;
                            cx.notify();
                        }))
                        .bg(rgb(0x3b3b3b))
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
                                        .text_color(rgb(0x9da5b5))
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
                                            .text_color(rgb(0x9da5b5))
                                            .child("No matching actions"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .mt_1()
                                .border_t_1()
                                .border_color(rgb(0x454545))
                                .child(self.action_input.clone()),
                        ),
                )
            } else {
                None
            }
        } else {
            None
        };
        let toast_buttons = self.toast.as_ref().and_then(|toast| {
            let id = toast["id"].as_str()?.to_owned();
            let mut buttons = Vec::new();
            for slot in ["primary", "secondary"] {
                if let Some(title) = toast[format!("{slot}Action")]["title"].as_str() {
                    let toast_id = id.clone();
                    let label = title.to_owned();
                    buttons.push(
                        div().px_2().py_1().bg(rgb(0x313644)).rounded_md()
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.input.read(cx).is_composing()
                    || (this.action_panel_open && this.action_input.read(cx).is_composing()) {
                    return;
                }
                if let Some(popup) = this.dropdown_popup {
                    let handled = match event.keystroke.key.as_str() {
                        "escape" => {
                            this.close_dropdown_popup(cx);
                            true
                        }
                        "enter" => {
                            this.choose_dropdown_popup(cx);
                            true
                        }
                        "up" | "down" => {
                            let count = this.filtered_dropdown_indices(popup, cx).len();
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
                                this.dropdown_popup = Some(match popup {
                                    DropdownPopup::Form { field, .. } => DropdownPopup::Form { field, selected: next },
                                    DropdownPopup::Tag { field, .. } => DropdownPopup::Tag { field, selected: next },
                                    DropdownPopup::Search { .. } => DropdownPopup::Search { selected: next },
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
                if matches!(&this.mode, Mode::ExtensionView { .. })
                    && event.keystroke.modifiers.platform
                    && event.keystroke.key == "k"
                {
                    this.action_panel_open = !this.action_panel_open;
                    if this.action_panel_open {
                        this.action_query.clear();
                        this.action_input.update(cx, |input, cx| input.set_text("", cx));
                        if let Mode::ExtensionView { view, .. } = &this.mode {
                            this.action_panel_scroll.scroll_to_item(action_panel_scroll_index(
                                &extension_actions(view, this.selected),
                                this.action_selection, &this.action_query,
                            ));
                        }
                    }
                    cx.notify();
                    return;
                }
                if let Mode::ExtensionView { view, .. } = &this.mode {
                    if let Some(id) = extension_shortcut_action(view, this.selected, &event.keystroke, this.action_panel_open) {
                        let id = id.to_owned();
                        if let Err(error) = this.submit_extension_shortcut(&id, cx) {
                            this.status = Some(format!("Action failed: {error}"));
                        }
                        cx.notify();
                        return;
                    }
                }
                if this.action_panel_open {
                    if let Mode::ExtensionView { view, .. } = &this.mode {
                        let actions = extension_actions(view, this.selected);
                        let indices = filtered_action_indices(&actions, &this.action_query);
                        match event.keystroke.key.as_str() {
                            "escape" => this.action_panel_open = false,
                            "up" | "down" | "tab" if !indices.is_empty() => {
                                let position = indices.iter().position(|index| *index == this.action_selection).unwrap_or(0);
                                let backwards = event.keystroke.key == "up"
                                    || (event.keystroke.key == "tab" && event.keystroke.modifiers.shift);
                                let next = if backwards { (position + indices.len() - 1) % indices.len() }
                                    else { (position + 1) % indices.len() };
                                this.action_selection = indices[next];
                                this.action_panel_scroll.scroll_to_item(action_panel_scroll_index(
                                    &actions, this.action_selection, &this.action_query));
                            }
                            "enter" if indices.contains(&this.action_selection) => {
                                this.status = None;
                                if let Err(error) = this.submit(cx) {
                                    this.status = Some(format!("Action failed: {error}"));
                                }
                            }
                            _ => {}
                        }
                    }
                    cx.notify();
                    return;
                }
                if matches!(this.mode, Mode::ClipboardHistory) && event.keystroke.modifiers.platform {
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
                        if let Err(error) = this.clipboard_action(action, cx) { this.status = Some(error.to_string()); }
                        cx.notify();
                        return;
                    }
                }
                if event.keystroke.modifiers.platform {
                    if matches!(this.mode, Mode::TextExpansion) {
                        let action = match event.keystroke.key.as_str() { "e" => "enable", "p" => "pause", "enter" => "save", _ => "" };
                        if let Err(error) = this.expansion_action(action, cx) { this.status = Some(error.to_string()); }
                        cx.notify();
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "enter" if matches!(this.mode, Mode::FileSearch) => {
                            if let Some(entry) = this.entries.get(this.selected) {
                                if let Err(error) = Command::new("/usr/bin/open").arg("-R").arg(&entry.target).spawn() {
                                    this.status = Some(format!("Reveal failed: {error}"));
                                }
                            }
                        }
                        "enter" if matches!(&this.mode, Mode::Note { .. } | Mode::Arguments { .. }) || matches!(&this.mode, Mode::ExtensionView { view, .. }
                            if view["kind"] == "form" && view["fields"][this.selected]["kind"] == "textarea") => {
                            this.status = None;
                            if let Err(error) = if matches!(this.mode, Mode::Note { .. }) { this.save_note(cx) }
                                else if matches!(this.mode, Mode::Arguments { .. }) { this.submit_arguments(cx) }
                                else { this.submit(cx) } {
                                this.status = Some(format!("Action failed: {error}"));
                            }
                        }
                        "l" => this.begin_create(EntryKind::Quicklink, cx),
                        "s" => this.begin_create(EntryKind::Snippet, cx),
                        "n" if matches!(this.mode, Mode::Search) => this.begin_note(None, cx),
                        "k" if matches!(this.mode, Mode::Search) => {
                            if let Err(error) = this.begin_snippet_keyword(cx) { this.status = Some(error.to_string()); }
                        }
                        "e" if matches!(this.mode, Mode::Search) => this.begin_edit(cx),
                        "d" if matches!(this.mode, Mode::Search) => this.begin_delete(cx),
                        _ => {}
                    }
                    cx.notify();
                    return;
                }
                match event.keystroke.key.as_str() {
                    "left" | "right" if matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "grid") && !event.keystroke.modifiers.alt => {
                        let count = match &this.mode {
                            Mode::ExtensionView { view, .. } => view["items"].as_array().map_or(0, Vec::len),
                            _ => 0,
                        };
                        let previous = this.selected;
                        this.selected = if event.keystroke.key == "left" {
                            this.selected.saturating_sub(1)
                        } else {
                            (this.selected + 1).min(count.saturating_sub(1))
                        };
                        if this.selected != previous {
                            this.action_selection = 0;
                            this.notify_item_selection();
                        }
                    }
                    "left" | "right" if event.keystroke.modifiers.alt && matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if (view["kind"] == "list" || view["kind"] == "grid")
                            && view["searchBarAccessory"]["options"].is_array()) => {
                        if let Mode::ExtensionView { view, .. } = &this.mode {
                            let dropdown = &view["searchBarAccessory"];
                            if let (Some(options), Some(control)) =
                                (dropdown["options"].as_array(), this.extension_control.as_ref())
                            {
                                if !options.is_empty() {
                                    let selected = options.iter().position(|option| option["value"] == dropdown["value"]);
                                    let next = if event.keystroke.key == "left" {
                                        selected.map_or(0, |index| (index + options.len() - 1) % options.len())
                                    } else {
                                        selected.map_or(0, |index| (index + 1) % options.len())
                                    };
                                    let _ = control.send(serde_json::json!({"type":"dropdown", "value":options[next]["value"]}));
                                }
                            }
                        }
                    }
                    "space" if matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][this.selected]["kind"] == "checkbox") => {
                        if let Mode::ExtensionView { view, .. } = &this.mode {
                            let field = &view["fields"][this.selected];
                            if let (Some(id), Some(control)) = (field["id"].as_str(), this.extension_control.as_ref()) {
                                let _ = control.send(serde_json::json!({"type":"field", "field_id":id, "value":field["value"] != true}));
                            }
                        }
                    }
                    "space" if matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][this.selected]["kind"] == "dropdown") => {
                        let selected = match &this.mode {
                            Mode::ExtensionView { view, .. } => view["fields"][this.selected]["options"]
                                .as_array()
                                .and_then(|options| options.iter().position(|option| option["value"] == view["fields"][this.selected]["value"]))
                                .unwrap_or(0),
                            _ => 0,
                        };
                        this.open_dropdown_popup(DropdownPopup::Form { field: this.selected, selected }, cx);
                    }
                    "space" if matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][this.selected]["kind"] == "tagpicker") => {
                        let selected = this.tag_option_selection;
                        this.open_dropdown_popup(DropdownPopup::Tag { field: this.selected, selected }, cx);
                    }
                    "space" if matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if (view["kind"] == "list" || view["kind"] == "grid")
                            && view["searchBarAccessory"]["options"].is_array()) => {
                        let selected = match &this.mode {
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
                        this.open_dropdown_popup(DropdownPopup::Search { selected }, cx);
                    }
                    "left" | "right" if matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][this.selected]["kind"] == "tagpicker") => {
                        if let Mode::ExtensionView { view, .. } = &this.mode {
                            let count = view["fields"][this.selected]["options"].as_array().map_or(0, Vec::len);
                            if count > 0 {
                                this.tag_option_selection = if event.keystroke.key == "left" {
                                    (this.tag_option_selection + count - 1) % count
                                } else {
                                    (this.tag_option_selection + 1) % count
                                };
                            }
                        }
                    }
                    "space" if matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][this.selected]["kind"] == "filepicker") => {
                        if let Mode::ExtensionView { view, .. } = &this.mode {
                            let field = &view["fields"][this.selected];
                            if let (Some(id), Some(control)) = (field["id"].as_str(), this.extension_control.clone()) {
                                let id = id.to_owned();
                                let options = PathPromptOptions {
                                    files: field["canChooseFiles"] != false,
                                    directories: field["canChooseDirectories"] == true,
                                    multiple: field["allowMultipleSelection"] != false,
                                    prompt: Some("Choose".into()),
                                };
                                let receiver = if field["showHiddenFiles"] == true {
                                    file_picker::prompt_for_paths_with_hidden_files(cx, options)
                                } else {
                                    cx.prompt_for_paths(options)
                                };
                                cx.spawn(async move |this, cx| {
                                    match receiver.await {
                                        Ok(Ok(Some(paths))) => {
                                            let values = paths.iter().map(|path| extension::encode_path(path)).collect::<Vec<_>>();
                                            let _ = control.send(serde_json::json!({"type":"field", "field_id":id, "value":values, "file_picker":true}));
                                        }
                                        Ok(Ok(None)) => {}
                                        result => {
                                            if let Some(this) = this.upgrade() {
                                                let _ = this.update(cx, |launcher, cx| {
                                                    launcher.status = Some(format!("File picker failed: {result:?}"));
                                                    cx.notify();
                                                });
                                            }
                                        }
                                    }
                                }).detach();
                            }
                        }
                    }
                    "enter" if event.keystroke.modifiers.alt && matches!(&this.mode, Mode::ExtensionView { view, .. }
                        if view["kind"] == "form" && view["fields"][this.selected]["kind"] == "date") => {
                        this.open_form_date_picker(cx);
                    }
                    "up" if matches!(this.mode, Mode::Search | Mode::FileSearch | Mode::ClipboardHistory | Mode::ExtensionView { .. }) => {
                        let previous_selection = this.selected;
                        if let Mode::ExtensionView { view, .. } = &this.mode {
                            if view["kind"] == "form" {
                                if let Some(fields) = view["fields"].as_array() {
                                    if let Some(index) = (0..this.selected).rev()
                                        .find(|&index| editable_form_row(&fields[index])) {
                                        this.selected = index;
                                    }
                                }
                            } else if view["kind"] == "grid" {
                                this.selected = grid_row_target(view, this.selected, false);
                            } else {
                                this.selected = this.selected.saturating_sub(1);
                            }
                        } else {
                            this.selected = this.selected.saturating_sub(1);
                        }
                        this.action_selection = 0;
                        this.tag_option_selection = 0;
                        this.show_selected_form_field(cx);
                        this.notify_form_focus();
                        if this.selected != previous_selection { this.notify_item_selection(); }
                    }
                    "down" if matches!(this.mode, Mode::Search | Mode::FileSearch | Mode::ClipboardHistory | Mode::ExtensionView { .. }) => {
                        let previous_selection = this.selected;
                        let count = match &this.mode {
                            Mode::ExtensionView { view, .. } => {
                                if view["kind"] == "form" {
                                    view["fields"].as_array().map_or(0, Vec::len)
                                } else {
                                    view["items"].as_array().map_or(0, Vec::len)
                                }
                            }
                            Mode::ClipboardHistory => this.clipboard_items.len(),
                            _ => this.entries.len(),
                        };
                        if let Mode::ExtensionView { view, .. } = &this.mode {
                            if view["kind"] == "form" {
                                if let Some(fields) = view["fields"].as_array() {
                                    if let Some(index) = (this.selected + 1..fields.len())
                                        .find(|&index| editable_form_row(&fields[index])) {
                                        this.selected = index;
                                    }
                                }
                            } else if view["kind"] == "grid" {
                                this.selected = grid_row_target(view, this.selected, true);
                            } else {
                                this.selected = (this.selected + 1).min(count.saturating_sub(1));
                            }
                        } else {
                            this.selected = (this.selected + 1).min(count.saturating_sub(1));
                        }
                        this.action_selection = 0;
                        this.tag_option_selection = 0;
                        this.show_selected_form_field(cx);
                        this.notify_form_focus();
                        if this.selected != previous_selection { this.notify_item_selection(); }
                        else if let Mode::ExtensionView { view, .. } = &this.mode {
                            if view["kind"] != "form" && count > 0 && this.selected == count - 1 {
                                this.request_load_more();
                            }
                        }
                    }
                    "tab" if matches!(this.mode, Mode::ExtensionView { .. }) => {
                        if let Mode::ExtensionView { view, .. } = &this.mode {
                            let actions = extension_actions(view, this.selected);
                            let count = actions.as_array().map_or(0, Vec::len);
                            if count > 0 {
                                this.action_selection = (this.action_selection + 1) % count;
                            }
                        }
                    }
                    "tab" if matches!(this.mode, Mode::Note { .. }) => {
                        let next = if matches!(this.mode, Mode::Note { field: NoteField::Title, .. }) {
                            NoteField::Body
                        } else { NoteField::Title };
                        this.switch_note_field(next, cx);
                    }
                    "tab" if matches!(this.mode, Mode::Arguments { .. }) => {
                        if let Mode::Arguments { fields, selected, .. } = &this.mode {
                            let next = if event.keystroke.modifiers.shift {
                                (selected + fields.len() - 1) % fields.len()
                            } else { (selected + 1) % fields.len() };
                            this.switch_argument(next, cx);
                        }
                    }
                    "enter" => {
                        if matches!(this.mode, Mode::Note { field: NoteField::Body, .. })
                            || matches!(&this.mode, Mode::ExtensionView { view, .. }
                            if view["kind"] == "form" && view["fields"][this.selected]["kind"] == "textarea") {
                            this.input.update(cx, |input, cx| input.insert_newline(cx));
                        } else {
                            this.status = None;
                            if let Err(error) = this.submit(cx) {
                                this.status = Some(format!("Action failed: {error}"));
                            }
                        }
                    }
                    "escape" => {
                        this.script_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        this.status = None;
                        if matches!(this.mode, Mode::ClipboardHistory) && this.clipboard_confirm_clear {
                            this.clipboard_confirm_clear = false;
                        } else if matches!(this.mode, Mode::ExtensionView { .. }) {
                            if this.extension_depth > 1 || matches!(&this.mode, Mode::ExtensionView { view, .. } if view["submenuOpen"] == true) {
                                if let Some(control) = this.extension_control.as_ref() {
                                    let _ = control.send(serde_json::json!({"type":"pop"}));
                                }
                            } else {
                                if let Some(control) = this.extension_control.take() {
                                    let _ = control.send(serde_json::json!({"type":"close"}));
                                }
                                this.extension_generation += 1;
                                this.close_notification(cx);
                                this.set_mode(Mode::Search, "", "Search apps and commands", cx);
                            }
                        } else if matches!(this.mode, Mode::Search) {
                            cx.hide();
                        } else {
                            this.set_mode(Mode::Search, "", "Search apps and commands", cx);
                        }
                    }
                    _ => {}
                }
                cx.notify();
            }))
            .flex()
            .flex_col()
            .relative()
            .size_full()
            .bg(if matches!(self.mode, Mode::ExtensionView { .. }) { rgba(0x151515dd) } else { rgb(0x20232c) })
            .text_color(rgb(0xf2f4f8))
            .when(list_detail.is_some(), |root| root.child(
                div().absolute().left(gpui::relative(0.38)).top(px(64.)).bottom_0()
                    .w(px(1.)).bg(rgba(0xffffff38))
            ))
            // Views without a visible input still need a focus target for action shortcuts.
            .when(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "detail"
                || (view["kind"] == "form" && !host_text_editable_form_row(&view["fields"][self.selected]))), |root| root.child(
                    div().absolute().size(px(0.)).overflow_hidden().child(self.input.clone())
            ))
            .when(!matches!(&self.mode, Mode::ExtensionView { .. }), |root| root.child(
                div()
                    .px_4()
                    .pt_3()
                    .text_color(rgb(if action_is_destructive { 0xff6b6b } else { 0x9da5b5 }))
                    .text_sm()
                    .child(mode_label.clone()),
            ))
            .child(div().flex().items_center().px_4()
                .when(matches!(&self.mode, Mode::ExtensionView { .. }), |header| header.py_4().child(
                    div().w(px(30.)).h(px(30.)).flex().items_center().cursor_pointer()
                        .child(img(Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg,
                            include_bytes!("../../../extensions/bridge/icons/chevron-left-16.svg").to_vec())))
                            .size(px(24.)).ml(px(-2.)).grayscale(true).opacity(0.75))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                            if this.extension_depth > 1 || matches!(&this.mode, Mode::ExtensionView { view, .. } if view["submenuOpen"] == true) {
                                if let Some(control) = this.extension_control.as_ref() {
                                    let _ = control.send(serde_json::json!({"type":"pop"}));
                                }
                            } else {
                                if let Some(control) = this.extension_control.take() {
                                    let _ = control.send(serde_json::json!({"type":"close"}));
                                }
                                this.extension_generation += 1;
                                this.close_notification(cx);
                                this.set_mode(Mode::Search, "", "Search apps and commands", cx);
                            }
                            cx.notify();
                        }))
                ))
                .when(!matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "list" || view["kind"] == "grid"), |header| header.py_4())
                .when(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "list" || view["kind"] == "grid"), |header| header.h(px(64.)))
                .when(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form" || view["kind"] == "detail"), |header| header.h(px(45.)).py_0())
                .when(!matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form" || view["kind"] == "detail"), |header| header.child(div().flex_1().child(self.input.clone()))))
            .when_some(clipboard_toolbar, |view, row| view.child(row))
            .when_some(expansion_panel, |view, panel| view.child(panel))
            .when_some(dropdown_row, |view, row| view.child(row))
            .children(dropdown_popup_rows)
            .when_some(link_row, |view, row| view.child(row))
            .when(matches!(&self.mode, Mode::ExtensionView { view, .. } if view["xcastStore"] == true), |view| view.child(
                div().px_4().pb_2().text_sm().text_color(rgb(0x9da5b5))
                    .child("Signed catalog · Review trust before installing · No account needed")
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
                            .children(clipboard_rows)
                            .children(note_rows)
                            .children(argument_rows)
                            .children(extension_rows),
                    )
                    .children(list_detail),
            )
            .child(
                div()
                    .px_4()
                    .text_color(rgb(if self.toast.as_ref().is_some_and(|toast| toast["style"] == "FAILURE" || toast["style"] == "failure") { 0xff8b8b } else { 0xc7d5ee }))
                    .text_sm()
                    .child(self.status.clone().unwrap_or_default()),
            )
            .when_some(toast_buttons, |view, buttons| {
                view.child(div().flex().gap_2().px_4().children(buttons))
            })
            .child(
                div()
                    .mt_auto()
                    .px_4()
                    .py_2()
                    .text_color(rgb(0x9da5b5))
                    .text_sm()
                    .when(matches!(&self.mode, Mode::ExtensionView { .. }), |row| row.px_2().text_size(px(12.)).font_weight(gpui::FontWeight::MEDIUM))
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(matches!(&self.mode, Mode::ExtensionView { .. }), |row| row.child(
                        div().flex_1().min_w_0().flex().child(
                            div().max_w(px(300.)).h(px(36.)).flex().items_center().gap_2().px_2().rounded_full()
                                .border_1().border_color(rgb(0x4a4a4a)).bg(rgb(0x383838)).text_color(rgb(0xc7c7c7))
                                .when_some(self.extension_icon.clone(), |pill, path| pill.child(img(path).size(px(18.)).flex_shrink_0()))
                                .child(div().min_w_0().overflow_hidden().text_ellipsis().child(match &self.mode {
                                    Mode::ExtensionView { title, .. } => title.clone(),
                                    _ => mode_label.clone(),
                                }))
                        )
                    ))
                    .when(!matches!(&self.mode, Mode::ExtensionView { .. }), |row| row.child(div().child(action_hint.clone())))
                    .when(matches!(&self.mode, Mode::ExtensionView { .. }), |row| row.child(
                        div().flex().items_center().gap(px(6.)).h(px(36.)).px_3().rounded_full()
                        .border_1().border_color(rgb(0x4a4a4a)).bg(rgb(0x383838))
                        .when_some(action_icon, |row, (path, mask)| {
                            row.child(img(path).size(px(16.))
                                .when(mask == "circle", |image| image.rounded_full())
                                .when(mask == "roundedRectangle", |image| image.rounded_md()))
                        })
                        .child(div().min_w_0().max_w(px(240.)).overflow_hidden().text_ellipsis().font_weight(gpui::FontWeight::SEMIBOLD).text_color(rgb(0xffffff)).child(action_hint.rsplit_once(" · ").map(|(title, _)| title).unwrap_or(&action_hint).to_owned()))
                        .child(shortcut_badges(action_hint.rsplit_once(" · ").map(|(_, keys)| keys).unwrap_or("")))
                        .child(div().w(px(1.)).h(px(20.)).bg(rgb(0x454545)))
                        .child(div().id("footer-actions").flex().items_center().gap_2().py_1().rounded_md().cursor_pointer().text_color(rgb(0xb3b3b3))
                            .hover(|button| button.bg(rgb(0x343434))).child("Actions").child(shortcut_badges("⌘K"))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                this.action_panel_open = !this.action_panel_open;
                                if this.action_panel_open {
                                    this.action_query.clear();
                                    this.action_input.update(cx, |input, cx| input.set_text("", cx));
                                    if let Mode::ExtensionView { view, .. } = &this.mode {
                                        this.action_panel_scroll.scroll_to_item(action_panel_scroll_index(&extension_actions(view, this.selected), this.action_selection, &this.action_query));
                                    }
                                }
                                cx.notify();
                            }))))),
            )
            .when_some(action_panel, |view, panel| view.child(panel))
    }
}

fn scan_apps(store: &Store) -> Result<()> {
    let mut roots = vec![
        std::path::PathBuf::from("/Applications"),
        std::path::PathBuf::from("/System/Applications"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(std::path::PathBuf::from(home).join("Applications"));
    }
    for root in roots {
        if root.exists() {
            scan_app_directory(store, &root, 0)?;
        }
    }
    Ok(())
}

fn scan_app_directory(store: &Store, directory: &Path, depth: usize) -> Result<()> {
    if depth > 3 {
        return Ok(());
    }
    let Ok(items) = std::fs::read_dir(directory) else {
        return Ok(());
    };
    for item in items {
        let Ok(item) = item else { continue };
        let path = item.path();
        if path.extension().is_some_and(|ext| ext == "app") {
            let title = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let target = path.to_string_lossy().into_owned();
            store.upsert(&Entry {
                id: format!("app:{target}"),
                kind: EntryKind::Application,
                title,
                subtitle: "Application".into(),
                target,
            })?;
        } else if path.is_dir() && !path.is_symlink() {
            // Application bundles are terminal: their internal helpers should not appear in search.
            scan_app_directory(store, &path, depth + 1)?;
        }
    }
    Ok(())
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
            "add-link" if args.len() == 3 => {
                let target = &args[2];
                if !(target.starts_with("https://") || target.starts_with("http://")) {
                    bail!("quicklink must start with https:// or http://");
                }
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
                "usage: xcast-desktop [add-link NAME URL | add-snippet NAME TEXT | snippet-keyword ID KEYWORD | text-expansion status|enable|disable|exclude [BUNDLE_ID ...] | add-note TITLE BODY | search QUERY | list | delete ID | sync [enable|disable|status] | sharing publish TEAM_ID LOCAL_ID | sharing list TEAM_ID | sharing import TEAM_ID SHARE_ID | sharing remove TEAM_ID SHARE_ID | sharing sync | login EMAIL < PASSWORD | logout | account | teams | billing TEAM_ID | entitlements TEAM_ID | ai TEAM_ID < PROMPT | diagnostics | script-commands-add FOLDER | extension-add DIRECTORY | extension-run DIRECTORY COMMAND | extension-tool DIRECTORY TOOL JSON | extension-schedule enable|disable DIRECTORY COMMAND]"
            ),
        }
    }
    scan_apps(&store)?;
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
    let initial_target_pid = extension::capture_frontmost_pid();
    clipboard::set_paste_target_pid(initial_target_pid);
    let initial_selected_text = extension::capture_selected_text();
    oauth::start(default_db_path().parent().context("XCast data directory")?)?;
    let application = Application::new();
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
        let hotkey = HotKey::new(Some(Modifiers::ALT), Code::Space);
        let hotkey_manager = GlobalHotKeyManager::new().and_then(|manager| {
            manager.register(hotkey)?;
            Ok(manager)
        });
        let view = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(750.), px(475.)),
                        cx,
                    ))),
                    titlebar: None,
                    window_background: WindowBackgroundAppearance::Blurred,
                    ..Default::default()
                },
                |_, cx| {
                    let input = cx.new(TextInput::new);
                    let action_input = cx.new(|cx| {
                        let mut input = TextInput::new(cx);
                        input.set_compact(true);
                        input.set_placeholder("Search for actions...", cx);
                        input
                    });
                    cx.new(|_cx| {
                        let mut launcher = Launcher {
                            query: String::new(),
                            selected: 0,
                            entries: Vec::new(),
                            status: None,
                            toast: None,
                            notification_window: None,
                            notification_generation: 0,
                            store,
                            input,
                            action_input,
                            action_query: String::new(),
                            action_panel_was_open: false,
                            results_scroll: ScrollHandle::new(),
                            action_panel_scroll: ScrollHandle::new(),
                            mode: Mode::Search,
                            extension_control: None,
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
                            tag_option_selection: 0,
                            dropdown_popup: None,
                            selected_text: initial_selected_text,
                            menu_sessions: HashMap::new(),
                            menu_controls: Arc::new(Mutex::new(HashMap::new())),
                            next_menu_id: 0,
                            image_paths: HashMap::new(),
                            image_pending: HashSet::new(),
                            image_cache_dir: std::env::temp_dir().join(format!(
                                "xcast-images-{}",
                                uuid::Uuid::new_v4()
                            )),
                            currency: currency::Currency::new(default_db_path().with_file_name("currency-rates.json")),
                            file_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                            script_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                            clipboard_watcher: None,
                            clipboard_items: Vec::new(),
                            clipboard_settings: xcast_core::ClipboardSettings::default(),
                            clipboard_confirm_clear: false,
                            clipboard_query: String::new(),
                            text_expander: text_expansion::Expander::default(),
                            pop_to_root_suspended: load_pop_to_root_suspended(
                                &pop_to_root_settings_path(),
                            ),
                        };
                        if let Err(error) = launcher.start_clipboard() { launcher.status = Some(error.to_string()); }
                        if let Err(error) = launcher.text_expander.sync(&launcher.store, &Launcher::expansion_data()) { launcher.status = Some(error.to_string()); }
                        launcher.refresh();
                        launcher
                    })
                },
            )
            .expect("open launcher window");
        let input_entity = view.read(cx).expect("read launcher").input.clone();
        let observer_view = view.clone();
        let shortcut_view = view.entity(cx).expect("read launcher entity");
        let shortcut_window = view;
        let shortcut_input = input_entity.clone();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != shortcut_window.into() || !window.is_window_active() {
                return;
            }
            let composing = shortcut_input.read(cx).is_composing();
            let handled = shortcut_view
                .update(cx, |launcher, cx| {
                    if composing || (launcher.action_panel_open && launcher.action_input.read(cx).is_composing()) {
                        return false;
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
                        launcher.status = Some(format!("Action failed: {error}"));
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
                if let Mode::ExtensionView { view, .. } = &launcher.mode {
                    let actions = extension_actions(view, launcher.selected);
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
                    launcher.query = query;
                    launcher.refresh();
                    launcher.request_currency(cx);
                } else if matches!(launcher.mode, Mode::ClipboardHistory) {
                    if let Err(error) = launcher.refresh_clipboard(&query) { launcher.status = Some(error.to_string()); }
                } else if matches!(launcher.mode, Mode::FileSearch) {
                    launcher.request_files(query, cx);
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
                        } else if view["xcastSaas"].is_string() && view["kind"] == "list" {
                            if composing { return; }
                            crate::saas_ui::filter(view, &query);
                            launcher.selected = 0;
                            launcher.action_selection = 0;
                            launcher.results_scroll.scroll_to_item(0);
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
            if clipboard_view.update(cx, |launcher, _, cx| {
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
                            Ok(true) => { launcher.status = Some(launcher.text_expander.status.clone()); cx.notify(); }
                            Err(error) => { launcher.status = Some(error.to_string()); cx.notify(); }
                            _ => {},
                        }
                    }
                    last_expansion_sync = std::time::Instant::now();
                }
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
            }).is_err() { break; }
          }
        }).detach();
        let hotkey_view = view.clone();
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
                        launcher.status = Some(format!("Launch failed: {error}"));
                        debug_dev_launch(format!("startup launch failed: {error}"));
                    }
                }
            }
            for target in startup_menu_targets {
                if let Err(error) = launcher.start_menu_session(target, None, cx) {
                    launcher.status = Some(format!("Menu bar failed: {error}"));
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
                                        launcher.status = Some(format!("Deeplink failed: {error}"));
                                        cx.notify();
                                    });
                                    cx.activate(true);
                                    window.activate_window();
                                    return None;
                                }
                            };
                            cx.activate(true);
                            window.activate_window();
                            Some(window.prompt(PromptLevel::Info, "Run command from link?",
                                Some(&format!("Run \"{}\" in XCast? Only continue if you trust the source of this link.", entry.title)),
                                &[PromptButton::ok("Run Command"), PromptButton::cancel("Cancel")], cx))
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
                                    Err(error) => { launcher.status = Some(format!("Deeplink failed: {error}")); true }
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
            match hotkey_manager {
                Ok(manager) => {
                    window
                        .spawn(cx, async move |cx| {
                            let _manager = manager;
                            loop {
                                Timer::after(Duration::from_millis(50)).await;
                                while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                                    if event.id == hotkey.id()
                                        && event.state == HotKeyState::Pressed
                                    {
                                        let target_pid = extension::capture_frontmost_pid();
                                        clipboard::set_paste_target_pid(target_pid);
                                        let selected_text = extension::capture_selected_text();
                                        let _ = cx.update(|window, cx| {
                                            let focus = hotkey_view.update(cx, |launcher, _, cx| {
                                                launcher.selected_text = selected_text;
                                                let input = if launcher.action_panel_open { &launcher.action_input } else { &launcher.input };
                                                input.read(cx).focus_handle(cx)
                                            });
                                            cx.activate(true);
                                            window.activate_window();
                                            if let Ok(focus) = focus { window.focus(&focus); }
                                        });
                                    }
                                }
                            }
                        })
                        .detach();
                }
                Err(error) => {
                    launcher.status = Some(format!("⌥ Space shortcut unavailable: {error}"));
                    cx.notify();
                }
            }
        })
        .expect("focus launcher");
        cx.activate(true);
    });
    scheduler_stop.store(true, Ordering::Relaxed);
    Ok(())
}
