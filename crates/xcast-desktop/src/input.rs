// Adapted from the GPUI 0.2.2 text input example (Apache-2.0).
// GPUI's EntityInputHandler is required for macOS marked-text/IME events.
use gpui::{
    actions, anchored, deferred, div, fill, point, prelude::*, px, relative, rgba, size, App,
    AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId,
    LineFragment, LineWrapper, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PaintQuad, Pixels, Point, ScrollHandle, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window,
};
use std::ops::Range;
use std::collections::HashMap;
use xcast_core::{emoji_symbols::{self, EmojiPreferences, EmojiSymbol}, LauncherUsage};
use unicode_segmentation::*;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, None),
        KeyBinding::new("delete", Delete, None),
        KeyBinding::new("left", Left, None),
        KeyBinding::new("right", Right, None),
        KeyBinding::new("shift-left", SelectLeft, None),
        KeyBinding::new("shift-right", SelectRight, None),
        KeyBinding::new("alt-left", WordLeft, None),
        KeyBinding::new("alt-right", WordRight, None),
        KeyBinding::new("alt-shift-left", SelectWordLeft, None),
        KeyBinding::new("alt-shift-right", SelectWordRight, None),
        KeyBinding::new("cmd-left", LineStart, None),
        KeyBinding::new("cmd-right", LineEnd, None),
        KeyBinding::new("cmd-shift-left", SelectLineStart, None),
        KeyBinding::new("cmd-shift-right", SelectLineEnd, None),
        KeyBinding::new("shift-home", SelectHome, None),
        KeyBinding::new("shift-end", SelectEnd, None),
        KeyBinding::new("alt-backspace", DeleteWordLeft, None),
        KeyBinding::new("alt-delete", DeleteWordRight, None),
        KeyBinding::new("cmd-backspace", DeleteLineStart, None),
        KeyBinding::new("cmd-delete", DeleteLineEnd, None),
        KeyBinding::new("cmd-z", Undo, None),
        KeyBinding::new("cmd-shift-z", Redo, None),
        KeyBinding::new("cmd-a", SelectAll, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-x", Cut, None),
        KeyBinding::new("home", Home, None),
        KeyBinding::new("end", End, None),
        KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, None),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("ctrl-a", SelectAll, None),
        KeyBinding::new("ctrl-c", Copy, None),
        KeyBinding::new("ctrl-v", Paste, None),
        KeyBinding::new("ctrl-x", Cut, None),
        KeyBinding::new("ctrl-z", Undo, None),
        KeyBinding::new("ctrl-shift-z", Redo, None),
        KeyBinding::new("ctrl-y", Redo, None),
        KeyBinding::new("ctrl-left", WordLeft, None),
        KeyBinding::new("ctrl-right", WordRight, None),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, None),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, None),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, None),
        KeyBinding::new("ctrl-delete", DeleteWordRight, None),
    ]);
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub fn bind_macos_emacs_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-a", LineStart, Some("TextInput")),
        KeyBinding::new("ctrl-e", LineEnd, Some("TextInput")),
        KeyBinding::new("ctrl-b", Left, Some("TextInput")),
        KeyBinding::new("ctrl-f", Right, Some("TextInput")),
        KeyBinding::new("ctrl-h", Backspace, Some("TextInput")),
        KeyBinding::new("ctrl-d", Delete, Some("TextInput")),
        KeyBinding::new("ctrl-k", DeleteLineEnd, Some("TextInput")),
        KeyBinding::new("ctrl-u", DeleteLineStart, Some("TextInput")),
        KeyBinding::new("ctrl-w", DeleteWordLeft, Some("TextInput")),
    ]);
}

actions!(
    text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        ShowCharacterPalette,
        Paste,
        Cut,
        Copy,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        LineStart,
        LineEnd,
        SelectLineStart,
        SelectLineEnd,
        SelectHome,
        SelectEnd,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteLineStart,
        DeleteLineEnd,
        Undo,
        Redo,
        Quit,
    ]
);

pub const FORM_TEXTAREA_VISIBLE_ROWS: usize = 4;
pub const FORM_TEXTAREA_LINE_HEIGHT: f32 = 22.;
pub const FORM_TEXTAREA_INNER_HEIGHT: f32 =
    FORM_TEXTAREA_LINE_HEIGHT * FORM_TEXTAREA_VISIBLE_ROWS as f32 + 4. * 2.;
pub const FORM_TEXTAREA_BOX_HEIGHT: f32 = FORM_TEXTAREA_INNER_HEIGHT + 2.;

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    masked: bool,
    editable: bool,
    multiline: bool,
    compact: bool,
    user_edited: bool,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Vec<VisualLine>,
    last_bounds: Option<Bounds<Pixels>>,
    last_line_height: Pixels,
    scroll_handle: ScrollHandle,
    is_selecting: bool,
    history: EditHistory,
    inline_enabled: bool,
    inline_locale: emoji_symbols::EmojiLocale,
    inline_prefs: EmojiPreferences,
    inline_usage: HashMap<String, LauncherUsage>,
    inline_query: Option<(Range<usize>, String)>,
    inline_items: Vec<&'static EmojiSymbol>,
    inline_selected: usize,
    inline_dismissed: Option<(Range<usize>, String)>,
    inline_frame: Option<fn(String) -> gpui::AnyElement>,
}

