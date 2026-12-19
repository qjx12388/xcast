use crate::{
    ai::{
        build_chat_run_options, clear_unread_on_open, dequeue_followup, enqueue_followup,
        load_history, next_effort, resolve_launcher_settings, restore_failed_send,
        update_unread_on_completion,
    },
    i18n,
    input::TextInput,
    theme,
};
use anyhow::Result;
use gpui::{
    div, prelude::*, px, size, App, Bounds, ClipboardItem, Context, Entity, Focusable,
    HighlightStyle, Hsla, KeyDownEvent, PathPromptOptions, SharedString, StyledText, Timer, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};
use xcast_core::{
    ai::{self, ImageAttachment, ProviderCatalog, ProviderProfile, ReasoningEffort},
    ai_attach,
    ai_history::{self, ConversationFilter, History, Message},
    ai_workspace::{self, AiAgent, AiProject, AiSkill, MemoryCandidate, MemoryStore},
    default_db_path,
    mcp::{self, McpApprovalStore, McpServerConfig, ToolCallRecord},
    notes::{
        fold_markdown_headings, insert_formatting, note_stats, parse_checklists,
        parse_heading_sections, reorder_list_item, split_inline_highlights,
        toggle_and_sort_checklist_item, visible_heading_sections, HeadingSection, HighlightSegment, MarkdownInsert, NoteRecord, NoteSort,
    },
    Store,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotesViewMode {
    Edit,
    Split,
    Preview,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotePreviewLine {
    Heading {
        section: HeadingSection,
        collapsed: bool,
    },
    CodeLine(String),
    QuoteLine(String),
    ChecklistLine {
        checked: bool,
        text: String,
    },
    BulletLine(String),
    ParagraphLine(String),
    Blank,
}

pub(crate) fn highlight_tint(colors: theme::Palette) -> Hsla {
    let mut tint: Hsla = colors.focus.into();
    tint.a = 0.24;
    tint
}

pub(crate) fn toggle_heading_collapsed(collapsed: &mut Vec<usize>, heading_index: usize) {
    if let Some(pos) = collapsed.iter().position(|&idx| idx == heading_index) {
        collapsed.remove(pos);
    } else {
        collapsed.push(heading_index);
        collapsed.sort_unstable();
        collapsed.dedup();
    }
}

pub(crate) fn prune_collapsed_headings(collapsed: &mut Vec<usize>, heading_count: usize) {
    collapsed.retain(|&idx| idx < heading_count);
}

pub(crate) fn build_highlighted_styled_text(text: &str, highlight_bg: Hsla) -> StyledText {
    let mut display = String::with_capacity(text.len());
    let mut highlights = Vec::new();
    for segment in split_inline_highlights(text) {
        match segment {
            HighlightSegment::Plain(plain) => display.push_str(plain),
            HighlightSegment::Highlighted(inner) => {
                let start = display.len();
                display.push_str(inner);
                let end = display.len();
                if end > start {
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            background_color: Some(highlight_bg),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
    }
    StyledText::new(display).with_highlights(highlights)
}

fn parse_preview_fence_open(raw_line: &str) -> Option<(u8, usize)> {
    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return None;
    }
    let rest = &line[leading_spaces..];
    let first = *rest.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let len = rest.bytes().take_while(|&b| b == first).count();
    if len < 3 {
        return None;
    }
    if first == b'`' && rest[len..].contains('`') {
        return None;
    }
    Some((first, len))
}

fn is_preview_fence_close(raw_line: &str, fence_ch: u8, fence_len: usize) -> bool {
    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return false;
    }
    let rest = &line[leading_spaces..];
    let len = rest.bytes().take_while(|&b| b == fence_ch).count();
    len >= fence_len && rest[len..].trim().is_empty()
}

fn is_atx_heading_line(raw_line: &str) -> bool {
    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return false;
    }
    let rest = &line[leading_spaces..];
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return false;
    }
    let after = &rest[hashes..];
    after.is_empty() || after.starts_with(' ') || after.starts_with('\t')
}

pub(crate) fn build_note_preview_lines(
    body: &str,
    collapsed_indices: &[usize],
) -> Vec<NotePreviewLine> {
    if body.is_empty() {
        return Vec::new();
    }
    let visible_headings = visible_heading_sections(body, collapsed_indices);
    let mut heading_iter = visible_headings.into_iter();
    let folded = fold_markdown_headings(body, collapsed_indices);
    let mut out = Vec::new();
    let mut active_fence: Option<(u8, usize)> = None;

    for raw_line in folded.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((fence_ch, fence_len)) = active_fence {
            if is_preview_fence_close(line, fence_ch, fence_len) {
                active_fence = None;
            } else {
                out.push(NotePreviewLine::CodeLine(line.to_owned()));
            }
            continue;
        }
        if let Some(fence) = parse_preview_fence_open(line) {
            active_fence = Some(fence);
            continue;
        }
        if line.trim().is_empty() {
            out.push(NotePreviewLine::Blank);
            continue;
        }
        if is_atx_heading_line(line) {
            if let Some((section, collapsed)) = heading_iter.next() {
                out.push(NotePreviewLine::Heading { section, collapsed });
                continue;
            }
        }
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("> ") {
            out.push(NotePreviewLine::QuoteLine(rest.to_owned()));
        } else if let Some(rest) = trimmed
            .strip_prefix("- [ ] ")
            .or_else(|| trimmed.strip_prefix("* [ ] "))
            .or_else(|| trimmed.strip_prefix("+ [ ] "))
        {
            out.push(NotePreviewLine::ChecklistLine {
                checked: false,
                text: rest.to_owned(),
            });
        } else if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
            .or_else(|| trimmed.strip_prefix("* [x] "))
            .or_else(|| trimmed.strip_prefix("* [X] "))
            .or_else(|| trimmed.strip_prefix("+ [x] "))
            .or_else(|| trimmed.strip_prefix("+ [X] "))
        {
            out.push(NotePreviewLine::ChecklistLine {
                checked: true,
                text: rest.to_owned(),
            });
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            out.push(NotePreviewLine::BulletLine(rest.to_owned()));
        } else {
            out.push(NotePreviewLine::ParagraphLine(line.to_owned()));
        }
    }
    out
}

pub struct PopoutNotesWindow {
    store: Store,
    notes: Vec<NoteRecord>,
    filtered: Vec<usize>,
    selected_id: Option<String>,
    pending_delete_id: Option<String>,
    sort: NoteSort,
    view_mode: NotesViewMode,
    auto_sort_checked: bool,
    collapsed_headings: HashMap<String, Vec<usize>>,
    active_pinned: bool,
    syncing_inputs: bool,
    search_input: Entity<TextInput>,
    title_input: Entity<TextInput>,
    body_input: Entity<TextInput>,
    status: String,
    focus: gpui::FocusHandle,
}

