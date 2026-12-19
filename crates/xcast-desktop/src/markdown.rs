use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::{
    collections::{hash_map::DefaultHasher, VecDeque},
    hash::{Hash, Hasher},
    sync::{Arc, Mutex, OnceLock},
};

const BLOCK_CACHE_CAPACITY: usize = 32;
const BLOCK_CACHE_MAX_INPUT_BYTES: usize = 256 * 1024;

struct CachedMarkdownBlocks {
    len: usize,
    hash: u64,
    input: String,
    blocks: Arc<Vec<Block>>,
}

fn block_cache() -> &'static Mutex<VecDeque<CachedMarkdownBlocks>> {
    static CACHE: OnceLock<Mutex<VecDeque<CachedMarkdownBlocks>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(BLOCK_CACHE_CAPACITY)))
}

#[cfg(test)]
thread_local! {
    static PARSE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn hash_markdown(markdown: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    markdown.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BlockKind {
    Paragraph,
    Heading(u8),
    Code,
    Quote,
    List,
    Rule,
    TableHeader(Vec<String>),
    TableRow(Vec<String>),
    Image {
        source: String,
        width: u16,
        height: u16,
        tint: Option<[u8; 4]>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    pub kind: BlockKind,
    pub text: String,
    pub link: Option<String>,
    pub spans: Vec<Span>,
    pub table_spans: Vec<Vec<Span>>,
    pub links: Vec<LinkSpan>,
    pub table_links: Vec<Vec<LinkSpan>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkSpan {
    pub start: usize,
    pub end: usize,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub start: usize,
    pub end: usize,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub highlight: bool,
}

pub(crate) fn highlight_background(colors: crate::theme::Palette) -> gpui::Hsla {
    gpui::Rgba {
        r: colors.focus.r,
        g: colors.focus.g,
        b: colors.focus.b,
        a: 0.24,
    }
    .into()
}

pub(crate) fn span_highlight_style(
    span: &Span,
    colors: crate::theme::Palette,
) -> gpui::HighlightStyle {
    let background_color = if span.highlight {
        Some(highlight_background(colors))
    } else if span.code {
        Some(colors.surface.into())
    } else {
        None
    };
    gpui::HighlightStyle {
        font_weight: span.bold.then_some(gpui::FontWeight::BOLD),
        font_style: span.italic.then_some(gpui::FontStyle::Italic),
        background_color,
        strikethrough: span.strike.then_some(gpui::StrikethroughStyle::default()),
        ..Default::default()
    }
}

pub(crate) fn styled_highlights(
    text: &str,
    spans: &[Span],
    colors: crate::theme::Palette,
) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> {
    let mut out = Vec::with_capacity(spans.len());
    let mut cursor = 0usize;
    for span in spans {
        let start = span.start.max(cursor).min(text.len());
        let end = span.end.min(text.len());
        if start < end && text.is_char_boundary(start) && text.is_char_boundary(end) {
            out.push((start..end, span_highlight_style(span, colors)));
            cursor = end;
        }
    }
    out
}

pub(crate) fn styled_text(
    text: String,
    spans: &[Span],
    colors: crate::theme::Palette,
) -> gpui::StyledText {
    let highlights = styled_highlights(&text, spans, colors);
    gpui::StyledText::new(text).with_highlights(highlights)
}

pub(crate) fn styled_text_slice(
    slice: &str,
    byte_offset: usize,
    spans: &[Span],
    colors: crate::theme::Palette,
) -> gpui::StyledText {
    let slice_end = byte_offset + slice.len();
    let mut local_spans = Vec::new();
    for span in spans {
        if span.end <= byte_offset || span.start >= slice_end {
            continue;
        }
        let start = span.start.saturating_sub(byte_offset);
        let end = span.end.min(slice_end) - byte_offset;
        if start < end && slice.is_char_boundary(start) && slice.is_char_boundary(end) {
            local_spans.push(Span {
                start,
                end,
                ..span.clone()
            });
        }
    }
    styled_text(slice.to_owned(), &local_spans, colors)
}

pub(crate) fn styled_checklist_from_parts(
    plain: String,
    spans: &[Span],
    checked: bool,
    colors: crate::theme::Palette,
) -> gpui::StyledText {
    if !checked {
        return styled_text(plain, spans, colors);
    }
    let strike_style = gpui::HighlightStyle {
        strikethrough: Some(gpui::StrikethroughStyle::default()),
        ..Default::default()
    };
    let mut highlights = Vec::new();
    let mut cursor = 0usize;
    for span in spans {
        let start = span.start.max(cursor).min(plain.len());
        let end = span.end.min(plain.len());
        if start < end && plain.is_char_boundary(start) && plain.is_char_boundary(end) {
            if cursor < start {
                highlights.push((cursor..start, strike_style));
            }
            let mut style = span_highlight_style(span, colors);
            style.strikethrough = Some(gpui::StrikethroughStyle::default());
            highlights.push((start..end, style));
            cursor = end;
        }
    }
    if cursor < plain.len() {
        highlights.push((cursor..plain.len(), strike_style));
    }
    gpui::StyledText::new(plain).with_highlights(highlights)
}

#[allow(dead_code)]
pub(crate) fn styled_inline_checklist_text(
    raw: &str,
    checked: bool,
    colors: crate::theme::Palette,
) -> gpui::StyledText {
    let parsed = blocks_cached(raw);
    let (plain, spans) = if let Some(first) = parsed.first() {
        (first.text.clone(), first.spans.as_slice())
    } else {
        (raw.to_owned(), [].as_slice())
    };
    styled_checklist_from_parts(plain, spans, checked, colors)
}

pub(crate) fn blocks_cached(markdown: &str) -> Arc<Vec<Block>> {
    if markdown.is_empty() {
        static EMPTY: OnceLock<Arc<Vec<Block>>> = OnceLock::new();
        return Arc::clone(EMPTY.get_or_init(|| Arc::new(Vec::new())));
    }
    if markdown.len() > BLOCK_CACHE_MAX_INPUT_BYTES {
        return Arc::new(parse_blocks(markdown));
    }
    let len = markdown.len();
    let hash = hash_markdown(markdown);
    {
        let mut cache = block_cache().lock().unwrap();
        if let Some(pos) = cache
            .iter()
            .position(|entry| entry.len == len && entry.hash == hash && entry.input == markdown)
        {
            if pos > 0 {
                if let Some(entry) = cache.remove(pos) {
                    let result = Arc::clone(&entry.blocks);
                    cache.push_front(entry);
                    return result;
                }
            }
            return Arc::clone(&cache[0].blocks);
        }
    }
    let parsed = Arc::new(parse_blocks(markdown));
    {
        let mut cache = block_cache().lock().unwrap();
        if let Some(pos) = cache
            .iter()
            .position(|entry| entry.len == len && entry.hash == hash && entry.input == markdown)
        {
            return Arc::clone(&cache[pos].blocks);
        }
        if cache.len() >= BLOCK_CACHE_CAPACITY {
            cache.pop_back();
        }
        cache.push_front(CachedMarkdownBlocks {
            len,
            hash,
            input: markdown.to_owned(),
            blocks: Arc::clone(&parsed),
        });
    }
    parsed
}

#[cfg(test)]
pub(crate) fn blocks(markdown: &str) -> Vec<Block> {
    (*blocks_cached(markdown)).clone()
}

fn parse_blocks(markdown: &str) -> Vec<Block> {
    #[cfg(test)]
    PARSE_COUNT.with(|count| count.set(count.get() + 1));
    let mut result = Vec::new();
    let mut text = String::new();
    let mut kind = BlockKind::Paragraph;
    let mut link = None;
    let mut list_numbers: Vec<Option<u64>> = Vec::new();
    let mut quote_depth = 0;
    let mut image_source: Option<String> = None;
    let mut image_alt = String::new();
    let mut spans = Vec::new();
    let mut links = Vec::new();
    let mut active_link: Option<(usize, String)> = None;
    let (mut bold, mut italic, mut strike) = (0u8, 0u8, 0u8);
    let mut table_cells: Option<Vec<String>> = None;
    let mut table_cell_spans: Vec<Vec<Span>> = Vec::new();
    let mut table_cell_links: Vec<Vec<LinkSpan>> = Vec::new();
    let mut table_header = false;
    let flush = |result: &mut Vec<Block>,
                 text: &mut String,
                 kind: &BlockKind,
                 link: &mut Option<String>,
                 spans: &mut Vec<Span>,
                 table_spans: &mut Vec<Vec<Span>>,
                 links: &mut Vec<LinkSpan>,
                 table_links: &mut Vec<Vec<LinkSpan>>| {
        let value = text.trim_end_matches('\n');
        if !value.is_empty() {
            result.push(Block {
                kind: kind.clone(),
                text: value.to_owned(),
                link: link.take(),
                spans: std::mem::take(spans),
                table_spans: std::mem::take(table_spans),
                links: std::mem::take(links),
                table_links: std::mem::take(table_links),
            });
        }
        text.clear();
        *link = None;
        spans.clear();
        table_spans.clear();
        links.clear();
        table_links.clear();
    };
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(markdown, options) {
        let inline_code = matches!(&event, Event::Code(_));
        match event {
            Event::Start(Tag::Table(_)) => {
                flush(
                    &mut result,
                    &mut text,
                    &kind,
                    &mut link,
                    &mut spans,
                    &mut table_cell_spans,
                    &mut links,
                    &mut table_cell_links,
                );
            }
            Event::Start(Tag::TableHead) => {
                table_cells = Some(Vec::new());
                table_cell_spans.clear();
                table_cell_links.clear();
                table_header = true;
            }
            Event::Start(Tag::TableRow) => {
                table_cells = Some(Vec::new());
                table_cell_spans.clear();
                table_cell_links.clear();
                table_header = false;
            }
            Event::End(TagEnd::TableCell) => {
                if let Some(cells) = &mut table_cells {
                    let trimmed = text.trim();
                    let trim_start = text.len() - text.trim_start().len();
                    let trim_end = trim_start + trimmed.len();
                    let cell_spans = std::mem::take(&mut spans)
                        .into_iter()
                        .filter_map(|mut s| {
                            let start = s.start.max(trim_start).min(trim_end) - trim_start;
                            let end = s.end.max(trim_start).min(trim_end) - trim_start;
                            (start < end
                                && trimmed.is_char_boundary(start)
                                && trimmed.is_char_boundary(end))
                            .then(|| {
                                s.start = start;
                                s.end = end;
                                s
                            })
                        })
                        .collect();
                    let cell_links = std::mem::take(&mut links)
                        .into_iter()
                        .filter_map(|mut l| {
                            let start = l.start.max(trim_start).min(trim_end) - trim_start;
                            let end = l.end.max(trim_start).min(trim_end) - trim_start;
                            (start < end
                                && trimmed.is_char_boundary(start)
                                && trimmed.is_char_boundary(end))
                            .then(|| {
                                l.start = start;
                                l.end = end;
                                l
                            })
                        })
                        .collect();
                    cells.push(trimmed.to_owned());
                    table_cell_spans.push(cell_spans);
                    table_cell_links.push(cell_links);
                    text.clear();
                }
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                if let Some(cells) = table_cells.take() {
                    result.push(Block {
                        kind: if table_header {
                            BlockKind::TableHeader(cells)
                        } else {
                            BlockKind::TableRow(cells)
                        },
                        text: String::new(),
                        link: None,
                        spans: Vec::new(),
                        table_spans: std::mem::take(&mut table_cell_spans),
                        links: Vec::new(),
                        table_links: std::mem::take(&mut table_cell_links),
                    });
                }
            }
            Event::Start(Tag::Strong) => bold = bold.saturating_add(1),
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic = italic.saturating_add(1),
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike = strike.saturating_add(1),
            Event::End(TagEnd::Strikethrough) => strike = strike.saturating_sub(1),
            Event::Start(Tag::Heading { level, .. }) => {
                kind = BlockKind::Heading(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
            }
            Event::Start(Tag::CodeBlock(_)) => kind = BlockKind::Code,
            Event::Start(Tag::BlockQuote(_)) => quote_depth += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote_depth -= 1,
            Event::Start(Tag::List(start)) => list_numbers.push(start),
            Event::End(TagEnd::List(_)) => {
                list_numbers.pop();
            }
            Event::Start(Tag::Item) => {
                kind = BlockKind::List;
                let indent = "  ".repeat(list_numbers.len().saturating_sub(1));
                let marker = match list_numbers.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}. ");
                        *number += 1;
                        marker
                    }
                    _ => "• ".to_owned(),
                };
                text.push_str(&indent);
                text.push_str(&marker);
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                if matches!(dest_url.as_ref(), url if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:"))
                {
                    link = Some(dest_url.to_string());
                    active_link = Some((text.len(), dest_url.to_string()));
                }
            }
            Event::End(TagEnd::Link) => {
                if let Some((start, target)) = active_link.take() {
                    if start < text.len() {
                        links.push(LinkSpan {
                            start,
                            end: text.len(),
                            target,
                        });
                    }
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                flush(
                    &mut result,
                    &mut text,
                    &kind,
                    &mut link,
                    &mut spans,
                    &mut table_cell_spans,
                    &mut links,
                    &mut table_cell_links,
                );
                image_source = Some(dest_url.to_string());
            }
            Event::End(TagEnd::Image) => {
                if let Some(source) = image_source.take() {
                    let (source, width, height, tint) = image_options(&source);
                    result.push(Block {
                        kind: BlockKind::Image {
                            source,
                            width,
                            height,
                            tint,
                        },
                        text: std::mem::take(&mut image_alt),
                        link: None,
                        spans: Vec::new(),
                        table_spans: Vec::new(),
                        links: Vec::new(),
                        table_links: Vec::new(),
                    });
                }
            }
            Event::Text(value) => {
                if image_source.is_some() {
                    image_alt.push_str(&value);
                } else if matches!(kind, BlockKind::Code) {
                    text.push_str(&value);
                } else {
                    for segment in xcast_core::notes::split_inline_highlights(&value) {
                        let (chunk, is_highlight) = match segment {
                            xcast_core::notes::HighlightSegment::Plain(s) => (s, false),
                            xcast_core::notes::HighlightSegment::Highlighted(s) => (s, true),
                        };
                        if chunk.is_empty() {
                            continue;
                        }
                        let start = text.len();
                        text.push_str(chunk);
                        if bold > 0 || italic > 0 || strike > 0 || is_highlight {
                            spans.push(Span {
                                start,
                                end: text.len(),
                                bold: bold > 0,
                                italic: italic > 0,
                                code: false,
                                strike: strike > 0,
                                highlight: is_highlight,
                            });
                        }
                    }
                }
            }
            Event::Html(value) | Event::InlineHtml(value) | Event::Code(value) => {
                if image_source.is_some() {
                    image_alt.push_str(&value);
                } else {
                    let start = text.len();
                    text.push_str(&value);
                    if bold > 0 || italic > 0 || strike > 0 || inline_code {
                        spans.push(Span {
                            start,
                            end: text.len(),
                            bold: bold > 0,
                            italic: italic > 0,
                            code: inline_code,
                            strike: strike > 0,
                            highlight: false,
                        });
                    }
                }
            }
            Event::SoftBreak => text.push(' '),
            Event::HardBreak => text.push('\n'),
            Event::TaskListMarker(checked) => text.push_str(if checked { "☑ " } else { "☐ " }),
            Event::Rule => result.push(Block {
                kind: BlockKind::Rule,
                text: "────────────────────────────".to_owned(),
                link: None,
                spans: Vec::new(),
                table_spans: Vec::new(),
                links: Vec::new(),
                table_links: Vec::new(),
            }),
            Event::End(TagEnd::Paragraph)
            | Event::End(TagEnd::Heading(_))
            | Event::End(TagEnd::CodeBlock) => {
                let current_kind = if quote_depth > 0 {
                    BlockKind::Quote
                } else {
                    kind.clone()
                };
                if table_cells.is_none() {
                    flush(
                        &mut result,
                        &mut text,
                        &current_kind,
                        &mut link,
                        &mut spans,
                        &mut table_cell_spans,
                        &mut links,
                        &mut table_cell_links,
                    );
                }
                kind = BlockKind::Paragraph;
            }
            Event::End(TagEnd::Item) => {
                flush(
                    &mut result,
                    &mut text,
                    &BlockKind::List,
                    &mut link,
                    &mut spans,
                    &mut table_cell_spans,
                    &mut links,
                    &mut table_cell_links,
                );
                kind = BlockKind::Paragraph;
            }
            _ => {}
        }
    }
    flush(
        &mut result,
        &mut text,
        &kind,
        &mut link,
        &mut spans,
        &mut table_cell_spans,
        &mut links,
        &mut table_cell_links,
    );
    result
}

fn image_options(source: &str) -> (String, u16, u16, Option<[u8; 4]>) {
    let Some((path, query)) = source.split_once('?') else {
        return (source.to_owned(), 240, 160, None);
    };
    let mut width = 240;
    let mut height = 160;
    let mut tint = None;
    let mut remaining = Vec::new();
    for part in query.split('&') {
        if let Some(value) = part.strip_prefix("raycast-width=") {
            width = value.parse::<u16>().unwrap_or(width).clamp(16, 480);
        } else if let Some(value) = part.strip_prefix("raycast-height=") {
            height = value.parse::<u16>().unwrap_or(height).clamp(16, 480);
        } else if let Some(value) = part
            .strip_prefix("raycast-tint-color=")
            .or_else(|| part.strip_prefix("raycast-tintColor="))
        {
            let decoded = percent_encoding::percent_decode_str(value).decode_utf8_lossy();
            tint = super::grid_color_rgba(&decoded);
        } else {
            remaining.push(part);
        }
    }
    let source = if remaining.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{}", remaining.join("&"))
    };
    (source, width, height, tint)
}

pub(crate) fn image_key(source: &str, tint: Option<[u8; 4]>) -> String {
    match tint {
        Some([red, green, blue, 0xff]) => {
            format!("{source}#tint-{red:02x}{green:02x}{blue:02x}")
        }
        Some([red, green, blue, alpha]) => {
            format!("{source}#tint-{red:02x}{green:02x}{blue:02x}{alpha:02x}")
        }
        None => source.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MarkdownBlockGroup {
    Single(usize),
    Table {
        header: Option<usize>,
        rows: Vec<usize>,
    },
}

pub(crate) fn group_markdown_blocks(blocks: &[Block]) -> Vec<MarkdownBlockGroup> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < blocks.len() {
        if matches!(blocks[i].kind, BlockKind::TableHeader(_) | BlockKind::TableRow(_)) {
            let header = if matches!(blocks[i].kind, BlockKind::TableHeader(_)) {
                let idx = i;
                i += 1;
                Some(idx)
            } else {
                None
            };
            let mut rows = Vec::new();
            while i < blocks.len() && matches!(blocks[i].kind, BlockKind::TableRow(_)) {
                rows.push(i);
                i += 1;
            }
            out.push(MarkdownBlockGroup::Table { header, rows });
        } else {
            out.push(MarkdownBlockGroup::Single(i));
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_structured_markdown_without_control_markup() {
        let rows = blocks(
            "# Heading\n\nA **bold** [link](https://example.com).\n\n- one\n- two\n\n```rust\nlet x = 1;\n```",
        );
        assert_eq!(
            rows[0],
            Block {
                kind: BlockKind::Heading(1),
                text: "Heading".into(),
                link: None,
                spans: Vec::new(),
                table_spans: Vec::new(),
                links: Vec::new(),
                table_links: Vec::new(),
            }
        );
        assert_eq!(rows[1].text, "A bold link.");
        assert_eq!(rows[1].link.as_deref(), Some("https://example.com"));
        assert_eq!(rows[2].text, "• one");
        assert_eq!(rows[3].text, "• two");
        assert_eq!(
            rows[4],
            Block {
                kind: BlockKind::Code,
                text: "let x = 1;".into(),
                link: None,
                spans: Vec::new(),
                table_spans: Vec::new(),
                links: Vec::new(),
                table_links: Vec::new(),
            }
        );
    }

    #[test]
    fn preserves_each_inline_link_target() {
        let rows = blocks("See [one](https://one.example) and [two](https://two.example).");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].links.len(), 2);
        assert_eq!(
            &rows[0].text[rows[0].links[0].start..rows[0].links[0].end],
            "one"
        );
        assert_eq!(rows[0].links[0].target, "https://one.example");
        assert_eq!(
            &rows[0].text[rows[0].links[1].start..rows[0].links[1].end],
            "two"
        );
        assert_eq!(rows[0].links[1].target, "https://two.example");
    }

    #[test]
    fn preserves_table_cell_link_targets() {
        let rows = blocks(
            "| Name |\n| --- |\n| [one](https://one.example) and [two](https://two.example) |",
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].table_links.len(), 1);
        assert_eq!(rows[1].table_links[0].len(), 2);
        assert_eq!(rows[1].table_links[0][0].target, "https://one.example");
        assert_eq!(rows[1].table_links[0][1].target, "https://two.example");
    }

    #[test]
    fn keeps_images_and_raycast_dimensions_without_exposing_query_to_file_resolver() {
        let rows =
            blocks("Before ![Logo](assets/logo.png?raycast-width=250&raycast-height=120) after");
        assert_eq!(rows[0].text, "Before ");
        assert_eq!(rows[1].text, "Logo");
        assert_eq!(
            rows[1].kind,
            BlockKind::Image {
                source: "assets/logo.png".into(),
                width: 250,
                height: 120,
                tint: None
            }
        );
        assert_eq!(rows[2].text, " after");
    }

    #[test]
    fn parses_hex_tint_without_passing_it_to_the_image_resolver() {
        let rows = blocks("![A](icon.svg?raycast-tint-color=%23ff8000&raycast-width=32)");
        assert_eq!(
            rows[0].kind,
            BlockKind::Image {
                source: "icon.svg".into(),
                width: 32,
                height: 160,
                tint: Some([0xff, 0x80, 0x00, 0xff])
            }
        );
        assert_eq!(
            image_key("icon.svg", Some([0xff, 0x80, 0x00, 0xff])),
            "icon.svg#tint-ff8000"
        );
    }

    #[test]
    fn parses_named_tint_without_passing_it_to_the_image_resolver() {
        let rows = blocks("![A](icon.svg?raycast-tint-color=rebeccapurple&raycast-width=32)");
        assert_eq!(
            rows[0].kind,
            BlockKind::Image {
                source: "icon.svg".into(),
                width: 32,
                height: 160,
                tint: Some([0x66, 0x33, 0x99, 0xff])
            }
        );
    }

    #[test]
    fn parses_rgba_tint_and_keeps_alpha_in_image_key() {
        let rows = blocks("![A](icon.svg?raycast-tint-color=rgba(255%20128%200%20/%2050%25))");
        assert_eq!(
            rows[0].kind,
            BlockKind::Image {
                source: "icon.svg".into(),
                width: 240,
                height: 160,
                tint: Some([0xff, 0x80, 0x00, 0x80])
            }
        );
        assert_eq!(
            image_key("icon.svg", Some([0xff, 0x80, 0x00, 0x80])),
            "icon.svg#tint-ff800080"
        );
    }

    #[test]
    fn parses_transparent_css_tint() {
        let rows = blocks(
            "![A](icon.svg?raycast-tint-color=hsla%28200%2C%2020%25%2C%2033%25%2C%200.2%29)",
        );
        assert_eq!(
            rows[0].kind,
            BlockKind::Image {
                source: "icon.svg".into(),
                width: 240,
                height: 160,
                tint: Some([0x43, 0x5a, 0x65, 0x33])
            }
        );
    }

    #[test]
    fn preserves_inline_styles_and_table_cells() {
        let rows = blocks(
            "A **bold _italic_** and `code` and ~~gone~~.\n\n| **Name** | Value |\n| --- | --- |\n| Alpha | 1 |\n| Beta | 2 |",
        );
        assert_eq!(rows[0].text, "A bold italic and code and gone.");
        assert!(rows[0].spans.iter().any(|span| span.bold
            && span.italic
            && &rows[0].text[span.start..span.end] == "italic"));
        assert!(rows[0]
            .spans
            .iter()
            .any(|span| span.code && &rows[0].text[span.start..span.end] == "code"));
        assert!(rows[0]
            .spans
            .iter()
            .any(|span| span.strike && &rows[0].text[span.start..span.end] == "gone"));
        assert_eq!(
            rows[1].kind,
            BlockKind::TableHeader(vec!["Name".into(), "Value".into()])
        );
        assert_eq!(
            rows[2].kind,
            BlockKind::TableRow(vec!["Alpha".into(), "1".into()])
        );
        assert!(rows[1].table_spans[0]
            .iter()
            .any(|span| span.bold && &"Name"[span.start..span.end] == "Name"));
        assert_eq!(
            rows[3].kind,
            BlockKind::TableRow(vec!["Beta".into(), "2".into()])
        );
    }

    #[test]
    fn parses_inline_highlights_across_blocks_and_preserves_code_literals() {
        let md = "# ==Title== Heading\n\n\
                  Body with ==key point==, **==bold mark==**, `==code==`, and a == b == c.\n\n\
                  > Quote ==excerpt== here\n\n\
                  - List ==item==\n\n\
                  | ==Col== | Val |\n| --- | --- |\n| ==Cell== | 1 |\n\n\
                  ```rust\nif x ==y== z {}\n```";
        let rows = blocks(md);

        assert_eq!(rows[0].kind, BlockKind::Heading(1));
        assert_eq!(rows[0].text, "Title Heading");
        assert!(rows[0]
            .spans
            .iter()
            .any(|s| s.highlight && &rows[0].text[s.start..s.end] == "Title"));

        assert_eq!(
            rows[1].text,
            "Body with key point, bold mark, ==code==, and a == b == c."
        );
        assert!(rows[1]
            .spans
            .iter()
            .any(|s| s.highlight && !s.bold && &rows[1].text[s.start..s.end] == "key point"));
        assert!(rows[1]
            .spans
            .iter()
            .any(|s| s.highlight && s.bold && &rows[1].text[s.start..s.end] == "bold mark"));
        assert!(rows[1]
            .spans
            .iter()
            .any(|s| s.code && !s.highlight && &rows[1].text[s.start..s.end] == "==code=="));

        assert_eq!(rows[2].kind, BlockKind::Quote);
        assert_eq!(rows[2].text, "Quote excerpt here");
        assert!(rows[2]
            .spans
            .iter()
            .any(|s| s.highlight && &rows[2].text[s.start..s.end] == "excerpt"));

        assert_eq!(rows[3].kind, BlockKind::List);
        assert_eq!(rows[3].text, "• List item");
        assert!(rows[3]
            .spans
            .iter()
            .any(|s| s.highlight && &rows[3].text[s.start..s.end] == "item"));

        assert_eq!(
            rows[4].kind,
            BlockKind::TableHeader(vec!["Col".into(), "Val".into()])
        );
        assert!(rows[4].table_spans[0]
            .iter()
            .any(|s| s.highlight && &"Col"[s.start..s.end] == "Col"));

        assert_eq!(
            rows[5].kind,
            BlockKind::TableRow(vec!["Cell".into(), "1".into()])
        );
        assert!(rows[5].table_spans[0]
            .iter()
            .any(|s| s.highlight && &"Cell"[s.start..s.end] == "Cell"));

        assert_eq!(rows[6].kind, BlockKind::Code);
        assert_eq!(rows[6].text, "if x ==y== z {}");
        assert!(rows[6].spans.is_empty());

        let palette = crate::theme::CustomTheme::presets()[0].to_palette().unwrap();
        let hl = styled_highlights(&rows[1].text, &rows[1].spans, palette);
        assert!(hl.windows(2).all(|w| w[0].0.end <= w[1].0.start));
        let mark_style = hl
            .iter()
            .find(|(range, _)| &rows[1].text[range.clone()] == "key point")
            .unwrap()
            .1;
        assert_eq!(mark_style.background_color, Some(highlight_background(palette)));
    }

    #[test]
    fn blocks_memoization_cache_hits_evicts_and_matches_fresh_parse() {
        let unique = format!("# Cache Probe {}\n\nA **bold** [link](https://cache.test).", uuid::Uuid::new_v4());
        let first = blocks_cached(&unique);
        let parses_after_first = PARSE_COUNT.with(|c| c.get());
        let second = blocks_cached(&unique);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(PARSE_COUNT.with(|c| c.get()), parses_after_first);
        assert_eq!(blocks(&unique), parse_blocks(&unique));

        // Same-length distinct input must never collide with cached output.
        let mut alt = unique.clone();
        alt.replace_range(2..7, "Other");
        assert_eq!(alt.len(), unique.len());
        assert_ne!(blocks(&alt), *first);

        // Exceeding capacity keeps the cache bounded.
        for i in 0..(BLOCK_CACHE_CAPACITY + 8) {
            let doc = format!("Eviction item {i} {}", uuid::Uuid::new_v4());
            let _ = blocks_cached(&doc);
        }
        assert!(block_cache().lock().unwrap().len() <= BLOCK_CACHE_CAPACITY);
    }

    #[test]
    fn group_markdown_blocks_groups_table_header_with_rows() {
        let md = "Intro\n\n| A | B |\n| - | - |\n| 1 | 2 |\n| 3 | 4 |\n\nOutro";
        let parsed = blocks(md);
        let groups = group_markdown_blocks(&parsed);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0], MarkdownBlockGroup::Single(0));
        assert_eq!(
            groups[1],
            MarkdownBlockGroup::Table {
                header: Some(1),
                rows: vec![2, 3],
            }
        );
        assert_eq!(groups[2], MarkdownBlockGroup::Single(4));
    }
}
