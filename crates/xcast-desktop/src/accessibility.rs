//! Native macOS semantics for the GPUI launcher, using the same command paths as keys/clicks.
use super::*;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::ffi::{CStr, CString};
use std::hash::{Hash, Hasher};

const CLIPBOARD_AX_WINDOW: usize = 40;
const EXTENSION_VIEW_AX_WINDOW: usize = 60;
const CLIPBOARD_AX_LABEL_MAX_CHARS: usize = 160;

#[derive(Default)]
struct PublishCache {
    by_window: HashMap<String, Value>,
    launcher_fingerprint: Option<u64>,
}

fn publish_cache() -> &'static Mutex<PublishCache> {
    static CACHE: std::sync::OnceLock<Mutex<PublishCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(PublishCache::default()))
}

unsafe extern "C" {
    fn xcast_ax_prepare_notification();
    fn xcast_ax_prepare_update(window: *const libc::c_char, layout: libc::c_int) -> libc::c_int;
    fn xcast_ax_update(json: *const libc::c_char);
    fn xcast_ax_events() -> *mut libc::c_char;
    fn xcast_ax_frame(
        window: *const libc::c_char,
        id: *const libc::c_char,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        hit_x: f64,
        hit_y: f64,
        hit_width: f64,
        hit_height: f64,
    );
}

pub fn frame(id: impl Into<String>) -> impl IntoElement {
    window_frame("XCast", id)
}

