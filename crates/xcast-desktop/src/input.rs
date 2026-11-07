// Adapted from the GPUI 0.2.2 text input example (Apache-2.0).
// GPUI's EntityInputHandler is required for macOS marked-text/IME events.
use gpui::{
    actions, div, fill, hsla, point, prelude::*, px, relative, rgb, rgba, size, App, Bounds,
    ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollHandle,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use std::ops::Range;
use unicode_segmentation::*;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, None),
        KeyBinding::new("delete", Delete, None),
        KeyBinding::new("left", Left, None),
        KeyBinding::new("right", Right, None),
        KeyBinding::new("shift-left", SelectLeft, None),
        KeyBinding::new("shift-right", SelectRight, None),
        KeyBinding::new("cmd-a", SelectAll, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-x", Cut, None),
        KeyBinding::new("home", Home, None),
        KeyBinding::new("end", End, None),
        KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, None),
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
        Quit,
    ]
);

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    masked: bool,
    editable: bool,
    multiline: bool,
    compact: bool,
    user_edited: bool,
    extension_search: bool,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Vec<VisualLine>,
    last_bounds: Option<Bounds<Pixels>>,
    last_line_height: Pixels,
    scroll_handle: ScrollHandle,
    is_selecting: bool,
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

impl TextInput {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: "".into(),
            placeholder: "Search apps and commands".into(),
            masked: false,
            editable: true,
            multiline: false,
            compact: false,
            user_edited: false,
            extension_search: false,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: Vec::new(),
            last_bounds: None,
            last_line_height: px(30.),
            scroll_handle: ScrollHandle::new(),
            is_selecting: false,
        }
    }

    pub fn set_compact(&mut self, value: bool) {
        self.compact = value;
    }

    pub fn set_extension_search(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.extension_search != value {
            self.extension_search = value;
            cx.notify();
        }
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

    pub fn set_text(&mut self, value: &str, cx: &mut Context<Self>) {
        self.user_edited = false;
        self.content = value.to_owned().into();
        self.selected_range = value.len()..value.len();
        self.marked_range = None;
        self.reveal_cursor();
        cx.notify();
    }

    pub fn set_placeholder(&mut self, value: &str, cx: &mut Context<Self>) {
        self.placeholder = value.to_owned().into();
        cx.notify();
    }

    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        if self.masked != masked {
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
        let range = self.selected_range.clone();
        self.content =
            (self.content[..range.start].to_owned() + "\n" + &self.content[range.end..]).into();
        self.selected_range = range.start + 1..range.start + 1;
        self.marked_range = None;
        self.reveal_cursor();
        cx.notify();
    }

    fn reveal_cursor(&self) {
        if !self.multiline {
            return;
        }
        let row = line_ranges(&self.content)
            .iter()
            .rposition(|line| line.start <= self.cursor_offset())
            .unwrap_or(0);
        let offset = self.scroll_handle.offset();
        let top = self.last_line_height * row as f32 + offset.y;
        let viewport = self.last_line_height * 5.;
        let y = if top < px(0.) {
            offset.y - top
        } else if top + self.last_line_height > viewport {
            offset.y + viewport - top - self.last_line_height
        } else {
            offset.y
        };
        self.scroll_handle.set_offset(point(offset.x, y));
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
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;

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

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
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

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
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
        let input = self.input.read(cx);
        let rows = if input.multiline {
            line_ranges(&input.content).len().max(5)
        } else {
            1
        };
        style.size.height = (window.line_height() * rows as f32).into();
        (window.request_layout(style, [], cx), ())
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
            (input.placeholder.clone(), hsla(0.61, 0.12, 0.68, 1.0))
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
        let ranges = if input.multiline && !input.content.is_empty() {
            line_ranges(&display_text)
        } else {
            vec![0..display_text.len()]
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
                        rgba(0x3311ff30),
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

        self.input.update(cx, |input, _cx| {
            input.last_layout = std::mem::take(&mut prepaint.lines);
            input.last_bounds = Some(bounds);
            input.last_line_height = line_height;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .when(!self.compact, |element| {
                element.bg(rgb(if self.extension_search {
                    0x151515
                } else {
                    0x2a2e38
                }))
            })
            .text_color(rgb(0xf2f4f8))
            .line_height(px(if self.compact || self.extension_search {
                22.
            } else {
                30.
            }))
            .text_size(px(if self.compact {
                13.
            } else if self.extension_search {
                18.
            } else {
                24.
            }))
            .child(
                div()
                    .id("text-input-scroll")
                    .h(if self.multiline {
                        px(30. * 5. + 4. * 2.)
                    } else {
                        px(if self.compact || self.extension_search {
                            30.
                        } else {
                            38.
                        })
                    })
                    .w_full()
                    .p(px(4.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .when(!self.compact, |element| {
                        element.bg(rgb(if self.extension_search {
                            0x151515
                        } else {
                            0x2a2e38
                        }))
                    })
                    .child(TextElement { input: cx.entity() }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        content_index, line_ranges, marked_selection, masked_index, utf16_offset, valid_text_range,
    };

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
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
