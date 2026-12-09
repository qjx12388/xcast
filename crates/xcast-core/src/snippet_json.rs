//! Account-free plain snippet interchange. This format is not a backup.
use crate::{ContentDocument, ContentMetadata, Entry, EntryKind, Store};
use anyhow::{bail, Context, Result};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ITEMS: usize = 1000;

fn present_keyword<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let value = String::deserialize(deserializer)?;
    Ok((!value.is_empty()).then_some(value))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnippetJson {
    pub name: String,
    pub text: String,
    #[serde(
        default,
        deserialize_with = "present_keyword",
        skip_serializing_if = "Option::is_none"
    )]
    pub keyword: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ImportResult {
    pub imported: usize,
    pub inactive_keywords: usize,
}

pub(crate) fn validate(items: &[SnippetJson]) -> Result<()> {
    if items.len() > MAX_ITEMS {
        bail!("at most 1000 snippets are supported");
    }
    for item in items {
        if item.name.trim().is_empty() || item.name.len() > 512 {
            bail!("snippet name must be nonblank and at most 512 bytes");
        }
        if item.text.len() > 1024 * 1024 {
            bail!("snippet text exceeds 1 MiB");
        }
        if let Some(keyword) = item.keyword.as_deref().filter(|k| !k.is_empty()) {
            crate::text_expansion::validate_keyword(keyword, &item.text)?;
        }
    }
    Ok(())
}

pub(crate) fn normalize(items: &mut [SnippetJson]) {
    for item in items {
        if item.keyword.as_deref() == Some("") {
            item.keyword = None;
        }
    }
}

pub fn parse(bytes: &[u8]) -> Result<Vec<SnippetJson>> {
    if bytes.len() > MAX_BYTES {
        bail!("snippet JSON exceeds 8 MiB");
    }
    let mut items: Vec<SnippetJson> =
        serde_json::from_slice(bytes).context("invalid snippet JSON")?;
    validate(&items)?;
    normalize(&mut items);
    Ok(items)
}

pub fn read(path: &Path) -> Result<Vec<SnippetJson>> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    parse(&bytes)
}