impl PopoutNotesWindow {
    pub fn open_notes_window(
        slot: &mut Option<WindowHandle<Self>>,
        initial_note_id: Option<String>,
        cx: &mut App,
    ) -> Result<()> {
        if let Some(handle) = slot.as_ref() {
            if handle
                .update(cx, |view, window, cx| {
                    view.reload(initial_note_id.clone(), cx);
                    window.activate_window();
                    cx.notify();
                })
                .is_ok()
            {
                return Ok(());
            }
            *slot = None;
        }
        let store = Store::open(&default_db_path())?;
        let _ = store.init_notes();
        let handle = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(860.), px(620.)),
                    cx,
                ))),
                window_min_size: Some(size(px(640.), px(460.))),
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
                    Self::new(store, initial_note_id, window, cx)
                })
            },
        )?;
        *slot = Some(handle);
        Ok(())
    }

    fn new(
        store: Store,
        initial_note_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Search notes…"), cx);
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
            input.set_placeholder(&i18n::text("Write Markdown notes or checklists (- [ ])…"), cx);
            input
        });
        cx.observe(&search_input, |this, _, cx| {
            this.refresh_filter(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&title_input, |this, _, cx| {
            if !this.syncing_inputs {
                this.pending_delete_id = None;
                cx.notify();
            }
        })
        .detach();
        cx.observe(&body_input, |this, _, cx| {
            if !this.syncing_inputs {
                this.pending_delete_id = None;
                cx.notify();
            }
        })
        .detach();

        let focus = cx.focus_handle();
        let mut this = Self {
            store,
            notes: Vec::new(),
            filtered: Vec::new(),
            selected_id: None,
            pending_delete_id: None,
            sort: NoteSort::UpdatedDesc,
            view_mode: NotesViewMode::Split,
            auto_sort_checked: false,
            collapsed_headings: HashMap::new(),
            active_pinned: false,
            syncing_inputs: false,
            search_input,
            title_input,
            body_input,
            status: String::new(),
            focus,
        };
        this.reload(initial_note_id, cx);
        window.focus(&this.body_input.focus_handle(cx));
        this
    }

    fn reload(&mut self, select_id: Option<String>, cx: &mut Context<Self>) {
        match self.store.list_notes(self.sort) {
            Ok(notes) => {
                self.notes = notes;
                self.refresh_filter(cx);
                let target_id = select_id
                    .or_else(|| self.selected_id.clone())
                    .filter(|id| self.notes.iter().any(|n| &n.entry.id == id))
                    .or_else(|| self.filtered.first().map(|&idx| self.notes[idx].entry.id.clone()));
                if let Some(id) = target_id {
                    self.select_note(&id, cx);
                } else {
                    self.start_new_note(cx);
                }
            }
            Err(error) => {
                self.status = error.to_string();
            }
        }
    }

    fn refresh_filter(&mut self, cx: &Context<Self>) {
        let needle = self.search_input.read(cx).text().trim().to_lowercase();
        self.filtered = self
            .notes
            .iter()
            .enumerate()
            .filter(|(_, note)| {
                needle.is_empty()
                    || note.entry.title.to_lowercase().contains(&needle)
                    || note.entry.target.to_lowercase().contains(&needle)
            })
            .map(|(idx, _)| idx)
            .collect();
    }

    fn select_note(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(note) = self.notes.iter().find(|n| n.entry.id == id).cloned() else {
            return;
        };
        self.selected_id = Some(note.entry.id.clone());
        self.active_pinned = note.pinned;
        self.pending_delete_id = None;
        self.syncing_inputs = true;
        self.title_input
            .update(cx, |input, cx| input.set_text(&note.entry.title, cx));
        self.body_input
            .update(cx, |input, cx| input.set_text(&note.entry.target, cx));
        self.syncing_inputs = false;
        self.refresh_filter(cx);
    }

    fn start_new_note(&mut self, cx: &mut Context<Self>) {
        self.selected_id = None;
        self.active_pinned = false;
        self.pending_delete_id = None;
        self.syncing_inputs = true;
        self.title_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.body_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.syncing_inputs = false;
        self.refresh_filter(cx);
    }

    fn save_current(&mut self, cx: &mut Context<Self>) {
        let raw_title = self.title_input.read(cx).text().trim().to_owned();
        let body = self.body_input.read(cx).text().to_owned();
        let title = if raw_title.is_empty() {
            body.lines()
                .map(|l| l.trim().trim_start_matches('#').trim())
                .find(|l| !l.is_empty())
                .unwrap_or("Untitled Note")
                .chars()
                .take(48)
                .collect()
        } else {
            raw_title
        };
        match self.store.save_note_record(
            self.selected_id.as_deref(),
            &title,
            &body,
            Some(self.active_pinned),
        ) {
            Ok(saved) => {
                self.selected_id = Some(saved.entry.id.clone());
                self.active_pinned = saved.pinned;
                self.status = i18n::text("Note saved");
                self.reload(Some(saved.entry.id), cx);
            }
            Err(error) => {
                self.status = error.to_string();
            }
        }
        cx.notify();
    }

    fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id.clone() else {
            self.active_pinned = !self.active_pinned;
            cx.notify();
            return;
        };
        let next = !self.active_pinned;
        match self.store.set_note_pinned(&id, next) {
            Ok(()) => {
                self.active_pinned = next;
                self.status = i18n::text(if next { "Note pinned" } else { "Note unpinned" });
                self.reload(Some(id), cx);
            }
            Err(error) => self.status = error.to_string(),
        }
        cx.notify();
    }

    fn delete_current(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id.clone() else {
            self.start_new_note(cx);
            cx.notify();
            return;
        };
        if self.pending_delete_id.as_deref() != Some(&id) {
            self.pending_delete_id = Some(id);
            self.status = i18n::text("Click Delete again to remove note permanently");
            cx.notify();
            return;
        }
        match self.store.delete(&id) {
            Ok(()) => {
                self.pending_delete_id = None;
                self.selected_id = None;
                self.status = i18n::text("Note deleted");
                self.reload(None, cx);
            }
            Err(error) => self.status = error.to_string(),
        }
        cx.notify();
    }

    fn active_note_key(&self) -> String {
        self.selected_id
            .clone()
            .unwrap_or_else(|| "__draft__".to_owned())
    }

    fn toggle_heading_fold(&mut self, heading_index: usize, cx: &mut Context<Self>) {
        let key = self.active_note_key();
        let entry = self.collapsed_headings.entry(key).or_default();
        toggle_heading_collapsed(entry, heading_index);
        cx.notify();
    }

    fn toggle_all_headings(&mut self, body: &str, cx: &mut Context<Self>) {
        let sections = parse_heading_sections(body);
        let foldable: Vec<usize> = sections
            .iter()
            .filter(|s| s.hidden_line_count > 0)
            .map(|s| s.index)
            .collect();
        let key = self.active_note_key();
        let entry = self.collapsed_headings.entry(key).or_default();
        prune_collapsed_headings(entry, sections.len());
        if !entry.is_empty() {
            entry.clear();
        } else {
            *entry = foldable;
        }
        cx.notify();
    }

    fn insert_markdown(&mut self, kind: MarkdownInsert, cx: &mut Context<Self>) {
        let body = self.body_input.read(cx).text().to_owned();
        let next = insert_formatting(&body, kind);
        self.body_input
            .update(cx, |input, cx| input.set_text(&next, cx));
        cx.notify();
    }

    fn toggle_check(&mut self, index: usize, cx: &mut Context<Self>) {
        let body = self.body_input.read(cx).text().to_owned();
        if let Some(next) = toggle_and_sort_checklist_item(&body, index, self.auto_sort_checked) {
            self.body_input
                .update(cx, |input, cx| input.set_text(&next, cx));
            if self.selected_id.is_some() {
                self.save_current(cx);
            } else {
                cx.notify();
            }
        }
    }

    fn move_check(&mut self, index: usize, move_up: bool, cx: &mut Context<Self>) {
        let body = self.body_input.read(cx).text().to_owned();
        let Some(item) = parse_checklists(&body).into_iter().nth(index) else {
            return;
        };
        if let Some(next) = reorder_list_item(&body, item.line_index, move_up) {
            self.body_input
                .update(cx, |input, cx| input.set_text(&next, cx));
            if self.selected_id.is_some() {
                self.save_current(cx);
            } else {
                cx.notify();
            }
        }
    }
}

