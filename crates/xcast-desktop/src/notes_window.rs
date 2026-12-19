use anyhow::Result;
use gpui::{
    div, img, prelude::*, px, size, App, Bounds, Context, Entity, Focusable, KeyDownEvent,
    ObjectFit, PathPromptOptions, ScrollHandle, Window, WindowBounds, WindowHandle, WindowKind,
    WindowOptions,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{hash_map::DefaultHasher, BTreeSet, HashMap},
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use xcast_core::{
    notes::{
        fold_markdown_headings, import_note_asset, insert_formatting, note_assets_dir, note_stats,
        parse_checklists, parse_heading_sections, reorder_list_item, resolve_note_asset_path,
        toggle_and_sort_checklist_item, visible_heading_sections,
        ChecklistItem, HeadingSection, MarkdownInsert, NoteRecord, NoteSort, NoteStats,
    },
    Store,
};
#[cfg(test)]
use xcast_core::notes::toggle_checklist_item;

use crate::{clipboard, i18n, input::TextInput, markdown, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotesViewMode {
    Split,
    Edit,
    Preview,
}

impl NotesViewMode {
    fn next(self) -> Self {
        match self {
            Self::Split => Self::Edit,
            Self::Edit => Self::Preview,
            Self::Preview => Self::Split,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Split => "Split",
            Self::Edit => "Edit",
            Self::Preview => "Preview",
        }
    }
}

pub fn filter_note_indices(notes: &[NoteRecord], query: &str) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    notes
        .iter()
        .enumerate()
        .filter(|(_, note)| {
            needle.is_empty()
                || note.entry.title.to_lowercase().contains(&needle)
                || note.entry.target.to_lowercase().contains(&needle)
        })
        .map(|(index, _)| index)
        .collect()
}

fn derived_title(title: &str, body: &str) -> String {
    let trimmed = title.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    let first = body
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches('#')
                .trim_start_matches("- [ ]")
                .trim_start_matches("- [x]")
                .trim_start_matches("- [X]")
                .trim_start_matches('-')
                .trim()
        })
        .find(|line| !line.is_empty())
        .unwrap_or("Untitled Note");
    first.chars().take(48).collect()
}

const DRAFT_NOTE_FOLD_KEY: &str = "__draft__";
const MAX_NOTES_WINDOW_PREFS_BYTES: u64 = 16 * 1024;
const NS_WINDOW_SHARING_NONE: usize = 0;
const NS_WINDOW_SHARING_READ_ONLY: usize = 1;
const NS_NORMAL_WINDOW_LEVEL: isize = 0;
const NS_FLOATING_WINDOW_LEVEL: isize = 3;
const NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES: usize = 1 << 0;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotesWindowPreferences {
    #[serde(default)]
    pub hide_while_screen_recording: bool,
    #[serde(default)]
    pub auto_sort_checked: bool,
}

fn window_collection_behavior_raw(current: usize, floating: bool) -> usize {
    if floating {
        current | NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES
    } else {
        current & !NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES
    }
}

impl NotesWindowPreferences {
    pub fn default_path() -> PathBuf {
        xcast_core::default_db_path().with_file_name("notes-window-prefs.json")
    }

    pub fn load_default() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return Self::default();
        };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_NOTES_WINDOW_PREFS_BYTES {
            return Self::default();
        }
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save_default(&self) -> Result<()> {
        self.save_to(&Self::default_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        xcast_core::focus::write_json_atomic(path, self)
    }
}

fn window_sharing_type_raw(hide_while_recording: bool) -> usize {
    if hide_while_recording {
        NS_WINDOW_SHARING_NONE
    } else {
        NS_WINDOW_SHARING_READ_ONLY
    }
}

