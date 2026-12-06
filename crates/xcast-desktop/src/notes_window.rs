use anyhow::Result;
use gpui::{
    div, img, prelude::*, px, size, App, Bounds, Context, Entity, Focusable, KeyDownEvent,
    ObjectFit, PathPromptOptions, ScrollHandle, StyledText, Window, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use xcast_core::{
    notes::{
        import_note_asset, insert_formatting, note_assets_dir, note_stats, parse_checklists,
        resolve_note_asset_path, toggle_checklist_item, MarkdownInsert, NoteRecord, NoteSort,
    },
    Store,
};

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

#[cfg(target_os = "macos")]
fn set_window_floating(floating: bool) {
    use cocoa::base::{id, nil};
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let app: id = msg_send![class!(NSApplication), sharedApplication];
        let windows: id = msg_send![app, windows];
        let count: usize = msg_send![windows, count];
        for index in 0..count {
            let window: id = msg_send![windows, objectAtIndex: index];
            if window == nil {
                continue;
            }
            let title: id = msg_send![window, title];
            if title == nil {
                continue;
            }
            let text: *const std::ffi::c_char = msg_send![title, UTF8String];
            if !text.is_null() && std::ffi::CStr::from_ptr(text).to_bytes() == b"XCast Notes" {
                let level: isize = if floating { 3 } else { 0 };
                let _: () = msg_send![window, setLevel: level];
                break;
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn set_window_floating(_floating: bool) {}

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
    syncing_inputs: bool,
    search_input: Entity<TextInput>,
    title_input: Entity<TextInput>,
    body_input: Entity<TextInput>,
    list_scroll: ScrollHandle,
    preview_scroll: ScrollHandle,
    status: Option<String>,
    focus: gpui::FocusHandle,
}

impl NotesWindow {
    pub fn open(
        cx: &mut App,
        revision: Arc<AtomicU64>,
        select_id: Option<String>,
        create_new: bool,
    ) -> Result<WindowHandle<Self>> {
        let store = Store::open(&xcast_core::default_db_path())?;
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
                    title: Some("XCast Notes".into()),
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
                    window.set_window_title("XCast Notes");
                    Self::new(store, revision, select_id, create_new, window, cx)
                })
            },
        )
    }

    fn new(
        store: Store,
        revision: Arc<AtomicU64>,
        select_id: Option<String>,
        create_new: bool,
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
            syncing_inputs: false,
            search_input,
            title_input,
            body_input,
            list_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            status: None,
            focus,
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
        self.syncing_inputs = true;
        self.title_input.update(cx, |input, cx| input.set_text("", cx));
        self.body_input.update(cx, |input, cx| input.set_text("", cx));
        self.syncing_inputs = false;
        self.status = None;
        let title_focus = self.title_input.read(cx).focus_handle(cx);
        window.focus(&title_focus);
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
        if let Some(updated) = toggle_checklist_item(&body, checklist_index) {
            self.syncing_inputs = true;
            self.body_input
                .update(cx, |input, cx| input.set_text(&updated, cx));
            self.syncing_inputs = false;
            self.autosave_active(cx);
        }
    }

    fn toggle_float_on_top(&mut self, cx: &mut Context<Self>) {
        self.float_on_top = !self.float_on_top;
        set_window_floating(self.float_on_top);
        self.status = Some(i18n::text(if self.float_on_top {
            "Notes window pinned on top"
        } else {
            "Notes window unpinned"
        }));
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

    fn render_preview(&self, body: &str, colors: theme::Palette, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        use markdown::BlockKind;
        let blocks = markdown::blocks(body);
        let checklists = parse_checklists(body);
        let assets_dir = note_assets_dir();
        let mut checklist_cursor = 0usize;
        let mut out = Vec::with_capacity(blocks.len());

        for (block_idx, block) in blocks.into_iter().enumerate() {
            match block.kind {
                BlockKind::Image { source, .. } => {
                    if let Some(local_path) = resolve_note_asset_path(&source, &assets_dir) {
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
                    for (line_idx, raw_line) in block.text.split('\n').enumerate() {
                        let is_task = raw_line.contains("☐ ") || raw_line.contains("☑ ");
                        if is_task && checklist_cursor < checklists.len() {
                            let idx = checklist_cursor;
                            checklist_cursor += 1;
                            let checked = checklists[idx].checked;
                            let display_text = checklists[idx].text.clone();
                            list_col = list_col.child(
                                div()
                                    .id(("note-check", (block_idx as u64) * 1024 + idx as u64))
                                    .flex()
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
                                            this.toggle_checklist(idx, cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(if checked { colors.focus } else { colors.muted })
                                            .child(if checked { "☑" } else { "☐" }),
                                    )
                                    .child({
                                        let len = display_text.len();
                                        let highlights = if checked && len > 0 {
                                            vec![(
                                                0..len,
                                                gpui::HighlightStyle {
                                                    strikethrough: Some(
                                                        gpui::StrikethroughStyle::default(),
                                                    ),
                                                    ..Default::default()
                                                },
                                            )]
                                        } else {
                                            Vec::new()
                                        };
                                        div()
                                            .text_sm()
                                            .text_color(if checked { colors.muted } else { colors.text })
                                            .child(
                                                StyledText::new(display_text)
                                                    .with_highlights(highlights),
                                            )
                                    }),
                            );
                        } else {
                            let _ = line_idx;
                            list_col = list_col.child(
                                div().text_sm().text_color(colors.text).child(raw_line.to_owned()),
                            );
                        }
                    }
                    out.push(list_col.into_any_element());
                }
                BlockKind::Rule => {
                    out.push(div().my_2().h(px(1.)).bg(colors.border).into_any_element());
                }
                BlockKind::Heading(level) => {
                    let element = div().font_weight(gpui::FontWeight::BOLD).text_color(colors.text);
                    let sized = match level {
                        1 => element.text_xl().pt_2(),
                        2 => element.text_lg().pt_1(),
                        _ => element.text_base().pt_1(),
                    };
                    out.push(sized.child(block.text).into_any_element());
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
                            .child(block.text)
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
                            .child(block.text)
                            .into_any_element(),
                    );
                }
                BlockKind::TableHeader(_) | BlockKind::TableRow(_) => {
                    let (is_header, cells) = match block.kind {
                        BlockKind::TableHeader(cells) => (true, cells),
                        BlockKind::TableRow(cells) => (false, cells),
                        _ => unreachable!(),
                    };
                    let mut row = div().flex().w_full().border_b_1().border_color(colors.border);
                    for cell in cells {
                        row = row.child(
                            div()
                                .flex_1()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .when(is_header, |d| d.font_weight(gpui::FontWeight::BOLD).bg(colors.surface))
                                .text_color(colors.text)
                                .child(cell),
                        );
                    }
                    out.push(row.into_any_element());
                }
                BlockKind::Paragraph => {
                    let highlights = block
                        .spans
                        .iter()
                        .map(|span| {
                            (
                                span.start..span.end,
                                gpui::HighlightStyle {
                                    font_weight: span.bold.then_some(gpui::FontWeight::BOLD),
                                    font_style: span.italic.then_some(gpui::FontStyle::Italic),
                                    background_color: span.code.then_some(colors.surface.into()),
                                    strikethrough: span
                                        .strike
                                        .then_some(gpui::StrikethroughStyle::default()),
                                    ..Default::default()
                                },
                            )
                        })
                        .collect::<Vec<_>>();
                    out.push(
                        div()
                            .text_sm()
                            .text_color(colors.text)
                            .child(StyledText::new(block.text).with_highlights(highlights))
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
        let stats = note_stats(&body_text);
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
            self.render_preview(&body_text, colors, cx)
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
                    this.toggle_float_on_top(cx);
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
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_float_on_top(cx);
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
}