impl Focusable for PopoutNotesWindow {
    fn focus_handle(&self, _: &App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl Render for PopoutNotesWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::palette(cx);
        self.refresh_filter(cx);
        let body = self.body_input.read(cx).text().to_owned();
        let stats = note_stats(&body);
        let checklist = parse_checklists(&body);
        let heading_sections = parse_heading_sections(&body);
        let note_key = self.active_note_key();
        let mut active_collapsed = self
            .collapsed_headings
            .get(&note_key)
            .cloned()
            .unwrap_or_default();
        prune_collapsed_headings(&mut active_collapsed, heading_sections.len());
        let has_foldable_headings = heading_sections.iter().any(|s| s.hidden_line_count > 0);
        let any_collapsed = !active_collapsed.is_empty();
        let highlight_bg = highlight_tint(colors);

        let mut list_col = div()
            .id("popout-notes-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for &idx in &self.filtered {
            let note = &self.notes[idx];
            let id = note.entry.id.clone();
            let active = self.selected_id.as_deref() == Some(&id);
            let title = if note.pinned {
                format!("★ {}", note.entry.title)
            } else {
                note.entry.title.clone()
            };
            list_col = list_col.child(
                div()
                    .id(SharedString::from(format!("popout-note:{id}")))
                    .px_2()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(if active { colors.selected } else { colors.card })
                    .hover(move |style| style.bg(colors.selected))
                    .child(div().text_sm().child(title))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .child(note.entry.subtitle.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_note(&id, cx);
                        window.focus(&this.body_input.focus_handle(cx));
                        cx.notify();
                    })),
            );
        }

        let mut checklist_panel = div().flex().flex_wrap().gap_2();
        for (idx, item) in checklist.into_iter().take(6).enumerate() {
            let mark = if item.checked { "[x]" } else { "[ ]" };
            checklist_panel = checklist_panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_md()
                    .bg(colors.surface)
                    .px_1p5()
                    .py_1()
                    .text_xs()
                    .child(
                        div()
                            .id(SharedString::from(format!("note-check:{idx}")))
                            .cursor_pointer()
                            .child(format!("{mark} {}", item.text))
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_check(idx, cx))),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("note-check-up:{idx}")))
                            .px_1()
                            .cursor_pointer()
                            .text_color(colors.muted)
                            .child("↑")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_check(idx, true, cx)
                            })),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("note-check-dn:{idx}")))
                            .px_1()
                            .cursor_pointer()
                            .text_color(colors.muted)
                            .child("↓")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_check(idx, false, cx)
                            })),
                    ),
            );
        }

        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .bg(colors.background)
            .text_color(colors.text)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                    && event.keystroke.key == "s"
                {
                    this.save_current(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .w(px(260.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .border_r_1()
                    .border_color(colors.divider)
                    .child(self.search_input.clone())
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .id("notes-new")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .hover(move |style| style.bg(colors.selected))
                                    .child(i18n::text("New Note"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_new_note(cx);
                                        window.focus(&this.title_input.focus_handle(cx));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("notes-sort")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(format!(
                                        "{}: {}",
                                        i18n::text("Sort"),
                                        self.sort.label()
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sort = this.sort.next();
                                        this.reload(None, cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(list_col),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_2()
                    .child(self.title_input.clone())
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .text_xs()
                            .child(
                                div()
                                    .id("fmt-h1")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child("H2")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.insert_markdown(MarkdownInsert::Heading, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .id("fmt-bold")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child("Bold")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.insert_markdown(MarkdownInsert::Bold, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .id("fmt-italic")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child("Italic")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.insert_markdown(MarkdownInsert::Italic, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .id("fmt-highlight")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text("Highlight"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.insert_markdown(MarkdownInsert::Highlight, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .id("fmt-code")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child("Code")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.insert_markdown(MarkdownInsert::CodeBlock, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .id("fmt-check")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child("Checklist")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.insert_markdown(MarkdownInsert::Checklist, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .id("fmt-list")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child("Bullet")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.insert_markdown(MarkdownInsert::BulletList, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .ml_auto()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("popout-note-autosort")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(if self.auto_sort_checked {
                                                colors.selected
                                            } else {
                                                colors.surface
                                            })
                                            .child(i18n::text("Auto-Sort Tasks"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.auto_sort_checked = !this.auto_sort_checked;
                                                cx.notify();
                                            })),
                                    )
                                    .when(
                                        has_foldable_headings && self.view_mode != NotesViewMode::Edit,
                                        |row| {
                                            let body_for_toggle = body.clone();
                                            row.child(
                                                div()
                                                    .id("popout-note-fold-all")
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_md()
                                                    .cursor_pointer()
                                                    .bg(colors.surface)
                                                    .child(i18n::text(if any_collapsed {
                                                        "Expand All"
                                                    } else {
                                                        "Collapse All"
                                                    }))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.toggle_all_headings(
                                                            &body_for_toggle,
                                                            cx,
                                                        );
                                                    })),
                                            )
                                        },
                                    )
                                    .child(
                                        div()
                                            .id("popout-note-mode-edit")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(if self.view_mode == NotesViewMode::Edit {
                                                colors.selected
                                            } else {
                                                colors.surface
                                            })
                                            .child(i18n::text("Edit"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.view_mode = NotesViewMode::Edit;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("popout-note-mode-split")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(if self.view_mode == NotesViewMode::Split {
                                                colors.selected
                                            } else {
                                                colors.surface
                                            })
                                            .child(i18n::text("Split"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.view_mode = NotesViewMode::Split;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("popout-note-mode-preview")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(if self.view_mode == NotesViewMode::Preview {
                                                colors.selected
                                            } else {
                                                colors.surface
                                            })
                                            .child(i18n::text("Preview"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.view_mode = NotesViewMode::Preview;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child({
                        let mut workspace = div().flex_1().min_h_0().flex().gap_2();
                        if self.view_mode != NotesViewMode::Preview {
                            workspace = workspace.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .child(self.body_input.clone()),
                            );
                        }
                        if self.view_mode != NotesViewMode::Edit {
                            let preview_lines =
                                build_note_preview_lines(&body, &active_collapsed);
                            let mut preview = div()
                                .id("popout-note-preview")
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .overflow_y_scroll()
                                .p_2()
                                .rounded_md()
                                .bg(colors.card)
                                .border_1()
                                .border_color(colors.divider)
                                .flex()
                                .flex_col()
                                .gap_1();
                            if preview_lines.is_empty() {
                                preview = preview.child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted)
                                        .child(i18n::text("Markdown preview (supports ==highlight== and collapsible # headings)")),
                                );
                            }
                            for line in preview_lines {
                                match line {
                                    NotePreviewLine::Heading { section, collapsed } => {
                                        let h_idx = section.index;
                                        let can_fold = section.hidden_line_count > 0;
                                        let chevron = if !can_fold {
                                            "•"
                                        } else if collapsed {
                                            "▸"
                                        } else {
                                            "▾"
                                        };
                                        let title_size = match section.level {
                                            1 => px(18.),
                                            2 => px(16.),
                                            3 => px(14.),
                                            _ => px(13.),
                                        };
                                        let mut row = div()
                                            .id(SharedString::from(format!(
                                                "popout-note-heading:{h_idx}"
                                            )))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .px_1()
                                            .py_0p5()
                                            .rounded_sm()
                                            .when(can_fold, |el| {
                                                el.cursor_pointer()
                                                    .hover(move |style| style.bg(colors.hover))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.toggle_heading_fold(h_idx, cx);
                                                    }))
                                            })
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.muted)
                                                    .child(chevron),
                                            )
                                            .child(
                                                div()
                                                    .text_size(title_size)
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .child(build_highlighted_styled_text(
                                                        &section.title,
                                                        highlight_bg,
                                                    )),
                                            );
                                        if collapsed && can_fold {
                                            row = row.child(
                                                div()
                                                    .ml_1()
                                                    .px_1()
                                                    .rounded_sm()
                                                    .bg(colors.badge)
                                                    .text_xs()
                                                    .text_color(colors.muted)
                                                    .child(format!(
                                                        "+{} {}",
                                                        section.hidden_line_count,
                                                        i18n::text("lines")
                                                    )),
                                            );
                                        }
                                        preview = preview.child(row);
                                    }
                                    NotePreviewLine::CodeLine(code) => {
                                        preview = preview.child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(colors.code)
                                                .text_xs()
                                                .child(code),
                                        );
                                    }
                                    NotePreviewLine::QuoteLine(quote) => {
                                        preview = preview.child(
                                            div()
                                                .pl_2()
                                                .border_l_2()
                                                .border_color(colors.focus)
                                                .text_sm()
                                                .text_color(colors.secondary)
                                                .child(build_highlighted_styled_text(
                                                    &quote,
                                                    highlight_bg,
                                                )),
                                        );
                                    }
                                    NotePreviewLine::ChecklistLine { checked, text } => {
                                        preview = preview.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .text_sm()
                                                .child(
                                                    div()
                                                        .text_color(if checked {
                                                            colors.focus
                                                        } else {
                                                            colors.muted
                                                        })
                                                        .child(if checked { "☑" } else { "☐" }),
                                                )
                                                .child(build_highlighted_styled_text(
                                                    &text,
                                                    highlight_bg,
                                                )),
                                        );
                                    }
                                    NotePreviewLine::BulletLine(item) => {
                                        preview = preview.child(
                                            div()
                                                .flex()
                                                .items_start()
                                                .gap_1()
                                                .text_sm()
                                                .child(div().text_color(colors.muted).child("•"))
                                                .child(build_highlighted_styled_text(
                                                    &item,
                                                    highlight_bg,
                                                )),
                                        );
                                    }
                                    NotePreviewLine::ParagraphLine(text) => {
                                        preview = preview.child(
                                            div()
                                                .text_sm()
                                                .child(build_highlighted_styled_text(
                                                    &text,
                                                    highlight_bg,
                                                )),
                                        );
                                    }
                                    NotePreviewLine::Blank => {
                                        preview = preview.child(div().h(px(6.)));
                                    }
                                }
                            }
                            workspace = workspace.child(preview);
                        }
                        workspace
                    })
                    .child(checklist_panel)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .id("popout-note-save")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.selected)
                                    .child(i18n::text("Save"))
                                    .on_click(cx.listener(|this, _, _, cx| this.save_current(cx))),
                            )
                            .child(
                                div()
                                    .id("popout-note-pin")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text(if self.active_pinned {
                                        "Unpin"
                                    } else {
                                        "Pin"
                                    }))
                                    .on_click(cx.listener(|this, _, _, cx| this.toggle_pin(cx))),
                            )
                            .child(
                                div()
                                    .id("popout-note-copy")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text("Copy Markdown"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let body = this.body_input.read(cx).text().to_owned();
                                        cx.write_to_clipboard(ClipboardItem::new_string(body));
                                        this.status = i18n::text("Copied");
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("popout-note-delete")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text("Delete"))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.delete_current(cx)),
                                    ),
                            )
                            .child(div().ml_auto().text_color(colors.muted).child(format!(
                                "{} {} · {} {} · {}/{} ✓",
                                stats.words,
                                i18n::text("words"),
                                stats.chars,
                                i18n::text("chars"),
                                stats.checklist_done,
                                stats.checklist_total,
                            ))),
                    )
                    .when(!self.status.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(self.status.clone()),
                        )
                    }),
            )
    }
}