fn window_level_raw(floating: bool) -> isize {
    if floating {
        NS_FLOATING_WINDOW_LEVEL
    } else {
        NS_NORMAL_WINDOW_LEVEL
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct NativeNotesWindowIdentity {
    identifier: String,
    window_number: Option<isize>,
}

#[cfg(target_os = "macos")]
fn bind_native_window_identity(
    window: &mut Window,
    display_title: &str,
) -> NativeNotesWindowIdentity {
    use cocoa::base::{id, nil};
    use cocoa::foundation::NSString;
    use objc::{class, msg_send, sel, sel_impl};

    let identifier = format!("dev.xcast.notes-window.{}", uuid::Uuid::new_v4());
    window.set_window_title(&identifier);
    let mut window_number = None;
    unsafe {
        let app: id = msg_send![class!(NSApplication), sharedApplication];
        let windows: id = msg_send![app, windows];
        let count: usize = msg_send![windows, count];
        for index in 0..count {
            let candidate: id = msg_send![windows, objectAtIndex: index];
            if candidate == nil {
                continue;
            }
            let title: id = msg_send![candidate, title];
            if title == nil {
                continue;
            }
            let text: *const std::ffi::c_char = msg_send![title, UTF8String];
            if !text.is_null() && std::ffi::CStr::from_ptr(text).to_bytes() == identifier.as_bytes() {
                let ns_ident = NSString::alloc(nil).init_str(&identifier);
                let _: () = msg_send![candidate, setIdentifier: ns_ident];
                let _: () = msg_send![ns_ident, release];
                let num: isize = msg_send![candidate, windowNumber];
                if num > 0 {
                    window_number = Some(num);
                }
                break;
            }
        }
    }
    window.set_window_title(display_title);
    NativeNotesWindowIdentity {
        identifier,
        window_number,
    }
}

#[cfg(not(target_os = "macos"))]
fn bind_native_window_identity(
    window: &mut Window,
    display_title: &str,
) -> NativeNotesWindowIdentity {
    window.set_window_title(display_title);
    NativeNotesWindowIdentity {
        identifier: format!("dev.xcast.notes-window.{}", uuid::Uuid::new_v4()),
        window_number: None,
    }
}

#[cfg(target_os = "macos")]
unsafe fn find_native_window(identity: &NativeNotesWindowIdentity) -> cocoa::base::id {
    use cocoa::base::{id, nil};
    use objc::{class, msg_send, sel, sel_impl};

    let app: id = msg_send![class!(NSApplication), sharedApplication];
    let windows: id = msg_send![app, windows];
    let count: usize = msg_send![windows, count];
    if !identity.identifier.is_empty() {
        for index in 0..count {
            let window: id = msg_send![windows, objectAtIndex: index];
            if window == nil {
                continue;
            }
            let ident: id = msg_send![window, identifier];
            if ident == nil {
                continue;
            }
            let text: *const std::ffi::c_char = msg_send![ident, UTF8String];
            if !text.is_null()
                && std::ffi::CStr::from_ptr(text).to_bytes() == identity.identifier.as_bytes()
            {
                return window;
            }
        }
    }
    if let Some(target_num) = identity.window_number.filter(|&n| n > 0) {
        for index in 0..count {
            let window: id = msg_send![windows, objectAtIndex: index];
            if window == nil {
                continue;
            }
            let num: isize = msg_send![window, windowNumber];
            if num == target_num {
                return window;
            }
        }
    }
    nil
}

#[cfg(target_os = "macos")]
fn apply_window_floating(identity: &NativeNotesWindowIdentity, floating: bool) -> bool {
    use cocoa::base::nil;
    use objc::{msg_send, sel, sel_impl};
    unsafe {
        let window = find_native_window(identity);
        if window == nil {
            return false;
        }
        let level: isize = window_level_raw(floating);
        let _: () = msg_send![window, setLevel: level];
        let current_behavior: usize = msg_send![window, collectionBehavior];
        let next_behavior = window_collection_behavior_raw(current_behavior, floating);
        let _: () = msg_send![window, setCollectionBehavior: next_behavior];
        true
    }
}

#[cfg(not(target_os = "macos"))]
fn apply_window_floating(_identity: &NativeNotesWindowIdentity, _floating: bool) -> bool {
    true
}

#[cfg(target_os = "macos")]
fn apply_window_sharing_type(
    identity: &NativeNotesWindowIdentity,
    hide_while_recording: bool,
) -> bool {
    use cocoa::base::nil;
    use objc::{msg_send, sel, sel_impl};
    unsafe {
        let window = find_native_window(identity);
        if window == nil {
            return false;
        }
        let sharing: usize = window_sharing_type_raw(hide_while_recording);
        let _: () = msg_send![window, setSharingType: sharing];
        true
    }
}

#[cfg(not(target_os = "macos"))]
fn apply_window_sharing_type(
    _identity: &NativeNotesWindowIdentity,
    _hide_while_recording: bool,
) -> bool {
    true
}

fn plain_heading_text(section: &HeadingSection) -> String {
    let probe = format!("{} {}", "#".repeat(section.level as usize), section.title);
    markdown::blocks_cached(&probe)
        .first()
        .map(|block| block.text.clone())
        .unwrap_or_else(|| section.title.clone())
}

fn hash_note_body(body: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    body.hash(&mut hasher);
    hasher.finish()
}

struct CachedHeading {
    section: HeadingSection,
    is_collapsed: bool,
    plain_text: String,
}

struct CachedChecklistEntry {
    orig_idx: usize,
    checked: bool,
    plain_text: String,
    spans: Vec<markdown::Span>,
}

struct NotesPreviewCache {
    body_len: usize,
    body_hash: u64,
    body: String,
    collapsed: Vec<usize>,
    blocks: Arc<Vec<markdown::Block>>,
    visible_headings: Vec<CachedHeading>,
    checklists: Vec<CachedChecklistEntry>,
    resolved_assets: HashMap<String, Option<PathBuf>>,
}

impl NotesPreviewCache {
    fn build(body: &str, collapsed: Vec<usize>, assets_dir: &Path) -> Self {
        let folded_body = fold_markdown_headings(body, &collapsed);
        let visible_headings = visible_heading_sections(body, &collapsed)
            .into_iter()
            .map(|(section, is_collapsed)| {
                let plain_text = plain_heading_text(&section);
                CachedHeading {
                    section,
                    is_collapsed,
                    plain_text,
                }
            })
            .collect();
        let blocks = markdown::blocks_cached(&folded_body);
        let checklists = visible_checklist_entries(body, &collapsed)
            .into_iter()
            .map(|(orig_idx, item)| {
                let parsed = markdown::blocks_cached(&item.text);
                let (plain_text, spans) = if let Some(first) = parsed.first() {
                    (first.text.clone(), first.spans.clone())
                } else {
                    (item.text, Vec::new())
                };
                CachedChecklistEntry {
                    orig_idx,
                    checked: item.checked,
                    plain_text,
                    spans,
                }
            })
            .collect();
        let mut resolved_assets = HashMap::new();
        for block in blocks.iter() {
            if let markdown::BlockKind::Image { source, .. } = &block.kind {
                resolved_assets
                    .entry(source.clone())
                    .or_insert_with(|| resolve_note_asset_path(source, assets_dir));
            }
        }
        Self {
            body_len: body.len(),
            body_hash: hash_note_body(body),
            body: body.to_owned(),
            collapsed,
            blocks,
            visible_headings,
            checklists,
            resolved_assets,
        }
    }

    fn matches(&self, body: &str, body_hash: u64, collapsed: &[usize]) -> bool {
        self.body_len == body.len()
            && self.body_hash == body_hash
            && self.collapsed == collapsed
            && self.body == body
    }
}

fn visible_checklist_entries(
    body: &str,
    collapsed_indices: &[usize],
) -> Vec<(usize, ChecklistItem)> {
    let all = parse_checklists(body);
    if collapsed_indices.is_empty() || all.is_empty() {
        return all.into_iter().enumerate().collect();
    }
    let sections = parse_heading_sections(body);
    let hidden_ranges: Vec<(usize, usize)> = collapsed_indices
        .iter()
        .filter_map(|&idx| sections.get(idx))
        .map(|section| (section.heading_line + 1, section.end_line))
        .filter(|(start, end)| start < end)
        .collect();
    all.into_iter()
        .enumerate()
        .filter(|(_, item)| {
            !hidden_ranges
                .iter()
                .any(|&(start, end)| item.line_index >= start && item.line_index < end)
        })
        .collect()
}

pub struct NotesWindow {
    store: Store,
    revision: Arc<AtomicU64>,
    notes: Vec<NoteRecord>,
    filtered: Vec<usize>,
    selected_id: Option<String>,
    active_pinned: bool,
    pending_delete_id: Option<String>,
    sort: NoteSort,
    view_mode: NotesViewMode,
    float_on_top: bool,
    hide_while_recording: bool,
    auto_sort_checked: bool,
    native_window: NativeNotesWindowIdentity,
    collapsed_headings: HashMap<String, BTreeSet<usize>>,
    syncing_inputs: bool,
    search_input: Entity<TextInput>,
    title_input: Entity<TextInput>,
    body_input: Entity<TextInput>,
    list_scroll: ScrollHandle,
    preview_scroll: ScrollHandle,
    status: Option<String>,
    focus: gpui::FocusHandle,
    stats_cache: Option<(usize, u64, String, NoteStats)>,
    preview_cache: Option<NotesPreviewCache>,
}

impl NotesWindow {
    pub fn open(
        cx: &mut App,
        revision: Arc<AtomicU64>,
        select_id: Option<String>,
        create_new: bool,
    ) -> Result<WindowHandle<Self>> {
        let store = Store::open(&xcast_core::default_db_path())?;
        let display_title = i18n::text("XCast Notes");
        let title_for_view = display_title.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(860.), px(560.)),
                    cx,
                ))),
                window_min_size: Some(size(px(640.), px(420.))),
                window_background: gpui::WindowBackgroundAppearance::Blurred,
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(display_title.into()),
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
                    let native_window = bind_native_window_identity(window, &title_for_view);
                    Self::new(
                        store,
                        revision,
                        select_id,
                        create_new,
                        native_window,
                        window,
                        cx,
                    )
                })
            },
        )
    }

    fn new(
        store: Store,
        revision: Arc<AtomicU64>,
        select_id: Option<String>,
        create_new: bool,
        native_window: NativeNotesWindowIdentity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Search notes"), cx);
            input
        });
        let title_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Note title"), cx);
            input
        });
        let body_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_multiline(true, cx);
            input.set_placeholder(
                &i18n::text("Write Markdown notes, checklists (- [ ]), code, or attach images…"),
                cx,
            );
            input
        });

        cx.observe(&search_input, |this, _, cx| {
            this.recompute_filter(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&title_input, |this, _, cx| {
            this.autosave_active(cx);
        })
        .detach();
        cx.observe(&body_input, |this, _, cx| {
            this.autosave_active(cx);
        })
        .detach();

        let prefs = NotesWindowPreferences::load_default();
        if prefs.hide_while_screen_recording {
            let _ = apply_window_sharing_type(&native_window, true);
        }

        let focus = cx.focus_handle();
        let mut this = Self {
            store,
            revision,
            notes: Vec::new(),
            filtered: Vec::new(),
            selected_id: None,
            active_pinned: false,
            pending_delete_id: None,
            sort: NoteSort::UpdatedDesc,
            view_mode: NotesViewMode::Split,
            float_on_top: false,
            hide_while_recording: prefs.hide_while_screen_recording,
            auto_sort_checked: prefs.auto_sort_checked,
            native_window,
            collapsed_headings: HashMap::new(),
            syncing_inputs: false,
            search_input,
            title_input,
            body_input,
            list_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            status: None,
            focus,
            stats_cache: None,
            preview_cache: None,
        };
        this.select_or_create(select_id.as_deref(), create_new, window, cx);
        this
    }

    pub fn select_or_create(
        &mut self,
        select_id: Option<&str>,
        create_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reload_list(cx);
        if create_new {
            self.begin_new_draft(window, cx);
            return;
        }
        let target_id = select_id
            .filter(|id| self.notes.iter().any(|note| note.entry.id == *id))
            .map(str::to_owned)
            .or_else(|| self.notes.first().map(|note| note.entry.id.clone()));
        if let Some(id) = target_id {
            self.load_note(&id, cx);
            let body_focus = self.body_input.read(cx).focus_handle(cx);
            window.focus(&body_focus);
        } else {
            self.begin_new_draft(window, cx);
        }
    }

    fn reload_list(&mut self, cx: &mut Context<Self>) {
        match self.store.list_notes(self.sort) {
            Ok(notes) => {
                self.notes = notes;
                self.recompute_filter(cx);
            }
            Err(error) => {
                self.status = Some(error.to_string());
            }
        }
    }

    fn recompute_filter(&mut self, cx: &Context<Self>) {
        let query = self.search_input.read(cx).text().to_owned();
        self.filtered = filter_note_indices(&self.notes, &query);
    }

    fn load_note(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(record) = self.notes.iter().find(|note| note.entry.id == id).cloned() else {
            return;
        };
        self.pending_delete_id = None;
        self.selected_id = Some(record.entry.id);
        self.active_pinned = record.pinned;
        self.syncing_inputs = true;
        self.title_input
            .update(cx, |input, cx| input.set_text(&record.entry.title, cx));
        self.body_input
            .update(cx, |input, cx| input.set_text(&record.entry.target, cx));
        self.syncing_inputs = false;
        self.status = None;
        cx.notify();
    }

    fn begin_new_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_delete_id = None;
        self.selected_id = None;
        self.active_pinned = false;
        self.collapsed_headings.remove(DRAFT_NOTE_FOLD_KEY);
        self.syncing_inputs = true;
        self.title_input.update(cx, |input, cx| input.set_text("", cx));
        self.body_input.update(cx, |input, cx| input.set_text("", cx));
        self.syncing_inputs = false;
        self.status = None;
        let title_focus = self.title_input.read(cx).focus_handle(cx);
        window.focus(&title_focus);
        cx.notify();
    }

    fn migrate_draft_folds_if_needed(&mut self, saved_id: &str) {
        if self.selected_id.is_none() {
            if let Some(draft_folds) = self.collapsed_headings.remove(DRAFT_NOTE_FOLD_KEY) {
                if !draft_folds.is_empty() {
                    self.collapsed_headings
                        .insert(saved_id.to_owned(), draft_folds);
                }
            }
        }
    }

    fn active_fold_key(&self) -> String {
        self.selected_id
            .clone()
            .unwrap_or_else(|| DRAFT_NOTE_FOLD_KEY.to_owned())
    }

    fn collapsed_indices_for_active(&self) -> Vec<usize> {
        let key = self.selected_id.as_deref().unwrap_or(DRAFT_NOTE_FOLD_KEY);
        self.collapsed_headings
            .get(key)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }

    fn toggle_heading_fold(&mut self, heading_index: usize, cx: &mut Context<Self>) {
        let body = self.body_input.read(cx).text().to_owned();
        let heading_count = parse_heading_sections(&body).len();
        let key = self.active_fold_key();
        let entry = self.collapsed_headings.entry(key).or_default();
        entry.retain(|&idx| idx < heading_count);
        if !entry.remove(&heading_index) && heading_index < heading_count {
            entry.insert(heading_index);
        }
        cx.notify();
    }

    fn autosave_active(&mut self, cx: &mut Context<Self>) {
        if self.syncing_inputs {
            return;
        }
        let raw_title = self.title_input.read(cx).text().to_owned();
        let body = self.body_input.read(cx).text().to_owned();
        if raw_title.trim().is_empty() && body.trim().is_empty() && self.selected_id.is_none() {
            return;
        }
        let title = derived_title(&raw_title, &body);
        match self.store.save_note_record(
            self.selected_id.as_deref(),
            &title,
            &body,
            Some(self.active_pinned),
        ) {
            Ok(saved) => {
                self.migrate_draft_folds_if_needed(&saved.entry.id);
                self.selected_id = Some(saved.entry.id);
                self.active_pinned = saved.pinned;
                self.revision.fetch_add(1, Ordering::Relaxed);
                self.reload_list(cx);
                cx.notify();
            }
            Err(error) => {
                self.status = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn save_explicit(&mut self, cx: &mut Context<Self>) {
        let raw_title = self.title_input.read(cx).text().to_owned();
        let body = self.body_input.read(cx).text().to_owned();
        let title = derived_title(&raw_title, &body);
        match self.store.save_note_record(
            self.selected_id.as_deref(),
            &title,
            &body,
            Some(self.active_pinned),
        ) {
            Ok(saved) => {
                self.migrate_draft_folds_if_needed(&saved.entry.id);
                self.selected_id = Some(saved.entry.id);
                self.active_pinned = saved.pinned;
                if raw_title.trim().is_empty() {
                    self.syncing_inputs = true;
                    self.title_input
                        .update(cx, |input, cx| input.set_text(&saved.entry.title, cx));
                    self.syncing_inputs = false;
                }
                self.revision.fetch_add(1, Ordering::Relaxed);
                self.reload_list(cx);
                self.status = Some(i18n::text("Note saved"));
            }
            Err(error) => {
                self.status = Some(error.to_string());
            }
        }
        cx.notify();
    }

    fn toggle_active_pin(&mut self, cx: &mut Context<Self>) {
        let next = !self.active_pinned;
        self.active_pinned = next;
        if let Some(id) = self.selected_id.clone() {
            if let Err(error) = self.store.set_note_pinned(&id, next) {
                self.status = Some(error.to_string());
            } else {
                self.revision.fetch_add(1, Ordering::Relaxed);
                self.reload_list(cx);
                self.status = Some(i18n::text(if next { "Note pinned" } else { "Note unpinned" }));
            }
        }
        cx.notify();
    }

    fn toggle_pin_for(&mut self, id: &str, pinned: bool, cx: &mut Context<Self>) {
        match self.store.set_note_pinned(id, pinned) {
            Ok(()) => {
                if self.selected_id.as_deref() == Some(id) {
                    self.active_pinned = pinned;
                }
                self.revision.fetch_add(1, Ordering::Relaxed);
                self.reload_list(cx);
                self.status = Some(i18n::text(if pinned { "Note pinned" } else { "Note unpinned" }));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn reorder_note_dir(&mut self, id: &str, move_up: bool, cx: &mut Context<Self>) {
        match self.store.reorder_note(id, move_up) {
            Ok(()) => {
                self.revision.fetch_add(1, Ordering::Relaxed);
                self.reload_list(cx);
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn request_or_confirm_delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_delete_id.as_deref() != Some(id.as_str()) {
            self.pending_delete_id = Some(id);
            self.status = Some(i18n::text("Click Delete again to confirm removal"));
            cx.notify();
            return;
        }
        self.pending_delete_id = None;
        if let Err(error) = self.store.delete(&id) {
            self.status = Some(error.to_string());
            cx.notify();
            return;
        }
        self.collapsed_headings.remove(&id);
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.reload_list(cx);
        if self.selected_id.as_deref() == Some(id.as_str()) {
            if let Some(first) = self.notes.first().map(|n| n.entry.id.clone()) {
                self.load_note(&first, cx);
            } else {
                self.begin_new_draft(window, cx);
            }
        }
        self.status = Some(i18n::text("Note deleted"));
        cx.notify();
    }

    fn apply_markdown_insert(&mut self, kind: MarkdownInsert, cx: &mut Context<Self>) {
        let current = self.body_input.read(cx).text().to_owned();
        let next = insert_formatting(&current, kind);
        self.syncing_inputs = true;
        self.body_input
            .update(cx, |input, cx| input.set_text(&next, cx));
        self.syncing_inputs = false;
        self.autosave_active(cx);
    }

    fn attach_image(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(i18n::text("Attach Image or GIF").into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = receiver.await.unwrap_or_else(|error| Err(error.into()));
            let path: Result<Option<PathBuf>> = match picked {
                Ok(Some(mut paths)) => Ok(paths.pop()),
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };
            let import_result = match path {
                Ok(Some(source)) => Some(
                    cx.background_executor()
                        .spawn(async move { import_note_asset(&source, &note_assets_dir()) })
                        .await,
                ),
                Ok(None) => None,
                Err(error) => Some(Err(error)),
            };
            let Some(result) = import_result else {
                return;
            };
            let _ = this.update(cx, |notes_win, cx| {
                match result {
                    Ok(asset) => {
                        let current = notes_win.body_input.read(cx).text().to_owned();
                        let updated = if current.is_empty() {
                            asset.markdown
                        } else if current.ends_with('\n') {
                            format!("{current}{}", asset.markdown)
                        } else {
                            format!("{current}\n{}", asset.markdown)
                        };
                        notes_win.syncing_inputs = true;
                        notes_win
                            .body_input
                            .update(cx, |input, cx| input.set_text(&updated, cx));
                        notes_win.syncing_inputs = false;
                        notes_win.autosave_active(cx);
                        notes_win.status = Some(i18n::text("Attached local image to note"));
                    }
                    Err(error) => {
                        notes_win.status = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_active_markdown(&mut self, cx: &mut Context<Self>) {
        let body = self.body_input.read(cx).text().to_owned();
        match clipboard::request(&serde_json::json!({"method": "write", "text": body})) {
            Ok(_) => self.status = Some(i18n::text("Copied to clipboard")),
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn toggle_checklist(&mut self, checklist_index: usize, cx: &mut Context<Self>) {
        let body = self.body_input.read(cx).text().to_owned();
        if let Some(updated) =
            toggle_and_sort_checklist_item(&body, checklist_index, self.auto_sort_checked)
        {
            self.syncing_inputs = true;
            self.body_input
                .update(cx, |input, cx| input.set_text(&updated, cx));
            self.syncing_inputs = false;
            self.autosave_active(cx);
        }
    }

    fn move_checklist_line(&mut self, checklist_index: usize, move_up: bool, cx: &mut Context<Self>) {
        let body = self.body_input.read(cx).text().to_owned();
        let Some(line_idx) = parse_checklists(&body)
            .get(checklist_index)
            .map(|item| item.line_index)
        else {
            return;
        };
        if let Some(updated) = reorder_list_item(&body, line_idx, move_up) {
            self.syncing_inputs = true;
            self.body_input
                .update(cx, |input, cx| input.set_text(&updated, cx));
            self.syncing_inputs = false;
            self.autosave_active(cx);
        }
    }

    fn toggle_auto_sort_checked(&mut self, cx: &mut Context<Self>) {
        self.auto_sort_checked = !self.auto_sort_checked;
        let prefs = NotesWindowPreferences {
            hide_while_screen_recording: self.hide_while_recording,
            auto_sort_checked: self.auto_sort_checked,
        };
        if let Err(error) = prefs.save_default() {
            self.status = Some(format!("Failed to save Notes preferences: {error}"));
        } else {
            self.status = Some(i18n::text(if self.auto_sort_checked {
                "Auto-sort checked tasks enabled"
            } else {
                "Auto-sort checked tasks disabled"
            }));
        }
        cx.notify();
    }

    fn ensure_native_window_bound(&mut self, window: &mut Window) {
        if self.native_window.identifier.is_empty() || self.native_window.window_number.is_none() {
            let current_title = window.window_title();
            let title = if current_title.is_empty() {
                i18n::text("XCast Notes")
            } else {
                current_title
            };
            self.native_window = bind_native_window_identity(window, &title);
        }
    }

    fn toggle_float_on_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.float_on_top = !self.float_on_top;
        if !apply_window_floating(&self.native_window, self.float_on_top) {
            self.ensure_native_window_bound(window);
            let _ = apply_window_floating(&self.native_window, self.float_on_top);
        }
        self.status = Some(i18n::text(if self.float_on_top {
            "Notes window pinned on top"
        } else {
            "Notes window unpinned"
        }));
        cx.notify();
    }

    fn toggle_hide_while_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_while_recording = !self.hide_while_recording;
        if !apply_window_sharing_type(&self.native_window, self.hide_while_recording) {
            self.ensure_native_window_bound(window);
            let _ = apply_window_sharing_type(&self.native_window, self.hide_while_recording);
        }
        let prefs = NotesWindowPreferences {
            hide_while_screen_recording: self.hide_while_recording,
            auto_sort_checked: self.auto_sort_checked,
        };
        if let Err(error) = prefs.save_default() {
            self.status = Some(error.to_string());
        } else {
            self.status = Some(i18n::text(if self.hide_while_recording {
                "Notes window hidden from screen recording"
            } else {
                "Notes window visible in screen recording"
            }));
        }
        cx.notify();
    }

    fn pill_button(
        &self,
        id: &'static str,
        label: String,
        active: bool,
        colors: theme::Palette,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .px_2p5()
            .py(px(4.))
            .rounded(px(7.))
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .cursor_pointer()
            .bg(if active { colors.selected } else { colors.surface })
            .border_1()
            .border_color(if active { colors.focus } else { colors.divider })
            .text_color(colors.text)
            .when(!active, |s| s.hover(|h| h.bg(colors.hover)))
            .child(label)
    }

    fn cached_note_stats(&mut self, body: &str, body_hash: u64) -> NoteStats {
        if let Some((len, hash, cached_body, stats)) = &self.stats_cache {
            if *len == body.len() && *hash == body_hash && cached_body == body {
                return *stats;
            }
        }
        let stats = note_stats(body);
        self.stats_cache = Some((body.len(), body_hash, body.to_owned(), stats));
        stats
    }

    fn ensure_preview_cache(&mut self, body: &str, body_hash: u64) {
        let collapsed = self.collapsed_indices_for_active();
        if self
            .preview_cache
            .as_ref()
            .is_some_and(|cache| cache.matches(body, body_hash, &collapsed))
        {
            return;
        }
        let assets_dir = note_assets_dir();
        self.preview_cache = Some(NotesPreviewCache::build(body, collapsed, &assets_dir));
    }

    fn render_preview(
        &mut self,
        body: &str,
        body_hash: u64,
        colors: theme::Palette,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        use markdown::BlockKind;
        self.ensure_preview_cache(body, body_hash);
        let cache = self.preview_cache.as_ref().expect("preview cache populated");
        let blocks = &cache.blocks;
        let visible_headings = &cache.visible_headings;
        let checklists = &cache.checklists;
        let resolved_assets = &cache.resolved_assets;
        let mut checklist_cursor = 0usize;
        let mut heading_cursor = 0usize;
        let groups = markdown::group_markdown_blocks(blocks);
        let mut out = Vec::with_capacity(groups.len());

        let render_table_row = |block: &markdown::Block, cells: &[String], is_header: bool| {
            let mut row = div().flex().w_full().border_b_1().border_color(colors.border);
            for (cell_idx, cell) in cells.iter().enumerate() {
                let cell_spans = block
                    .table_spans
                    .get(cell_idx)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                row = row.child(
                    div()
                        .flex_1()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .when(is_header, |d| d.font_weight(gpui::FontWeight::BOLD).bg(colors.surface))
                        .text_color(colors.text)
                        .child(markdown::styled_text(cell.clone(), cell_spans, colors)),
                );
            }
            row
        };

        for (group_idx, group) in groups.into_iter().enumerate() {
            if let markdown::MarkdownBlockGroup::Table { header, rows } = group {
                let sticky = rows.len() > 6;
                let mut table = div()
                    .w_full()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(colors.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col();
                if let Some(h_idx) = header {
                    if let BlockKind::TableHeader(cells) = &blocks[h_idx].kind {
                        table = table.child(render_table_row(&blocks[h_idx], cells, true));
                    }
                }
                let mut body = div().flex().flex_col().w_full();
                for r_idx in rows {
                    if let BlockKind::TableRow(cells) = &blocks[r_idx].kind {
                        body = body.child(render_table_row(&blocks[r_idx], cells, false));
                    }
                }
                if sticky {
                    table = table.child(
                        div()
                            .id(("notes-table-scroll", group_idx as u64))
                            .max_h(px(280.))
                            .overflow_y_scroll()
                            .child(body),
                    );
                } else {
                    table = table.child(body);
                }
                out.push(table.into_any_element());
                continue;
            }
            let markdown::MarkdownBlockGroup::Single(block_idx) = group else {
                continue;
            };
            let block = &blocks[block_idx];
            match &block.kind {
                BlockKind::Image { source, .. } => {
                    if let Some(local_path) = resolved_assets.get(source).and_then(|p| p.clone()) {
                        out.push(
                            div()
                                .py_1()
                                .child(
                                    div()
                                        .rounded(px(6.))
                                        .overflow_hidden()
                                        .child(
                                            img(local_path)
                                                .w(px(320.))
                                                .h(px(200.))
                                                .object_fit(ObjectFit::Contain),
                                        ),
                                )
                                .into_any_element(),
                        );
                    } else {
                        out.push(
                            div()
                                .px_2()
                                .py_1()
                                .rounded(px(6.))
                                .bg(colors.surface)
                                .text_xs()
                                .text_color(colors.muted)
                                .child(i18n::text("Image unavailable outside local note assets"))
                                .into_any_element(),
                        );
                    }
                }
                BlockKind::List => {
                    let mut list_col = div().flex().flex_col().gap_1();
                    let mut line_offset = 0usize;
                    for raw_line in block.text.split('\n') {
                        let is_task = raw_line.contains("☐ ") || raw_line.contains("☑ ");
                        if is_task && checklist_cursor < checklists.len() {
                            let item = &checklists[checklist_cursor];
                            let orig_idx = item.orig_idx;
                            checklist_cursor += 1;
                            let checked = item.checked;
                            list_col = list_col.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(("note-check", (block_idx as u64) * 1024 + orig_idx as u64))
                                            .flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap_2()
                                            .px_2()
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(colors.hover))
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.toggle_checklist(orig_idx, cx);
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(if checked { colors.focus } else { colors.muted })
                                                    .child(if checked { "☑" } else { "☐" }),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(if checked { colors.muted } else { colors.text })
                                                    .child(markdown::styled_checklist_from_parts(
                                                        item.plain_text.clone(),
                                                        &item.spans,
                                                        checked,
                                                        colors,
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .id(("note-check-up", (block_idx as u64) * 1024 + orig_idx as u64))
                                                    .px_1()
                                                    .rounded(px(3.))
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .text_color(colors.muted)
                                                    .hover(|s| s.bg(colors.hover).text_color(colors.text))
                                                    .child("↑")
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.move_checklist_line(orig_idx, true, cx);
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(("note-check-dn", (block_idx as u64) * 1024 + orig_idx as u64))
                                                    .px_1()
                                                    .rounded(px(3.))
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .text_color(colors.muted)
                                                    .hover(|s| s.bg(colors.hover).text_color(colors.text))
                                                    .child("↓")
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.move_checklist_line(orig_idx, false, cx);
                                                        }),
                                                    ),
                                            ),
                                    ),
                            );
                        } else {
                            list_col = list_col.child(
                                div().text_sm().text_color(colors.text).child(
                                    markdown::styled_text_slice(
                                        raw_line,
                                        line_offset,
                                        &block.spans,
                                        colors,
                                    ),
                                ),
                            );
                        }
                        line_offset += raw_line.len() + 1;
                    }
                    out.push(list_col.into_any_element());
                }
                BlockKind::Rule => {
                    out.push(div().my_2().h(px(1.)).bg(colors.border).into_any_element());
                }
                BlockKind::Heading(level) => {
                    let level = *level;
                    let matched_heading = visible_headings
                        .get(heading_cursor)
                        .filter(|entry| {
                            entry.section.level == level && entry.plain_text == block.text
                        });
                    if matched_heading.is_some() {
                        heading_cursor += 1;
                    }
                    let styled = markdown::styled_text(block.text.clone(), &block.spans, colors);
                    if let Some(entry) = matched_heading
                        .filter(|entry| entry.section.hidden_line_count > 0 || entry.is_collapsed)
                    {
                        let heading_idx = entry.section.index;
                        let hidden_count = entry.section.hidden_line_count;
                        let is_collapsed = entry.is_collapsed;
                        let chevron = if is_collapsed { "▸" } else { "▾" };
                        let row = div()
                            .id(("note-heading-fold", heading_idx as u64))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_1()
                            .py(px(2.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(|style| style.bg(colors.hover))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.toggle_heading_fold(heading_idx, cx);
                                }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .flex_shrink_0()
                                    .child(chevron),
                            )
                            .child(
                                match level {
                                    1 => div().text_xl(),
                                    2 => div().text_lg(),
                                    _ => div().text_base(),
                                }
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(colors.text)
                                .child(styled),
                            )
                            .when(is_collapsed && hidden_count > 0, |row| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(colors.surface)
                                        .text_xs()
                                        .text_color(colors.muted)
                                        .child(format!("+{hidden_count}")),
                                )
                            });
                        let spaced = match level {
                            1 => row.mt_2(),
                            _ => row.mt_1(),
                        };
                        out.push(spaced.into_any_element());
                    } else {
                        let element = div().font_weight(gpui::FontWeight::BOLD).text_color(colors.text);
                        let sized = match level {
                            1 => element.text_xl().pt_2(),
                            2 => element.text_lg().pt_1(),
                            _ => element.text_base().pt_1(),
                        };
                        out.push(sized.child(styled).into_any_element());
                    }
                }
                BlockKind::Code => {
                    out.push(
                        div()
                            .p_2()
                            .rounded(px(6.))
                            .bg(colors.code)
                            .border_1()
                            .border_color(colors.border)
                            .text_xs()
                            .text_color(colors.text)
                            .child(block.text.clone())
                            .into_any_element(),
                    );
                }
                BlockKind::Quote => {
                    out.push(
                        div()
                            .pl_3()
                            .py_1()
                            .border_l_1()
                            .border_color(colors.focus)
                            .text_sm()
                            .text_color(colors.secondary)
                            .child(markdown::styled_text(block.text.clone(), &block.spans, colors))
                            .into_any_element(),
                    );
                }
                BlockKind::TableHeader(_) | BlockKind::TableRow(_) => {}
                BlockKind::Paragraph => {
                    out.push(
                        div()
                            .text_sm()
                            .text_color(colors.text)
                            .child(markdown::styled_text(block.text.clone(), &block.spans, colors))
                            .into_any_element(),
                    );
                }
            }
        }
        if out.is_empty() {
            out.push(
                div()
                    .text_sm()
                    .text_color(colors.muted)
                    .child(i18n::text("Markdown preview updates as you write…"))
                    .into_any_element(),
            );
        }
        out
    }
}

impl Focusable for NotesWindow {
    fn focus_handle(&self, _: &App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl Render for NotesWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::palette(cx);
        let body_text = self.body_input.read(cx).text().to_owned();
        let body_hash = hash_note_body(&body_text);
        let stats = self.cached_note_stats(&body_text, body_hash);
        let sort_label = i18n::text(&format!("Sort: {}", self.sort.label()));
        let mode_label = i18n::text(self.view_mode.label());
        let stats_text = if stats.checklist_total > 0 {
            i18n::text(&format!(
                "{}w · {}/{} tasks",
                stats.words, stats.checklist_done, stats.checklist_total
            ))
        } else {
            i18n::text(&format!("{}w · {}c", stats.words, stats.chars))
        };

        let mut sidebar = div().flex().flex_col().gap_1().w_full();
        for &idx in &self.filtered {
            let note = &self.notes[idx];
            let note_id = note.entry.id.clone();
            let note_id_pin = note_id.clone();
            let note_id_up = note_id.clone();
            let note_id_down = note_id.clone();
            let is_selected = self.selected_id.as_deref() == Some(note.entry.id.as_str());
            let next_pinned = !note.pinned;
            let row = div()
                .id(("note-row", idx as u64))
                .flex()
                .flex_col()
                .gap(px(2.))
                .px_2p5()
                .py(px(7.))
                .rounded(px(8.))
                .border_1()
                .border_color(if is_selected { colors.border } else { gpui::rgba(0x00000000) })
                .cursor_pointer()
                .when(is_selected, |el| el.bg(colors.selected))
                .when(!is_selected, |el| el.hover(|s| s.bg(colors.hover)))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.load_note(&note_id, cx);
                    }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(colors.text)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(if note.pinned {
                                    format!("★ {}", note.entry.title)
                                } else {
                                    note.entry.title.clone()
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .when(self.sort == NoteSort::Manual, |bar| {
                                    bar.child(
                                        div()
                                            .id(("note-up", idx as u64))
                                            .px_1()
                                            .text_xs()
                                            .text_color(colors.muted)
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.reorder_note_dir(&note_id_up, true, cx);
                                                }),
                                            )
                                            .child("↑"),
                                    )
                                    .child(
                                        div()
                                            .id(("note-down", idx as u64))
                                            .px_1()
                                            .text_xs()
                                            .text_color(colors.muted)
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.reorder_note_dir(&note_id_down, false, cx);
                                                }),
                                            )
                                            .child("↓"),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("note-pin", idx as u64))
                                        .px_1()
                                        .text_xs()
                                        .text_color(if note.pinned { colors.focus } else { colors.muted })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_pin_for(&note_id_pin, next_pinned, cx);
                                            }),
                                        )
                                        .child(if note.pinned { "★" } else { "☆" }),
                                ),
                        ),
                )
                .when(!note.entry.subtitle.is_empty(), |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(note.entry.subtitle.clone()),
                    )
                });
            sidebar = sidebar.child(row);
        }
        if self.filtered.is_empty() {
            sidebar = sidebar.child(
                div()
                    .p_3()
                    .text_xs()
                    .text_color(colors.muted)
                    .child(i18n::text("No matching notes")),
            );
        }

        let preview_items = if self.view_mode != NotesViewMode::Edit {
            self.render_preview(&body_text, body_hash, colors, cx)
        } else {
            Vec::new()
        };

        let selected_for_delete = self.selected_id.clone();
        let delete_confirming = self
            .selected_id
            .as_ref()
            .is_some_and(|id| self.pending_delete_id.as_ref() == Some(id));

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(colors.window)
            .text_color(colors.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.platform && key.modifiers.shift && key.key == "p" {
                    this.toggle_float_on_top(window, cx);
                    return;
                }
                if key.modifiers.platform && key.key == "s" {
                    this.save_explicit(cx);
                    return;
                }
                if key.modifiers.platform && key.key == "n" {
                    this.begin_new_draft(window, cx);
                    return;
                }
                if key.modifiers.platform && key.key == "\\" {
                    this.view_mode = this.view_mode.next();
                    cx.notify();
                    return;
                }
                if key.key == "enter"
                    && !key.modifiers.platform
                    && !key.modifiers.control
                    && this.body_input.read(cx).focus_handle(cx).is_focused(window)
                {
                    this.body_input.update(cx, |input, cx| input.insert_newline(cx));
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .bg(colors.wash)
                    .border_b_1()
                    .border_color(colors.divider)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                self.pill_button("notes-new", i18n::text("+ New Note"), false, colors)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.begin_new_draft(window, cx);
                                        }),
                                    ),
                            )
                            .child(
                                self.pill_button("notes-sort", sort_label, false, colors)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.sort = this.sort.next();
                                            this.reload_list(cx);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                self.pill_button("notes-mode", mode_label, false, colors)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.view_mode = this.view_mode.next();
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                self.pill_button(
                                    "notes-float",
                                    i18n::text(if self.float_on_top { "Pinned on Top" } else { "Pin Window" }),
                                    self.float_on_top,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.toggle_float_on_top(window, cx);
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "notes-hide-recording",
                                    i18n::text(if self.hide_while_recording {
                                        "Hidden While Screen Recording"
                                    } else {
                                        "Hide While Screen Recording"
                                    }),
                                    self.hide_while_recording,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.toggle_hide_while_recording(window, cx);
                                    }),
                                ),
                            ),
                    )
                    .child(div().text_xs().text_color(colors.muted).child(stats_text)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(236.))
                            .flex_shrink_0()
                            .h_full()
                            .bg(colors.wash)
                            .border_r_1()
                            .border_color(colors.divider)
                            .child(
                                div()
                                    .p_2()
                                    .border_b_1()
                                    .border_color(colors.subtle_divider)
                                    .child(self.search_input.clone()),
                            )
                            .child(
                                div()
                                    .id("notes-sidebar-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .p_2()
                                    .overflow_y_scroll()
                                    .overflow_x_hidden()
                                    .track_scroll(&self.list_scroll)
                                    .child(sidebar),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(colors.subtle_divider)
                                    .child(div().flex_1().min_w_0().child(self.title_input.clone()))
                                    .child(
                                        self.pill_button(
                                            "note-auto-sort",
                                            i18n::text("Auto-Sort Tasks"),
                                            self.auto_sort_checked,
                                            colors,
                                        )
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_auto_sort_checked(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        self.pill_button(
                                            "note-active-pin",
                                            i18n::text(if self.active_pinned { "Unpin" } else { "Pin" }),
                                            self.active_pinned,
                                            colors,
                                        )
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_active_pin(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        self.pill_button("note-copy", i18n::text("Copy"), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.copy_active_markdown(cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        self.pill_button("note-save", i18n::text("Save"), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.save_explicit(cx);
                                                }),
                                            ),
                                    )
                                    .when_some(selected_for_delete, |bar, id| {
                                        bar.child(
                                            div()
                                                .id("note-delete")
                                                .px_2()
                                                .py_1()
                                                .rounded(px(6.))
                                                .text_xs()
                                                .cursor_pointer()
                                                .border_1()
                                                .border_color(colors.danger)
                                                .bg(if delete_confirming {
                                                    colors.danger
                                                } else {
                                                    colors.surface
                                                })
                                                .text_color(if delete_confirming {
                                                    colors.window
                                                } else {
                                                    colors.danger
                                                })
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    cx.listener(move |this, _, window, cx| {
                                                        this.request_or_confirm_delete(
                                                            id.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(i18n::text(if delete_confirming {
                                                    "Confirm Delete"
                                                } else {
                                                    "Delete"
                                                })),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1()
                                    .px_3()
                                    .py(px(6.))
                                    .border_b_1()
                                    .border_color(colors.subtle_divider)
                                    .child(
                                        self.pill_button("fmt-h2", "H2".into(), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.apply_markdown_insert(MarkdownInsert::Heading, cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        self.pill_button("fmt-b", i18n::text("Bold"), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.apply_markdown_insert(MarkdownInsert::Bold, cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        self.pill_button("fmt-i", i18n::text("Italic"), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.apply_markdown_insert(MarkdownInsert::Italic, cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        self.pill_button(
                                            "fmt-highlight",
                                            i18n::text("Highlight"),
                                            false,
                                            colors,
                                        )
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.apply_markdown_insert(
                                                    MarkdownInsert::Highlight,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                    .child(
                                        self.pill_button("fmt-list", i18n::text("List"), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.apply_markdown_insert(MarkdownInsert::BulletList, cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        self.pill_button("fmt-check", i18n::text("Checklist"), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.apply_markdown_insert(MarkdownInsert::Checklist, cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        self.pill_button("fmt-code", i18n::text("Code"), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.apply_markdown_insert(MarkdownInsert::CodeBlock, cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        self.pill_button("fmt-link", i18n::text("Link"), false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.apply_markdown_insert(MarkdownInsert::Link, cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        self.pill_button(
                                            "fmt-img",
                                            i18n::text("Attach Image/GIF…"),
                                            false,
                                            colors,
                                        )
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.attach_image(cx);
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_h_0()
                                    .when(self.view_mode != NotesViewMode::Preview, |pane| {
                                        pane.child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .min_h_0()
                                                .p_3()
                                                .when(self.view_mode == NotesViewMode::Split, |d| {
                                                    d.border_r_1().border_color(colors.border)
                                                })
                                                .child(self.body_input.clone()),
                                        )
                                    })
                                    .when(self.view_mode != NotesViewMode::Edit, |pane| {
                                        pane.child(
                                            div()
                                                .id("notes-preview-scroll")
                                                .flex_1()
                                                .min_w_0()
                                                .min_h_0()
                                                .p_3()
                                                .overflow_y_scroll()
                                                .overflow_x_hidden()
                                                .track_scroll(&self.preview_scroll)
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_2()
                                                        .children(preview_items),
                                                ),
                                        )
                                    }),
                            ),
                    ),
            )
            .when_some(self.status.as_ref(), |root, message| {
                let _ = window;
                root.child(
                    div()
                        .px_3()
                        .py_1()
                        .border_t_1()
                        .border_color(colors.border)
                        .text_xs()
                        .text_color(colors.muted)
                        .child(message.clone()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcast_core::{Entry, EntryKind};

    #[test]
    fn filter_note_indices_matches_title_and_markdown_body() {
        let notes = vec![
            NoteRecord {
                entry: Entry {
                    id: "1".into(),
                    kind: EntryKind::Note,
                    title: "Architecture".into(),
                    subtitle: "Design doc".into(),
                    target: "# Spec\n- [ ] Check bounds".into(),
                },
                pinned: true,
                sort_order: 0,
                updated_at: 10,
                created_at: 10,
            },
            NoteRecord {
                entry: Entry {
                    id: "2".into(),
                    kind: EntryKind::Note,
                    title: "Shopping".into(),
                    subtitle: "Milk".into(),
                    target: "Apples\nBananas".into(),
                },
                pinned: false,
                sort_order: 1,
                updated_at: 5,
                created_at: 5,
            },
        ];
        assert_eq!(filter_note_indices(&notes, ""), vec![0, 1]);
        assert_eq!(filter_note_indices(&notes, "bounds"), vec![0]);
        assert_eq!(filter_note_indices(&notes, "shop"), vec![1]);
        assert!(filter_note_indices(&notes, "missing").is_empty());
    }

    #[test]
    fn notes_window_preferences_default_opt_in_off_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes-window-prefs.json");
        assert!(!NotesWindowPreferences::load_from(&path).hide_while_screen_recording);

        let prefs = NotesWindowPreferences {
            hide_while_screen_recording: true,
            ..NotesWindowPreferences::default()
        };
        prefs.save_to(&path).unwrap();
        assert_eq!(NotesWindowPreferences::load_from(&path), prefs);

        // Corrupt JSON falls back safely to opt-in off.
        std::fs::write(&path, b"{not json").unwrap();
        assert!(!NotesWindowPreferences::load_from(&path).hide_while_screen_recording);

        // Symlink is ignored and falls back to opt-in off.
        #[cfg(unix)]
        {
            let target = dir.path().join("real.json");
            prefs.save_to(&target).unwrap();
            let link = dir.path().join("link-prefs.json");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert!(!NotesWindowPreferences::load_from(&link).hide_while_screen_recording);
        }

        assert_eq!(window_sharing_type_raw(true), 0);
        assert_eq!(window_sharing_type_raw(false), 1);
        assert_eq!(window_level_raw(true), 3);
        assert_eq!(window_level_raw(false), 0);
    }

    #[test]
    fn folded_preview_preserves_original_checklist_indices_and_heading_matching() {
        let body = "# ==Section One==\n- [ ] Task A\n## Sub\n- [ ] Task B\n# Section Two\n- [ ] Task C\n";
        let sections = parse_heading_sections(body);
        assert_eq!(sections.len(), 3);
        assert_eq!(plain_heading_text(&sections[0]), "Section One");

        // Collapse `# ==Section One==` (index 0), hiding Task A (0) and Task B (1).
        let collapsed = vec![0usize];
        let folded = fold_markdown_headings(body, &collapsed);
        assert!(!folded.contains("Task A"));
        assert!(!folded.contains("Task B"));
        assert!(folded.contains("Task C"));

        let visible_checks = visible_checklist_entries(body, &collapsed);
        assert_eq!(visible_checks.len(), 1);
        // Clicking the only visible checklist item must still map to original index 2 ("Task C").
        assert_eq!(visible_checks[0].0, 2);
        assert_eq!(visible_checks[0].1.text, "Task C");

        let toggled = toggle_checklist_item(body, visible_checks[0].0).unwrap();
        assert!(toggled.contains("- [ ] Task A"));
        assert!(toggled.contains("- [ ] Task B"));
        assert!(toggled.contains("- [x] Task C"));

        let dir = tempfile::tempdir().unwrap();
        let cache = NotesPreviewCache::build(body, collapsed.clone(), dir.path());
        assert!(cache.matches(body, hash_note_body(body), &collapsed));
        assert!(!cache.matches(body, hash_note_body(body), &[]));
        assert!(!cache.matches(&toggled, hash_note_body(&toggled), &collapsed));
        assert_eq!(cache.visible_headings.len(), 2);
        assert_eq!(cache.visible_headings[0].plain_text, "Section One");
        assert_eq!(cache.checklists.len(), 1);
        assert_eq!(cache.checklists[0].orig_idx, 2);
        assert_eq!(cache.checklists[0].plain_text, "Task C");
    }

    #[test]
    fn pinned_notes_toggle_join_all_spaces_behavior_bit() {
        let base = 0b100usize;
        let pinned = window_collection_behavior_raw(base, true);
        assert_eq!(pinned & NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES, 1);
        assert_eq!(pinned & base, base);
        let unpinned = window_collection_behavior_raw(pinned, false);
        assert_eq!(unpinned, base);
    }
}