pub struct InlineEmojiAccepted(pub String);
impl gpui::EventEmitter<InlineEmojiAccepted> for TextInput {}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EditState {
    text: SharedString,
    selection: Range<usize>,
    reversed: bool,
}

#[derive(Default)]
struct EditHistory {
    undo: Vec<EditState>,
    redo: Vec<EditState>,
}

impl EditHistory {
    fn push(stack: &mut Vec<EditState>, state: EditState) {
        stack.push(state);
        // Keep large notes from retaining an unbounded copy for every edit.
        while stack.len() > 100 || stack.iter().map(|s| s.text.len()).sum::<usize>() > 1024 * 1024 {
            stack.remove(0);
        }
    }

    fn record(&mut self, state: EditState, masked: bool, composing: bool) {
        if masked || composing {
            return;
        }
        Self::push(&mut self.undo, state);
        self.redo.clear();
    }

    fn restore(&mut self, current: EditState, redo: bool) -> Option<EditState> {
        let (source, target) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let state = source.pop()?;
        Self::push(target, current);
        Some(state)
    }
}

fn word_boundary(content: &str, offset: usize, forward: bool) -> usize {
    if forward {
        content
            .unicode_word_indices()
            .map(|(start, word)| start + word.len())
            .find(|end| *end > offset)
            .unwrap_or(content.len())
    } else {
        content
            .unicode_word_indices()
            .map(|(start, _)| start)
            .take_while(|start| *start < offset)
            .last()
            .unwrap_or(0)
    }
}

fn line_boundary(content: &str, offset: usize, forward: bool) -> usize {
    if forward {
        content[offset..]
            .find('\n')
            .map(|end| offset + end)
            .unwrap_or(content.len())
    } else {
        content[..offset]
            .rfind('\n')
            .map(|start| start + 1)
            .unwrap_or(0)
    }
}

fn masked_index(content: &str, byte_index: usize) -> usize {
    content
        .grapheme_indices(true)
        .take_while(|(start, _)| *start < byte_index)
        .count()
}

fn content_index(content: &str, display_index: usize) -> usize {
    content
        .grapheme_indices(true)
        .nth(display_index)
        .map(|(start, _)| start)
        .unwrap_or(content.len())
}

fn valid_text_range(content: &str, range: Range<usize>) -> Range<usize> {
    let boundary = |index: usize| {
        let mut index = index.min(content.len());
        while !content.is_char_boundary(index) {
            index -= 1;
        }
        index
    };
    let start = boundary(range.start);
    start..boundary(range.end).max(start)
}

fn utf16_offset(content: &str, offset: usize) -> usize {
    let mut utf8_offset = 0;
    let mut utf16_count = 0;
    for ch in content.chars() {
        if utf16_count >= offset {
            break;
        }
        utf16_count += ch.len_utf16();
        utf8_offset += ch.len_utf8();
    }
    utf8_offset
}

fn marked_selection(text: &str, start: usize, selected: &Range<usize>) -> Range<usize> {
    start + utf16_offset(text, selected.start)..start + utf16_offset(text, selected.end)
}

fn line_ranges(content: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    let mut lines = Vec::new();
    for (index, ch) in content.char_indices() {
        if ch == '\n' {
            lines.push(start..index);
            start = index + 1;
        }
    }
    lines.push(start..content.len());
    lines
}

fn slice_line_with_wrap_indices(
    line_range: Range<usize>,
    text: &str,
    boundaries: impl IntoIterator<Item = usize>,
) -> Vec<Range<usize>> {
    let base = line_range.start;
    let slice = &text[line_range];
    let mut start = 0;
    let mut ranges = Vec::new();
    for boundary in boundaries {
        if boundary > start && boundary < slice.len() && slice.is_char_boundary(boundary) {
            ranges.push((base + start)..(base + boundary));
            start = boundary;
        }
    }
    ranges.push((base + start)..(base + slice.len()));
    ranges
}

fn wrapped_line_ranges(
    text: &str,
    wrap_width: Pixels,
    wrapper: &mut LineWrapper,
) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for line_range in line_ranges(text) {
        let slice = &text[line_range.clone()];
        if slice.is_empty() || wrap_width <= px(1.) {
            ranges.push(line_range);
            continue;
        }
        let fragments = [LineFragment::text(slice)];
        let boundaries: Vec<usize> = wrapper
            .wrap_line(&fragments, wrap_width)
            .map(|boundary| boundary.ix)
            .collect();
        ranges.extend(slice_line_with_wrap_indices(line_range, text, boundaries));
    }
    ranges
}