pub fn write(path: &Path, items: &[SnippetJson]) -> Result<()> {
    validate(items)?;
    let mut normalized = items.to_vec();
    normalize(&mut normalized);
    struct Bounded(Vec<u8>);
    impl Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
                return Err(std::io::Error::other("snippet JSON exceeds 8 MiB"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut bytes = Bounded(Vec::new());
    serde_json::to_writer_pretty(&mut bytes, &normalized)?;
    bytes.write_all(b"\n")?;
    let bytes = bytes.0;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(&bytes).and_then(|_| file.flush()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}

impl Store {
    pub fn import_snippets(&self, items: &[SnippetJson]) -> Result<ImportResult> {
        validate(items)?;
        let tx = self.db.unchecked_transaction()?;
        let mut result = ImportResult::default();
        for item in items {
            let id = loop {
                let id = format!("snippet:{}", uuid::Uuid::new_v4());
                let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE id=?1 UNION ALL SELECT 1 FROM sync_items WHERE id=?1)", [&id], |r| r.get(0))?;
                if !exists {
                    break id;
                }
            };
            let doc = ContentDocument {
                entry: Entry {
                    id,
                    kind: EntryKind::Snippet,
                    title: item.name.clone(),
                    subtitle: String::new(),
                    target: item.text.clone(),
                },
                metadata: ContentMetadata {
                    tags: Vec::new(),
                    snippet_keyword: item.keyword.clone().unwrap_or_default(),
                    ..Default::default()
                },
            };
            Self::upsert_entry(&tx, &doc.entry)?;
            Self::apply_content_metadata(&tx, &doc, true)?;
            if !doc.metadata.snippet_keyword.is_empty() {
                let active: Option<String> = tx
                    .query_row(
                        "SELECT keyword FROM snippet_keywords WHERE id=?1",
                        [&doc.entry.id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if active.is_none() {
                    result.inactive_keywords += 1;
                }
            }
            result.imported += 1;
        }
        tx.commit()?;
        Ok(result)
    }

    pub fn export_snippets(&self) -> Result<Vec<SnippetJson>> {
        let tx = self.db.unchecked_transaction()?;
        let ids = tx
            .prepare("SELECT id FROM entries WHERE kind='snippet' ORDER BY title,id")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut result = Vec::with_capacity(ids.len());
        for id in ids {
            let doc = self
                .content_document(&id)?
                .context("snippet disappeared during export")?;
            if !doc.metadata.tags.is_empty() {
                bail!("cannot export snippet with tags in plain JSON");
            }
            result.push(SnippetJson {
                name: doc.entry.title,
                text: doc.entry.target,
                keyword: (!doc.metadata.snippet_keyword.is_empty())
                    .then_some(doc.metadata.snippet_keyword),
            });
        }
        validate(&result)?;
        tx.commit()?;
        Ok(result)
    }
}

const MAX_PLIST_DEPTH: usize = 32;
const MAX_ALFRED_SCAN_DEPTH: usize = 4;
const MAX_ALFRED_FILES_SCANNED: usize = 2000;

#[derive(Debug, Clone, PartialEq)]
enum PlistValue {
    String(String),
    Integer(i64),
    Bool(bool),
    Array(Vec<PlistValue>),
    Dict(Vec<(String, PlistValue)>),
    Other,
}

impl PlistValue {
    fn as_dict(&self) -> Option<&[(String, PlistValue)]> {
        match self {
            Self::Dict(entries) => Some(entries),
            _ => None,
        }
    }

    fn dict_get(&self, key: &str) -> Option<&PlistValue> {
        self.as_dict()?
            .iter()
            .find_map(|(k, v)| (k == key).then_some(v))
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }
}

struct XmlPlistParser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> XmlPlistParser<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn skip_ws_and_prolog(&mut self) -> Result<()> {
        loop {
            let trimmed = self.rest().trim_start();
            self.pos = self.src.len() - trimmed.len();
            if self.rest().starts_with("<!--") {
                let end = self
                    .rest()
                    .find("-->")
                    .context("unterminated XML comment in plist")?;
                self.pos += end + 3;
            } else if self.rest().starts_with("<?") {
                let end = self
                    .rest()
                    .find("?>")
                    .context("unterminated XML processing instruction in plist")?;
                self.pos += end + 2;
            } else if self.rest().starts_with("<!DOCTYPE") || self.rest().starts_with("<!doctype") {
                let rest = self.rest();
                let mut depth = 0usize;
                let mut end_idx = None;
                for (i, ch) in rest.char_indices() {
                    match ch {
                        '<' => depth += 1,
                        '>' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                end_idx = Some(i + 1);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let len = end_idx.context("unterminated DOCTYPE in plist")?;
                let doctype = &rest[..len];
                if doctype.to_ascii_uppercase().contains("<!ENTITY") {
                    bail!("custom XML entities are not allowed in plist");
                }
                self.pos += len;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn parse_root(&mut self) -> Result<PlistValue> {
        self.skip_ws_and_prolog()?;
        let (tag, self_closing) = self.read_open_tag()?;
        if tag != "plist" {
            bail!("expected <plist> root element, found <{tag}>");
        }
        if self_closing {
            return Ok(PlistValue::Array(Vec::new()));
        }
        self.skip_ws_and_prolog()?;
        if self.rest().starts_with("</plist") {
            self.read_close_tag("plist")?;
            return Ok(PlistValue::Array(Vec::new()));
        }
        let root = self.parse_value(0)?;
        self.skip_ws_and_prolog()?;
        self.read_close_tag("plist")?;
        Ok(root)
    }

    fn read_open_tag(&mut self) -> Result<(String, bool)> {
        self.skip_ws_and_prolog()?;
        if !self.rest().starts_with('<') || self.rest().starts_with("</") {
            bail!("expected opening XML tag in plist");
        }
        let end = self
            .rest()
            .find('>')
            .context("unterminated XML tag in plist")?;
        let inner = &self.rest()[1..end];
        self.pos += end + 1;
        let self_closing = inner.trim_end().ends_with('/');
        let inner = inner.trim_end().strip_suffix('/').unwrap_or(inner).trim();
        let name = inner
            .split_whitespace()
            .next()
            .filter(|n| !n.is_empty())
            .context("empty XML tag name in plist")?;
        Ok((name.to_owned(), self_closing))
    }

    fn read_close_tag(&mut self, expected: &str) -> Result<()> {
        self.skip_ws_and_prolog()?;
        let rest = self
            .rest()
            .strip_prefix("</")
            .with_context(|| format!("expected </{expected}> in plist"))?;
        let end = rest
            .find('>')
            .with_context(|| format!("unterminated </{expected}> in plist"))?;
        let name = rest[..end].trim();
        if name != expected {
            bail!("mismatched closing tag: expected </{expected}>, found </{name}>");
        }
        self.pos += 2 + end + 1;
        Ok(())
    }

    fn read_text_until_close(&mut self, tag: &str) -> Result<String> {
        let close = format!("</{tag}>");
        let end = self
            .rest()
            .find(&close)
            .with_context(|| format!("missing </{tag}> closing tag in plist"))?;
        let raw = &self.rest()[..end];
        self.pos += end + close.len();
        unescape_xml(raw)
    }

    fn parse_value(&mut self, depth: usize) -> Result<PlistValue> {
        if depth > MAX_PLIST_DEPTH {
            bail!("plist nesting depth exceeds safety limit");
        }
        let (tag, self_closing) = self.read_open_tag()?;
        match tag.as_str() {
            "string" => {
                if self_closing {
                    Ok(PlistValue::String(String::new()))
                } else {
                    Ok(PlistValue::String(self.read_text_until_close("string")?))
                }
            }
            "integer" => {
                if self_closing {
                    bail!("empty <integer/> element in plist");
                }
                let text = self.read_text_until_close("integer")?;
                let val: i64 = text.trim().parse().context("invalid plist integer")?;
                Ok(PlistValue::Integer(val))
            }
            "true" => {
                if !self_closing {
                    self.read_close_tag("true")?;
                }
                Ok(PlistValue::Bool(true))
            }
            "false" => {
                if !self_closing {
                    self.read_close_tag("false")?;
                }
                Ok(PlistValue::Bool(false))
            }
            "real" | "date" | "data" => {
                if !self_closing {
                    let _ = self.read_text_until_close(&tag)?;
                }
                Ok(PlistValue::Other)
            }
            "array" => {
                if self_closing {
                    return Ok(PlistValue::Array(Vec::new()));
                }
                let mut items = Vec::new();
                loop {
                    self.skip_ws_and_prolog()?;
                    if self.rest().starts_with("</array") {
                        self.read_close_tag("array")?;
                        break;
                    }
                    if items.len() > MAX_ITEMS * 4 {
                        bail!("plist array exceeds safety item limit");
                    }
                    items.push(self.parse_value(depth + 1)?);
                }
                Ok(PlistValue::Array(items))
            }
            "dict" => {
                if self_closing {
                    return Ok(PlistValue::Dict(Vec::new()));
                }
                let mut entries = Vec::new();
                loop {
                    self.skip_ws_and_prolog()?;
                    if self.rest().starts_with("</dict") {
                        self.read_close_tag("dict")?;
                        break;
                    }
                    let (key_tag, key_self_closing) = self.read_open_tag()?;
                    if key_tag != "key" {
                        bail!("expected <key> inside <dict>, found <{key_tag}>");
                    }
                    let key = if key_self_closing {
                        String::new()
                    } else {
                        self.read_text_until_close("key")?
                    };
                    let val = self.parse_value(depth + 1)?;
                    if entries.len() > MAX_ITEMS * 4 {
                        bail!("plist dict exceeds safety entry limit");
                    }
                    entries.push((key, val));
                }
                Ok(PlistValue::Dict(entries))
            }
            other => bail!("unsupported plist XML element <{other}>"),
        }
    }
}

fn unescape_xml(raw: &str) -> Result<String> {
    if !raw.contains('&') {
        return Ok(raw.to_owned());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after.find(';').context("unterminated XML entity in plist")?;
        let entity = &after[..semi];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            num if num.starts_with("#x") || num.starts_with("#X") => {
                let code = u32::from_str_radix(&num[2..], 16)
                    .context("invalid hex numeric entity in plist")?;
                let ch = char::from_u32(code).context("invalid Unicode scalar in plist")?;
                out.push(ch);
            }
            num if num.starts_with('#') => {
                let code: u32 = num[1..]
                    .parse()
                    .context("invalid decimal numeric entity in plist")?;
                let ch = char::from_u32(code).context("invalid Unicode scalar in plist")?;
                out.push(ch);
            }
            other => bail!("unsupported XML entity &{other}; in plist"),
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn parse_xml_plist(bytes: &[u8]) -> Result<PlistValue> {
    if bytes.len() > MAX_BYTES {
        bail!("plist exceeds 8 MiB safety limit");
    }
    if bytes.starts_with(b"bplist") {
        bail!("binary plist format is not supported; export as XML plist");
    }
    let text = std::str::from_utf8(bytes).context("plist is not valid UTF-8 XML")?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut parser = XmlPlistParser::new(text);
    parser.parse_root()
}

fn fallback_snippet_name(shortcut: &str, text: &str) -> Option<String> {
    let candidate = if !shortcut.trim().is_empty() {
        shortcut.trim()
    } else {
        text.lines()
            .find(|line| !line.trim().is_empty())
            .map(str::trim)
            .unwrap_or("")
    };
    if candidate.is_empty() {
        return None;
    }
    let mut out = String::new();
    for ch in candidate.chars() {
        if out.len() + ch.len_utf8() > 512 {
            break;
        }
        out.push(ch);
    }
    (!out.trim().is_empty()).then_some(out)
}

/// Pure-Rust parser for macOS Text Replacements XML `.plist` exports.
///
/// Accepts both System Settings drag-out `.plist` (`<array>` of `{ shortcut, phrase }` dicts)
/// and `NSUserDictionaryReplacementItems` preference plists (`{ replace, with, on }`).
pub fn parse_macos_text_replacements_plist(bytes: &[u8]) -> Result<Vec<SnippetJson>> {
    let root = parse_xml_plist(bytes)?;
    let array = match &root {
        PlistValue::Array(items) => items.as_slice(),
        PlistValue::Dict(_) => {
            if let Some(PlistValue::Array(items)) = root.dict_get("NSUserDictionaryReplacementItems")
            {
                items.as_slice()
            } else if root.dict_get("phrase").is_some() || root.dict_get("with").is_some() {
                std::slice::from_ref(&root)
            } else {
                bail!("plist does not contain NSUserDictionaryReplacementItems or replacement array");
            }
        }
        _ => bail!("expected plist root <array> or <dict>"),
    };

    let mut snippets = Vec::new();
    for item in array {
        if item.as_dict().is_none() {
            bail!("each macOS text replacement entry must be a <dict>");
        }
        // Respect disabled entries in `NSUserDictionaryReplacementItems` (`on == 0` / `false`).
        if matches!(
            item.dict_get("on"),
            Some(PlistValue::Integer(0) | PlistValue::Bool(false))
        ) {
            continue;
        }
        let shortcut = item
            .dict_get("shortcut")
            .or_else(|| item.dict_get("replace"))
            .and_then(PlistValue::as_str)
            .unwrap_or("");
        let phrase = item
            .dict_get("phrase")
            .or_else(|| item.dict_get("with"))
            .and_then(PlistValue::as_str)
            .unwrap_or("");
        if shortcut.trim().is_empty() && phrase.trim().is_empty() {
            continue;
        }
        let Some(name) = fallback_snippet_name(shortcut, phrase) else {
            continue;
        };
        let keyword = (!shortcut.is_empty()
            && crate::text_expansion::validate_keyword(shortcut, phrase).is_ok())
        .then(|| shortcut.to_owned());
        snippets.push(SnippetJson {
            name,
            text: phrase.to_owned(),
            keyword,
        });
        if snippets.len() > MAX_ITEMS {
            bail!("at most 1000 snippets are supported");
        }
    }
    validate(&snippets)?;
    normalize(&mut snippets);
    Ok(snippets)
}

pub fn read_macos_text_replacements_plist(path: &Path) -> Result<Vec<SnippetJson>> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    parse_macos_text_replacements_plist(&bytes)
}

#[derive(Debug, Deserialize)]
struct AlfredSnippetEnvelope {
    alfredsnippet: AlfredSnippetBody,
}

#[derive(Debug, Deserialize)]
struct AlfredSnippetBody {
    snippet: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    keyword: String,
    #[serde(default)]
    #[allow(dead_code)]
    uid: String,
    #[serde(default)]
    dontautoexpand: bool,
}

/// Converts Alfred dynamic snippet placeholders (`{clipboard}`, `{date}`, `{time}`,
/// `{datetime}`, `{isodate}`, `{cursor}`, `{uid}`/`{uuid}`, plus date offsets/formats
/// and clipboard modifiers) into XCast snippet placeholder syntax.
pub fn convert_alfred_placeholders(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    while let Some(rel_open) = input[pos..].find('{') {
        let open = pos + rel_open;
        out.push_str(&input[pos..open]);
        let after_open = &input[open + 1..];
        let Some(rel_close) = after_open.find('}') else {
            out.push_str(&input[open..]);
            return out;
        };
        let token = &after_open[..rel_close];
        if token.contains('{') || token.contains('\n') || token.len() > 96 {
            out.push('{');
            pos = open + 1;
            continue;
        }
        if let Some(converted) = convert_single_alfred_token(token) {
            out.push_str(&converted);
        } else {
            out.push('{');
            out.push_str(token);
            out.push('}');
        }
        pos = open + 1 + rel_close + 1;
    }
    out.push_str(&input[pos..]);
    out
}

fn convert_single_alfred_token(token: &str) -> Option<String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    if lower == "cursor" {
        return Some("{cursor}".to_owned());
    }
    if lower == "uuid" || lower == "uid" {
        return Some("{uuid}".to_owned());
    }
    if lower == "isodate" {
        return Some(r#"{date format="yyyy-MM-dd"}"#.to_owned());
    }
    if lower == "clipboard" || lower == "clipboard:0" {
        return Some("{clipboard}".to_owned());
    }
    if let Some(mod_name) = lower.strip_prefix("clipboard:") {
        return match mod_name.trim() {
            "uppercase" => Some("{clipboard | uppercase}".to_owned()),
            "lowercase" => Some("{clipboard | lowercase}".to_owned()),
            "trim" => Some("{clipboard | trim}".to_owned()),
            _ => Some("{clipboard}".to_owned()),
        };
    }

    for kind in ["datetime", "date", "time"] {
        if lower == kind {
            return Some(format!("{{{kind}}}"));
        }
        let Some(rest_raw) = lower
            .strip_prefix(kind)
            .filter(|r| r.starts_with(':') || r.starts_with(char::is_whitespace))
            .map(|_| &trimmed[kind.len()..])
        else {
            continue;
        };
        let (offset_part, fmt_part) = if let Some((l, r)) = rest_raw.split_once(':') {
            (l.trim(), Some(r.trim()))
        } else {
            (rest_raw.trim(), None)
        };
        let mut attrs = Vec::new();
        if !offset_part.is_empty() && crate::date_offsets::Offset::parse(offset_part).is_ok() {
            attrs.push(format!(r#"offset="{offset_part}""#));
        }
        if let Some(fmt) = fmt_part {
            let fmt_lower = fmt.to_ascii_lowercase();
            if !matches!(fmt_lower.as_str(), "" | "short" | "medium" | "long" | "full")
                && !fmt.contains('"')
                && crate::date_formats::DateFormat::parse(fmt).is_ok()
            {
                attrs.push(format!(r#"format="{fmt}""#));
            }
        }
        if attrs.is_empty() {
            return Some(format!("{{{kind}}}"));
        }
        return Some(format!("{{{kind} {}}}", attrs.join(" ")));
    }

    None
}

fn alfred_body_to_snippet(
    body: AlfredSnippetBody,
    keyword_prefix: &str,
    keyword_suffix: &str,
) -> Result<SnippetJson> {
    let text = convert_alfred_placeholders(&body.snippet);
    let raw_keyword = if body.dontautoexpand || body.keyword.trim().is_empty() {
        String::new()
    } else {
        format!("{keyword_prefix}{}{keyword_suffix}", body.keyword.trim())
    };
    let name = fallback_snippet_name(&body.name, &raw_keyword)
        .or_else(|| fallback_snippet_name("", &text))
        .context("Alfred snippet is missing name and body")?;
    let keyword = (!raw_keyword.is_empty()
        && crate::text_expansion::validate_keyword(&raw_keyword, &text).is_ok())
    .then_some(raw_keyword);
    Ok(SnippetJson {
        name,
        text,
        keyword,
    })
}

/// Pure-Rust parser for a single Alfred snippet JSON file (`{ "alfredsnippet": { ... } }`)
/// or an array of Alfred snippet envelopes.
pub fn parse_alfred_snippet_json(bytes: &[u8]) -> Result<Vec<SnippetJson>> {
    parse_alfred_snippet_json_with_affixes(bytes, "", "")
}

fn parse_alfred_snippet_json_with_affixes(
    bytes: &[u8],
    keyword_prefix: &str,
    keyword_suffix: &str,
) -> Result<Vec<SnippetJson>> {
    if bytes.len() > MAX_BYTES {
        bail!("Alfred snippet JSON exceeds 8 MiB");
    }
    let envelopes: Vec<AlfredSnippetEnvelope> =
        if let Ok(single) = serde_json::from_slice::<AlfredSnippetEnvelope>(bytes) {
            vec![single]
        } else {
            serde_json::from_slice::<Vec<AlfredSnippetEnvelope>>(bytes)
                .context("invalid Alfred snippet JSON")?
        };
    if envelopes.len() > MAX_ITEMS {
        bail!("at most 1000 snippets are supported");
    }
    let mut items = Vec::with_capacity(envelopes.len());
    for env in envelopes {
        items.push(alfred_body_to_snippet(
            env.alfredsnippet,
            keyword_prefix,
            keyword_suffix,
        )?);
    }
    validate(&items)?;
    normalize(&mut items);
    Ok(items)
}

fn read_alfred_collection_affixes(dir: &Path) -> (String, String) {
    let plist_path = dir.join("info.plist");
    let Ok(meta) = fs::symlink_metadata(&plist_path) else {
        return (String::new(), String::new());
    };
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return (String::new(), String::new());
    }
    let Ok(bytes) = fs::read(&plist_path) else {
        return (String::new(), String::new());
    };
    let Ok(root) = parse_xml_plist(&bytes) else {
        return (String::new(), String::new());
    };
    let prefix = root
        .dict_get("snippetkeywordprefix")
        .and_then(PlistValue::as_str)
        .unwrap_or("")
        .to_owned();
    let suffix = root
        .dict_get("snippetkeywordsuffix")
        .and_then(PlistValue::as_str)
        .unwrap_or("")
        .to_owned();
    (prefix, suffix)
}

/// Reads either a single Alfred snippet `.json` file or performs a bounded, symlink-safe
/// directory scan of `.json` Alfred snippet files (honoring optional `info.plist` keyword affixes).
pub fn read_alfred_snippets(path: &Path) -> Result<Vec<SnippetJson>> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        bail!("refusing to follow symlink when importing Alfred snippets");
    }
    if meta.is_file() {
        let file = fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
        return parse_alfred_snippet_json(&bytes);
    }
    if !meta.is_dir() {
        bail!("Alfred snippet path must be a JSON file or directory");
    }
    let mut items = Vec::new();
    let mut total_bytes = 0usize;
    let mut files_visited = 0usize;
    scan_alfred_dir(
        path,
        0,
        &mut items,
        &mut total_bytes,
        &mut files_visited,
    )?;
    validate(&items)?;
    normalize(&mut items);
    Ok(items)
}

fn scan_alfred_dir(
    dir: &Path,
    depth: usize,
    items: &mut Vec<SnippetJson>,
    total_bytes: &mut usize,
    files_visited: &mut usize,
) -> Result<()> {
    if depth > MAX_ALFRED_SCAN_DEPTH {
        return Ok(());
    }
    let (prefix, suffix) = read_alfred_collection_affixes(dir);
    let mut entries: Vec<_> = fs::read_dir(dir)?
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        *files_visited += 1;
        if *files_visited > MAX_ALFRED_FILES_SCANNED {
            bail!("Alfred snippet directory exceeds 2000 scanned entries limit");
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            scan_alfred_dir(&path, depth + 1, items, total_bytes, files_visited)?;
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let is_json = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));
        if !is_json {
            continue;
        }
        let remaining = MAX_BYTES.saturating_sub(*total_bytes);
        let file = fs::File::open(&path)?;
        let mut bytes = Vec::new();
        file.take((remaining + 1) as u64).read_to_end(&mut bytes)?;
        *total_bytes = total_bytes.saturating_add(bytes.len());
        if *total_bytes > MAX_BYTES {
            bail!("Alfred snippet import exceeds 8 MiB total limit");
        }
        let mut parsed = parse_alfred_snippet_json_with_affixes(&bytes, &prefix, &suffix)
            .with_context(|| format!("failed to parse Alfred snippet {}", path.display()))?;
        if items.len() + parsed.len() > MAX_ITEMS {
            bail!("at most 1000 snippets are supported");
        }
        items.append(&mut parsed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippet(name: &str, keyword: Option<&str>) -> SnippetJson {
        SnippetJson {
            name: name.into(),
            text: "line 1\n你好 {date}\n{argument name=\"n\"}".into(),
            keyword: keyword.map(str::to_owned),
        }
    }
    fn store() -> Store {
        Store::open(Path::new(":memory:")).unwrap()
    }

    #[test]
    fn parse_unicode_multiline_literals_and_optional_keyword() {
        let bytes = r#"[{"name":"Hello","text":"line 1\n你好 {date}\n{argument name=\"n\"}","keyword":";hi"},{"name":"No key","text":""},{"name":"Empty","text":"ok","keyword":""}]"#;
        let items = parse(bytes.as_bytes()).unwrap();
        assert_eq!(items[0], snippet("Hello", Some(";hi")));
        assert_eq!(items[1].keyword, None);
        assert_eq!(items[2].keyword, None);
    }

    #[test]
    fn reject_invalid_documents_before_import() {
        for raw in [
            r#"{}"#,
            r#"[1]"#,
            r#"[{"name":"x","text":"x","keyword":null}]"#,
            r#"[{"name":"x","text":"x","future":1}]"#,
            r#"[{"name":" ","text":"x"}]"#,
            r#"[{"name":"x","text":"x","keyword":"a b"}]"#,
            "[",
        ] {
            assert!(parse(raw.as_bytes()).is_err(), "{raw}");
        }
        assert!(parse(&vec![b' '; MAX_BYTES + 1]).is_err());
        let store = store();
        let invalid = vec![snippet("good", Some(";good")), snippet(" ", None)];
        assert!(store.import_snippets(&invalid).is_err());
        assert!(store.export_snippets().unwrap().is_empty());
        assert!(store
            .import_snippets(&vec![snippet("x", None); MAX_ITEMS + 1])
            .is_err());
        assert!(store
            .import_snippets(&[SnippetJson {
                name: "x".into(),
                text: "x".repeat(1024 * 1024 + 1),
                keyword: None
            }])
            .is_err());
    }

    #[test]
    fn duplicates_import_as_distinct_entries_with_requested_keyword() {
        let store = store();
        let items = vec![
            snippet("same", Some(";same")),
            snippet("same", Some(";same")),
        ];
        assert_eq!(
            store.import_snippets(&items).unwrap(),
            ImportResult {
                imported: 2,
                inactive_keywords: 1
            }
        );
        let pending = store.pending_content_documents(EntryKind::Snippet).unwrap();
        assert_eq!(pending.len(), 2);
        assert_ne!(pending[0].id, pending[1].id);
        assert!(pending
            .iter()
            .all(|p| p.document.as_ref().unwrap().metadata.snippet_keyword == ";same"));
        assert_eq!(store.export_snippets().unwrap(), items);
    }

    #[test]
    fn database_failure_rolls_back_every_import() {
        let store = store();
        store.db.execute_batch("CREATE TRIGGER test_failure BEFORE INSERT ON entries WHEN NEW.title='bad' BEGIN SELECT RAISE(ABORT, 'failure'); END;").unwrap();
        assert!(store
            .import_snippets(&[snippet("good", Some(";good")), snippet("bad", None)])
            .is_err());
        assert!(store.list().unwrap().is_empty());
        assert!(store
            .pending_content_documents(EntryKind::Snippet)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn tagged_content_cannot_be_exported() {
        let store = store();
        let entry = Entry {
            id: "one".into(),
            kind: EntryKind::Snippet,
            title: "one".into(),
            subtitle: "".into(),
            target: "body".into(),
        };
        store
            .upsert_content_document(&ContentDocument {
                entry,
                metadata: ContentMetadata {
                    tags: vec!["tag".into()],
                    snippet_keyword: String::new(),
                    ..Default::default()
                },
            })
            .unwrap();
        assert!(store.export_snippets().is_err());
    }

    #[test]
    fn file_roundtrip_is_private_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippets.json");
        let values = vec![snippet("unicode", Some(";hi")), snippet("other", None)];
        write(&path, &values).unwrap();
        assert_eq!(read(&path).unwrap(), values);
        let original = fs::read(&path).unwrap();
        assert!(write(&path, &[]).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let oversized_path = dir.path().join("large.json");
        let big = vec![
            SnippetJson {
                name: "big".into(),
                text: "\n".repeat(1024 * 1024),
                keyword: None
            };
            5
        ];
        assert!(write(&oversized_path, &big).is_err());
        assert!(!oversized_path.exists());
    }

    #[test]
    fn macos_text_replacements_plist_parses_both_schemas_and_unescapes_xml() {
        // Schema 1: macOS System Settings drag-out `<array>` of `{ shortcut, phrase }`
        let drag_out = br#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<array>
    <!-- user replacements -->
    <dict>
        <key>phrase</key>
        <string>Tom &amp; Jerry &lt;3 &quot;hi&quot; &apos;ok&apos; &#x1F600; &#64;</string>
        <key>shortcut</key>
        <string>omw</string>
    </dict>
    <dict>
        <key>phrase</key>
        <string>Single char shortcut stays snippet without invalid expansion keyword</string>
        <key>shortcut</key>
        <string>x</string>
    </dict>
</array>
</plist>"#;
        let items = parse_macos_text_replacements_plist(drag_out).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "omw");
        assert_eq!(items[0].text, "Tom & Jerry <3 \"hi\" 'ok' \u{1F600} @");
        assert_eq!(items[0].keyword.as_deref(), Some("omw"));
        assert_eq!(items[1].name, "x");
        assert_eq!(items[1].keyword, None);

        // Schema 2: `NSUserDictionaryReplacementItems` (`replace` / `with` / `on`)
        let global_prefs = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>NSUserDictionaryReplacementItems</key>
    <array>
        <dict>
            <key>on</key>
            <integer>1</integer>
            <key>replace</key>
            <string>;addr</string>
            <key>with</key>
            <string>123 Main St</string>
        </dict>
        <dict>
            <key>on</key>
            <integer>0</integer>
            <key>replace</key>
            <string>;disabled</string>
            <key>with</key>
            <string>Should be skipped</string>
        </dict>
    </array>
</dict>
</plist>"#;
        let prefs_items = parse_macos_text_replacements_plist(global_prefs).unwrap();
        assert_eq!(prefs_items.len(), 1);
        assert_eq!(prefs_items[0].name, ";addr");
        assert_eq!(prefs_items[0].text, "123 Main St");
        assert_eq!(prefs_items[0].keyword.as_deref(), Some(";addr"));

        // End-to-end import into Store succeeds cleanly.
        let store = store();
        let imported = store.import_snippets(&items).unwrap();
        assert_eq!(imported.imported, 2);

        // Reject binary plists, XXE entities, excessive size, and deep nesting.
        assert!(parse_macos_text_replacements_plist(b"bplist00\x00\x01").is_err());
        assert!(parse_macos_text_replacements_plist(
            br#"<!DOCTYPE plist [<!ENTITY xxe "boom">]><plist><array/></plist>"#
        )
        .is_err());
        assert!(parse_macos_text_replacements_plist(&vec![b' '; MAX_BYTES + 1]).is_err());
        let deep = format!(
            "<plist>{}{}</plist>",
            "<array>".repeat(40),
            "</array>".repeat(40)
        );
        assert!(parse_macos_text_replacements_plist(deep.as_bytes()).is_err());
    }

    #[test]
    fn alfred_snippets_convert_placeholders_and_scan_directories_safely() {
        assert_eq!(
            convert_alfred_placeholders(
                "Hi {clipboard}, {clipboard:uppercase}, {date:short}, {date:yyyy-MM-dd}, {date +1d}, {isodate}, {time}, {datetime}, {uid} {cursor} {keep_me}"
            ),
            r#"Hi {clipboard}, {clipboard | uppercase}, {date}, {date format="yyyy-MM-dd"}, {date offset="+1d"}, {date format="yyyy-MM-dd"}, {time}, {datetime}, {uuid} {cursor} {keep_me}"#
        );

        let single = br#"{
            "alfredsnippet": {
                "snippet": "Hello {clipboard}, today is {date:short} {cursor}",
                "uid": "1111-2222",
                "name": "Greeting",
                "keyword": ";hi"
            }
        }"#;
        let parsed = parse_alfred_snippet_json(single).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Greeting");
        assert_eq!(parsed[0].text, "Hello {clipboard}, today is {date} {cursor}");
        assert_eq!(parsed[0].keyword.as_deref(), Some(";hi"));

        // `dontautoexpand: true` drops the auto-expansion keyword while keeping the snippet.
        let no_expand = br#"{
            "alfredsnippet": {
                "snippet": "Manual snippet",
                "uid": "3333",
                "name": "Manual",
                "keyword": ";manual",
                "dontautoexpand": true
            }
        }"#;
        let parsed_manual = parse_alfred_snippet_json(no_expand).unwrap();
        assert_eq!(parsed_manual[0].keyword, None);

        // Directory scan with nested collection, `info.plist` prefix, and non-JSON file ignored.
        let dir = tempfile::tempdir().unwrap();
        let collection = dir.path().join("Work");
        fs::create_dir(&collection).unwrap();
        fs::write(
            collection.join("info.plist"),
            br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>snippetkeywordprefix</key>
    <string>!</string>
    <key>snippetkeywordsuffix</key>
    <string></string>
</dict>
</plist>"#,
        )
        .unwrap();
        fs::write(
            collection.join("a_sig.json"),
            br#"{"alfredsnippet":{"snippet":"Best,\n{cursor}","uid":"u1","name":"Signature","keyword":"sig"}}"#,
        )
        .unwrap();
        fs::write(
            collection.join("b_today.json"),
            br#"{"alfredsnippet":{"snippet":"Date: {isodate}","uid":"u2","name":"Today","keyword":"day"}}"#,
        )
        .unwrap();
        fs::write(collection.join("notes.txt"), b"ignored").unwrap();

        let scanned = read_alfred_snippets(dir.path()).unwrap();
        assert_eq!(scanned.len(), 2);
        assert_eq!(scanned[0].name, "Signature");
        assert_eq!(scanned[0].keyword.as_deref(), Some("!sig"));
        assert_eq!(scanned[0].text, "Best,\n{cursor}");
        assert_eq!(scanned[1].name, "Today");
        assert_eq!(scanned[1].keyword.as_deref(), Some("!day"));
        assert_eq!(scanned[1].text, r#"Date: {date format="yyyy-MM-dd"}"#);

        // Single-file read works via `read_alfred_snippets` too.
        let single_file = dir.path().join("single.json");
        fs::write(&single_file, single).unwrap();
        assert_eq!(read_alfred_snippets(&single_file).unwrap(), parsed);

        // Verify imported Alfred snippets pass full Store import + template validation.
        let store = store();
        let res = store.import_snippets(&scanned).unwrap();
        assert_eq!(res.imported, 2);
        assert_eq!(res.inactive_keywords, 0);

        // Verify macOS plist file reader round-trip.
        let plist_file = dir.path().join("replacements.plist");
        fs::write(
            &plist_file,
            br#"<plist version="1.0"><array><dict><key>shortcut</key><string>ty</string><key>phrase</key><string>Thank you!</string></dict></array></plist>"#,
        )
        .unwrap();
        let from_file = read_macos_text_replacements_plist(&plist_file).unwrap();
        assert_eq!(from_file.len(), 1);
        assert_eq!(from_file[0].keyword.as_deref(), Some("ty"));
    }
}