pub struct PopoutAiChatWindow {
    history: History,
    history_path: std::path::PathBuf,
    filter: ConversationFilter,
    selected_id: Option<String>,
    settings: ai::Settings,
    profile: Option<ProviderProfile>,
    catalog: ProviderCatalog,
    agents: Vec<AiAgent>,
    projects: Vec<AiProject>,
    memory: MemoryStore,
    skills: Vec<AiSkill>,
    mcp_servers: Vec<McpServerConfig>,
    mcp_approvals: McpApprovalStore,
    tools: bool,
    allow_web_fetch: bool,
    reasoning_effort: ReasoningEffort,
    running: bool,
    generation: Arc<AtomicU64>,
    failed_send: Option<(String, Vec<Message>)>,
    queued_prompts: VecDeque<String>,
    editing_message_index: Option<usize>,
    pending_images: Vec<ImageAttachment>,
    last_citations: Vec<ai::CitationRef>,
    memory_candidates: Vec<MemoryCandidate>,
    last_docs: Vec<ai::Document>,
    last_prompt: String,
    search_input: Entity<TextInput>,
    composer: Entity<TextInput>,
    status: String,
    focus: gpui::FocusHandle,
}

impl PopoutAiChatWindow {
    pub fn open_ai_chat_window(slot: &mut Option<WindowHandle<Self>>, cx: &mut App) -> Result<()> {
        if let Some(handle) = slot.as_ref() {
            if handle
                .update(cx, |view, window, cx| {
                    view.reload_workspace();
                    if let Some(id) = view.selected_id.clone() {
                        if clear_unread_on_open(&mut view.history, &id) {
                            let _ = view.history.save(&view.history_path);
                        }
                    }
                    window.activate_window();
                    cx.notify();
                })
                .is_ok()
            {
                return Ok(());
            }
            *slot = None;
        }
        let handle = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(880.), px(680.)),
                    cx,
                ))),
                window_min_size: Some(size(px(640.), px(500.))),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("XCast AI Chat".into()),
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
                    window.set_window_title("XCast AI Chat");
                    Self::new(window, cx)
                })
            },
        )?;
        *slot = Some(handle);
        Ok(())
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Search conversations…"), cx);
            input
        });
        let composer = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_multiline(true, cx);
            input.set_placeholder(&i18n::text("Ask AI anything…"), cx);
            input
        });
        cx.observe(&search_input, |_, _, cx| cx.notify()).detach();

        let history = load_history();
        let (settings, profile, catalog, status) = match resolve_launcher_settings() {
            Ok((s, p, c)) => (s, p, c, String::new()),
            Err(err) => (
                ai::Settings::default(),
                None,
                ai::load_profiles().unwrap_or_default(),
                err.to_string(),
            ),
        };
        let selected_id = history
            .filtered(ConversationFilter::Active, "")
            .first()
            .map(|c| c.id.clone());
        let reasoning_effort = profile
            .as_ref()
            .map(|p| p.default_reasoning)
            .unwrap_or(ReasoningEffort::Off);

        let mut this = Self {
            history,
            history_path: ai_history::path(),
            filter: ConversationFilter::Active,
            selected_id,
            settings,
            profile,
            catalog,
            agents: ai_workspace::load_all_agents().unwrap_or_else(|_| ai_workspace::builtin_agents()),
            projects: ai_workspace::load_projects().unwrap_or_default(),
            memory: ai_workspace::load_memory().unwrap_or_default(),
            skills: ai_workspace::discover_skills().unwrap_or_default(),
            mcp_servers: default_db_path()
                .parent()
                .and_then(|d| mcp::load_all_servers(d).ok())
                .unwrap_or_default(),
            mcp_approvals: mcp::load_approvals().unwrap_or_default(),
            tools: false,
            allow_web_fetch: false,
            reasoning_effort,
            running: false,
            generation: Arc::new(AtomicU64::new(1)),
            failed_send: None,
            queued_prompts: VecDeque::new(),
            editing_message_index: None,
            pending_images: Vec::new(),
            last_citations: Vec::new(),
            memory_candidates: Vec::new(),
            last_docs: Vec::new(),
            last_prompt: String::new(),
            search_input,
            composer,
            status,
            focus: cx.focus_handle(),
        };
        if let Some(id) = this.selected_id.clone() {
            if clear_unread_on_open(&mut this.history, &id) {
                let _ = this.history.save(&this.history_path);
            }
        }
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                if let Some(id) = this.selected_id.clone() {
                    if clear_unread_on_open(&mut this.history, &id) {
                        let _ = this.history.save(&this.history_path);
                        cx.notify();
                    }
                }
            }
        })
        .detach();
        if this.selected_id.is_none() && ai::validate(&this.settings).is_ok() {
            let _ = this.new_chat();
        }
        window.focus(&this.composer.focus_handle(cx));
        this
    }

    fn reload_workspace(&mut self) {
        if let Ok((s, p, c)) = resolve_launcher_settings() {
            self.settings = s;
            self.profile = p;
            self.catalog = c;
        }
        self.agents =
            ai_workspace::load_all_agents().unwrap_or_else(|_| ai_workspace::builtin_agents());
        self.projects = ai_workspace::load_projects().unwrap_or_default();
        self.memory = ai_workspace::load_memory().unwrap_or_default();
        self.skills = ai_workspace::discover_skills().unwrap_or_default();
        self.mcp_servers = default_db_path()
            .parent()
            .and_then(|d| mcp::load_all_servers(d).ok())
            .unwrap_or_default();
        self.mcp_approvals = mcp::load_approvals().unwrap_or_default();
    }

    fn new_chat(&mut self) -> Result<String> {
        ai::validate(&self.settings)?;
        self.queued_prompts.clear();
        self.editing_message_index = None;
        self.pending_images.clear();
        self.last_citations.clear();
        self.memory_candidates.clear();
        let id = self
            .history
            .start_provider(&self.settings, self.tools, Vec::new())?;
        self.selected_id = Some(id.clone());
        Ok(id)
    }

    fn attach_files(&mut self, cx: &mut Context<Self>) {
        let Some(target_id) = self.selected_id.clone() else {
            return;
        };
        let task = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(i18n::text("Choose Text, PDF, or Image Attachments…").into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match task.await {
                Ok(Ok(Some(paths))) => paths,
                _ => return,
            };
            let res = cx
                .background_executor()
                .spawn(async move { ai_attach::read_attachments(&paths) })
                .await;
            let _ = this.update(cx, |win, cx| {
                match res {
                    Ok((docs, images)) => {
                        let doc_len = docs.len();
                        let img_len = images.len();
                        if let Ok(chat) = win.history.get_mut(&target_id) {
                            chat.documents = docs;
                        }
                        win.pending_images = images;
                        win.status = format!(
                            "{doc_len} docs, {img_len} images — {}",
                            i18n::text("attachments ready")
                        );
                    }
                    Err(err) => win.status = err.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ensure_chat_id(&mut self) -> Result<String> {
        if let Some(id) = self.selected_id.clone() {
            if self.history.get(&id).is_ok() {
                return Ok(id);
            }
        }
        self.new_chat()
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = self.composer.read(cx).text().to_owned();
        if self.running {
            match enqueue_followup(&mut self.queued_prompts, &prompt) {
                Ok(n) => {
                    self.composer.update(cx, |input, cx| input.set_text("", cx));
                    self.status = format!("{} ({n})", i18n::text("Queued follow-up"));
                }
                Err(error) => self.status = error.to_string(),
            }
            cx.notify();
            return;
        }
        let edit_index = self.editing_message_index.take();
        if let Err(error) = self.dispatch_prompt(prompt, edit_index, window, cx) {
            if edit_index.is_some() {
                self.editing_message_index = edit_index;
            }
            self.status = error.to_string();
        } else {
            self.composer.update(cx, |input, cx| input.set_text("", cx));
        }
        cx.notify();
    }

    fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let result = (|| -> Result<()> {
            let id = self.ensure_chat_id()?;
            let prompt = self.history.retry(&id)?;
            self.dispatch_prompt(prompt, None, window, cx)
        })();
        if let Err(error) = result {
            self.status = error.to_string();
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.running = false;
        self.failed_send = None;
        self.queued_prompts.clear();
        self.editing_message_index = None;
        let _ = self.history.save(&self.history_path);
        self.status = i18n::text("Stopped");
        cx.notify();
    }

    fn dispatch_prompt(
        &mut self,
        prompt: String,
        edit_index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        anyhow::ensure!(!self.running, "AI generation is already running");
        self.reload_workspace();
        ai::validate(&self.settings)?;
        let id = self.ensure_chat_id()?;
        let chat_snapshot = self.history.get(&id)?.clone();
        if edit_index.is_none() {
            ai::check_conversation(&self.settings, &chat_snapshot)?;
        }
        let previous_messages = chat_snapshot.messages.clone();
        let messages = if let Some(idx) = edit_index {
            self.history.edit_and_truncate(&id, idx, &prompt)?
        } else {
            self.history.send(&id, &prompt)?
        };
        self.failed_send = Some((id.clone(), previous_messages));
        let tool_log = Arc::new(Mutex::new(Vec::<ToolCallRecord>::new()));
        let (options, merged_docs) = build_chat_run_options(
            &self.history,
            &id,
            &prompt,
            &chat_snapshot.documents,
            self.pending_images.clone(),
            self.tools,
            self.reasoning_effort,
            self.allow_web_fetch,
            self.agents.first(),
            self.projects.first(),
            &self.memory,
            &self.skills,
            &self.mcp_servers,
            &self.mcp_approvals,
            Arc::clone(&tool_log),
        );
        self.last_docs = merged_docs.clone();
        self.last_prompt = prompt;
        self.last_citations.clear();
        self.memory_candidates.clear();
        let run_settings = self.settings.clone();
        let tools = self.tools;
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let active_generation = Arc::clone(&self.generation);
        let (sender, receiver) = mpsc::sync_channel::<std::result::Result<Option<String>, String>>(32);
        self.running = true;
        self.status = i18n::text("Generating AI response…");

        cx.background_executor()
            .spawn(async move {
                let result = ai::run_with_options(
                    &run_settings,
                    &messages,
                    &merged_docs,
                    tools,
                    &options,
                    &ai::RunLabels {
                        shared_sources: "Shared Sources",
                        read_only_tool: "Read-only Tool",
                    },
                    || active_generation.load(Ordering::Acquire) == generation,
                    |chunk| {
                        sender
                            .send(Ok(Some(chunk.to_owned())))
                            .map_err(|_| anyhow::anyhow!("AI output channel closed"))
                    },
                );
                let _ = sender.send(result.map(|_| None).map_err(|error| error.to_string()));
            })
            .detach();

        let target_id = id;
        cx.spawn_in(window, async move |this, cx| loop {
            let mut chunks = String::new();
            let mut completed: Option<std::result::Result<(), String>> = None;
            loop {
                match receiver.try_recv() {
                    Ok(Ok(Some(chunk))) => chunks.push_str(&chunk),
                    Ok(Ok(None)) => {
                        completed = Some(Ok(()));
                        break;
                    }
                    Ok(Err(error)) => {
                        completed = Some(Err(error));
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        completed = Some(Err("AI connection closed".to_owned()));
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
                if chunks.len() > 50_000 {
                    completed = Some(Err("AI response exceeds 50000 bytes".to_owned()));
                    break;
                }
            }
            let finished = completed.is_some();
            let still_running = this
                .update_in(cx, |win, window, cx| {
                    if win.generation.load(Ordering::Acquire) != generation {
                        return false;
                    }
                    if !chunks.is_empty() {
                        if let Err(err) = win.history.append(&target_id, &chunks) {
                            completed = Some(Err(err.to_string()));
                        }
                    }
                    if let Some(res) = completed.take() {
                        win.running = false;
                        if let Ok(mut guard) = tool_log.lock() {
                            let records = std::mem::take(&mut *guard);
                            if !records.is_empty() {
                                let _ = win.history.append_tool_calls(&target_id, records);
                            }
                        }
                        match res {
                            Ok(()) => {
                                win.failed_send = None;
                                win.pending_images.clear();
                                if let Ok(chat) = win.history.get(&target_id) {
                                    let reply_text = chat
                                        .messages
                                        .iter()
                                        .rev()
                                        .find(|m| m.role == "assistant")
                                        .map(|m| m.content.as_str())
                                        .unwrap_or("");
                                    win.last_citations =
                                        ai::extract_verified_citations(reply_text, &win.last_docs);
                                    if !win.history.is_private() && win.memory.enabled {
                                        win.memory_candidates =
                                            ai_workspace::extract_memory_candidates(
                                                &win.last_prompt,
                                                reply_text,
                                                &win.memory,
                                            );
                                    }
                                }
                                let is_viewing = window.is_window_active()
                                    && win.selected_id.as_deref() == Some(target_id.as_str());
                                update_unread_on_completion(
                                    &mut win.history,
                                    &target_id,
                                    is_viewing,
                                );
                                if let Err(err) = win.history.save(&win.history_path) {
                                    win.status = err.to_string();
                                } else {
                                    win.status = i18n::text("AI reply ready");
                                }
                                if let Some(next_prompt) = dequeue_followup(&mut win.queued_prompts) {
                                    if let Err(err) =
                                        win.dispatch_prompt(next_prompt, None, window, cx)
                                    {
                                        win.status = err.to_string();
                                    }
                                }
                            }
                            Err(err) => {
                                win.status = err;
                                if let Some((fid, prev)) = win.failed_send.take() {
                                    restore_failed_send(&mut win.history, &fid, prev);
                                }
                                let _ = win.history.save(&win.history_path);
                            }
                        }
                    }
                    cx.notify();
                    win.running
                })
                .unwrap_or(false);
            if !still_running || finished {
                break;
            }
            Timer::after(Duration::from_millis(50)).await;
        })
        .detach();
        Ok(())
    }
}

impl Focusable for PopoutAiChatWindow {
    fn focus_handle(&self, _: &App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl Render for PopoutAiChatWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::palette(cx);
        let unread_total = self.history.unread_count();
        let needle = self.search_input.read(cx).text().to_owned();
        let conversations: Vec<_> = self
            .history
            .filtered(self.filter, &needle)
            .into_iter()
            .cloned()
            .collect();

        let mut sidebar_list = div()
            .id("popout-ai-history")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for conv in conversations {
            let cid = conv.id.clone();
            let active = self.selected_id.as_deref() == Some(&cid);
            let is_unread = conv.unread;
            sidebar_list = sidebar_list.child(
                div()
                    .id(SharedString::from(format!("popout-chat:{cid}")))
                    .px_2()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(if active { colors.selected } else { colors.card })
                    .hover(move |style| style.bg(colors.selected))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when(is_unread, |el| {
                                el.child(
                                    div()
                                        .w(px(7.))
                                        .h(px(7.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(colors.focus),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .when(is_unread, |el| el.font_weight(gpui::FontWeight::SEMIBOLD))
                                    .child(conv.display_title()),
                            ),
                    )
                    .child(div().text_xs().text_color(colors.muted).child(conv.model.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_id = Some(cid.clone());
                        this.editing_message_index = None;
                        this.queued_prompts.clear();
                        if clear_unread_on_open(&mut this.history, &cid) {
                            let _ = this.history.save(&this.history_path);
                        }
                        cx.notify();
                    })),
            );
        }

        let active_chat = self
            .selected_id
            .as_deref()
            .and_then(|id| self.history.get(id).ok())
            .cloned();
        let mut transcript = div()
            .id("popout-ai-transcript")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_3();
        if let Some(chat) = &active_chat {
            for (idx, msg) in chat.messages.iter().enumerate() {
                let is_user = msg.role == "user";
                let content = msg.content.clone();
                transcript = transcript.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_2()
                        .rounded_md()
                        .bg(if is_user { colors.surface } else { colors.card })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted)
                                        .child(msg.role.clone()),
                                )
                                .when(is_user && !self.running, |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!("popout-edit:{idx}")))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(colors.background)
                                            .text_xs()
                                            .child(i18n::text("Edit"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.editing_message_index = Some(idx);
                                                this.composer.update(cx, |input, cx| {
                                                    input.set_text(&content, cx);
                                                });
                                                this.status = i18n::text(
                                                    "Editing prompt — submit to branch and resend",
                                                );
                                                window.focus(&this.composer.focus_handle(cx));
                                                cx.notify();
                                            })),
                                    )
                                }),
                        )
                        .child(div().text_sm().child(msg.content.clone())),
                );
            }
        }

        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .bg(colors.background)
            .text_color(colors.text)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                    && event.keystroke.key == "enter"
                {
                    this.send(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .w(px(250.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .border_r_1()
                    .border_color(colors.divider)
                    .child(self.search_input.clone())
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .text_xs()
                            .child(
                                div()
                                    .id("popout-ai-new")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.selected)
                                    .child(i18n::text("New Chat"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Err(err) = this.new_chat() {
                                            this.status = err.to_string();
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("popout-ai-filter")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(match self.filter {
                                        ConversationFilter::Active => "Active",
                                        ConversationFilter::Pinned => "Pinned",
                                        ConversationFilter::Archived => "Archived",
                                        ConversationFilter::Trash => "Trash",
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.filter = match this.filter {
                                            ConversationFilter::Active => ConversationFilter::Pinned,
                                            ConversationFilter::Pinned => ConversationFilter::Archived,
                                            ConversationFilter::Archived => ConversationFilter::Trash,
                                            ConversationFilter::Trash => ConversationFilter::Active,
                                        };
                                        cx.notify();
                                    })),
                            )
                            .when(unread_total > 0, |row| {
                                row.child(
                                    div()
                                        .ml_auto()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(colors.badge)
                                        .text_color(colors.focus)
                                        .child(format!("{unread_total} {}", i18n::text("unread"))),
                                )
                            }),
                    )
                    .child(sidebar_list),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(transcript)
                    .when(!self.last_citations.is_empty(), |el| {
                        let lines = self
                            .last_citations
                            .iter()
                            .map(|c| {
                                let tag = i18n::text(if c.verified { "Verified" } else { "Unverified" });
                                format!("[{}] {} ({}) — {tag}", c.source_id, c.doc_name, c.line_range)
                            })
                            .collect::<Vec<_>>()
                            .join(" · ");
                        el.child(
                            div()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .bg(colors.surface)
                                .child(format!("{}: {lines}", i18n::text("Source Citations"))),
                        )
                    })
                    .when(!self.memory_candidates.is_empty(), |el| {
                        let cands = self.memory_candidates.clone();
                        let mut bar = div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_1()
                            .text_xs()
                            .bg(colors.surface)
                            .child(i18n::text("Suggested Memory:"));
                        for (idx, cand) in cands.into_iter().enumerate() {
                            bar = bar
                                .child(format!("[{}] {}", cand.category, cand.content))
                                .child(
                                    div()
                                        .id(("popout-mem-save", idx as u64))
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(colors.selected)
                                        .child(i18n::text("Save Memory"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if idx < this.memory_candidates.len() {
                                                let item = this.memory_candidates.remove(idx);
                                                match ai_workspace::add_memory_item(
                                                    &item.content,
                                                    &item.category,
                                                    false,
                                                ) {
                                                    Ok(updated) => {
                                                        this.memory = updated;
                                                        this.status = i18n::text("Saved memory item");
                                                    }
                                                    Err(err) => this.status = err.to_string(),
                                                }
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(
                                    div()
                                        .id(("popout-mem-dismiss", idx as u64))
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(colors.background)
                                        .child(i18n::text("Dismiss"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if idx < this.memory_candidates.len() {
                                                this.memory_candidates.remove(idx);
                                                cx.notify();
                                            }
                                        })),
                                );
                        }
                        el.child(bar)
                    })
                    .when_some(self.editing_message_index, |el, idx| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .bg(colors.surface)
                                .child(format!(
                                    "{} #{}",
                                    i18n::text("Editing message"),
                                    idx + 1
                                ))
                                .child(
                                    div()
                                        .id("popout-ai-cancel-edit")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(colors.background)
                                        .child(i18n::text("Cancel Edit"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.editing_message_index = None;
                                            this.composer.update(cx, |input, cx| input.set_text("", cx));
                                            this.status.clear();
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .when(!self.queued_prompts.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .bg(colors.surface)
                                .child(format!(
                                    "{}: {}",
                                    i18n::text("Queued follow-ups"),
                                    self.queued_prompts.len()
                                ))
                                .child(
                                    div()
                                        .id("popout-ai-clear-queue")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(colors.background)
                                        .child(i18n::text("Clear Queue"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.queued_prompts.clear();
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .child(div().px_3().pt_2().child(self.composer.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .p_3()
                            .text_xs()
                            .when(self.running, |el| {
                                el.child(
                                    div()
                                        .id("popout-ai-stop")
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(colors.surface)
                                        .child(i18n::text("Stop Generating"))
                                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                                )
                                .child(
                                    div()
                                        .id("popout-ai-queue")
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(colors.selected)
                                        .child(i18n::text("Queue Follow-up"))
                                        .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                                )
                            })
                            .when(!self.running, |el| {
                                el.child(
                                    div()
                                        .id("popout-ai-send")
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(colors.selected)
                                        .child(i18n::text(
                                            if self.editing_message_index.is_some() {
                                                "Save & Resend"
                                            } else {
                                                "Send to AI"
                                            },
                                        ))
                                        .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                                )
                            })
                            .child(
                                div()
                                    .id("popout-ai-retry")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text("Retry Last Reply"))
                                    .on_click(cx.listener(|this, _, window, cx| this.retry(window, cx))),
                            )
                            .child(
                                div()
                                    .id("popout-ai-attach")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text("Attach…"))
                                    .on_click(cx.listener(|this, _, _, cx| this.attach_files(cx))),
                            )
                            .child(
                                div()
                                    .id("popout-ai-tools")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text(if self.tools {
                                        "Disable Tools"
                                    } else {
                                        "Enable Tools"
                                    }))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.tools = !this.tools;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("popout-ai-reason")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(format!(
                                        "{}: {}",
                                        i18n::text("Reasoning Effort"),
                                        self.reasoning_effort.label()
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reasoning_effort = next_effort(this.reasoning_effort);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("popout-ai-export")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text("Export MD"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(chat) = this
                                            .selected_id
                                            .as_deref()
                                            .and_then(|id| this.history.get(id).ok())
                                        {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                chat.to_markdown(),
                                            ));
                                            this.status = i18n::text(
                                                "Markdown transcript copied to clipboard",
                                            );
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                div()
                                    .id("popout-ai-profile")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(colors.surface)
                                    .child(i18n::text("Cycle AI Profile"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !this.catalog.profiles.is_empty() {
                                            let next_idx = this
                                                .profile
                                                .as_ref()
                                                .map(|p| p.id.clone())
                                                .and_then(|aid| {
                                                    this.catalog
                                                        .profiles
                                                        .iter()
                                                        .position(|p| p.id == aid)
                                                })
                                                .map(|i| (i + 1) % this.catalog.profiles.len())
                                                .unwrap_or(0);
                                            let next_id = this.catalog.profiles[next_idx].id.clone();
                                            if ai::activate_profile(&next_id).is_ok() {
                                                this.reload_workspace();
                                                if let Some(p) = &this.profile {
                                                    this.status =
                                                        format!("{} · {}", p.name, p.model);
                                                }
                                            }
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .when(!self.status.is_empty(), |el| {
                        el.child(
                            div()
                                .px_3()
                                .pb_2()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(self.status.clone()),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_preview_folds_headings_without_touching_code_fences_and_preserves_highlights() {
        let body = "\
# Intro
Mark ==important== text and `==literal==`.
## Sub
Child line
```md
# Not a heading
==not highlighted==
```
# Next
After next";

        let expanded = build_note_preview_lines(body, &[]);
        assert!(expanded.iter().any(|l| matches!(
            l,
            NotePreviewLine::Heading { section, collapsed: false } if section.title == "Intro" && section.index == 0
        )));
        assert!(expanded.iter().any(|l| matches!(
            l,
            NotePreviewLine::Heading { section, collapsed: false } if section.title == "Sub" && section.index == 1
        )));
        assert!(expanded
            .iter()
            .any(|l| matches!(l, NotePreviewLine::CodeLine(c) if c == "# Not a heading")));

        let mut collapsed = Vec::new();
        toggle_heading_collapsed(&mut collapsed, 0);
        assert_eq!(collapsed, vec![0]);

        let folded = build_note_preview_lines(body, &collapsed);
        assert!(folded.iter().any(|l| matches!(
            l,
            NotePreviewLine::Heading { section, collapsed: true } if section.title == "Intro"
        )));
        assert!(!folded
            .iter()
            .any(|l| matches!(l, NotePreviewLine::Heading { section, .. } if section.title == "Sub")));
        assert!(folded.iter().any(|l| matches!(
            l,
            NotePreviewLine::Heading { section, collapsed: false } if section.title == "Next" && section.index == 2
        )));
        assert!(folded
            .iter()
            .any(|l| matches!(l, NotePreviewLine::ParagraphLine(p) if p == "After next")));

        toggle_heading_collapsed(&mut collapsed, 0);
        assert!(collapsed.is_empty());

        let mut stale = vec![0, 5, 9];
        prune_collapsed_headings(&mut stale, 3);
        assert_eq!(stale, vec![0]);

        let segments = split_inline_highlights("Mark ==important== and `==literal==`.");
        assert_eq!(
            segments,
            vec![
                HighlightSegment::Plain("Mark "),
                HighlightSegment::Highlighted("important"),
                HighlightSegment::Plain(" and `==literal==`."),
            ]
        );
    }

    #[test]
    fn checklist_auto_sort_and_reorder_preserve_markdown_tasks() {
        let body = "- [ ] First\n- [ ] Second\n- [ ] Third";
        let sorted = toggle_and_sort_checklist_item(body, 0, true).unwrap();
        assert_eq!(sorted, "- [ ] Second\n- [ ] Third\n- [x] First");
        let moved = reorder_list_item(&sorted, 1, true).unwrap();
        assert_eq!(moved, "- [ ] Third\n- [ ] Second\n- [x] First");
    }
}