fn line_for_offset(lines: &[VisualLine], offset: usize) -> usize {
    lines
        .iter()
        .rposition(|line| line.range.start <= offset)
        .unwrap_or(0)
}

struct VisualLine {
    range: Range<usize>,
    layout: ShapedLine,
}

fn inline_query_at_boundary(text: &str, cursor: usize) -> Option<(Range<usize>, String)> {
    if cursor != text.len() && !text.grapheme_indices(true).any(|(offset, _)| offset == cursor) {
        return None;
    }
    emoji_symbols::inline_query(text, cursor)
}

fn eligible_inline_query(text: &str, selection: &Range<usize>, enabled: bool, editable: bool, masked: bool, composing: bool, focused: bool) -> Option<(Range<usize>, String)> {
    if enabled && editable && !masked && !composing && focused && selection.is_empty() {
        inline_query_at_boundary(text, selection.end)
    } else { None }
}

impl TextInput {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: "".into(),
            placeholder: crate::i18n::text("Search apps and commands").into(),
            masked: false,
            editable: true,
            multiline: false,
            compact: false,
            user_edited: false,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: Vec::new(),
            last_bounds: None,
            last_line_height: px(30.),
            scroll_handle: ScrollHandle::new(),
            is_selecting: false,
            history: EditHistory::default(),
            inline_enabled: false,
            inline_locale: super::i18n::emoji_locale(),
            inline_prefs: EmojiPreferences::default(),
            inline_usage: HashMap::new(),
            inline_query: None,
            inline_items: Vec::new(),
            inline_selected: 0,
            inline_dismissed: None,
            inline_frame: None,
        }
    }

    pub fn configure_inline_emoji(&mut self, enabled: bool, prefs: EmojiPreferences, usage: HashMap<String, LauncherUsage>, cx: &mut Context<Self>) {
        let locale = super::i18n::emoji_locale();
        if self.inline_enabled != enabled || self.inline_prefs != prefs || self.inline_usage != usage || self.inline_locale != locale {
            self.inline_enabled = enabled;
            self.inline_locale = locale;
            self.inline_prefs = prefs;
            self.inline_usage = usage;
            self.inline_query = None;
            self.inline_items.clear();
            if !enabled { self.inline_dismissed = None; }
            cx.notify();
        }
    }

    pub fn set_inline_emoji_frame(&mut self, frame: fn(String) -> gpui::AnyElement) {
        self.inline_frame = Some(frame);
    }

    pub(crate) fn refresh_inline_emoji(&mut self, window: &Window) {
        let query = eligible_inline_query(&self.content, &self.selected_range, self.inline_enabled,
            self.editable, self.masked, self.marked_range.is_some(), self.focus_handle.is_focused(window));
        if query != self.inline_query {
            if query != self.inline_dismissed { self.inline_dismissed = None; }
            self.inline_selected = 0;
            self.inline_query = query.clone();
            self.inline_items = query.as_ref().filter(|q| Some(*q) != self.inline_dismissed.as_ref())
                .map(|(_, q)| emoji_symbols::inline_suggestions_locale(q, 6, &self.inline_prefs, &self.inline_usage, self.inline_locale))
                .unwrap_or_default();
        }
    }

    fn inline_emoji_anchor(&self) -> Option<Point<Pixels>> {
        let bounds = self.last_bounds?;
        if self.last_layout.is_empty() { return None; }
        let row = line_for_offset(&self.last_layout, self.selected_range.end);
        let line = &self.last_layout[row];
        let index = self.selected_range.end.clamp(line.range.start, line.range.end) - line.range.start;
        Some(point(bounds.left() + line.layout.x_for_index(index), bounds.top() + self.last_line_height * (row + 1) as f32))
    }

    pub fn inline_emoji_items(&self) -> Vec<(String, String)> {
        self.inline_items.iter().map(|entry| (entry.value.clone(), super::i18n::emoji_name(entry).to_owned())).collect()
    }

    pub fn inline_emoji_selected(&self) -> usize { self.inline_selected }

    pub fn inline_emoji_accept_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        self.refresh_inline_emoji(window);
        let value = self.inline_items.get(index)?.value.clone();
        let range = self.inline_query.as_ref()?.0.clone();
        let range_utf16 = self.range_to_utf16(&range);
        self.replace_text_in_range(Some(range_utf16), &value, window, cx);
        self.inline_query = None;
        self.inline_items.clear();
        cx.emit(InlineEmojiAccepted(value.clone()));
        Some(value)
    }

    pub fn inline_emoji_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        self.inline_emoji_accept_index(self.inline_selected, window, cx)
    }

    pub fn inline_emoji_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        self.refresh_inline_emoji(window);
        if self.inline_items.is_empty() { return None; }
        match key {
            "up" => self.inline_selected = (self.inline_selected + self.inline_items.len() - 1) % self.inline_items.len(),
            "down" => self.inline_selected = (self.inline_selected + 1) % self.inline_items.len(),
            "enter" | "tab" => return self.inline_emoji_accept(window, cx),
            "escape" => {
                self.inline_dismissed = self.inline_query.clone();
                self.inline_items.clear();
            }
            _ => return None,
        }
        cx.notify();
        Some(String::new())
    }

    pub fn set_compact(&mut self, value: bool) {
        if self.compact != value {
            self.compact = value;
            self.last_line_height = px(0.);
        }
    }

    pub fn accessible_value(&self) -> String {
        if self.masked {
            "•".repeat(self.content.graphemes(true).count())
        } else {
            self.content.to_string()
        }
    }

    pub fn accessible_masked(&self) -> bool {
        self.masked
    }
    pub fn accessible_editable(&self) -> bool {
        self.editable
    }
    pub fn accessible_selection(&self) -> (usize, usize) {
        let start = self.content[..self.selected_range.start]
            .encode_utf16()
            .count();
        (
            start,
            self.content[self.selected_range.clone()]
                .encode_utf16()
                .count(),
        )
    }
    pub fn set_accessible_text(&mut self, value: &str, cx: &mut Context<Self>) {
        if self.editable {
            self.set_text(value, cx);
            self.user_edited = true;
        }
    }
    pub fn set_accessible_selection(
        &mut self,
        start: usize,
        length: usize,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = utf16_offset(&self.content, start)
            ..utf16_offset(&self.content, start.saturating_add(length));
        self.selection_reversed = false;
        self.reveal_cursor();
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn user_edited(&self) -> bool {
        self.user_edited
    }

    pub fn is_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    pub fn reset_inline_emoji(&mut self, cx: &mut Context<Self>) {
        if self.inline_query.is_none()
            && self.inline_items.is_empty()
            && self.inline_selected == 0
            && self.inline_dismissed.is_none()
        {
            return;
        }
        self.inline_query = None;
        self.inline_items.clear();
        self.inline_selected = 0;
        self.inline_dismissed = None;
        cx.notify();
    }

    pub fn set_text(&mut self, value: &str, cx: &mut Context<Self>) {
        self.reset_inline_emoji(cx);
        self.history = EditHistory::default();
        self.selection_reversed = false;
        self.user_edited = false;
        self.content = value.to_owned().into();
        self.selected_range = value.len()..value.len();
        self.marked_range = None;
        self.last_layout.clear();
        self.last_bounds = None;
        self.scroll_handle.set_offset(point(px(0.), px(0.)));
        self.reveal_cursor();
        cx.notify();
    }

    pub fn set_placeholder(&mut self, value: &str, cx: &mut Context<Self>) {
        self.placeholder = value.to_owned().into();
        cx.notify();
    }

    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        if self.masked != masked {
            self.history = EditHistory::default();
            self.masked = masked;
            cx.notify();
        }
    }

    pub fn set_editable(&mut self, editable: bool, cx: &mut Context<Self>) {
        self.editable = editable;
        cx.notify();
    }

    pub fn set_multiline(&mut self, multiline: bool, cx: &mut Context<Self>) {
        if self.multiline != multiline {
            self.multiline = multiline;
            cx.notify();
        }
    }

    pub fn insert_newline(&mut self, cx: &mut Context<Self>) {
        if !self.multiline || !self.editable {
            return;
        }
        self.record_edit();
        self.user_edited = true;
        let range = self.selected_range.clone();
        self.content =
            (self.content[..range.start].to_owned() + "\n" + &self.content[range.end..]).into();
        self.selected_range = range.start + 1..range.start + 1;
        self.selection_reversed = false;
        self.marked_range = None;
        self.reveal_cursor();
        cx.notify();
    }

    fn line_height_px(&self) -> f32 {
        if self.compact || !self.multiline {
            FORM_TEXTAREA_LINE_HEIGHT
        } else {
            30.
        }
    }

    fn multiline_visible_rows(&self) -> usize {
        if self.compact {
            FORM_TEXTAREA_VISIBLE_ROWS
        } else {
            5
        }
    }

    fn multiline_box_height_px(&self) -> f32 {
        self.line_height_px() * self.multiline_visible_rows() as f32 + 4. * 2.
    }

    fn reveal_cursor(&self) {
        if !self.multiline {
            self.scroll_handle.set_offset(point(px(0.), px(0.)));
            return;
        }
        let row = if !self.last_layout.is_empty() {
            line_for_offset(&self.last_layout, self.cursor_offset())
        } else {
            line_ranges(&self.content)
                .iter()
                .rposition(|line| line.start <= self.cursor_offset())
                .unwrap_or(0)
        };
        let line_height = if self.last_line_height > px(0.) {
            self.last_line_height
        } else {
            px(self.line_height_px())
        };
        let offset = self.scroll_handle.offset();
        let top = line_height * row as f32 + offset.y;
        let viewport = line_height * self.multiline_visible_rows() as f32;
        let y = if top < px(0.) {
            offset.y - top
        } else if top + line_height > viewport {
            offset.y + viewport - top - line_height
        } else {
            offset.y
        };
        self.scroll_handle.set_offset(point(px(0.), y));
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx)
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.previous_boundary(self.cursor_offset()), window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.next_boundary(self.cursor_offset()), window, cx)
    }

    fn edit_state(&self) -> EditState {
        EditState {
            text: self.content.clone(),
            selection: self.selected_range.clone(),
            reversed: self.selection_reversed,
        }
    }

    fn record_edit(&mut self) {
        // IME interim updates share the snapshot taken before composition began.
        self.history
            .record(self.edit_state(), self.masked, self.is_composing());
    }

    fn restore_edit(&mut self, redo: bool, cx: &mut Context<Self>) {
        if !self.editable || self.masked || self.is_composing() {
            return;
        }
        if let Some(state) = self.history.restore(self.edit_state(), redo) {
            self.content = state.text;
            self.selected_range = state.selection;
            self.selection_reversed = state.reversed;
            self.user_edited = true;
            self.reveal_cursor();
            cx.notify();
        }
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.restore_edit(false, cx);
    }
    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.restore_edit(true, cx);
    }

    fn delete_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        let cursor = self.cursor_offset();
        let range = if self.selected_range.is_empty() {
            offset.min(cursor)..offset.max(cursor)
        } else {
            self.selected_range.clone()
        };
        if range.is_empty() {
            return;
        }
        self.replace_text_in_range(Some(self.range_to_utf16(&range)), "", window, cx);
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.move_to(
            word_boundary(&self.content, self.cursor_offset(), false),
            cx,
        );
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.move_to(word_boundary(&self.content, self.cursor_offset(), true), cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.select_to(
            word_boundary(&self.content, self.cursor_offset(), false),
            cx,
        );
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.select_to(word_boundary(&self.content, self.cursor_offset(), true), cx);
    }

    fn line_start(&mut self, _: &LineStart, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.move_to(
            line_boundary(&self.content, self.cursor_offset(), false),
            cx,
        );
    }

    fn line_end(&mut self, _: &LineEnd, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.move_to(line_boundary(&self.content, self.cursor_offset(), true), cx);
    }

    fn select_line_start(&mut self, _: &SelectLineStart, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.select_to(
            line_boundary(&self.content, self.cursor_offset(), false),
            cx,
        );
    }

    fn select_line_end(&mut self, _: &SelectLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.select_to(line_boundary(&self.content, self.cursor_offset(), true), cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.select_to(0, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.is_composing() {
            return;
        }
        self.select_to(self.content.len(), cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_to(
            word_boundary(&self.content, self.cursor_offset(), false),
            window,
            cx,
        );
    }

    fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_to(
            word_boundary(&self.content, self.cursor_offset(), true),
            window,
            cx,
        );
    }

    fn delete_line_start(
        &mut self,
        _: &DeleteLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_to(
            line_boundary(&self.content, self.cursor_offset(), false),
            window,
            cx,
        );
    }

    fn delete_line_end(&mut self, _: &DeleteLineEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(
            line_boundary(&self.content, self.cursor_offset(), true),
            window,
            cx,
        );
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = !self.content.is_empty();

        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = if self.multiline {
                text.replace("\r\n", "\n")
            } else {
                text.replace(['\r', '\n'], " ")
            };
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        if !self.selected_range.is_empty() {
            if !self.masked {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    self.content[self.selected_range.clone()].to_string(),
                ));
            }
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.reveal_cursor();
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }

        let Some(bounds) = self.last_bounds.as_ref() else {
            return 0;
        };
        if self.last_layout.is_empty() {
            return 0;
        }
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let row = (0..self.last_layout.len())
            .find(|row| position.y < bounds.top() + self.last_line_height * (*row + 1) as f32)
            .unwrap_or(self.last_layout.len() - 1);
        let line = &self.last_layout[row];
        let index = line.layout.closest_index_for_x(position.x - bounds.left()) + line.range.start;
        if self.masked {
            content_index(&self.content, index)
        } else {
            index
        }
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.reveal_cursor();
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        utf16_offset(&self.content, offset)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editable {
            return;
        }
        self.user_edited = true;
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = valid_text_range(&self.content, range);
        self.record_edit();

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        self.reveal_cursor();
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editable {
            return;
        }
        self.user_edited = true;
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = valid_text_range(&self.content, range);
        self.record_edit();

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        self.selection_reversed = false;
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|selected| marked_selection(new_text, range.start, selected))
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());

        self.reveal_cursor();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.last_layout.is_empty() {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        let row = line_for_offset(&self.last_layout, range.start);
        let line = &self.last_layout[row];
        let start = range.start.clamp(line.range.start, line.range.end) - line.range.start;
        let end = range.end.clamp(line.range.start, line.range.end) - line.range.start;
        let display = |index| {
            if self.masked {
                masked_index(&self.content[line.range.clone()], index)
            } else {
                index
            }
        };
        let top = bounds.top() + self.last_line_height * row as f32;
        Some(Bounds::from_corners(
            point(bounds.left() + line.layout.x_for_index(display(start)), top),
            point(
                bounds.left() + line.layout.x_for_index(display(end)),
                top + self.last_line_height,
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        if self.last_layout.is_empty() {
            return None;
        }
        let top = self.last_bounds?.top();
        let row = (0..self.last_layout.len())
            .find(|row| point.y < top + self.last_line_height * (*row + 1) as f32)
            .unwrap_or(self.last_layout.len() - 1);
        let line = &self.last_layout[row];
        let utf8_index = line.layout.index_for_x(point.x - line_point.x)?;
        Some(self.offset_to_utf16(if self.masked {
            content_index(&self.content[line.range.clone()], utf8_index) + line.range.start
        } else {
            utf8_index + line.range.start
        }))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    lines: Vec<VisualLine>,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let line_height = window.line_height();
        let text_style = window.text_style();
        let font = text_style.font();
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let input = self.input.read(cx);
        if !input.multiline {
            style.size.height = line_height.into();
            return (window.request_layout(style, [], cx), ());
        }
        let visible_rows = input.multiline_visible_rows();
        let display_text: SharedString = if input.content.is_empty() {
            input.placeholder.clone()
        } else if input.masked {
            "*".repeat(input.content.graphemes(true).count()).into()
        } else {
            input.content.clone()
        };
        let layout_id = window.request_measured_layout(style, move |known, available, window, _cx| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let rows = if let Some(w) = width {
                let wrap_width = (w - px(4.)).max(px(0.));
                let mut wrapper = window.text_system().line_wrapper(font.clone(), font_size);
                wrapped_line_ranges(&display_text, wrap_width, &mut wrapper)
                    .len()
                    .max(visible_rows)
            } else {
                line_ranges(&display_text).len().max(visible_rows)
            };
            size(width.unwrap_or(px(0.)), line_height * rows as f32)
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            (
                input.placeholder.clone(),
                super::theme::palette(cx).muted.into(),
            )
        } else if input.masked {
            (
                "*".repeat(content.graphemes(true).count()).into(),
                style.color,
            )
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: 0,
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let ranges = if input.multiline {
            let wrap_width = (bounds.size.width - px(4.)).max(px(0.));
            let mut wrapper = window.text_system().line_wrapper(style.font(), font_size);
            wrapped_line_ranges(&display_text, wrap_width, &mut wrapper)
        } else {
            std::iter::once(0..display_text.len()).collect()
        };
        let line_height = window.line_height();
        let mut lines = Vec::with_capacity(ranges.len());
        let mut selection = Vec::new();
        let mut cursor_quad = None;
        for (row, range) in ranges.into_iter().enumerate() {
            let mut runs = Vec::new();
            if let Some(marked) = input.marked_range.as_ref() {
                let marked_start = if input.masked {
                    masked_index(&input.content, marked.start)
                } else {
                    marked.start
                };
                let marked_end = if input.masked {
                    masked_index(&input.content, marked.end)
                } else {
                    marked.end
                };
                let start = marked_start.clamp(range.start, range.end) - range.start;
                let end = marked_end.clamp(range.start, range.end) - range.start;
                if start > 0 {
                    runs.push(TextRun {
                        len: start,
                        ..run.clone()
                    });
                }
                if end > start {
                    runs.push(TextRun {
                        len: end - start,
                        underline: Some(UnderlineStyle {
                            color: Some(run.color),
                            thickness: px(1.),
                            wavy: false,
                        }),
                        ..run.clone()
                    });
                }
                if range.len() > end {
                    runs.push(TextRun {
                        len: range.len() - end,
                        ..run.clone()
                    });
                }
            } else {
                runs.push(TextRun {
                    len: range.len(),
                    ..run.clone()
                });
            }
            let layout = window.text_system().shape_line(
                display_text[range.clone()].to_owned().into(),
                font_size,
                &runs,
                None,
            );
            let top = bounds.top() + line_height * row as f32;
            let display_index = |offset: usize| {
                let local = offset.clamp(range.start, range.end) - range.start;
                if input.masked {
                    masked_index(&input.content, local)
                } else {
                    local
                }
            };
            if selected_range.is_empty() && cursor >= range.start && cursor <= range.end {
                cursor_quad = Some(fill(
                    Bounds::new(
                        point(
                            bounds.left() + layout.x_for_index(display_index(cursor)),
                            top,
                        ),
                        size(px(2.), line_height),
                    ),
                    gpui::blue(),
                ));
            } else if !selected_range.is_empty()
                && selected_range.start <= range.end
                && selected_range.end >= range.start
            {
                let start = selected_range.start.max(range.start);
                let end = selected_range.end.min(range.end);
                if end > start {
                    selection.push(fill(
                        Bounds::from_corners(
                            point(
                                bounds.left() + layout.x_for_index(display_index(start)),
                                top,
                            ),
                            point(
                                bounds.left() + layout.x_for_index(display_index(end)),
                                top + line_height,
                            ),
                        ),
                        rgba(0x2684ff36),
                    ));
                }
            }
            lines.push(VisualLine { range, layout });
        }
        PrepaintState {
            lines,
            cursor: cursor_quad,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        for selection in prepaint.selection.drain(..) {
            window.paint_quad(selection)
        }
        let line_height = window.line_height();
        for (row, line) in prepaint.lines.iter().enumerate() {
            line.layout
                .paint(
                    point(bounds.left(), bounds.top() + line_height * row as f32),
                    line_height,
                    window,
                    cx,
                )
                .unwrap();
        }

        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        self.input.update(cx, |input, cx| {
            let previous_anchor = input.inline_emoji_anchor();
            input.last_layout = std::mem::take(&mut prepaint.lines);
            input.last_bounds = Some(bounds);
            input.last_line_height = line_height;
            if !input.inline_items.is_empty() && previous_anchor != input.inline_emoji_anchor() {
                cx.notify();
            }
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_inline_emoji(window);
        let colors = super::theme::palette(cx);
        let popup = self.inline_emoji_anchor().filter(|_| !self.inline_items.is_empty()).map(|anchor| {
            let rows = self.inline_items.iter().enumerate().map(|(index, entry)| {
                div().id(SharedString::from(format!("inline-emoji:{index}")))
                    .relative().children(self.inline_frame.map(|frame| frame(format!("inline-emoji:{index}"))))
                    .px(px(10.)).py(px(4.)).w_full().overflow_hidden().whitespace_nowrap()
                    .when(index == self.inline_selected, |row| row.bg(colors.selected))
                    .child(format!("{}  {}", entry.value, super::i18n::emoji_name(entry)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.inline_emoji_accept_index(index, window, cx);
                    }))
            }).collect::<Vec<_>>();
            deferred(anchored().position(anchor).child(
                div().w(px(300.)).rounded(px(6.)).bg(colors.background).text_color(colors.text)
                    .text_size(px(14.)).children(rows)
            )).with_priority(2)
        });
        div()
            .flex()
            .key_context("TextInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .when(self.editable, |element| {
                element
                    .on_action(cx.listener(Self::left))
                    .on_action(cx.listener(Self::right))
            })
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::line_start))
            .on_action(cx.listener(Self::line_end))
            .on_action(cx.listener(Self::select_line_start))
            .on_action(cx.listener(Self::select_line_end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_line_start))
            .on_action(cx.listener(Self::delete_line_end))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .children(popup)
            .text_color(super::theme::palette(cx).text)
            .line_height(px(self.line_height_px()))
            .text_size(px(if self.compact { 13. } else { 18. }))
            .child(
                div()
                    .id("text-input-scroll")
                    .h(if self.multiline {
                        px(self.multiline_box_height_px())
                    } else {
                        px(30.)
                    })
                    .w_full()
                    .p(px(4.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .child(TextElement { input: cx.entity() }),
            )
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        content_index, line_boundary, line_ranges, marked_selection, masked_index, utf16_offset,
        valid_text_range, word_boundary, inline_query_at_boundary, eligible_inline_query, EditHistory, EditState,
    };

    fn edit(text: &str, selection: std::ops::Range<usize>) -> EditState {
        EditState {
            text: text.to_owned().into(),
            selection,
            reversed: false,
        }
    }

    #[test]
    fn inline_completion_requires_an_editable_focused_plain_collapsed_input() {
        let query = |range, enabled, editable, masked, composing, focused| {
            eligible_inline_query(":wave", &range, enabled, editable, masked, composing, focused)
        };
        assert!(query(5..5, true, true, false, false, true).is_some());
        assert!(query(0..5, true, true, false, false, true).is_none());
        assert!(query(5..5, false, true, false, false, true).is_none());
        assert!(query(5..5, true, false, false, false, true).is_none());
        assert!(query(5..5, true, true, true, false, true).is_none());
        assert!(query(5..5, true, true, false, true, true).is_none());
        assert!(query(5..5, true, true, false, false, false).is_none());
    }

    #[test]
    fn inline_query_rejects_cursor_inside_a_grapheme() {
        assert!(inline_query_at_boundary(":wave👩‍💻", ":wave".len()).is_some());
        assert!(inline_query_at_boundary(":wave‍💻", ":wave".len()).is_none());
        assert!(inline_query_at_boundary(":wave suffix", ":wave".len()).is_some());
    }

    #[test]
    fn word_and_line_navigation_use_unicode_byte_boundaries() {
        let text = "café, world!\n你好 👩‍💻";
        assert_eq!(word_boundary(text, 0, true), "café".len());
        assert_eq!(
            word_boundary(text, "café, ".len(), true),
            "café, world".len()
        );
        assert_eq!(
            word_boundary(text, "café, world!".len(), false),
            "café, ".len()
        );
        assert_eq!(
            line_boundary(text, text.len(), false),
            "café, world!\n".len()
        );
        assert_eq!(line_boundary(text, 0, true), "café, world!".len());
        assert_eq!(line_boundary(text, text.len(), true), text.len());
        for offset in text.char_indices().map(|(i, _)| i).chain([text.len()]) {
            for forward in [false, true] {
                assert!(text.is_char_boundary(word_boundary(text, offset, forward)));
                assert!(text.is_char_boundary(line_boundary(text, offset, forward)));
            }
        }
    }

    #[test]
    fn undo_restores_selection_and_redo_is_invalidated_by_new_edits() {
        let mut history = EditHistory::default();
        let before = edit("你好 café", 0..6);
        let after = edit("Hello café", 5..5);
        history.record(before.clone(), false, false);
        assert_eq!(history.restore(after.clone(), false), Some(before));
        assert_eq!(
            history.restore(edit("你好 café", 0..6), true),
            Some(after.clone())
        );
        history.restore(after, false).unwrap();
        history.record(edit("new", 3..3), false, false);
        assert!(history.restore(edit("newer", 5..5), true).is_none());
    }

    #[test]
    fn composition_is_one_edit_and_passwords_are_not_retained() {
        let mut history = EditHistory::default();
        let initial = edit("", 0..0);
        history.record(initial.clone(), false, false);
        for text in ["n", "ni", "你"] {
            history.record(edit(text, text.len()..text.len()), false, true);
        }
        assert_eq!(history.restore(edit("你", 3..3), false), Some(initial));
        assert!(history.restore(edit("", 0..0), false).is_none());
        let mut private = EditHistory::default();
        private.record(edit("secret", 6..6), true, false);
        assert!(private.undo.is_empty());
    }

    #[test]
    fn undo_history_has_count_and_memory_limits() {
        let mut history = EditHistory::default();
        for _ in 0..120 {
            history.record(edit("small", 0..0), false, false);
        }
        assert_eq!(history.undo.len(), 100);
        history.record(edit(&"a".repeat(1024 * 1024), 0..0), false, false);
        assert_eq!(history.undo.len(), 1);
        history.record(edit(&"a".repeat(1024 * 1024 + 1), 0..0), false, false);
        assert!(history.undo.is_empty());
    }

    #[test]
    fn marked_selection_is_relative_to_replacement_text() {
        let prefix = "前缀-";
        let marked = "👩你好";
        let selected = 2..3;
        let range = marked_selection(marked, prefix.len(), &selected);
        assert_eq!(&format!("{prefix}{marked}suffix")[range], "你");
        assert_eq!(utf16_offset(marked, 99), marked.len());
    }

    #[test]
    fn stale_ime_range_is_clamped_to_current_text() {
        assert_eq!(valid_text_range("", 1..1), 0..0);
        assert_eq!(valid_text_range("é", 1..9), 0..2);
    }

    #[test]
    fn multiline_ranges_preserve_empty_lines_and_utf8_offsets() {
        assert_eq!(line_ranges(""), vec![0..0]);
        assert_eq!(line_ranges("é\n\n中\n"), vec![0..2, 3..3, 4..7, 8..8]);
    }

    #[test]
    fn password_positions_follow_grapheme_boundaries() {
        let password = "aé👩‍💻z";
        let boundaries = [0, 1, 3, 14, 15];
        for (display, byte) in boundaries.into_iter().enumerate() {
            assert_eq!(masked_index(password, byte), display);
            assert_eq!(content_index(password, display), byte);
        }
        assert_eq!(content_index(password, 99), password.len());
    }

    #[test]
    fn compact_textarea_dimensions_align_with_visible_rows() {
        assert_eq!(super::FORM_TEXTAREA_VISIBLE_ROWS, 4);
        assert_eq!(super::FORM_TEXTAREA_LINE_HEIGHT, 22.);
        assert_eq!(super::FORM_TEXTAREA_INNER_HEIGHT, 96.);
        assert_eq!(super::FORM_TEXTAREA_BOX_HEIGHT, 98.);
    }

    #[test]
    fn slice_line_with_wrap_indices_handles_ascii_utf8_and_invalid_boundaries() {
        let text = "first\nhello world middle\n\n你好世界";
        let ranges = super::line_ranges(text);
        assert_eq!(
            super::slice_line_with_wrap_indices(ranges[1].clone(), text, [6, 6, 12, 99, 1]),
            vec![6..12, 12..18, 18..24]
        );
        assert_eq!(
            super::slice_line_with_wrap_indices(ranges[2].clone(), text, [0, 1]),
            vec![25..25]
        );
        // Offset 2 falls inside multi-byte UTF-8 char '你' and must be ignored safely.
        assert_eq!(
            super::slice_line_with_wrap_indices(ranges[3].clone(), text, [2, 6, 12]),
            vec![26..32, 32..38]
        );
    }
}