pub fn window_frame(title: &'static str, id: impl Into<String>) -> impl IntoElement {
    let id = CString::new(id.into()).unwrap();
    let title = CString::new(title).unwrap();
    gpui::canvas(
        move |bounds, window, _| {
            let hit = bounds.intersect(&window.content_mask().bounds);
            unsafe {
                xcast_ax_frame(
                    title.as_ptr(),
                    id.as_ptr(),
                    f32::from(bounds.origin.x) as f64,
                    f32::from(bounds.origin.y) as f64,
                    f32::from(bounds.size.width).max(0.) as f64,
                    f32::from(bounds.size.height).max(0.) as f64,
                    f32::from(hit.origin.x) as f64,
                    f32::from(hit.origin.y) as f64,
                    f32::from(hit.size.width).max(0.) as f64,
                    f32::from(hit.size.height).max(0.) as f64,
                );
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
    .top_0()
    .left_0()
}

pub fn prepare_notification() {
    unsafe {
        xcast_ax_prepare_notification();
    }
}

pub fn next_field(fields: &[Value], current: usize, backwards: bool) -> Option<usize> {
    if fields.is_empty() {
        return None;
    }
    (1..=fields.len())
        .map(|step| {
            if backwards {
                (current + fields.len() - step) % fields.len()
            } else {
                (current + step) % fields.len()
            }
        })
        .find(|&index| editable_form_row(&fields[index]))
}

// Controls use the same parser and IDs as their individual rendered hit targets.
pub fn detail_controls(detail: &Value, prefix: &str) -> Vec<Value> {
    let mut nodes = Vec::new();
    let mut add = |id: String, role: &str, label: &str, message: Value| {
        let mut item = node(&id, role, label, "");
        item["press"] = json!(true);
        item["message"] = message;
        nodes.push(item);
    };
    for (block_index, block) in markdown::blocks_cached(detail["markdown"].as_str().unwrap_or(""))
        .iter()
        .enumerate()
    {
        if let markdown::BlockKind::TableHeader(cells) | markdown::BlockKind::TableRow(cells) =
            &block.kind
        {
            for (cell_index, links) in block.table_links.iter().enumerate() {
                for (index, link) in links.iter().enumerate() {
                    add(
                        format!("{prefix}:table:{block_index}:{cell_index}:{index}"),
                        "AXLink",
                        &cells[cell_index][link.start..link.end],
                        json!({"type":"metadata_link", "target":link.target}),
                    );
                }
            }
        } else {
            for (index, link) in block.links.iter().enumerate() {
                add(
                    format!("{prefix}:link:{block_index}:{index}"),
                    "AXLink",
                    &block.text[link.start..link.end],
                    json!({"type":"metadata_link", "target":link.target}),
                );
            }
        }
    }
    for (row_index, row) in detail["metadata"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if row["kind"] == "link" {
            add(
                format!("{prefix}:metadata:{row_index}"),
                "AXLink",
                &format!("{}: {}", text(&row["title"]), text(&row["text"])),
                json!({"type":"metadata_link", "target":row["target"]}),
            );
        } else if row["kind"] == "tags" {
            for (index, tag) in row["tag_items"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                if let Some(action) = tag["action"].as_str() {
                    add(
                        format!("{prefix}:tag:{row_index}:{index}"),
                        "AXButton",
                        &text(&tag["text"]),
                        json!({"type":"action", "action_id":action}),
                    );
                }
            }
        }
    }
    nodes
}

pub fn view_controls(view: &Value, selected: usize) -> Vec<Value> {
    if view["kind"] == "detail" {
        detail_controls(view, "detail-control")
    } else if view["kind"] == "list" && view["isShowingDetail"] == true {
        detail_controls(&view["items"][selected]["detail"], "item-detail-control")
    } else if view["kind"] == "form" {
        view["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(_, field)| field["kind"] == "textarea" && field["enableMarkdown"] == true)
            .flat_map(|(index, field)| {
                detail_controls(
                    &json!({"markdown":field["value"]}),
                    &format!("preview-control:{index}"),
                )
            })
            .collect()
    } else {
        Vec::new()
    }
}

pub fn tab_order(view: &Value, selected: usize) -> Vec<String> {
    let controls = view_controls(view, selected);
    tab_order_with_controls(view, &controls)
}

pub fn tab_order_with_controls(view: &Value, controls: &[Value]) -> Vec<String> {
    let mut order = Vec::new();
    if view["kind"] == "form" {
        for (index, field) in view["fields"].as_array().into_iter().flatten().enumerate() {
            if editable_form_row(field) {
                order.push(format!("field:{index}"));
                let prefix = format!("preview-control:{index}:");
                order.extend(
                    controls
                        .iter()
                        .filter_map(|node| node["id"].as_str())
                        .filter(|id| id.starts_with(&prefix))
                        .map(str::to_owned),
                );
            }
        }
    } else {
        if view["kind"] != "detail" {
            order.push("input".into());
        }
        order.extend(
            controls
                .iter()
                .filter_map(|node| node["id"].as_str())
                .map(str::to_owned),
        );
    }
    if view["searchBarAccessory"]["options"].is_array() {
        order.push("search-options".into());
    }
    if view["searchBarAccessory"]["text"].is_string() {
        order.push("form-link".into());
    }
    if view["pagination"]["hasMore"] == true {
        order.push("load-more".into());
    }
    order
}

pub fn control(id: String, focus: Option<&str>, scroll: &ScrollHandle) -> gpui::Div {
    let focused = focus == Some(id.as_str());
    let scroll = scroll.clone();
    div()
        .relative()
        .when(focused, |view| view.bg(rgb(0x384864)))
        .child(frame(id))
        .child(
            gpui::canvas(
                move |bounds, window, _| {
                    if focused {
                        let viewport = scroll.bounds();
                        let delta = if bounds.top() < viewport.top() {
                            viewport.top() - bounds.top()
                        } else if bounds.bottom() > viewport.bottom() {
                            viewport.bottom() - bounds.bottom()
                        } else {
                            px(0.)
                        };
                        if delta != px(0.) {
                            let scroll = scroll.clone();
                            let mut offset = scroll.offset();
                            offset.y += delta;
                            window.on_next_frame(move |window, cx| {
                                scroll.set_offset(offset);
                                window.refresh();
                                cx.refresh_windows();
                            });
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
}

fn node(id: &str, role: &str, label: &str, value: &str) -> Value {
    json!({"id":id, "role":role, "label":label, "value":value})
}

fn accepts_scene(
    event: &Value,
    current: &str,
    focus_transition: Option<(&str, &str, &str)>,
) -> bool {
    event["scene"] == current
        || focus_transition.is_some_and(|(old, new, id)| {
            event["scene"] == old
                && current == new
                && event["id"] == id
                && matches!(event["action"].as_str(), Some("set" | "selection"))
        })
}

fn should_publish_snapshot(
    cache: &mut HashMap<String, Value>,
    window_name: &str,
    snapshot: &Value,
    host_attached: bool,
) -> bool {
    if host_attached && cache.get(window_name).is_some_and(|prev| prev == snapshot) {
        return false;
    }
    cache.insert(window_name.to_owned(), snapshot.clone());
    true
}

fn publish_prepared(
    window_name: &str,
    prepare_status: libc::c_int,
    mut state: Value,
    launcher_fingerprint: Option<u64>,
) {
    if prepare_status == 0 {
        return;
    }
    let layout = state.as_object_mut().and_then(|obj| obj.remove("layout"));
    let host_attached = prepare_status == 1;
    let needs_ffi = {
        let mut guard = publish_cache().lock().unwrap();
        let changed = should_publish_snapshot(&mut guard.by_window, window_name, &state, host_attached);
        if window_name == "XCast" {
            guard.launcher_fingerprint = launcher_fingerprint;
        }
        changed
    };
    if !needs_ffi {
        return;
    }
    if let Some(layout) = layout {
        if let Some(obj) = state.as_object_mut() {
            obj.insert("layout".into(), layout);
        }
    }
    if let Ok(json) = CString::new(state.to_string()) {
        unsafe {
            xcast_ax_update(json.as_ptr());
        }
    }
}

pub fn publish(state: Value) {
    let Some(window_name) = state["window"].as_str().map(str::to_owned) else {
        return;
    };
    let Ok(window_cstr) = CString::new(window_name.as_str()) else {
        return;
    };
    let layout_flag = if state.get("layout").and_then(Value::as_bool) == Some(false) {
        0
    } else {
        1
    };
    let prepare_status = unsafe { xcast_ax_prepare_update(window_cstr.as_ptr(), layout_flag) };
    publish_prepared(&window_name, prepare_status, state, None);
}

fn bounded_ax_indices(total: usize, selected: usize, limit: usize) -> Vec<usize> {
    if total == 0 || limit == 0 {
        return Vec::new();
    }
    if total <= limit {
        return (0..total).collect();
    }
    let clamped = selected.min(total - 1);
    let range = visible_entry_range(total, clamped, limit);
    let mut indices = Vec::with_capacity(limit + 1);
    if range.start > 0 {
        indices.push(0);
    }
    indices.extend(range);
    indices
}

fn compact_preview(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    let mut count = 0usize;
    for ch in raw.trim().chars() {
        let ch = if matches!(ch, '\n' | '\r' | '\t') {
            ' '
        } else {
            ch
        };
        if ch == ' ' {
            if prev_space {
                continue;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
        if count >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
        count += 1;
    }
    out
}

fn clipboard_ax_label(entry: &xcast_core::ClipboardItem) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(4);
    if let Some(title) = entry.title.as_deref() {
        let preview = compact_preview(title, 80);
        if !preview.is_empty() {
            parts.push(preview);
        }
    }
    let body = if entry.is_file() {
        let first = entry
            .file_paths
            .first()
            .map(String::as_str)
            .or(entry.file_path.as_deref())
            .unwrap_or("File");
        let preview = compact_preview(first, 120);
        if entry.file_paths.len() > 1 {
            format!("{preview} (+{} files)", entry.file_paths.len() - 1)
        } else {
            preview
        }
    } else if entry.is_image() {
        let mut label = crate::i18n::text("Image");
        if let Some(ocr) = entry.ocr_text.as_deref() {
            let preview = compact_preview(ocr, 80);
            if !preview.is_empty() {
                label.push_str(": ");
                label.push_str(&preview);
            }
        }
        label
    } else if let Some(text_value) = entry.text.as_deref() {
        let preview = compact_preview(text_value, CLIPBOARD_AX_LABEL_MAX_CHARS);
        if !preview.is_empty() {
            preview
        } else if entry.html.as_deref().is_some_and(|h| !h.is_empty()) {
            "HTML".into()
        } else {
            crate::i18n::text("Clipboard item")
        }
    } else if entry.html.as_deref().is_some_and(|h| !h.is_empty()) {
        "HTML".into()
    } else {
        crate::i18n::text("Clipboard item")
    };
    if !body.is_empty() && parts.first().map(String::as_str) != Some(body.as_str()) {
        parts.push(body);
    }
    if entry.pinned {
        parts.push(crate::i18n::text("Pinned"));
    }
    if let Some(app) = entry.source_app.as_deref() {
        let preview = compact_preview(app, 40);
        if !preview.is_empty() {
            parts.push(preview);
        }
    }
    parts.join(", ")
}

fn hash_str_bounded<H: Hasher>(value: &str, max_bytes: usize, hasher: &mut H) {
    value.len().hash(hasher);
    if value.len() <= max_bytes {
        value.hash(hasher);
    } else {
        let head = max_bytes / 2;
        let tail = max_bytes - head;
        value.as_bytes()[..head].hash(hasher);
        value.as_bytes()[value.len() - tail..].hash(hasher);
    }
}

fn hash_json_value<H: Hasher>(value: &Value, hasher: &mut H) {
    match value {
        Value::Null => 0u8.hash(hasher),
        Value::Bool(b) => {
            1u8.hash(hasher);
            b.hash(hasher);
        }
        Value::Number(n) => {
            2u8.hash(hasher);
            if let Some(i) = n.as_i64() {
                0u8.hash(hasher);
                i.hash(hasher);
            } else if let Some(u) = n.as_u64() {
                1u8.hash(hasher);
                u.hash(hasher);
            } else if let Some(f) = n.as_f64() {
                2u8.hash(hasher);
                f.to_bits().hash(hasher);
            }
        }
        Value::String(s) => {
            3u8.hash(hasher);
            s.hash(hasher);
        }
        Value::Array(items) => {
            4u8.hash(hasher);
            items.len().hash(hasher);
            for item in items {
                hash_json_value(item, hasher);
            }
        }
        Value::Object(map) => {
            5u8.hash(hasher);
            map.len().hash(hasher);
            for (k, v) in map {
                k.hash(hasher);
                hash_json_value(v, hasher);
            }
        }
    }
}

fn hash_clipboard_item_summary<H: Hasher>(item: &xcast_core::ClipboardItem, hasher: &mut H) {
    item.id.hash(hasher);
    item.captured_at.hash(hasher);
    item.pinned.hash(hasher);
    item.title.hash(hasher);
    item.source_app.hash(hasher);
    item.file_path.hash(hasher);
    item.file_paths.len().hash(hasher);
    if let Some(first) = item.file_paths.first() {
        first.hash(hasher);
    }
    item.image_path.hash(hasher);
    item.png_base64.as_deref().map(str::len).hash(hasher);
    item.html.as_deref().map(str::len).hash(hasher);
    if let Some(text_value) = item.text.as_deref() {
        1u8.hash(hasher);
        hash_str_bounded(text_value, 1024, hasher);
    } else {
        0u8.hash(hasher);
    }
    if let Some(ocr) = item.ocr_text.as_deref() {
        1u8.hash(hasher);
        hash_str_bounded(ocr, 512, hasher);
    } else {
        0u8.hash(hasher);
    }
}

fn hash_clipboard_scene<H: Hasher>(
    items: &[xcast_core::ClipboardItem],
    selected: usize,
    hasher: &mut H,
) {
    items.len().hash(hasher);
    if let Some(first) = items.first() {
        hash_clipboard_item_summary(first, hasher);
    }
    if let Some(last) = items.last() {
        hash_clipboard_item_summary(last, hasher);
    }
    for index in bounded_ax_indices(items.len(), selected, CLIPBOARD_AX_WINDOW) {
        index.hash(hasher);
        hash_clipboard_item_summary(&items[index], hasher);
    }
}

fn hash_action_list_summary<H: Hasher>(actions: &Value, hasher: &mut H) {
    if let Some(list) = actions.as_array() {
        list.len().hash(hasher);
        for action in list {
            action["id"].as_str().hash(hasher);
            action["title"].as_str().hash(hasher);
        }
    } else {
        0usize.hash(hasher);
    }
}

fn hash_extension_view_scene<H: Hasher>(
    generation: u64,
    title: &str,
    view: &Value,
    selected: usize,
    hasher: &mut H,
) {
    generation.hash(hasher);
    title.hash(hasher);
    view["kind"].as_str().hash(hasher);
    view["isLoading"].as_bool().hash(hasher);
    view["isShowingDetail"].as_bool().hash(hasher);
    view["empty"].as_str().hash(hasher);
    view["emptyDescription"].as_str().hash(hasher);
    view["pagination"]["hasMore"].as_bool().hash(hasher);
    hash_json_value(&view["searchBarAccessory"], hasher);
    view["markdown"].as_str().hash(hasher);
    hash_json_value(&view["metadata"], hasher);
    hash_action_list_summary(&view["actions"], hasher);
    if view["kind"] == "form" {
        if let Some(fields) = view["fields"].as_array() {
            fields.len().hash(hasher);
            for field in fields {
                hash_json_value(field, hasher);
            }
        }
    } else if let Some(items) = view["items"].as_array() {
        items.len().hash(hasher);
        if let Some(last) = items.last() {
            last["id"].as_str().hash(hasher);
            last["title"].as_str().hash(hasher);
        }
        for index in bounded_ax_indices(items.len(), selected, EXTENSION_VIEW_AX_WINDOW) {
            let entry = &items[index];
            index.hash(hasher);
            entry["id"].as_str().hash(hasher);
            hash_json_value(&entry["title"], hasher);
            hash_json_value(&entry["subtitle"], hasher);
            hash_json_value(&entry["accessories"], hasher);
            hash_json_value(&entry["sectionTitle"], hasher);
        }
        if let Some(active) = items.get(selected) {
            hash_json_value(&active["detail"], hasher);
            hash_action_list_summary(&active["actions"], hasher);
        }
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(value) => value.clone(),
        Value::Array(values) => values.iter().map(text).collect::<Vec<_>>().join(", "),
        Value::Object(values) => values
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "id" | "icon" | "color" | "target"))
            .map(|(_, value)| text(value))
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        _ => value.to_string(),
    }
}

// Focus remains valid across value updates only while the target field and session remain the same.
fn field_focus_scene(generation: u64, title: &str, view: &Value, modal_open: bool, id: &str) -> Option<String> {
    let index = id.strip_prefix("field:")?.parse::<usize>().ok()?;
    if view["kind"] != "form" || modal_open { return None; }
    let mut field = view["fields"].get(index)?.clone();
    if !editable_form_row(&field) { return None; }
    field.as_object_mut()?.remove("value");
    let mut hash = DefaultHasher::new();
    (generation, title, index, field.to_string()).hash(&mut hash);
    Some(hash.finish().to_string())
}

impl Launcher {
    fn ax_field_focus_scene(&self, id: &str) -> Option<String> {
        let Mode::ExtensionView { title, view } = &self.mode else { return None; };
        field_focus_scene(self.extension_generation, title, view, self.action_panel_open || self.dropdown_popup.is_some(), id)
    }

    fn ax_scene(&self) -> String {
        // Index-based actions must expire when content or filtered option positions change.
        let mut hash = DefaultHasher::new();
        match &self.mode {
            Mode::ExtensionView { title, view } => {
                0u8.hash(&mut hash);
                hash_extension_view_scene(
                    self.extension_generation,
                    title,
                    view,
                    self.selected,
                    &mut hash,
                );
            }
            Mode::ClipboardHistory => {
                1u8.hash(&mut hash);
                hash_clipboard_scene(&self.clipboard_items, self.selected, &mut hash);
            }
            Mode::Arguments {
                entry,
                fields,
                selected,
                ..
            } => {
                2u8.hash(&mut hash);
                entry.id.hash(&mut hash);
                selected.hash(&mut hash);
                fields[*selected].options.hash(&mut hash);
            }
            _ => {
                3u8.hash(&mut hash);
                std::mem::discriminant(&self.mode).hash(&mut hash);
            }
        }
        (
            self.selected,
            self.dropdown_popup.is_some(),
            &self.query,
            self.action_panel_open,
            &self.action_query,
        )
            .hash(&mut hash);
        hash.finish().to_string()
    }

    fn ax_state_fingerprint(&self, heading: &str, scene: &str, cx: &Context<Self>) -> u64 {
        let mut hash = DefaultHasher::new();
        heading.hash(&mut hash);
        scene.hash(&mut hash);
        std::mem::discriminant(&crate::i18n::emoji_locale()).hash(&mut hash);
        self.ax_focus.hash(&mut hash);
        self.status.hash(&mut hash);
        self.remote_permission.hash(&mut hash);
        if let Some(toast) = &self.toast {
            1u8.hash(&mut hash);
            hash_json_value(toast, &mut hash);
        } else {
            0u8.hash(&mut hash);
        }
        let main_input = self.input.read(cx);
        main_input.accessible_value().hash(&mut hash);
        main_input.text().hash(&mut hash);
        main_input.accessible_editable().hash(&mut hash);
        main_input.accessible_masked().hash(&mut hash);
        main_input.accessible_selection().hash(&mut hash);
        main_input.inline_emoji_selected().hash(&mut hash);
        for (value, name) in main_input.inline_emoji_items() {
            value.hash(&mut hash);
            name.hash(&mut hash);
        }
        if self.action_panel_open {
            1u8.hash(&mut hash);
            self.action_selection.hash(&mut hash);
            let action_input = self.action_input.read(cx);
            action_input.accessible_value().hash(&mut hash);
            action_input.accessible_editable().hash(&mut hash);
            action_input.accessible_masked().hash(&mut hash);
            action_input.accessible_selection().hash(&mut hash);
            let actions = self.current_actions();
            let filtered = filtered_action_indices(&actions, &self.action_query);
            filtered.len().hash(&mut hash);
            for index in filtered {
                index.hash(&mut hash);
                hash_json_value(&actions[index]["title"], &mut hash);
            }
        } else {
            0u8.hash(&mut hash);
        }
        if let Some(popup) = self.dropdown_popup {
            1u8.hash(&mut hash);
            match popup {
                DropdownPopup::Form { field, selected } => {
                    0u8.hash(&mut hash);
                    field.hash(&mut hash);
                    selected.hash(&mut hash);
                }
                DropdownPopup::Tag { field, selected } => {
                    1u8.hash(&mut hash);
                    field.hash(&mut hash);
                    selected.hash(&mut hash);
                }
                DropdownPopup::Search { selected } => {
                    2u8.hash(&mut hash);
                    selected.hash(&mut hash);
                }
            }
            if let Some(options) = self.dropdown_options(popup) {
                for index in self.filtered_dropdown_indices(popup, cx) {
                    index.hash(&mut hash);
                    hash_json_value(&options[index]["title"], &mut hash);
                    hash_json_value(&options[index]["value"], &mut hash);
                }
            }
        } else {
            0u8.hash(&mut hash);
        }
        match &self.mode {
            Mode::Search | Mode::FileSearch | Mode::EmojiSearch => {
                let visible = self.visible_entry_range();
                self.entries.len().hash(&mut hash);
                visible.start.hash(&mut hash);
                visible.end.hash(&mut hash);
                let is_emoji = matches!(self.mode, Mode::EmojiSearch);
                for entry in &self.entries[visible] {
                    entry.id.hash(&mut hash);
                    entry.title.hash(&mut hash);
                    entry.subtitle.hash(&mut hash);
                    if is_emoji {
                        self.emoji_preferences
                            .favorites
                            .contains(&entry.target)
                            .hash(&mut hash);
                    }
                }
                if is_emoji {
                    self.emoji_ai_mode.hash(&mut hash);
                    self.emoji_local_count.hash(&mut hash);
                    self.emoji_ai.loading().hash(&mut hash);
                    self.emoji_loading_selected().hash(&mut hash);
                    self.emoji_category.hash(&mut hash);
                    self.emoji_preferences.grid_columns.hash(&mut hash);
                    self.emoji_preferences.ai_results.hash(&mut hash);
                    self.emoji_preferences.save_ai_keywords.hash(&mut hash);
                }
            }
            Mode::Note {
                title, body, field, ..
            } => {
                title.hash(&mut hash);
                body.hash(&mut hash);
                std::mem::discriminant(field).hash(&mut hash);
            }
            Mode::Arguments {
                fields,
                values,
                selected,
                ..
            } => {
                selected.hash(&mut hash);
                fields.len().hash(&mut hash);
                for field in fields {
                    field.name.hash(&mut hash);
                    field.options.hash(&mut hash);
                }
                values.hash(&mut hash);
            }
            // ClipboardHistory, ExtensionView, TextExpansion, and other modes are captured by `scene`.
            _ => {}
        }
        hash.finish()
    }

    pub(super) fn update_accessibility(&self, heading: &str, layout: bool, cx: &Context<Self>) {
        let prepare_status =
            unsafe { xcast_ax_prepare_update(c"XCast".as_ptr(), libc::c_int::from(layout)) };
        if prepare_status == 0 {
            return;
        }
        let scene = self.ax_scene();
        let fingerprint = self.ax_state_fingerprint(heading, &scene, cx);
        if prepare_status == 1
            && publish_cache().lock().unwrap().launcher_fingerprint == Some(fingerprint)
        {
            return;
        }
        let mut nodes = vec![node("heading", "AXStaticText", heading, "")];
        let form = matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "form");
        let detail =
            matches!(&self.mode, Mode::ExtensionView { view, .. } if view["kind"] == "detail");
        let mut focus = if detail && !self.action_panel_open { "heading" } else { "input" }.to_string();
        if (!form && !detail && !matches!(self.mode, Mode::Note { .. } | Mode::Arguments { .. }))
            || self.dropdown_popup.is_some()
            || self.action_panel_open
        {
            let input = if self.action_panel_open {
                self.action_input.read(cx)
            } else {
                self.input.read(cx)
            };
            let mut field = node(
                "input",
                "AXTextField",
                &if self.action_panel_open {
                    crate::i18n::text("Filter actions")
                } else if self.dropdown_popup.is_some() {
                    crate::i18n::text("Filter options")
                } else {
                    heading.to_owned()
                },
                input.accessible_value().as_str(),
            );
            field["editable"] = json!(input.accessible_editable());
            if input.accessible_masked() {
                field["secure"] = json!(true);
            }
            let (start, length) = input.accessible_selection();
            field["selectionStart"] = json!(start);
            field["selectionLength"] = json!(length);
            nodes.push(field);
        }
        if let Some(popup) = self.dropdown_popup {
            let selected = match popup {
                DropdownPopup::Form { selected, .. }
                | DropdownPopup::Tag { selected, .. }
                | DropdownPopup::Search { selected } => selected,
            };
            for (position, index) in self
                .filtered_dropdown_indices(popup, cx)
                .into_iter()
                .enumerate()
            {
                let option = &self.dropdown_options(popup).unwrap()[index];
                let id = format!("option:{position}");
                let mut item = node(
                    &id,
                    "AXButton",
                    &text(&option["title"]),
                    &text(&option["value"]),
                );
                item["press"] = json!(true);
                item["selected"] = json!(selected == position);
                nodes.push(item);
            }
        } else if self.action_panel_open {
            {
                let actions = self.current_actions();
                for index in filtered_action_indices(&actions, &self.action_query) {
                    let id = format!("action:{index}");
                    let mut item = node(&id, "AXButton", &text(&actions[index]["title"]), "");
                    item["press"] = json!(true);
                    item["selected"] = json!(self.action_selection == index);
                    nodes.push(item);
                }
            }
        } else {
            match &self.mode {
                Mode::Search | Mode::FileSearch | Mode::EmojiSearch => {
                    let visible = self.visible_entry_range();
                    for (offset, entry) in self.entries[visible.clone()].iter().enumerate() {
                        let index = visible.start + offset;
                        let id = format!("entry:{}", entry.id);
                        let subtitle = crate::i18n::entry_subtitle(entry);
                        let description = if matches!(self.mode, Mode::EmojiSearch) && self.emoji_preferences.favorites.contains(&entry.target) { format!("{} · {}", subtitle, crate::i18n::text("Pinned")) } else { subtitle };
                        let mut item = node(&id, "AXButton", &crate::i18n::entry_title(entry), &description);
                        item["press"] = json!(true);
                        item["selected"] = json!(index == self.selected);
                        nodes.push(item);
                    }
                }
                Mode::ClipboardHistory => {
                    for index in bounded_ax_indices(
                        self.clipboard_items.len(),
                        self.selected,
                        CLIPBOARD_AX_WINDOW,
                    ) {
                        let entry = &self.clipboard_items[index];
                        let id = format!("clipboard:{index}");
                        let mut item = node(&id, "AXButton", &clipboard_ax_label(entry), "");
                        item["press"] = json!(true);
                        item["selected"] = json!(index == self.selected);
                        nodes.push(item);
                    }
                    for (id, label) in [
                        ("paste", "Paste"),
                        ("copy", "Copy"),
                        ("pin", "Pin or unpin"),
                        ("delete", "Delete clipboard item"),
                        ("clear", "Clear clipboard history"),
                        ("toggle", "Enable or disable clipboard history"),
                        ("retention", "Change clipboard retention"),
                    ] {
                        let mut item =
                            node(&format!("clipboard-action:{id}"), "AXButton", &crate::i18n::text(label), "");
                        item["press"] = json!(true);
                        nodes.push(item);
                    }
                }
                Mode::ExtensionView { view, .. } => {
                    if view["isLoading"] == true {
                        nodes.push(node("loading", "AXStaticText", &crate::i18n::text("Loading"), ""));
                    }
                    if view["kind"] == "form" {
                        for (index, field) in
                            view["fields"].as_array().into_iter().flatten().enumerate()
                        {
                            let id = format!("field:{index}");
                            let kind = field["kind"].as_str().unwrap_or("");
                            let editable = host_text_editable_form_row(field);
                            let role = match kind {
                                "checkbox" => "AXCheckBox",
                                "dropdown" | "tagpicker" | "filepicker" => "AXPopUpButton",
                                "textarea" => "AXTextArea",
                                "description" | "separator" => "AXStaticText",
                                _ => "AXTextField",
                            };
                            let value = if kind == "password" {
                                "••••".into()
                            } else if index == self.selected && editable {
                                self.input.read(cx).text().to_owned()
                            } else if kind == "description" {
                                text(&field["text"])
                            } else if kind == "dropdown" {
                                field["options"].as_array()
                                    .and_then(|options| options.iter().find(|option| option["value"] == field["value"]))
                                    .and_then(|option| option["title"].as_str())
                                    .map(ToOwned::to_owned)
                                    .unwrap_or_else(|| text(&field["value"]))
                            } else {
                                text(&field["value"])
                            };
                            let mut item = node(&id, role, &text(&field["title"]), &value);
                            if kind == "checkbox" {
                                item["value"] = json!(i32::from(field["value"] == true));
                            }
                            item["editable"] = json!(editable);
                            item["press"] = json!(editable_form_row(field) && !editable);
                            item["help"] = json!([
                                text(&field["description"]),
                                text(&field["error"]),
                                text(&field["placeholder"])
                            ]
                            .join(". "));
                            if kind == "password" {
                                item["secure"] = json!(true);
                            }
                            if index == self.selected {
                                focus = id.clone();
                                let (start, length) = self.input.read(cx).accessible_selection();
                                item["selectionStart"] = json!(start);
                                item["selectionLength"] = json!(length);
                            }
                            nodes.push(item);
                            if kind == "date" {
                                let mut picker = node(
                                    &format!("date:{index}"),
                                    "AXButton",
                                    &format!("Choose {}", text(&field["title"])),
                                    "",
                                );
                                picker["press"] = json!(true);
                                nodes.push(picker);
                            }
                        }
                    } else if let Some(items) = view["items"].as_array() {
                        for index in bounded_ax_indices(
                            items.len(),
                            self.selected,
                            EXTENSION_VIEW_AX_WINDOW,
                        ) {
                            let entry = &items[index];
                            let id = format!("item:{index}");
                            let mut item = node(
                                &id,
                                "AXButton",
                                &text(&entry["title"]),
                                &[
                                    text(&entry["subtitle"]),
                                    text(&entry["accessories"]),
                                    text(&entry["sectionTitle"]),
                                ]
                                .join(". "),
                            );
                            item["press"] = json!(true);
                            item["selected"] = json!(index == self.selected);
                            nodes.push(item);
                        }
                        if items.is_empty() {
                            nodes.push(node(
                                "empty",
                                "AXStaticText",
                                view["empty"].as_str().unwrap_or("No results"),
                                &text(&view["emptyDescription"]),
                            ));
                        }
                    }
                    for (id, content) in [
                        ("detail", text(&view["markdown"])),
                        ("metadata", text(&view["metadata"])),
                    ] {
                        if !content.is_empty() {
                            nodes.push(node(id, "AXStaticText", &content, ""));
                        }
                    }
                    if let Some(detail) = view["items"]
                        .get(self.selected)
                        .and_then(|item| item.get("detail"))
                    {
                        nodes.push(node("item-detail", "AXStaticText", &text(detail), ""));
                    }
                    if view["searchBarAccessory"]["options"].is_array() {
                        let mut item = node(
                            "search-options",
                            "AXPopUpButton",
                            &text(&view["searchBarAccessory"]["tooltip"]),
                            &text(&view["searchBarAccessory"]["value"]),
                        );
                        item["press"] = json!(true);
                        nodes.push(item);
                    }
                    if let Some(label) = view["searchBarAccessory"]["text"].as_str() {
                        let mut item = node("form-link", "AXLink", label, "");
                        item["press"] = json!(true);
                        nodes.push(item);
                    }
                    if view["pagination"]["hasMore"] == true {
                        let mut item = node("load-more", "AXButton", &crate::i18n::text("Load more results"), "");
                        item["press"] = json!(true);
                        nodes.push(item);
                    }
                    nodes.extend(view_controls(view, self.selected));
                }
                Mode::TextExpansion => {
                    for (id, label) in [
                        ("grant", "Grant Text Expansion permissions"),
                        ("enable", "Enable or disable Text Expansion"),
                        ("pause", "Pause or resume Text Expansion"),
                        ("save", "Save excluded applications"),
                    ] {
                        let mut item = node(&format!("expansion:{id}"), "AXButton", &crate::i18n::text(label), "");
                        item["press"] = json!(true);
                        nodes.push(item);
                    }
                }
                Mode::Note {
                    title, body, field, ..
                } => {
                    for (id, label, saved, selected) in [
                        ("note:title", "Title", title, *field == NoteField::Title),
                        ("note:body", "Body", body, *field == NoteField::Body),
                    ] {
                        let mut item = node(
                            id,
                            if id == "note:body" {
                                "AXTextArea"
                            } else {
                                "AXTextField"
                            },
                            label,
                            if selected {
                                self.input.read(cx).text()
                            } else {
                                saved
                            },
                        );
                        item["editable"] = json!(true);
                        if selected {
                            focus = id.into();
                        }
                        nodes.push(item);
                    }
                }
                Mode::Arguments {
                    fields,
                    values,
                    selected,
                    ..
                } => {
                    for (index, field) in fields.iter().enumerate() {
                        let id = format!("argument:{index}");
                        let mut item = node(
                            &id,
                            "AXTextField",
                            &if field.options.is_empty() { field.name.clone() } else { format!("{}: use up or down to choose, backspace to clear", field.name) },
                            if index == *selected {
                                self.input.read(cx).text()
                            } else {
                                &values[index]
                            },
                        );
                        item["editable"] = json!(field.options.is_empty());
                        if index == *selected {
                            focus = id;
                        }
                        nodes.push(item);
                    }
                    let current = self.input.read(cx).text();
                    for (index, option) in fields[*selected].options.iter().enumerate() {
                        let mut item = node(&format!("argument-option:{index}"), "AXButton", option, option);
                        item["press"] = json!(true);
                        item["selected"] = json!(option == current);
                        nodes.push(item);
                    }
                }
                _ => {}
            }
        }
        if let Some(status) = &self.status {
            nodes.push(node("status", "AXStaticText", &crate::i18n::text(status), ""));
        }
        if let Some(permission) = &self.remote_permission {
            nodes.push(node("extension-permission", "AXStaticText", permission, ""));
            let mut end = node("end-extension", "AXButton", &crate::i18n::text("End Extension"), "");
            end["press"] = json!(true);
            nodes.push(end);
        }
        if let Some(toast) = &self.toast {
            nodes.push(node(
                "toast",
                "AXStaticText",
                &format!("{}. {}", text(&toast["title"]), text(&toast["message"])),
                "",
            ));
            for slot in ["primary", "secondary"] {
                if let Some(label) = toast[format!("{slot}Action")]["title"].as_str() {
                    let mut item = node(&format!("toast:{slot}"), "AXButton", &crate::i18n::text(label), "");
                    item["press"] = json!(true);
                    nodes.push(item);
                }
            }
        }
        if matches!(self.mode, Mode::EmojiSearch) && !self.action_panel_open && self.emoji_ai_mode {
            if self.emoji_local_count > 0 {
                nodes.push(node("emoji-results-heading", "AXStaticText", &format!("{} {}", crate::i18n::text("Results"), self.emoji_local_count), ""));
            }
            let count = self.entries.len().saturating_sub(self.emoji_local_count);
            let label = if count > 0 { format!("{} {}", crate::i18n::text("AI Results"), count) } else { crate::i18n::text("AI Results") };
            nodes.push(node("emoji-ai-results-heading", "AXStaticText", &label, ""));
            if self.emoji_ai.loading() {
                let mut item = node("emoji-ai-loading", "AXStaticText", &crate::i18n::text("Loading AI suggestions…"), "");
                item["selected"] = json!(self.emoji_loading_selected());
                nodes.push(item);
            }
        }
        if matches!(self.mode, Mode::EmojiSearch) && !self.action_panel_open {
            for (id, label) in [("emoji-category", "Category"), ("emoji-columns", "Grid Columns")] {
                let mut item = node(id, "AXButton", &crate::i18n::text(label), "");
                item["press"] = json!(true);
                item["value"] = if id == "emoji-category" { json!(self.emoji_category.clone().unwrap_or_else(|| crate::i18n::text("All Categories"))) } else { json!(self.emoji_preferences.grid_columns.to_string()) };
                nodes.push(item);
            }
        }
        if matches!(self.mode, Mode::EmojiSearch) && !self.action_panel_open {
            let label = if self.emoji_preferences.ai_results { "Disable AI Suggestions" } else { "Enable AI Suggestions (sends searches to your configured AI provider)" };
            let mut item = node("emoji-ai-toggle", "AXButton", &crate::i18n::text(label), "");
            item["press"] = json!(true);
            item["value"] = json!(self.emoji_preferences.ai_results);
            nodes.push(item);
            if self.emoji_preferences.ai_results {
                let label = if self.emoji_preferences.save_ai_keywords { "Save AI-generated keywords: On" } else { "Save AI-generated keywords: Off" };
                let mut item = node("emoji-ai-save-toggle", "AXButton", &crate::i18n::text(label), "");
                item["press"] = json!(true);
                item["value"] = json!(self.emoji_preferences.save_ai_keywords);
                nodes.push(item);
            }
        }
        if !self.action_panel_open && self.dropdown_popup.is_none() {
            let input = self.input.read(cx);
            for (index, (value, name)) in input.inline_emoji_items().iter().enumerate() {
                let mut item = node(&format!("inline-emoji:{index}"), "AXButton", name, value);
                item["selected"] = json!(index == input.inline_emoji_selected());
                item["press"] = json!(true);
                nodes.push(item);
            }
        }
        if matches!(self.mode, Mode::Search) && !self.action_panel_open {
            let mut settings = node("settings", "AXButton", &crate::i18n::text("XCast Settings, Command comma"), "");
            settings["press"] = json!(true);
            nodes.push(settings);
        }
        for (id, label) in [
            ("submit", "Continue or run selected action"),
            ("back", "Back or close"),
            ("actions", "Show or hide actions, Command K"),
        ] {
            if id == "submit" && matches!(self.mode, Mode::EmojiSearch) && !self.action_panel_open && self.emoji_loading_selected() { continue; }
            if id == "submit" && self.action_panel_open && matches!(&self.mode, Mode::ExtensionView { view, .. }
                if filtered_action_indices(extension_actions(view, self.selected), &self.action_query).is_empty()) { continue; }
            if id == "submit" && matches!(&self.mode, Mode::ExtensionView { view, .. }
                if !extension_actions(view, self.selected).as_array().is_some_and(|actions| !actions.is_empty())) { continue; }
            if id == "actions" && matches!(&self.mode, Mode::ExtensionView { view, .. }
                if !extension_actions(view, self.selected).as_array().is_some_and(|actions| !actions.is_empty())) { continue; }
            if (id == "submit" || id == "actions")
                && matches!(self.mode, Mode::Search | Mode::FileSearch | Mode::EmojiSearch)
                && self.entries.is_empty() && !self.action_panel_open { continue; }
            let mut item = node(id, "AXButton", &crate::i18n::text(label), "");
            item["press"] = json!(true);
            nodes.push(item);
        }
        if let Some(id) = &self.ax_focus {
            if nodes.iter().any(|item| item["id"] == *id) {
                focus = id.clone();
            }
        }
        for item in &mut nodes {
            item["scene"] = json!(scene);
            if let Some(focus_scene) = item["id"].as_str().and_then(|id| self.ax_field_focus_scene(id)) {
                item["focusScene"] = json!(focus_scene);
            }
            item["focused"] = json!(item["id"] == focus);
            if item["id"] == focus && item["id"] != "input" && item["editable"] == true {
                let (start, length) = self.input.read(cx).accessible_selection();
                item["selectionStart"] = json!(start);
                item["selectionLength"] = json!(length);
            }
        }
        let selection = nodes
            .iter()
            .find(|item| item["selected"] == true)
            .map(|item| format!("{}. {}", text(&item["label"]), text(&item["value"])));
        let status = format!(
            "{} {} {}",
            self.status.as_deref().unwrap_or(""),
            selection.unwrap_or_default(),
            self.toast
                .as_ref()
                .map(|toast| text(&toast["title"]))
                .unwrap_or_default()
        );
        publish_prepared(
            "XCast",
            prepare_status,
            json!({"window":"XCast", "nodes": nodes, "focus":focus, "status":status, "layout":layout}),
            Some(fingerprint),
        );
    }

    pub(super) fn accessibility_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = unsafe {
            let ptr = xcast_ax_events();
            if ptr.is_null() {
                return;
            }
            let result = serde_json::from_slice::<Vec<Value>>(CStr::from_ptr(ptr).to_bytes());
            libc::free(ptr.cast());
            result
        };
        let mut focus_transition: Option<(String, String, String)> = None;
        for event in value.unwrap_or_default() {
            if event["scene"]
                .as_str()
                .is_some_and(|scene| scene.starts_with("notification:"))
            {
                if let Some(handle) = self.notification_window {
                    let _ = handle.update(cx, |notification, window, cx| {
                        notification.accessibility_event(&event);
                        if notification.dismissed {
                            window.remove_window();
                        }
                        cx.notify();
                    });
                }
                continue;
            }
            let scene = self.ax_scene();
            let valid_field_focus = event["action"] == "focus"
                && event["focusScene"].as_str().is_some_and(|token|
                    self.ax_field_focus_scene(event["id"].as_str().unwrap_or("")).as_deref() == Some(token));
            if !valid_field_focus && !accepts_scene(
                &event,
                &scene,
                focus_transition
                    .as_ref()
                    .map(|(old, new, id)| (old.as_str(), new.as_str(), id.as_str())),
            ) {
                focus_transition = None;
                continue;
            }
            let id = event["id"].as_str().unwrap_or("");
            let action = event["action"].as_str().unwrap_or("");
            if !matches!(action, "set" | "selection")
                || focus_transition
                    .as_ref()
                    .is_some_and(|(old, _, target)| event["scene"] != *old || id != target)
            {
                focus_transition = None;
            }
            let press = action == "press";
            if action == "focus" || action == "set" || action == "selection" {
                self.ax_focus = Some(id.to_owned());
            }
            if let Some(index) = id
                .strip_prefix("argument:")
                .and_then(|value| value.parse::<usize>().ok())
            {
                if !matches!(&self.mode, Mode::Arguments { fields, .. } if index < fields.len()) {
                    continue;
                }
                self.switch_argument(index, cx);
            } else if id.starts_with("note:") {
                if !matches!(&self.mode, Mode::Note { .. }) {
                    continue;
                }
                self.switch_note_field(
                    if id == "note:title" {
                        NoteField::Title
                    } else {
                        NoteField::Body
                    },
                    cx,
                );
            }
            if let Some(index) = id
                .strip_prefix("field:")
                .and_then(|i| i.parse::<usize>().ok())
            {
                let valid = matches!(&self.mode, Mode::ExtensionView { view, .. } if view["fields"].get(index).is_some_and(editable_form_row));
                if !valid {
                    continue;
                }
                if self.selected != index {
                    self.selected = index;
                    self.show_selected_form_field(cx);
                    self.notify_form_focus();
                    if action == "focus" {
                        focus_transition = Some((scene.clone(), self.ax_scene(), id.to_owned()));
                    }
                }
            } else if let Some(entry_id) = id.strip_prefix("entry:") {
                let Some(index) = self.entries.iter().position(|entry| entry.id == entry_id) else {
                    continue;
                };
                self.selected = index;
                self.notify_item_selection();
            } else if let Some(index) = id
                .strip_prefix("item:")
                .and_then(|i| i.parse::<usize>().ok())
            {
                if !matches!(&self.mode, Mode::ExtensionView { view, .. } if view["items"].get(index).is_some())
                {
                    continue;
                }
                self.selected = index;
                self.action_selection = 0;
                self.notify_item_selection();
            } else if let Some(index) = id
                .strip_prefix("clipboard:")
                .and_then(|i| i.parse::<usize>().ok())
            {
                if index >= self.clipboard_items.len() {
                    continue;
                }
                self.selected = index;
                self.notify_item_selection();
            }
            if action == "set" {
                if let Some(value) = event["value"].as_str() {
                    let input = if self.action_panel_open {
                        &self.action_input
                    } else {
                        &self.input
                    };
                    input.update(cx, |input, cx| input.set_accessible_text(value, cx));
                    if !self.action_panel_open {
                        let should_commit = matches!(&self.mode, Mode::ExtensionView { view, .. } if {
                            if view["kind"] == "form" {
                                let field = &view["fields"][self.selected];
                                host_text_editable_form_row(field)
                                    && (field["kind"] != "date"
                                        || date_text_edit_ready(field, value, true))
                                    && field["id"].is_string()
                                    && field["value"].as_str() != Some(value)
                            } else {
                                false
                            }
                        });
                        if should_commit {
                            self.commit_host_form_text(value);
                        }
                    }
                }
            } else if action == "selection" {
                let start = event["value"][0].as_u64().unwrap_or(0) as usize;
                let length = event["value"][1].as_u64().unwrap_or(0) as usize;
                let input = if self.action_panel_open {
                    &self.action_input
                } else {
                    &self.input
                };
                input.update(cx, |input, cx| {
                    input.set_accessible_selection(start, length, cx)
                });
            } else if press {
                let control = if let Mode::ExtensionView { view, .. } = &self.mode {
                    view_controls(view, self.selected)
                        .into_iter()
                        .find(|item| item["id"] == id)
                } else {
                    None
                };
                let result = if let Some(index) = id.strip_prefix("inline-emoji:").and_then(|i| i.parse::<usize>().ok()) {
                    if !self.action_panel_open && self.dropdown_popup.is_none() {
                        self.input.update(cx, |input, cx| { input.inline_emoji_accept_index(index, window, cx); });
                    }
                    Ok(())
                } else if let Some(item) = control {
                    if let Some(control) = &self.extension_control {
                        let _ = control.send(item["message"].clone());
                    }
                    Ok(())
                } else if id == "emoji-category" && matches!(self.mode, Mode::EmojiSearch) {
                    self.emoji_open_menu(EmojiMenu::Category, cx); Ok(())
                } else if id == "emoji-columns" && matches!(self.mode, Mode::EmojiSearch) {
                    self.emoji_open_menu(EmojiMenu::Columns, cx); Ok(())
                } else if (id == "emoji-ai-toggle" || id == "emoji-ai-save-toggle") && matches!(self.mode, Mode::EmojiSearch) && !self.action_panel_open {
                    self.toggle_emoji_ai(id == "emoji-ai-save-toggle", cx)
                } else if id == "settings" {
                    self.open_inline_settings(cx);
                    Ok(())
                } else if id == "submit" {
                    self.status = None;
                    if matches!(self.mode, Mode::Note { .. }) { self.save_note(cx) } else { self.submit(cx) }
                } else if let Some(index) = id.strip_prefix("action:").and_then(|i| i.parse().ok())
                {
                    self.submit_with_action(index, cx)
                } else if let Some(index) = id.strip_prefix("argument-option:").and_then(|i| i.parse::<usize>().ok()) {
                    let value = match &self.mode {
                        Mode::Arguments { fields, selected, .. } => fields[*selected].options.get(index).cloned(),
                        _ => None,
                    };
                    if let Some(value) = value { self.set_argument_choice(value, cx); }
                    Ok(())
                } else if let Some(index) = id.strip_prefix("option:").and_then(|i| i.parse().ok())
                {
                    self.dropdown_popup = self.dropdown_popup.map(|popup| match popup {
                        DropdownPopup::Form { field, .. } => DropdownPopup::Form {
                            field,
                            selected: index,
                        },
                        DropdownPopup::Tag { field, .. } => DropdownPopup::Tag {
                            field,
                            selected: index,
                        },
                        DropdownPopup::Search { .. } => DropdownPopup::Search { selected: index },
                    });
                    self.choose_dropdown_popup(cx);
                    Ok(())
                } else if let Some(action) = id.strip_prefix("clipboard-action:") {
                    self.clipboard_action(
                        match action {
                            "paste" => ClipboardAction::Paste,
                            "copy" => ClipboardAction::Copy,
                            "pin" => ClipboardAction::Pin,
                            "delete" => ClipboardAction::Delete,
                            "clear" => ClipboardAction::Clear,
                            "toggle" => ClipboardAction::Toggle,
                            _ => ClipboardAction::Retention,
                        },
                        cx,
                    )
                } else if let Some(action) = id.strip_prefix("expansion:") {
                    self.expansion_action(action, cx)
                } else if let Some(slot) = id.strip_prefix("toast:") {
                    if let (Some(toast), Some(control)) = (&self.toast, &self.extension_control) {
                        let _ = control.send(
                            json!({"type":"toast_action", "toast_id":toast["id"], "slot":slot}),
                        );
                    }
                    Ok(())
                } else if let Some(index) = id
                    .strip_prefix("date:")
                    .and_then(|value| value.parse::<usize>().ok())
                {
                    if matches!(&self.mode, Mode::ExtensionView { view, .. } if view["fields"][index]["kind"] == "date")
                    {
                        self.selected = index;
                        self.show_selected_form_field(cx);
                        self.open_form_date_picker(cx);
                    }
                    Ok(())
                } else if id == "end-extension" {
                    self.end_remote_extension(cx);
                    Ok(())
                } else if id == "search-options" {
                    self.open_dropdown_popup(DropdownPopup::Search { selected: 0 }, cx);
                    Ok(())
                } else if id == "form-link" {
                    if let Some(control) = &self.extension_control {
                        let _ = control.send(json!({"type":"link"}));
                    }
                    Ok(())
                } else if id == "load-more" {
                    self.request_load_more();
                    Ok(())
                } else {
                    let key = if id == "back" {
                        "escape"
                    } else if id == "actions" {
                        "cmd-k"
                    } else if id == "search-options" || id.starts_with("field:") {
                        "space"
                    } else {
                        "enter"
                    };
                    self.handle_key(
                        &KeyDownEvent {
                            keystroke: gpui::Keystroke::parse(key).unwrap(),
                            is_held: false,
                        },
                        cx,
                    );
                    Ok(())
                };
                if let Err(error) = result {
                    self.status = Some(crate::i18n::text(&format!("Action failed: {error}")));
                }
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_focus_identity_survives_value_updates_but_not_field_or_session_changes() {
        let view = json!({"kind":"form", "fields":[{"id":"first", "kind":"textfield", "value":"a"}, {"id":"second", "kind":"textfield", "value":"b"}]});
        let token = field_focus_scene(1, "Form", &view, false, "field:0").unwrap();
        let mut changed = view.clone();
        changed["fields"][0]["value"] = json!("updated");
        assert_eq!(field_focus_scene(1, "Form", &changed, false, "field:0"), Some(token.clone()));
        changed["fields"][1]["value"] = json!("updated sibling");
        assert_eq!(field_focus_scene(1, "Form", &changed, false, "field:0"), Some(token.clone()));
        changed["fields"].as_array_mut().unwrap().swap(0, 1);
        assert_ne!(field_focus_scene(1, "Form", &changed, false, "field:0"), Some(token.clone()));
        changed = view.clone(); changed["fields"][0]["kind"] = json!("textarea");
        assert_ne!(field_focus_scene(1, "Form", &changed, false, "field:0"), Some(token.clone()));
        assert_ne!(field_focus_scene(2, "Form", &view, false, "field:0"), Some(token.clone()));
        assert_ne!(field_focus_scene(1, "Other", &view, false, "field:0"), Some(token));
        assert_eq!(field_focus_scene(1, "Form", &view, true, "field:0"), None);
        assert_eq!(field_focus_scene(1, "Form", &json!({"kind":"list"}), false, "field:0"), None);
    }
    #[test]
    fn focus_transition_accepts_only_edits_to_the_same_field_and_scene() {
        let transition = Some(("old", "new", "field:1"));
        let event = json!({"scene":"old", "id":"field:1", "action":"set", "value":"text"});
        assert!(accepts_scene(&event, "new", transition));
        assert!(accepts_scene(
            &json!({"scene":"old", "id":"field:1", "action":"selection"}),
            "new",
            transition
        ));
        assert!(!accepts_scene(&event, "different", transition));
        assert!(!accepts_scene(
            &json!({"scene":"old", "id":"field:2", "action":"set"}),
            "new",
            transition
        ));
        assert!(!accepts_scene(
            &json!({"scene":"old", "id":"field:1", "action":"press"}),
            "new",
            transition
        ));
        assert!(!accepts_scene(&event, "new", None));
    }
    #[test]
    fn detail_controls_keep_distinct_targets_and_only_active_tags() {
        let detail = json!({"kind":"detail", "markdown":"[One](https://one.test) and [中文](https://two.test)\n\n| Link |\n| --- |\n| [Table](https://table.test) |", "metadata":[
            {"kind":"link", "title":"Website", "text":"Metadata", "target":"https://metadata.test"},
            {"kind":"tags", "tag_items":[{"text":"Static"}, {"text":"Run", "action":"7"}]}
        ]});
        let controls = view_controls(&detail, 0);
        assert_eq!(
            controls
                .iter()
                .map(|node| text(&node["label"]))
                .collect::<Vec<_>>(),
            ["One", "中文", "Table", "Website: Metadata", "Run"]
        );
        assert_eq!(
            controls
                .iter()
                .take(4)
                .map(|node| text(&node["message"]["target"]))
                .collect::<Vec<_>>(),
            [
                "https://one.test",
                "https://two.test",
                "https://table.test",
                "https://metadata.test"
            ]
        );
        assert_eq!(
            controls[4]["message"],
            json!({"type":"action", "action_id":"7"})
        );
        let ids = controls
            .iter()
            .map(|node| text(&node["id"]))
            .collect::<HashSet<_>>();
        assert_eq!(ids.len(), controls.len());
        let list = json!({"kind":"list", "isShowingDetail":true, "items":[{"detail":detail}, {"detail":{"markdown":"Plain"}}]});
        assert_eq!(view_controls(&list, 0).len(), 5);
        assert!(view_controls(&list, 1).is_empty());
        assert!(view_controls(&list, 99).is_empty());
        let form = json!({"kind":"form", "fields":[{"id":"preview", "kind":"textarea", "enableMarkdown":true, "value":"[Preview](https://preview.test)"}]});
        assert_eq!(
            view_controls(&form, 0)[0]["id"],
            "preview-control:0:link:0:0"
        );
        assert_eq!(
            tab_order(&form, 0),
            ["field:0", "preview-control:0:link:0:0"]
        );
        assert_eq!(tab_order(&list, 1), ["input"]);
        assert_eq!(tab_order(&detail, 0).len(), 5);
    }

    #[test]
    fn form_traversal_wraps_both_ways_and_skips_decorations() {
        let fields = vec![
            json!({"kind":"description"}),
            json!({"kind":"textfield","id":"a"}),
            json!({"kind":"separator"}),
            json!({"kind":"checkbox","id":"b"}),
        ];
        assert_eq!(next_field(&fields, 1, false), Some(3));
        assert_eq!(next_field(&fields, 1, true), Some(3));
        assert_eq!(next_field(&fields, 3, false), Some(1));
        assert_eq!(next_field(&fields[..1], 0, false), None);
        assert_eq!(next_field(&[], 0, true), None);
    }

    #[test]
    fn bounded_ax_indices_caps_large_lists_while_keeping_zero_and_selection() {
        assert_eq!(bounded_ax_indices(0, 0, 40), Vec::<usize>::new());
        assert_eq!(bounded_ax_indices(10, 4, 40), (0..10).collect::<Vec<_>>());

        let mid = bounded_ax_indices(1000, 500, CLIPBOARD_AX_WINDOW);
        assert!(mid.len() <= CLIPBOARD_AX_WINDOW + 1);
        assert_eq!(mid[0], 0);
        assert!(mid.contains(&500));
        assert!(mid.contains(&499));
        assert!(mid.contains(&501));
        assert!(mid.windows(2).all(|w| w[0] < w[1]));

        let tail = bounded_ax_indices(1000, 999, EXTENSION_VIEW_AX_WINDOW);
        assert!(tail.len() <= EXTENSION_VIEW_AX_WINDOW + 1);
        assert_eq!(tail[0], 0);
        assert_eq!(*tail.last().unwrap(), 999);
    }

    #[test]
    fn clipboard_ax_label_is_concise_and_omits_blobs() {
        let big_text = format!("Hello\n\tworld {}", "x".repeat(5000));
        let entry = xcast_core::ClipboardItem {
            id: "clip-1".into(),
            captured_at: 42,
            text: Some(big_text),
            html: Some("<div>HUGE_HTML_BLOB_SHOULD_NOT_APPEAR</div>".into()),
            png_base64: None,
            source_app: Some("Safari".into()),
            pinned: true,
            title: Some("My Note".into()),
            ..Default::default()
        };
        let label = clipboard_ax_label(&entry);
        assert!(label.contains("My Note"));
        assert!(label.contains("Hello world"));
        assert!(label.contains("Pinned"));
        assert!(label.contains("Safari"));
        assert!(!label.contains("HUGE_HTML_BLOB"));
        assert!(!label.contains('\n'));
        assert!(label.len() < 400);

        let image_entry = xcast_core::ClipboardItem {
            id: "clip-img".into(),
            captured_at: 43,
            png_base64: Some("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJ".repeat(500)),
            ocr_text: Some("Invoice #42".into()),
            ..Default::default()
        };
        let img_label = clipboard_ax_label(&image_entry);
        assert!(img_label.contains("Invoice #42"));
        assert!(!img_label.contains("iVBORw0KGgo"));
    }

    #[test]
    fn scene_hashing_ignores_all_items_duplicates_and_tracks_visible_changes() {
        let hash_view = |view: &Value, selected: usize| {
            let mut h = DefaultHasher::new();
            hash_extension_view_scene(7, "Store", view, selected, &mut h);
            h.finish()
        };
        let mut view = json!({
            "kind": "list",
            "items": [
                {"id": "a", "title": "Alpha", "subtitle": "First"},
                {"id": "b", "title": "Beta", "subtitle": "Second"}
            ],
            "allItems": [{"id": "blob", "title": "Huge"}],
            "storeItems": [{"id": "blob2", "title": "Huge2"}]
        });
        let h1 = hash_view(&view, 0);
        view["allItems"] = json!([{"id": "changed-blob", "title": "Different"}]);
        view["storeItems"] = json!([{"id": "changed-blob2", "title": "Different2"}]);
        assert_eq!(hash_view(&view, 0), h1);

        view["items"][1]["title"] = json!("Beta Updated");
        assert_ne!(hash_view(&view, 0), h1);

        let mut clips = vec![xcast_core::ClipboardItem {
            id: "1".into(),
            captured_at: 100,
            text: Some("hello".into()),
            pinned: false,
            ..Default::default()
        }];
        let hash_clips = |items: &[xcast_core::ClipboardItem], selected: usize| {
            let mut h = DefaultHasher::new();
            hash_clipboard_scene(items, selected, &mut h);
            h.finish()
        };
        let c1 = hash_clips(&clips, 0);
        clips[0].pinned = true;
        assert_ne!(hash_clips(&clips, 0), c1);
    }

    #[test]
    fn publish_snapshot_cache_skips_identical_attached_and_republishes_on_change_or_detach() {
        let mut cache = HashMap::new();
        let snap1 = json!({"window": "XCast", "nodes": [{"id": "input"}], "focus": "input"});
        let snap2 = json!({"window": "XCast", "nodes": [{"id": "input", "value": "a"}], "focus": "input"});

        assert!(should_publish_snapshot(&mut cache, "XCast", &snap1, true));
        assert!(!should_publish_snapshot(&mut cache, "XCast", &snap1, true));
        assert!(should_publish_snapshot(&mut cache, "XCast", &snap1, false));
        assert!(should_publish_snapshot(&mut cache, "XCast", &snap2, true));
        assert!(!should_publish_snapshot(&mut cache, "XCast", &snap2, true));
    }

    #[test]
    fn tab_order_with_controls_matches_tab_order() {
        let form = json!({
            "kind": "form",
            "fields": [{"id": "preview", "kind": "textarea", "enableMarkdown": true, "value": "[Preview](https://preview.test)"}],
            "searchBarAccessory": {"text": "Docs"},
            "pagination": {"hasMore": true}
        });
        let controls = view_controls(&form, 0);
        assert_eq!(tab_order_with_controls(&form, &controls), tab_order(&form, 0));
    }
}
