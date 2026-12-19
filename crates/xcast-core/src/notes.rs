use crate::{Entry, EntryKind, Store};
use anyhow::{bail, Context, Result};
use rusqlite::{params, OptionalExtension};
use std::path::{Path, PathBuf};

pub const MAX_NOTE_ASSET_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_NOTE_ASSETS_TOTAL_BYTES: usize = 50 * 1024 * 1024;
const MAX_NOTE_BODY_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRecord {
    pub entry: Entry,
    pub pinned: bool,
    pub sort_order: i64,
    pub updated_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteSort {
    UpdatedDesc,
    CreatedDesc,
    TitleAsc,
    Manual,
}

impl NoteSort {
    pub fn next(self) -> Self {
        match self {
            Self::UpdatedDesc => Self::CreatedDesc,
            Self::CreatedDesc => Self::TitleAsc,
            Self::TitleAsc => Self::Manual,
            Self::Manual => Self::UpdatedDesc,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::UpdatedDesc => "Updated",
            Self::CreatedDesc => "Created",
            Self::TitleAsc => "Title",
            Self::Manual => "Manual",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoteStats {
    pub words: usize,
    pub chars: usize,
    pub checklist_done: usize,
    pub checklist_total: usize,
    pub asset_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChecklistItem {
    pub line_index: usize,
    pub checked: bool,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownInsert {
    Heading,
    Bold,
    Italic,
    Highlight,
    CodeBlock,
    Checklist,
    Link,
    BulletList,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineHighlightSpan {
    /// Byte range (`content_start..content_end`) of the highlighted inner text.
    pub content_start: usize,
    pub content_end: usize,
    /// Byte range (`raw_start..raw_end`) including enclosing `==` markers.
    pub raw_start: usize,
    pub raw_end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HighlightSegment<'a> {
    Plain(&'a str),
    Highlighted(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingSection {
    /// 0-based index among all headings in the note body.
    pub index: usize,
    /// Heading level (`1..=6`).
    pub level: u8,
    /// Trimmed heading title text (without leading `#` markers).
    pub title: String,
    /// 0-based line index of the heading itself.
    pub heading_line: usize,
    /// Exclusive 0-based end line index of this heading's collapsible section.
    pub end_line: usize,
    /// Number of body lines folded when this heading is collapsed.
    pub hidden_line_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteAsset {
    pub file_name: String,
    pub path: PathBuf,
    pub markdown: String,
    pub bytes: usize,
}

pub fn note_assets_dir() -> PathBuf {
    crate::default_db_path().with_file_name("note-assets")
}

impl Store {
    pub fn init_notes(&self) -> Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS note_metadata (
               id TEXT PRIMARY KEY REFERENCES entries(id),
               pinned INTEGER NOT NULL DEFAULT 0,
               sort_order INTEGER NOT NULL DEFAULT 0,
               created_at INTEGER NOT NULL DEFAULT (unixepoch())
             );",
        )?;
        Ok(())
    }

    pub fn list_notes(&self, sort: NoteSort) -> Result<Vec<NoteRecord>> {
        let mut statement = self.db.prepare(
            "SELECT e.id, e.title, e.subtitle, e.target,
                    COALESCE(m.pinned, 0),
                    COALESCE(m.sort_order, 0),
                    e.updated_at,
                    COALESCE(m.created_at, e.updated_at)
             FROM entries e
             LEFT JOIN note_metadata m ON m.id = e.id
             WHERE e.kind = 'note'",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(NoteRecord {
                entry: Entry {
                    id: row.get(0)?,
                    kind: EntryKind::Note,
                    title: row.get(1)?,
                    subtitle: row.get(2)?,
                    target: row.get(3)?,
                },
                pinned: row.get::<_, i64>(4)? != 0,
                sort_order: row.get(5)?,
                updated_at: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?;
        let mut records: Vec<NoteRecord> = rows.collect::<std::result::Result<_, _>>()?;
        records.sort_by(|left, right| {
            right.pinned.cmp(&left.pinned).then_with(|| match sort {
                NoteSort::UpdatedDesc => right
                    .updated_at
                    .cmp(&left.updated_at)
                    .then_with(|| left.entry.title.to_lowercase().cmp(&right.entry.title.to_lowercase()))
                    .then_with(|| left.entry.id.cmp(&right.entry.id)),
                NoteSort::CreatedDesc => right
                    .created_at
                    .cmp(&left.created_at)
                    .then_with(|| left.entry.title.to_lowercase().cmp(&right.entry.title.to_lowercase()))
                    .then_with(|| left.entry.id.cmp(&right.entry.id)),
                NoteSort::TitleAsc => left
                    .entry
                    .title
                    .to_lowercase()
                    .cmp(&right.entry.title.to_lowercase())
                    .then_with(|| right.updated_at.cmp(&left.updated_at))
                    .then_with(|| left.entry.id.cmp(&right.entry.id)),
                NoteSort::Manual => left
                    .sort_order
                    .cmp(&right.sort_order)
                    .then_with(|| right.updated_at.cmp(&left.updated_at))
                    .then_with(|| left.entry.id.cmp(&right.entry.id)),
            })
        });
        Ok(records)
    }

    pub fn get_note_record(&self, id: &str) -> Result<Option<NoteRecord>> {
        self.db
            .query_row(
                "SELECT e.id, e.title, e.subtitle, e.target,
                        COALESCE(m.pinned, 0),
                        COALESCE(m.sort_order, 0),
                        e.updated_at,
                        COALESCE(m.created_at, e.updated_at)
                 FROM entries e
                 LEFT JOIN note_metadata m ON m.id = e.id
                 WHERE e.id = ?1 AND e.kind = 'note'",
                [id],
                |row| {
                    Ok(NoteRecord {
                        entry: Entry {
                            id: row.get(0)?,
                            kind: EntryKind::Note,
                            title: row.get(1)?,
                            subtitle: row.get(2)?,
                            target: row.get(3)?,
                        },
                        pinned: row.get::<_, i64>(4)? != 0,
                        sort_order: row.get(5)?,
                        updated_at: row.get(6)?,
                        created_at: row.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn save_note_record(
        &self,
        id: Option<&str>,
        title: &str,
        body: &str,
        pinned: Option<bool>,
    ) -> Result<NoteRecord> {
        let title = title.trim();
        if title.is_empty() {
            bail!("Note title is required");
        }
        if body.len() > MAX_NOTE_BODY_BYTES {
            bail!("Note body exceeds 1 MiB");
        }
        let note_id = id
            .map(str::to_owned)
            .unwrap_or_else(|| format!("note:{}", uuid::Uuid::new_v4()));
        let entry = Entry {
            id: note_id.clone(),
            kind: EntryKind::Note,
            title: title.to_owned(),
            subtitle: crate::note_preview(body),
            target: body.to_owned(),
        };
        let tx = self.db.unchecked_transaction()?;
        Self::upsert_entry(&tx, &entry)?;
        let existing_meta: Option<(i64, i64, i64)> = tx
            .query_row(
                "SELECT pinned, sort_order, created_at FROM note_metadata WHERE id = ?1",
                [&note_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        match existing_meta {
            Some((cur_pinned, _, _)) => {
                let next_pinned = i64::from(pinned.unwrap_or(cur_pinned != 0));
                tx.execute(
                    "UPDATE note_metadata SET pinned = ?2 WHERE id = ?1",
                    params![note_id, next_pinned],
                )?;
            }
            None => {
                let next_order: i64 = tx.query_row(
                    "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM note_metadata",
                    [],
                    |row| row.get(0),
                )?;
                let next_pinned = i64::from(pinned.unwrap_or(false));
                tx.execute(
                    "INSERT INTO note_metadata(id, pinned, sort_order, created_at)
                     VALUES (?1, ?2, ?3, unixepoch())",
                    params![note_id, next_pinned, next_order],
                )?;
            }
        }
        tx.commit()?;
        self.get_note_record(&note_id)?
            .context("Saved note not found")
    }

    pub fn set_note_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        let exists: Option<String> = self
            .db
            .query_row(
                "SELECT id FROM entries WHERE id = ?1 AND kind = 'note'",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            bail!("Note not found");
        }
        self.db.execute(
            "INSERT INTO note_metadata(id, pinned, sort_order, created_at)
             VALUES (?1, ?2,
               (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM note_metadata),
               COALESCE((SELECT updated_at FROM entries WHERE id = ?1), unixepoch()))
             ON CONFLICT(id) DO UPDATE SET pinned = excluded.pinned",
            params![id, i64::from(pinned)],
        )?;
        Ok(())
    }

    pub fn reorder_note(&self, id: &str, move_up: bool) -> Result<()> {
        let all = self.list_notes(NoteSort::Manual)?;
        let target = all
            .iter()
            .find(|note| note.entry.id == id)
            .context("Note not found")?;
        let mut bucket: Vec<String> = all
            .iter()
            .filter(|note| note.pinned == target.pinned)
            .map(|note| note.entry.id.clone())
            .collect();
        let Some(pos) = bucket.iter().position(|existing| existing == id) else {
            return Ok(());
        };
        let swap_pos = if move_up {
            if pos == 0 {
                return Ok(());
            }
            pos - 1
        } else {
            if pos + 1 >= bucket.len() {
                return Ok(());
            }
            pos + 1
        };
        bucket.swap(pos, swap_pos);
        let pinned_int = i64::from(target.pinned);
        let tx = self.db.unchecked_transaction()?;
        for (idx, note_id) in bucket.iter().enumerate() {
            let order = idx as i64;
            tx.execute(
                "INSERT INTO note_metadata(id, pinned, sort_order, created_at)
                 VALUES (?1, ?2, ?3, COALESCE((SELECT updated_at FROM entries WHERE id = ?1), unixepoch()))
                 ON CONFLICT(id) DO UPDATE SET sort_order = excluded.sort_order",
                params![note_id, pinned_int, order],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn parse_checklist_line(raw_line: &str) -> Option<(usize, bool, String)> {
    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    let bullet = trimmed.as_bytes().first().copied()?;
    if !matches!(bullet, b'-' | b'*' | b'+') {
        return None;
    }
    let after_bullet = trimmed.get(1..)?.strip_prefix(' ')?.trim_start();
    let box_offset = line.len() - after_bullet.len();
    let rest = after_bullet.as_bytes();
    if rest.len() < 3 || rest[0] != b'[' || rest[2] != b']' {
        return None;
    }
    let checked = match rest[1] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    let tail = &after_bullet[3..];
    if !tail.is_empty() && !tail.starts_with(' ') && !tail.starts_with('\t') {
        return None;
    }
    let _ = indent;
    Some((box_offset + 1, checked, tail.trim_start().to_owned()))
}

pub fn parse_checklists(body: &str) -> Vec<ChecklistItem> {
    let mut items = Vec::new();
    let mut in_fence: Option<u8> = None;
    for (line_index, raw_line) in body.split('\n').enumerate() {
        let trimmed = raw_line.trim_start();
        if let Some(ch) = in_fence {
            if trimmed.starts_with(&std::iter::repeat_n(ch as char, 3).collect::<String>()) {
                in_fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            in_fence = Some(b'`');
            continue;
        }
        if trimmed.starts_with("~~~") {
            in_fence = Some(b'~');
            continue;
        }
        if let Some((_, checked, text)) = parse_checklist_line(raw_line) {
            items.push(ChecklistItem {
                line_index,
                checked,
                text,
            });
        }
    }
    items
}

pub fn daily_note_title(date: chrono::NaiveDate) -> String {
    format!("Daily Note · {}", date.format("%Y-%m-%d"))
}

impl Store {
    pub fn open_or_create_daily_note(&self, date: chrono::NaiveDate) -> Result<NoteRecord> {
        let title = daily_note_title(date);
        let needle = title.to_lowercase();
        if let Some(existing) = self
            .list_notes(NoteSort::UpdatedDesc)?
            .into_iter()
            .find(|note| note.entry.title.trim().to_lowercase() == needle)
        {
            return Ok(existing);
        }
        let body = format!("# {}\n\n## Tasks\n- [ ] \n\n## Notes\n", date.format("%Y-%m-%d"));
        self.save_note_record(None, &title, &body, Some(false))
    }

    pub fn open_or_create_today_daily_note(&self) -> Result<NoteRecord> {
        self.open_or_create_daily_note(chrono::Local::now().date_naive())
    }
}

fn is_markdown_list_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        return true;
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && trimmed.as_bytes().get(digits..digits + 2) == Some(b". ")
}

pub fn toggle_and_sort_checklist_item(
    body: &str,
    item_index: usize,
    auto_sort_checked: bool,
) -> Option<String> {
    let target_line = parse_checklists(body).get(item_index)?.line_index;
    let toggled = toggle_checklist_item(body, item_index)?;
    if !auto_sort_checked {
        return Some(toggled);
    }
    let mut lines: Vec<String> = toggled.split('\n').map(str::to_owned).collect();
    if target_line >= lines.len() {
        return Some(toggled);
    }
    let mut start = target_line;
    while start > 0 && parse_checklist_line(&lines[start - 1]).is_some() {
        start -= 1;
    }
    let mut end = target_line + 1;
    while end < lines.len() && parse_checklist_line(&lines[end]).is_some() {
        end += 1;
    }
    let (mut unchecked, mut checked): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for line in lines.drain(start..end) {
        if let Some((_, is_checked, _)) = parse_checklist_line(&line) {
            if is_checked {
                checked.push(line);
            } else {
                unchecked.push(line);
            }
        } else {
            unchecked.push(line);
        }
    }
    let mut sorted = unchecked;
    sorted.extend(checked);
    lines.splice(start..start, sorted);
    Some(lines.join("\n"))
}

pub fn reorder_list_item(body: &str, line_index: usize, move_up: bool) -> Option<String> {
    let mut lines: Vec<String> = body.split('\n').map(str::to_owned).collect();
    if line_index >= lines.len() || !is_markdown_list_line(&lines[line_index]) {
        return None;
    }
    let neighbor = if move_up {
        line_index.checked_sub(1)?
    } else {
        let next = line_index + 1;
        if next >= lines.len() {
            return None;
        }
        next
    };
    if !is_markdown_list_line(&lines[neighbor]) {
        return None;
    }
    lines.swap(line_index, neighbor);
    Some(lines.join("\n"))
}

pub fn toggle_checklist_item(body: &str, item_index: usize) -> Option<String> {
    let items = parse_checklists(body);
    let target = items.get(item_index)?;
    let mut lines: Vec<String> = body.split('\n').map(str::to_owned).collect();
    let line = lines.get_mut(target.line_index)?;
    let (mark_pos, checked, _) = parse_checklist_line(line)?;
    let replacement = if checked { b' ' } else { b'x' };
    // Safety: `mark_pos` sits inside an ASCII `[ ]` / `[x]` sequence verified by `parse_checklist_line`.
    let bytes = unsafe { line.as_bytes_mut() };
    bytes[mark_pos] = replacement;
    Some(lines.join("\n"))
}

pub fn insert_formatting(body: &str, kind: MarkdownInsert) -> String {
    let snippet = match kind {
        MarkdownInsert::Heading => "## Heading",
        MarkdownInsert::Bold => "**bold**",
        MarkdownInsert::Italic => "*italic*",
        MarkdownInsert::Highlight => "==highlight==",
        MarkdownInsert::CodeBlock => "```\ncode\n```",
        MarkdownInsert::Checklist => "- [ ] Task",
        MarkdownInsert::Link => "[title](https://example.com)",
        MarkdownInsert::BulletList => "- Item",
    };
    let line_prefix = matches!(
        kind,
        MarkdownInsert::Heading
            | MarkdownInsert::CodeBlock
            | MarkdownInsert::Checklist
            | MarkdownInsert::BulletList
    );
    if body.is_empty() {
        return snippet.to_owned();
    }
    if line_prefix {
        if body.ends_with('\n') {
            format!("{body}{snippet}")
        } else {
            format!("{body}\n{snippet}")
        }
    } else if body.ends_with(|ch: char| ch.is_whitespace()) {
        format!("{body}{snippet}")
    } else {
        format!("{body} {snippet}")
    }
}

fn is_backslash_escaped(bytes: &[u8], pos: usize) -> bool {
    let mut backslashes = 0usize;
    let mut idx = pos;
    while idx > 0 && bytes[idx - 1] == b'\\' {
        backslashes += 1;
        idx -= 1;
    }
    backslashes % 2 == 1
}

fn count_ascii_run(bytes: &[u8], start: usize, needle: u8) -> usize {
    bytes[start..].iter().take_while(|&&b| b == needle).count()
}

fn find_matching_code_span_end(bytes: &[u8], start: usize) -> Option<usize> {
    let tick_len = count_ascii_run(bytes, start, b'`');
    if tick_len == 0 {
        return None;
    }
    let mut j = start + tick_len;
    while j < bytes.len() {
        if bytes[j] == b'`' {
            let run_len = count_ascii_run(bytes, j, b'`');
            if run_len == tick_len {
                return Some(j + run_len);
            }
            j += run_len;
        } else {
            j += 1;
        }
    }
    None
}

/// Parses inline `==highlight==` spans in a single Markdown text run while ignoring
/// inline backtick code spans (e.g. `` `==literal==` ``), escaped delimiters, and
/// bare equality operators surrounded by whitespace (`a == b == c`).
pub fn parse_inline_highlights(input: &str) -> Vec<InlineHighlightSpan> {
    let bytes = input.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' && !is_backslash_escaped(bytes, i) {
            if let Some(code_end) = find_matching_code_span_end(bytes, i) {
                i = code_end;
            } else {
                i += count_ascii_run(bytes, i, b'`');
            }
            continue;
        }
        if bytes[i] == b'=' && !is_backslash_escaped(bytes, i) {
            let run_len = count_ascii_run(bytes, i, b'=');
            if run_len != 2 {
                i += run_len;
                continue;
            }
            let valid_open = input[i + 2..]
                .chars()
                .next()
                .is_some_and(|ch| !ch.is_whitespace() && ch != '=');
            if !valid_open {
                i += 2;
                continue;
            }
            let mut j = i + 2;
            let mut closed_at = None;
            while j < bytes.len() {
                if bytes[j] == b'\n' || bytes[j] == b'\r' {
                    break;
                }
                if bytes[j] == b'`' && !is_backslash_escaped(bytes, j) {
                    if let Some(code_end) = find_matching_code_span_end(bytes, j) {
                        if bytes[j..code_end].iter().any(|&b| b == b'\n' || b == b'\r') {
                            break;
                        }
                        j = code_end;
                    } else {
                        j += count_ascii_run(bytes, j, b'`');
                    }
                    continue;
                }
                if bytes[j] == b'=' && !is_backslash_escaped(bytes, j) {
                    let close_len = count_ascii_run(bytes, j, b'=');
                    if close_len == 2 && j > i + 2 {
                        let valid_close = input[i + 2..j]
                            .chars()
                            .next_back()
                            .is_some_and(|ch| !ch.is_whitespace() && ch != '=');
                        if valid_close {
                            closed_at = Some(j);
                            break;
                        }
                    }
                    j += close_len;
                    continue;
                }
                j += input[j..].chars().next().map_or(1, char::len_utf8);
            }
            if let Some(content_end) = closed_at {
                spans.push(InlineHighlightSpan {
                    content_start: i + 2,
                    content_end,
                    raw_start: i,
                    raw_end: content_end + 2,
                });
                i = content_end + 2;
            } else {
                i += 2;
            }
            continue;
        }
        i += input[i..].chars().next().map_or(1, char::len_utf8);
    }
    spans
}

/// Splits an inline text string into alternating plain and `==highlighted==` segments.
pub fn split_inline_highlights(input: &str) -> Vec<HighlightSegment<'_>> {
    if input.is_empty() {
        return Vec::new();
    }
    let spans = parse_inline_highlights(input);
    if spans.is_empty() {
        return vec![HighlightSegment::Plain(input)];
    }
    let mut out = Vec::with_capacity(spans.len() * 2 + 1);
    let mut cursor = 0usize;
    for span in spans {
        if span.raw_start > cursor {
            out.push(HighlightSegment::Plain(&input[cursor..span.raw_start]));
        }
        out.push(HighlightSegment::Highlighted(
            &input[span.content_start..span.content_end],
        ));
        cursor = span.raw_end;
    }
    if cursor < input.len() {
        out.push(HighlightSegment::Plain(&input[cursor..]));
    }
    out
}

fn split_logical_lines(body: &str) -> (Vec<&str>, bool) {
    if body.is_empty() {
        return (Vec::new(), false);
    }
    if let Some(stripped) = body.strip_suffix('\n') {
        (stripped.split('\n').collect(), true)
    } else {
        (body.split('\n').collect(), false)
    }
}

fn parse_fence_open(raw_line: &str) -> Option<(u8, usize)> {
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
    let len = count_ascii_run(rest.as_bytes(), 0, first);
    if len < 3 {
        return None;
    }
    // CommonMark: backtick fence info strings cannot contain backtick characters.
    if first == b'`' && rest[len..].contains('`') {
        return None;
    }
    Some((first, len))
}

fn is_fence_close(raw_line: &str, fence_ch: u8, fence_len: usize) -> bool {
    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return false;
    }
    let rest = &line[leading_spaces..];
    let len = count_ascii_run(rest.as_bytes(), 0, fence_ch);
    len >= fence_len && rest[len..].trim().is_empty()
}

fn parse_atx_heading(raw_line: &str) -> Option<(u8, String)> {
    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return None;
    }
    let rest = &line[leading_spaces..];
    let hashes = count_ascii_run(rest.as_bytes(), 0, b'#');
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let after_hashes = &rest[hashes..];
    if !after_hashes.is_empty()
        && !after_hashes.starts_with(' ')
        && !after_hashes.starts_with('\t')
    {
        return None;
    }
    let mut title = after_hashes.trim_matches([' ', '\t']);
    let without_trailing_hashes = title.trim_end_matches('#');
    if without_trailing_hashes.len() < title.len()
        && (without_trailing_hashes.is_empty()
            || without_trailing_hashes.ends_with([' ', '\t']))
    {
        title = without_trailing_hashes.trim_end_matches([' ', '\t']);
    }
    Some((hashes as u8, title.to_owned()))
}

/// Parses ATX Markdown headings (`#`–`######`, ignoring fenced code blocks) into
/// collapsible sections whose ranges run until the next heading of equal or higher
/// level (`<= level`) or the end of the document.
pub fn parse_heading_sections(body: &str) -> Vec<HeadingSection> {
    let (lines, _) = split_logical_lines(body);
    let mut raw_headings: Vec<(usize, u8, String)> = Vec::new();
    let mut active_fence: Option<(u8, usize)> = None;

    for (line_index, raw_line) in lines.iter().enumerate() {
        if let Some((fence_ch, fence_len)) = active_fence {
            if is_fence_close(raw_line, fence_ch, fence_len) {
                active_fence = None;
            }
            continue;
        }
        if let Some(fence) = parse_fence_open(raw_line) {
            active_fence = Some(fence);
            continue;
        }
        if let Some((level, title)) = parse_atx_heading(raw_line) {
            raw_headings.push((line_index, level, title));
        }
    }

    let total_lines = lines.len();
    raw_headings
        .iter()
        .enumerate()
        .map(|(index, (heading_line, level, title))| {
            let end_line = raw_headings[index + 1..]
                .iter()
                .find(|(_, next_level, _)| *next_level <= *level)
                .map(|(next_line, _, _)| *next_line)
                .unwrap_or(total_lines);
            HeadingSection {
                index,
                level: *level,
                title: title.clone(),
                heading_line: *heading_line,
                end_line,
                hidden_line_count: end_line.saturating_sub(heading_line + 1),
            }
        })
        .collect()
}

/// Returns the headings that remain visible after applying `collapsed_heading_indices`,
/// paired with whether each visible heading is itself collapsed.
pub fn visible_heading_sections(
    body: &str,
    collapsed_heading_indices: &[usize],
) -> Vec<(HeadingSection, bool)> {
    let sections = parse_heading_sections(body);
    let collapsed: std::collections::HashSet<usize> =
        collapsed_heading_indices.iter().copied().collect();
    let mut visible = Vec::with_capacity(sections.len());
    let mut hidden_until = 0usize;
    for section in sections {
        if section.heading_line < hidden_until {
            continue;
        }
        let is_collapsed = collapsed.contains(&section.index);
        if is_collapsed {
            hidden_until = hidden_until.max(section.end_line);
        }
        visible.push((section, is_collapsed));
    }
    visible
}

/// Produces preview-mode Markdown with the body lines of every collapsed heading
/// (specified by 0-based `HeadingSection::index`) folded away while keeping the
/// heading line itself visible.
pub fn fold_markdown_headings(body: &str, collapsed_heading_indices: &[usize]) -> String {
    if collapsed_heading_indices.is_empty() || body.is_empty() {
        return body.to_owned();
    }
    let (lines, trailing_nl) = split_logical_lines(body);
    let sections = parse_heading_sections(body);
    let mut hidden = vec![false; lines.len()];
    for &heading_index in collapsed_heading_indices {
        if let Some(section) = sections.get(heading_index) {
            let start = (section.heading_line + 1).min(lines.len());
            let end = section.end_line.min(lines.len());
            for flag in &mut hidden[start..end] {
                *flag = true;
            }
        }
    }
    let mut out = lines
        .iter()
        .enumerate()
        .filter(|(idx, _)| !hidden[*idx])
        .map(|(_, line)| *line)
        .collect::<Vec<_>>()
        .join("\n");
    if trailing_nl {
        out.push('\n');
    }
    out
}

pub fn note_stats(body: &str) -> NoteStats {
    let checklists = parse_checklists(body);
    let checklist_done = checklists.iter().filter(|item| item.checked).count();
    let checklist_total = checklists.len();
    let asset_count = body.match_indices("![").count();
    NoteStats {
        words: body.split_whitespace().count(),
        chars: body.chars().count(),
        checklist_done,
        checklist_total,
        asset_count,
    }
}

fn detect_image_extension(bytes: &[u8], file_ext: &str) -> Result<&'static str> {
    let detected = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.len() >= 3 && bytes[0..3] == [0xff, 0xd8, 0xff] {
        "jpg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "gif"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        bail!("Unsupported image format; only PNG, JPEG, GIF, and WEBP are allowed");
    };
    let normalized_ext = file_ext.to_ascii_lowercase();
    let matches_ext = match detected {
        "jpg" => matches!(normalized_ext.as_str(), "jpg" | "jpeg"),
        other => normalized_ext == other,
    };
    if !matches_ext {
        bail!("Image file contents do not match extension .{file_ext}");
    }
    Ok(detected)
}

fn percent_encode_path(path: &Path) -> String {
    let mut out = String::from("file://");
    for byte in path.to_string_lossy().as_bytes() {
        let keep = matches!(
            *byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/'
        );
        if keep {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = char::from(*bytes.get(i + 1)?).to_digit(16)?;
            let lo = char::from(*bytes.get(i + 2)?).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn import_note_asset(source: &Path, assets_dir: &Path) -> Result<NoteAsset> {
    let meta = std::fs::metadata(source)
        .with_context(|| format!("Image file not found: {}", source.display()))?;
    if !meta.is_file() {
        bail!("Selected attachment is not a regular file");
    }
    let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if len == 0 {
        bail!("Selected image file is empty");
    }
    if len > MAX_NOTE_ASSET_BYTES {
        bail!("Image exceeds maximum size of 5 MiB");
    }
    let bytes = std::fs::read(source)?;
    if bytes.len() > MAX_NOTE_ASSET_BYTES {
        bail!("Image exceeds maximum size of 5 MiB");
    }
    let ext = source
        .extension()
        .and_then(|value| value.to_str())
        .context("Image file must have a supported extension (.png, .jpg, .gif, .webp)")?;
    let safe_ext = detect_image_extension(&bytes, ext)?;

    std::fs::create_dir_all(assets_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(assets_dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut total_existing: usize = 0;
    for entry in std::fs::read_dir(assets_dir)? {
        let entry = entry?;
        if let Ok(entry_meta) = entry.metadata() {
            if entry_meta.is_file() {
                total_existing = total_existing
                    .saturating_add(usize::try_from(entry_meta.len()).unwrap_or(usize::MAX));
            }
        }
    }
    if total_existing.saturating_add(bytes.len()) > MAX_NOTE_ASSETS_TOTAL_BYTES {
        bail!("Note asset storage limit of 50 MiB reached");
    }

    let file_name = format!("{}.{safe_ext}", uuid::Uuid::new_v4());
    let dest = assets_dir.join(&file_name);
    let temp = assets_dir.join(format!("{file_name}.tmp"));
    let write_res = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, &dest)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    write_res?;

    let canonical_dest = dest.canonicalize().unwrap_or(dest);
    let alt_raw = source
        .file_stem()
        .map(|s| s.to_string_lossy())
        .unwrap_or_else(|| "image".into());
    let alt: String = alt_raw
        .chars()
        .filter(|ch| !matches!(ch, '[' | ']' | '\n' | '\r'))
        .collect();
    let alt = if alt.trim().is_empty() { "image" } else { alt.trim() };
    let uri = percent_encode_path(&canonical_dest);
    let markdown = format!("![{alt}]({uri})");
    Ok(NoteAsset {
        file_name,
        path: canonical_dest,
        markdown,
        bytes: bytes.len(),
    })
}

pub fn resolve_note_asset_path(source: &str, assets_dir: &Path) -> Option<PathBuf> {
    let trimmed = source.trim();
    let without_query = trimmed.split(['?', '#']).next()?;
    let decoded = if let Some(rest) = without_query.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        percent_decode(rest)?
    } else if Path::new(without_query).is_absolute() {
        without_query.to_owned()
    } else {
        return None;
    };
    if decoded.contains('\0') {
        return None;
    }
    let canon_dir = assets_dir.canonicalize().ok()?;
    let canon_target = Path::new(&decoded).canonicalize().ok()?;
    if canon_target.starts_with(&canon_dir) && canon_target.is_file() {
        Some(canon_target)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_header() -> Vec<u8> {
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R']);
        data
    }

    #[test]
    fn plain_notes_migrate_losslessly_and_survive_reopen_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("notes.sqlite");
        let store = Store::open(&db_path).unwrap();
        // Legacy plain note created before note_metadata exists for that row.
        let legacy = Entry {
            id: "note:legacy".into(),
            kind: EntryKind::Note,
            title: "Legacy Plain Note".into(),
            subtitle: "Line one".into(),
            target: "Line one\n- [ ] Task A\n- [x] Task B".into(),
        };
        store.upsert(&legacy).unwrap();

        let listed = store.list_notes(NoteSort::UpdatedDesc).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].entry.target, legacy.target);
        assert!(!listed[0].pinned);

        let saved = store
            .save_note_record(None, "Pinned Note", "First line\n\nSecond line", Some(true))
            .unwrap();
        drop(store);

        let reopened = Store::open(&db_path).unwrap();
        let after = reopened.list_notes(NoteSort::TitleAsc).unwrap();
        assert_eq!(after.len(), 2);
        // Pinned notes always sort ahead of unpinned notes even under TitleAsc.
        assert_eq!(after[0].entry.id, saved.entry.id);
        assert!(after[0].pinned);
        assert_eq!(after[1].entry.id, legacy.id);

        // Unpin then reorder manually.
        reopened.set_note_pinned(&saved.entry.id, false).unwrap();
        reopened.reorder_note(&legacy.id, true).unwrap();
        let manual = reopened.list_notes(NoteSort::Manual).unwrap();
        assert_eq!(manual[0].entry.id, legacy.id);

        reopened.delete(&saved.entry.id).unwrap();
        assert!(reopened.get_note_record(&saved.entry.id).unwrap().is_none());
    }

    #[test]
    fn checklists_and_formatting_preserve_code_fences_and_line_endings() {
        let body = "# Title\r\n```md\r\n- [ ] ignore inside code fence\r\n```\r\n  * [ ] First item\r\n- [X] Second item\r\n";
        let items = parse_checklists(body);
        assert_eq!(items.len(), 2);
        assert!(!items[0].checked);
        assert_eq!(items[0].text, "First item");
        assert!(items[1].checked);

        let toggled = toggle_checklist_item(body, 0).unwrap();
        assert!(toggled.contains("  * [x] First item\r\n"));
        assert!(toggled.contains("- [ ] ignore inside code fence\r\n"));
        assert!(toggle_checklist_item(body, 5).is_none());

        let with_bold = insert_formatting("Hello", MarkdownInsert::Bold);
        assert_eq!(with_bold, "Hello **bold**");
        let with_list = insert_formatting("Hello", MarkdownInsert::Checklist);
        assert_eq!(with_list, "Hello\n- [ ] Task");

        let stats = note_stats("One two\n- [ ] Todo\n- [x] Done\n![pic](file:///tmp/a.png)");
        assert_eq!(stats.checklist_done, 1);
        assert_eq!(stats.checklist_total, 2);
        assert_eq!(stats.asset_count, 1);
        assert!(stats.words >= 4);
    }

    #[test]
    fn note_assets_validate_magic_bytes_bounds_and_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("src with spaces");
        let assets_dir = dir.path().join("data with spaces/note-assets");
        std::fs::create_dir_all(&src_dir).unwrap();

        let png_path = src_dir.join("diagram [1].png");
        std::fs::write(&png_path, png_header()).unwrap();
        let imported = import_note_asset(&png_path, &assets_dir).unwrap();
        assert!(imported.markdown.starts_with("![diagram 1](file://"));
        assert!(imported.path.exists());

        let uri = imported
            .markdown
            .split_once("](")
            .unwrap()
            .1
            .trim_end_matches(')');
        assert_eq!(resolve_note_asset_path(uri, &assets_dir), Some(imported.path));

        // Disguised executable or wrong extension rejected.
        let fake_png = src_dir.join("fake.png");
        std::fs::write(&fake_png, b"GIF89a...").unwrap();
        assert!(import_note_asset(&fake_png, &assets_dir).is_err());

        // Traversal outside assets_dir and remote URLs rejected.
        let parent_file = dir.path().join("secret.png");
        std::fs::write(&parent_file, png_header()).unwrap();
        assert!(resolve_note_asset_path(&format!("file://{}", parent_file.display()), &assets_dir).is_none());
        assert!(resolve_note_asset_path("https://example.com/a.png", &assets_dir).is_none());
    }

    #[test]
    fn highlight_insert_and_inline_parser_respect_code_spans_and_edge_cases() {
        assert_eq!(insert_formatting("", MarkdownInsert::Highlight), "==highlight==");
        assert_eq!(
            insert_formatting("Note", MarkdownInsert::Highlight),
            "Note ==highlight=="
        );
        assert_eq!(
            insert_formatting("Note ", MarkdownInsert::Highlight),
            "Note ==highlight=="
        );

        let line = "Mark ==important==, keep `==literal==`, and `` `==also literal==` `` plus ==重点==!";
        let spans = parse_inline_highlights(line);
        assert_eq!(spans.len(), 2);
        assert_eq!(&line[spans[0].content_start..spans[0].content_end], "important");
        assert_eq!(&line[spans[0].raw_start..spans[0].raw_end], "==important==");
        assert_eq!(&line[spans[1].content_start..spans[1].content_end], "重点");

        assert_eq!(
            split_inline_highlights(line),
            vec![
                HighlightSegment::Plain("Mark "),
                HighlightSegment::Highlighted("important"),
                HighlightSegment::Plain(", keep `==literal==`, and `` `==also literal==` `` plus "),
                HighlightSegment::Highlighted("重点"),
                HighlightSegment::Plain("!"),
            ]
        );

        // Code span nested inside a highlight should not terminate the highlight prematurely.
        assert_eq!(
            split_inline_highlights("Check ==use `==` carefully== now"),
            vec![
                HighlightSegment::Plain("Check "),
                HighlightSegment::Highlighted("use `==` carefully"),
                HighlightSegment::Plain(" now"),
            ]
        );

        // Bare equality, triple equals, escaped delimiters, empty, unclosed, and multiline spans are ignored.
        for plain in [
            "if a == b && c == d",
            "=== divider ===",
            "====",
            "==   ==",
            "\\==escaped==",
            "==unclosed highlight",
            "==line one\nline two==",
        ] {
            assert!(parse_inline_highlights(plain).is_empty(), "should not highlight: {plain}");
            assert_eq!(split_inline_highlights(plain), vec![HighlightSegment::Plain(plain)]);
        }
        assert!(split_inline_highlights("").is_empty());
    }

    #[test]
    fn heading_sections_and_folding_handle_hierarchy_code_fences_and_crlf() {
        let body = "\
Preamble
# Chapter 1
Intro line
```bash
# Not a heading inside fence
## Also ignored
```
## Section 1.1 ##
Detail A
### Deep 1.1.1
Deep body
## Section 1.2
Detail B
###### Level 6
Tiny detail
# Chapter 2
Final line
";
        let sections = parse_heading_sections(body);
        assert_eq!(sections.len(), 6);
        assert_eq!(sections[0], HeadingSection {
            index: 0,
            level: 1,
            title: "Chapter 1".into(),
            heading_line: 1,
            end_line: 15,
            hidden_line_count: 13,
        });
        assert_eq!(sections[1], HeadingSection {
            index: 1,
            level: 2,
            title: "Section 1.1".into(),
            heading_line: 7,
            end_line: 11,
            hidden_line_count: 3,
        });
        assert_eq!(sections[2], HeadingSection {
            index: 2,
            level: 3,
            title: "Deep 1.1.1".into(),
            heading_line: 9,
            end_line: 11,
            hidden_line_count: 1,
        });
        assert_eq!(sections[3].title, "Section 1.2");
        assert_eq!(sections[3].heading_line, 11);
        assert_eq!(sections[3].end_line, 15);
        assert_eq!(sections[4].level, 6);
        assert_eq!(sections[4].title, "Level 6");
        assert_eq!(sections[5].title, "Chapter 2");
        assert_eq!(sections[5].heading_line, 15);
        assert_eq!(sections[5].end_line, 17);
        assert_eq!(sections[5].hidden_line_count, 1);

        // Collapsing nothing preserves original text verbatim.
        assert_eq!(fold_markdown_headings(body, &[]), body);

        // Collapsing H2 (index 1) folds its body and nested H3, leaving sibling H2 visible.
        let folded_h2 = fold_markdown_headings(body, &[1]);
        assert!(folded_h2.contains("## Section 1.1 ##\n## Section 1.2\n"));
        assert!(!folded_h2.contains("Detail A"));
        assert!(!folded_h2.contains("### Deep 1.1.1"));
        assert!(folded_h2.contains("Detail B"));

        // Collapsing Chapter 1 (index 0) hides its code fence and all nested subsections,
        // while keeping Preamble and Chapter 2 visible.
        let folded_h1 = fold_markdown_headings(body, &[0, 999]);
        assert_eq!(folded_h1, "Preamble\n# Chapter 1\n# Chapter 2\nFinal line\n");

        let visible = visible_heading_sections(body, &[0]);
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].0.index, 0);
        assert!(visible[0].1);
        assert_eq!(visible[1].0.index, 5);
        assert!(!visible[1].1);

        // Non-headings (#hashtag, 4-space indented, 7 hashes) are ignored, and CRLF is preserved.
        let crlf = "#hashtag\r\n    # Indented\r\n####### Seven\r\n# Real\r\nBody\r\n";
        let crlf_sections = parse_heading_sections(crlf);
        assert_eq!(crlf_sections.len(), 1);
        assert_eq!(crlf_sections[0].title, "Real");
        assert_eq!(
            fold_markdown_headings(crlf, &[0]),
            "#hashtag\r\n    # Indented\r\n####### Seven\r\n# Real\r\n"
        );
    }

    #[test]
    fn daily_note_auto_sort_checklists_and_list_reorder_work() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("xcast.db")).unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let first = store.open_or_create_daily_note(day).unwrap();
        let second = store.open_or_create_daily_note(day).unwrap();
        assert_eq!(first.entry.id, second.entry.id);
        assert_eq!(first.entry.title, "Daily Note · 2026-12-18");

        let body = "Header\n- [ ] Alpha\n- [ ] Beta\n- [ ] Gamma\n\nFooter";
        let unsorted = toggle_and_sort_checklist_item(body, 0, false).unwrap();
        assert!(unsorted.starts_with("Header\n- [x] Alpha\n- [ ] Beta"));

        let sorted = toggle_and_sort_checklist_item(body, 0, true).unwrap();
        assert_eq!(sorted, "Header\n- [ ] Beta\n- [ ] Gamma\n- [x] Alpha\n\nFooter");

        let moved_up = reorder_list_item(body, 2, true).unwrap();
        assert_eq!(moved_up, "Header\n- [ ] Beta\n- [ ] Alpha\n- [ ] Gamma\n\nFooter");
        let moved_down = reorder_list_item(body, 1, false).unwrap();
        assert_eq!(moved_down, "Header\n- [ ] Beta\n- [ ] Alpha\n- [ ] Gamma\n\nFooter");
        assert!(reorder_list_item(body, 1, true).is_none());
        assert!(reorder_list_item(body, 3, false).is_none());
    }
}
