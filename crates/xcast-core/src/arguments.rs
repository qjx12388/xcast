use anyhow::{bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Argument {
    pub name: String,
    pub placeholder: String,
    pub default: Option<String>,
    pub options: Vec<String>,
}

impl Argument {
    pub fn resolved_value<'a>(&'a self, value: &'a str) -> Result<&'a str> {
        if value.is_empty() {
            self.default
                .as_deref()
                .with_context(|| format!("{} is required", self.name))
        } else {
            if !self.options.is_empty() && !self.options.iter().any(|option| option == value) {
                bail!("{} must match an available option", self.name);
            }
            Ok(value)
        }
    }
}

struct Token {
    range: Range<usize>,
    index: usize,
    modifiers: Vec<Modifier>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
enum Modifier {
    Uppercase,
    Lowercase,
    Trim,
    PercentEncode,
    JsonStringify,
    Raw,
}

fn modifiers(template: &str, cursor: &mut usize) -> Result<Vec<Modifier>> {
    let mut result = Vec::new();
    loop {
        let rest = template[*cursor..].trim_start();
        *cursor = template.len() - rest.len();
        if rest.starts_with('}') {
            *cursor += 1;
            return Ok(result);
        }
        let rest = rest
            .strip_prefix('|')
            .context("Expected modifier or closing brace")?;
        let end = rest
            .find(['|', '}'])
            .context("Unclosed placeholder modifier")?;
        let modifier = match rest[..end].trim() {
            "uppercase" => Modifier::Uppercase,
            "lowercase" => Modifier::Lowercase,
            "trim" => Modifier::Trim,
            "percent-encode" => Modifier::PercentEncode,
            "json-stringify" => Modifier::JsonStringify,
            "raw" => Modifier::Raw,
            name => bail!("Unsupported placeholder modifier: {name}"),
        };
        result.push(modifier);
        *cursor = template.len() - rest.len() + end;
    }
}

fn percent_encode(value: &str) -> String {
    let mut result = String::new();
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            result.push(byte as char);
        } else {
            result.push('%');
            result.push(HEX[(byte >> 4) as usize] as char);
            result.push(HEX[(byte & 15) as usize] as char);
        }
    }
    result
}

fn transform(value: &str, chain: &[Modifier], quicklink: bool) -> Result<String> {
    const MAX_MODIFIED_BYTES: usize = 1024 * 1024;
    if !chain.is_empty() && value.len() > MAX_MODIFIED_BYTES {
        bail!("Modified placeholder exceeds 1 MiB");
    }
    let mut value = value.to_owned();
    let mut raw = false;
    for modifier in chain {
        value = match modifier {
            Modifier::Uppercase => value.to_uppercase(),
            Modifier::Lowercase => value.to_lowercase(),
            Modifier::Trim => value.trim().to_owned(),
            Modifier::PercentEncode => percent_encode(&value),
            Modifier::JsonStringify => serde_json::to_string(&value)?,
            Modifier::Raw => {
                raw = true;
                value
            }
        };
        if value.len() > MAX_MODIFIED_BYTES {
            bail!("Modified placeholder exceeds 1 MiB");
        }
    }
    if quicklink && !raw {
        value = percent_encode(&value);
        if value.len() > MAX_MODIFIED_BYTES {
            bail!("Modified placeholder exceeds 1 MiB");
        }
    }
    Ok(value)
}

#[derive(Clone, Debug, Default)]
struct DateSpec {
    offset: Option<crate::date_offsets::Offset>,
    format: Option<crate::date_formats::DateFormat>,
    locale: Option<icu_locale::Locale>,
    calc: Option<String>,
}

/// A browser page requested by an AI template.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BrowserTabSpec {
    pub format: String,
    pub selector: Option<String>,
}

fn browser_token(gap: &str) -> Result<Option<(usize, BrowserTabSpec, Vec<Modifier>)>> {
    let Some(rest) = gap.strip_prefix("{browser-tab") else { return Ok(None) };
    if !rest.is_empty() && !rest.starts_with('}') && !rest.starts_with('|') && !rest.starts_with(char::is_whitespace) {
        return Ok(None);
    }
    let mut cursor = "{browser-tab".len();
    let mut format = None;
    let mut selector = None;
    loop {
        let rest = &gap[cursor..];
        let trimmed = rest.trim_start();
        let separated = rest.len() != trimmed.len();
        cursor += rest.len() - trimmed.len();
        if trimmed.starts_with('}') || trimmed.starts_with('|') {
            let chain = modifiers(gap, &mut cursor)?;
            return Ok(Some((cursor, BrowserTabSpec { format: format.unwrap_or_else(|| "markdown".into()), selector }, chain)));
        }
        if !separated || trimmed.is_empty() { bail!("Malformed browser-tab placeholder"); }
        let (key, slot) = if trimmed.starts_with("format=") { ("format", &mut format) }
            else if trimmed.starts_with("selector=") { ("selector", &mut selector) }
            else { bail!("Unsupported browser-tab attribute"); };
        if slot.is_some() { bail!("Duplicate browser-tab attribute: {key}"); }
        cursor += key.len() + 1;
        if !gap[cursor..].starts_with('"') { bail!("Browser-tab attributes must be quoted"); }
        cursor += 1;
        let mut value = String::new();
        loop {
            let ch = gap[cursor..].chars().next().context("Unclosed browser-tab attribute")?;
            cursor += ch.len_utf8();
            match ch {
                '"' => break,
                '\\' => {
                    let escaped = gap[cursor..].chars().next().context("Unclosed browser-tab escape")?;
                    if !matches!(escaped, '"' | '\\') { bail!("Unsupported browser-tab escape"); }
                    cursor += escaped.len_utf8();
                    value.push(escaped);
                }
                c => value.push(c),
            }
        }
        if key == "format" && !matches!(value.as_str(), "markdown" | "text" | "html") { bail!("Unsupported browser-tab format: {value}"); }
        if key == "selector" && value.is_empty() { bail!("Browser-tab selector must not be empty"); }
        *slot = Some(value);
    }
}

// Skip reference metadata when searching for browser placeholders.
fn snippet_reference_end(template: &str, start: usize) -> Option<usize> {
    let tail = template[start..].strip_prefix("{snippet")?;
    if !tail.starts_with('}') && !tail.starts_with('|') && !tail.starts_with(char::is_whitespace) { return None; }
    let mut quoted = false;
    let mut escaped = false;
    for (at, ch) in tail.char_indices() {
        if escaped { escaped = false; continue; }
        match ch {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '}' if !quoted => return Some(start + "{snippet".len() + at + 1),
            _ => {}
        }
    }
    None
}

// AI-only mask preserves offsets while keeping browser metadata opaque to other parsers.
fn mask_ai_browser(template: &str) -> Result<String> {
    let mut masked = template.as_bytes().to_vec();
    let mut at = 0;
    while let Some(offset) = template[at..].find('{') {
        at += offset;
        if let Some(end) = argument_end(template, at).or_else(|| snippet_reference_end(template, at)) { at = end; continue; }
        if let Some((len, _, _, _)) = context_token(&template[at..])? { at += len; continue; }
        if let Some((len, _, _)) = browser_token(&template[at..])? {
            masked[at..at + len].fill(b' ');
            at += len;
        } else { at += 1; }
    }
    Ok(String::from_utf8(masked).expect("mask retains UTF-8"))
}

fn parse_ai(template: &str) -> Result<(Vec<Argument>, Vec<Token>)> {
    parse(&mask_ai_browser(template)?, true)
}

fn eval_calc_placeholder(spec: &DateSpec) -> Result<String> {
    let expr = spec
        .calc
        .as_deref()
        .context("Calculator placeholder requires an expression")?;
    let entry = crate::search::calculator_entry(&format!("={expr}"))
        .with_context(|| format!("Invalid calculator expression: {expr}"))?;
    Ok(entry.target)
}

fn parse_calc_placeholder(gap: &str, name: &str) -> Result<(usize, Vec<Modifier>, String)> {
    let mut cursor = 1 + name.len();
    let rest = &gap[cursor..];
    let trimmed = rest.trim_start();
    cursor += rest.len() - trimmed.len();
    let expr = if let Some(after_attr) = trimmed.strip_prefix("expression=") {
        cursor += "expression=".len();
        if !after_attr.starts_with('"') {
            bail!("Calculator expression attribute must use double quotes");
        }
        cursor += 1;
        let mut value = String::new();
        loop {
            let ch = gap[cursor..]
                .chars()
                .next()
                .context("Unclosed calculator expression attribute")?;
            cursor += ch.len_utf8();
            match ch {
                '"' => break,
                '\\' => {
                    let escaped = gap[cursor..]
                        .chars()
                        .next()
                        .context("Unclosed calculator escape")?;
                    if !matches!(escaped, '"' | '\\') {
                        bail!("Unsupported calculator escape");
                    }
                    cursor += escaped.len_utf8();
                    value.push(escaped);
                }
                c => value.push(c),
            }
        }
        let tail = &gap[cursor..];
        let tail_trimmed = tail.trim_start();
        cursor += tail.len() - tail_trimmed.len();
        if tail_trimmed.is_empty() {
            bail!("Unclosed calculator placeholder");
        }
        if !tail_trimmed.starts_with('}') && !tail_trimmed.starts_with('|') {
            bail!("Unsupported attribute in calculator placeholder");
        }
        value
    } else {
        let end = gap[cursor..]
            .find(['|', '}'])
            .context("Unclosed calculator placeholder")?;
        let raw = &gap[cursor..cursor + end];
        cursor += end;
        raw.to_owned()
    };
    let expr = expr.trim().to_owned();
    if expr.is_empty() {
        bail!("Calculator placeholder requires an expression");
    }
    let chain = modifiers(gap, &mut cursor)?;
    Ok((cursor, chain, expr))
}

type ParsedContextToken<'a> = (usize, &'a str, Vec<Modifier>, DateSpec);

// Recognized context tokens only; unsupported attributes remain literal as a unit.
fn context_token(gap: &str) -> Result<Option<ParsedContextToken<'_>>> {
    for name in [
        "date",
        "time",
        "day",
        "datetime",
        "clipboard",
        "uuid",
        "calculator",
        "calc",
    ] {
        let prefix = format!("{{{name}");
        let Some(rest) = gap.strip_prefix(&prefix) else {
            continue;
        };
        if !rest.starts_with('}')
            && !rest.starts_with('|')
            && !rest.starts_with(char::is_whitespace)
        {
            continue;
        }
        if matches!(name, "calc" | "calculator") {
            let (len, chain, expr) = parse_calc_placeholder(gap, name)?;
            return Ok(Some((
                len,
                name,
                chain,
                DateSpec {
                    calc: Some(expr),
                    ..Default::default()
                },
            )));
        }
        let mut cursor = prefix.len();
        let mut offset = None;
        let mut format = None;
        let mut locale = None;
        loop {
            let rest = &gap[cursor..];
            let trimmed = rest.trim_start();
            let separated = rest.len() != trimmed.len();
            cursor += rest.len() - trimmed.len();
            if trimmed.starts_with('}') || trimmed.starts_with('|') {
                if format.is_some() && locale.is_some() {
                    bail!("Date/time format and locale cannot be used together");
                }
                let spec = DateSpec {
                    offset: offset
                        .as_deref()
                        .map(crate::date_offsets::Offset::parse)
                        .transpose()?,
                    format: format
                        .as_deref()
                        .map(crate::date_formats::DateFormat::parse)
                        .transpose()?,
                    locale: locale
                        .as_deref()
                        .map(crate::date_formats::parse_date_locale)
                        .transpose()?,
                    ..Default::default()
                };
                let chain = modifiers(gap, &mut cursor)?;
                return Ok(Some((cursor, name, chain, spec)));
            }
            if trimmed.is_empty() {
                bail!("Unclosed date/time placeholder");
            }
            if !matches!(name, "date" | "time" | "day" | "datetime") {
                break;
            }
            let key = if trimmed.starts_with("offset=") {
                "offset"
            } else if trimmed.starts_with("format=") {
                "format"
            } else if trimmed.starts_with("locale=") {
                "locale"
            } else {
                break;
            };
            if !separated {
                bail!("Date/time attributes must be separated by whitespace");
            }
            cursor += key.len() + 1;
            let value = if gap[cursor..].starts_with('"') {
                cursor += 1;
                let mut value = String::new();
                let mut literal = false;
                loop {
                    let ch = gap[cursor..]
                        .chars()
                        .next()
                        .context("Unclosed date/time attribute")?;
                    cursor += ch.len_utf8();
                    match ch {
                        '"' => break,
                        '}' if key != "format" || !literal => bail!("Unclosed date/time attribute"),
                        '\\' => {
                            let escaped = gap[cursor..]
                                .chars()
                                .next()
                                .context("Unclosed date/time escape")?;
                            if !matches!(escaped, '"' | '\\') {
                                bail!("Unsupported date/time escape");
                            }
                            cursor += escaped.len_utf8();
                            value.push(escaped);
                        }
                        c => {
                            if key == "format" && c == '\'' {
                                literal = !literal;
                            }
                            value.push(c);
                        }
                    }
                }
                value
            } else {
                if key != "offset" {
                    bail!("Date/time {key} must use double quotes");
                }
                let end = gap[cursor..]
                    .find(|c: char| c.is_whitespace() || c == '|' || c == '}')
                    .map(|n| cursor + n)
                    .unwrap_or(gap.len());
                let value = gap[cursor..end].to_owned();
                cursor = end;
                value
            };
            let field = match key {
                "offset" => &mut offset,
                "format" => &mut format,
                _ => &mut locale,
            };
            if field.replace(value).is_some() {
                bail!("Duplicate date/time {key}");
            }
        }
    }
    Ok(None)
}

#[derive(Clone, Copy)]
struct SnippetContext<'a> {
    date: &'a str,
    time: &'a str,
    clock: Option<&'a crate::SnippetClock>,
}

impl<'a> SnippetContext<'a> {
    fn legacy(date: &'a str, time: &'a str) -> Self {
        Self {
            date,
            time,
            clock: None,
        }
    }
    fn captured(clock: &'a crate::SnippetClock) -> Self {
        Self {
            date: clock.date(),
            time: clock.time(),
            clock: Some(clock),
        }
    }
    fn render_date(self, spec: &DateSpec, kind: crate::date_formats::DateKind) -> Result<String> {
        use crate::date_formats::DateKind;
        if spec.format.is_some()
            || spec.locale.is_some()
            || self.clock.is_some()
            || matches!(kind, DateKind::Day | DateKind::DateTime)
        {
            let fallback;
            let clock = if let Some(clock) = self.clock {
                clock
            } else {
                fallback = crate::SnippetClock::from_local_strings(self.date, self.time)?;
                &fallback
            };
            if let Some(format) = &spec.format {
                format.render(clock, spec.offset.as_ref())
            } else {
                crate::date_formats::render_localized(
                    clock,
                    kind,
                    spec.offset.as_ref(),
                    spec.locale.as_ref(),
                )
            }
        } else if let Some(offset) = &spec.offset {
            offset.apply(self.date, self.time, matches!(kind, DateKind::Date))
        } else {
            Ok(if matches!(kind, DateKind::Date) {
                self.date
            } else {
                self.time
            }
            .to_owned())
        }
    }
}

// Read quoted attributes rather than splitting on braces or spaces: both can occur
// inside a name or placeholder. Ranges remain UTF-8 byte offsets in the original.
fn parse(template: &str, snippet: bool) -> Result<(Vec<Argument>, Vec<Token>)> {
    let mut tokens = Vec::new();
    let mut arguments: Vec<Argument> = Vec::new();
    let mut named: HashMap<String, usize> = HashMap::new();
    let mut cursor = 0;
    while let Some(offset) = template[cursor..].find(if snippet { "{" } else { "{argument" }) {
        let start = cursor + offset;
        if snippet {
            if let Some((len, _, _, _)) = context_token(&template[start..])? {
                cursor = start + len;
                continue;
            }
        }
        cursor = start + 1;
        if !template[start..].starts_with("{argument") {
            continue;
        }
        cursor = start + "{argument".len();
        if template[cursor..]
            .chars()
            .next()
            .is_some_and(|ch| ch != '}' && ch != '|' && !ch.is_whitespace())
        {
            continue;
        }
        let mut name = None;
        let mut placeholder = None;
        let mut default = None;
        let mut options = None;
        let chain;
        loop {
            let rest = &template[cursor..];
            let trimmed = rest.trim_start();
            let separated = rest.len() != trimmed.len();
            cursor += rest.len() - trimmed.len();
            if trimmed.starts_with('}') || trimmed.starts_with('|') {
                chain = modifiers(template, &mut cursor)?;
                break;
            }
            if trimmed.is_empty() {
                bail!("Unclosed argument placeholder");
            }
            if !separated {
                bail!("Argument attributes must be separated by whitespace");
            }
            let key_end = trimmed
                .find(|ch: char| !ch.is_ascii_alphabetic())
                .unwrap_or(trimmed.len());
            let key = &trimmed[..key_end];
            cursor += key_end;
            let rest = template[cursor..].trim_start();
            let rest = rest
                .strip_prefix('=')
                .context("Argument attribute needs =")?;
            let rest = rest.trim_start();
            cursor = template.len() - rest.len();
            if !rest.starts_with('"') {
                bail!("Argument attributes must use double quotes");
            }
            cursor += 1;
            let mut value = String::new();
            loop {
                let ch = template[cursor..]
                    .chars()
                    .next()
                    .context("Unclosed argument attribute")?;
                cursor += ch.len_utf8();
                match ch {
                    '"' => break,
                    '\\' => {
                        let escaped = template[cursor..]
                            .chars()
                            .next()
                            .context("Unclosed argument escape")?;
                        if !matches!(escaped, '"' | '\\') {
                            bail!("Unsupported argument escape");
                        }
                        cursor += escaped.len_utf8();
                        value.push(escaped);
                    }
                    ch => value.push(ch),
                }
            }
            let attribute = match key {
                "name" => &mut name,
                "placeholder" => &mut placeholder,
                "default" => &mut default,
                "options" => &mut options,
                _ => bail!("Unsupported argument attribute: {key}"),
            };
            if attribute.replace(value).is_some() {
                bail!("Duplicate argument attribute: {key}");
            }
        }
        if name.as_ref().is_some_and(|name| name.trim().is_empty()) {
            bail!("Argument name must not be empty");
        }
        let options = match options {
            Some(value) => {
                let items: Vec<String> = value
                    .split(',')
                    .map(|item| item.trim().to_owned())
                    .collect();
                if items.iter().any(String::is_empty) {
                    bail!("Argument options must not contain empty items");
                }
                items
            }
            None => Vec::new(),
        };
        let argument = Argument {
            name: name
                .clone()
                .unwrap_or_else(|| format!("Argument {}", arguments.len() + 1)),
            placeholder: placeholder.unwrap_or_default(),
            default,
            options,
        };
        let index = if let Some(&index) = name.as_ref().and_then(|name| named.get(name)) {
            if arguments[index] != argument {
                bail!("Conflicting attributes for argument: {}", argument.name);
            }
            index
        } else {
            let index = arguments.len();
            if let Some(name) = name {
                named.insert(name, index);
            }
            arguments.push(argument);
            index
        };
        tokens.push(Token {
            range: start..cursor,
            index,
            modifiers: chain,
        });
    }
    if snippet {
        reject_nested_unsupported_dates(template, &tokens)?;
    }
    Ok((arguments, tokens))
}

// Unsupported date attributes remain literal. Reject nested braces rather than
// allowing their contents to acquire clipboard or clock context as separate tokens.
fn reject_nested_unsupported_dates(template: &str, tokens: &[Token]) -> Result<()> {
    let mut cursor = 0;
    let mut token_index = 0;
    while let Some(relative) = template[cursor..].find('{') {
        cursor += relative;
        while token_index < tokens.len() && tokens[token_index].range.start < cursor {
            token_index += 1;
        }
        if let Some(token) = tokens
            .get(token_index)
            .filter(|token| token.range.start == cursor)
        {
            cursor = token.range.end;
            token_index += 1;
            continue;
        }
        let rest = &template[cursor..];
        if let Some((len, _, _, _)) = context_token(rest)? {
            cursor += len;
            continue;
        }
        let candidate = ["{date", "{time", "{day", "{datetime"]
            .iter()
            .any(|prefix| {
                rest.strip_prefix(prefix)
                    .is_some_and(|tail| tail.starts_with(char::is_whitespace))
            });
        if candidate && context_token(rest)?.is_none()
            && rest[1..]
                .find(['{', '}'])
                .is_some_and(|end| rest.as_bytes()[end + 1] == b'{')
            {
                bail!("Nested placeholders in unsupported date/time attributes are not supported");
            }
        cursor += 1;
    }
    Ok(())
}

/// Distinct arguments in first-occurrence order. Repeated names share one input.
/// Malformed argument tokens are errors; unrelated brace-delimited text is literal.
pub fn parse_arguments(template: &str) -> Result<Vec<Argument>> {
    Ok(parse(template, true)?.0)
}

/// Parse up to three distinct Quicklink arguments in first-occurrence order.
pub fn parse_quicklink_arguments(template: &str) -> Result<Vec<Argument>> {
    let arguments = parse(template, false)?.0;
    if arguments.len() > 3 {
        bail!("Quicklinks support at most three distinct arguments");
    }
    Ok(arguments)
}

/// Build a URL-validation probe without resolving references or reading context.
pub fn quicklink_template_probe(template: &str) -> Result<String> {
    let references = snippet_references(template)?;
    let mut without_references = String::new();
    let mut cursor = 0;
    for (range, _, _) in references {
        without_references.push_str(&template[cursor..range.start]);
        without_references.push_str("probe");
        cursor = range.end;
    }
    without_references.push_str(&template[cursor..]);
    let (arguments, tokens) = parse(&without_references, true)?;
    if arguments.len() > 3 {
        bail!("Quicklinks support at most three distinct arguments");
    }
    let mut probe = String::new();
    let mut cursor = 0;
    for range in tokens
        .iter()
        .map(|t| t.range.clone())
        .chain(std::iter::once(
            without_references.len()..without_references.len(),
        ))
    {
        let gap = &without_references[cursor..range.start];
        let mut at = 0;
        while let Some(offset) = gap[at..].find('{') {
            let start = at + offset;
            probe.push_str(&gap[at..start]);
            if let Some((len, _)) = selection_token(&gap[start..])? {
                probe.push_str("probe");
                at = start + len;
            } else if let Some((len, _, _, _)) = context_token(&gap[start..])? {
                probe.push_str("probe");
                at = start + len;
            } else {
                probe.push('{');
                at = start + 1;
            }
        }
        probe.push_str(&gap[at..]);
        probe.push_str(&without_references[range.clone()]);
        cursor = range.end;
    }
    let values: Vec<String> = arguments
        .iter()
        .map(|a| a.options.first().cloned().unwrap_or_else(|| "probe".into()))
        .collect();
    render_quicklink_arguments(&probe, &values)
}

/// Substitute original argument tokens, percent-encoding each resolved value as UTF-8.
pub fn render_quicklink_arguments(template: &str, values: &[String]) -> Result<String> {
    let (arguments, tokens) = parse(template, false)?;
    if arguments.len() > 3 {
        bail!("Quicklinks support at most three distinct arguments");
    }
    if arguments.len() != values.len() {
        bail!(
            "Expected {} arguments, got {}",
            arguments.len(),
            values.len()
        );
    }
    let mut result = String::new();
    let mut cursor = 0;
    for token in tokens {
        result.push_str(&template[cursor..token.range.start]);
        let value = arguments[token.index].resolved_value(&values[token.index])?;
        result.push_str(&transform(value, &token.modifiers, true)?);
        cursor = token.range.end;
    }
    result.push_str(&template[cursor..]);
    Ok(result)
}

/// Replace original tokens once. Values are never interpreted as new templates;
/// callers must encode values first when substituting into a URL.
pub fn substitute_arguments(template: &str, values: &[String]) -> Result<String> {
    let (arguments, tokens) = parse(template, false)?;
    if arguments.len() != values.len() {
        bail!(
            "Expected {} arguments, got {}",
            arguments.len(),
            values.len()
        );
    }
    let mut result = String::new();
    let mut cursor = 0;
    for token in &tokens {
        result.push_str(&template[cursor..token.range.start]);
        let value = arguments[token.index].resolved_value(&values[token.index])?;
        result.push_str(&transform(value, &token.modifiers, false)?);
        cursor = token.range.end;
    }
    result.push_str(&template[cursor..]);
    Ok(result)
}

/// Whether the template contains a clipboard token outside argument attributes.
pub fn snippet_template_uses_clipboard(template: &str) -> Result<bool> {
    snippet_template_uses_any(template, &["{clipboard}"])
}

/// Whether the template contains a date, time, day, or datetime token outside argument attributes.
pub fn snippet_template_uses_clock(template: &str) -> Result<bool> {
    snippet_template_uses_any(template, &["{date}", "{time}", "{day}", "{datetime}"])
}

fn snippet_template_uses_any(template: &str, needles: &[&str]) -> Result<bool> {
    let (_, tokens) = parse(template, true)?;
    let mut cursor = 0;
    for token in tokens
        .iter()
        .map(|t| t.range.clone())
        .chain(std::iter::once(template.len()..template.len()))
    {
        let gap = &template[cursor..token.start];
        let mut at = 0;
        while let Some(offset) = gap[at..].find('{') {
            at += offset;
            if let Some((len, name, _, _)) = context_token(&gap[at..])? {
                if needles
                    .iter()
                    .any(|needle| *needle == format!("{{{name}}}"))
                {
                    return Ok(true);
                }
                at += len;
            } else {
                at += 1;
            }
        }
        cursor = token.end;
    }
    Ok(false)
}

/// Render only tokens present in the original template; inserted values stay literal.
pub fn render_snippet_template(
    template: &str,
    values: &[String],
    date: &str,
    time: &str,
    clipboard: Option<&str>,
) -> Result<String> {
    render_snippet(
        template,
        values,
        SnippetContext::legacy(date, time),
        clipboard,
        true,
    )
}

/// Render a snippet for copying without the automatic expansion size limit.
pub fn render_snippet_copy(
    template: &str,
    values: &[String],
    date: &str,
    time: &str,
    clipboard: Option<&str>,
) -> Result<String> {
    render_snippet(
        template,
        values,
        SnippetContext::legacy(date, time),
        clipboard,
        false,
    )
}

fn render_snippet(
    template: &str,
    values: &[String],
    context: SnippetContext<'_>,
    clipboard: Option<&str>,
    bounded: bool,
) -> Result<String> {
    PreparedSnippet { text: template.to_owned(), references: Vec::new() }
        .render_positioned(values, context, clipboard, bounded, false)
        .map(|rendered| rendered.text)
}

#[allow(clippy::too_many_arguments)]
fn render_gap(
    result: &mut String,
    mut gap: &str,
    context: SnippetContext<'_>,
    clipboard: Option<&str>,
    bounded: bool,
    intermediate: bool,
    quicklink: bool,
    selection: Option<Option<&str>>,
) -> Result<()> {
    while let Some(start) = gap.find('{') {
        append_snippet(result, &gap[..start], bounded, intermediate)?;
        gap = &gap[start..];
        if let Some((len, chain)) = if selection.is_some() {
            selection_token(gap)?
        } else {
            None
        } {
            let value = selection
                .flatten()
                .context("selected text is unavailable")?;
            append_snippet(
                result,
                &transform(value, &chain, quicklink)?,
                bounded,
                intermediate,
            )?;
            gap = &gap[len..];
        } else if let Some((len, name, chain, spec)) = context_token(gap)? {
            let uuid;
            let formatted;
            let value = match name {
                "date" | "time" | "day" | "datetime" => {
                    use crate::date_formats::DateKind;
                    let kind = match name {
                        "date" => DateKind::Date,
                        "time" => DateKind::Time,
                        "day" => DateKind::Day,
                        _ => DateKind::DateTime,
                    };
                    formatted = context.render_date(&spec, kind)?;
                    &formatted
                }
                "clipboard" => clipboard.context("clipboard text is unavailable")?,
                "uuid" => {
                    uuid = uuid::Uuid::new_v4().to_string().to_uppercase();
                    &uuid
                }
                "calc" | "calculator" => {
                    formatted = eval_calc_placeholder(&spec)?;
                    &formatted
                }
                _ => unreachable!(),
            };
            append_snippet(
                result,
                &transform(value, &chain, quicklink)?,
                bounded,
                intermediate,
            )?;
            gap = &gap[len..];
        } else {
            append_snippet(result, "{", bounded, intermediate)?;
            gap = &gap[1..];
        }
    }
    append_snippet(result, gap, bounded, intermediate)?;
    Ok(())
}

fn append_snippet(
    result: &mut String,
    value: &str,
    bounded: bool,
    intermediate: bool,
) -> Result<()> {
    if intermediate && value.len() > (1024 * 1024usize).saturating_sub(result.len()) {
        bail!("Modified snippet intermediate exceeds 1 MiB");
    }
    if bounded && value.len() > (16_384 * 4usize).saturating_sub(result.len()) {
        bail!("rendered expansion must contain 1–16384 UTF-16 units");
    }
    result.push_str(value);
    Ok(())
}

// Skip argument metadata while masking reference names; its quoted values stay literal.
fn argument_end(template: &str, start: usize) -> Option<usize> {
    let tail = template[start..].strip_prefix("{argument")?;
    if !tail.starts_with('}') && !tail.starts_with('|') && !tail.starts_with(char::is_whitespace) {
        return None;
    }
    let mut quoted = false;
    let mut escaped = false;
    for (at, c) in tail.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '}' if !quoted => return Some(start + "{argument".len() + at + 1),
            _ => {}
        }
    }
    None
}

// Hide braces in quoted reference names from the argument parser while preserving offsets.
fn argument_tokens(template: &str) -> Result<Vec<Token>> {
    let mut masked = template.as_bytes().to_vec();
    let mut cursor = 0;
    while let Some(offset) = template[cursor..].find('{') {
        let start = cursor + offset;
        if let Some(end) = argument_end(template, start) {
            cursor = end;
            continue;
        }
        if let Some((len, _, _, _)) = context_token(&template[start..])? {
            cursor = start + len;
            continue;
        }
        cursor = start + 1;
        if !template[start..].starts_with("{snippet") {
            continue;
        }
        cursor = start + "{snippet".len();
        let rest = template[cursor..].trim_start();
        if rest.len() == template[cursor..].len() {
            continue;
        }
        let Some(rest) = rest.strip_prefix("name") else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('"') else {
            continue;
        };
        let mut at = template.len() - rest.len();
        while at < template.len() {
            match masked[at] {
                b'\\' => {
                    at += 1;
                    if at < template.len() {
                        at += 1;
                    }
                }
                b'"' => break,
                b'{' => {
                    masked[at] = b' ';
                    at += 1;
                }
                _ => at += 1,
            }
        }
        cursor = (at + 1).min(template.len());
    }
    Ok(parse(std::str::from_utf8(&masked)?, true)?.1)
}

type SnippetReference = (Range<usize>, String, Vec<Modifier>);

// Parse references only outside argument attributes, which are literal metadata.
fn snippet_references(template: &str) -> Result<Vec<SnippetReference>> {
    let arguments = argument_tokens(template)?;
    let mut refs = Vec::new();
    let mut cursor = 0;
    while let Some(offset) = template[cursor..].find('{') {
        let start = cursor + offset;
        if let Some(argument) = arguments.iter().find(|a| a.range.contains(&start)) {
            cursor = argument.range.end;
            continue;
        }
        if let Some((len, _, _, _)) = context_token(&template[start..])? {
            cursor = start + len;
            continue;
        }
        cursor = start + 1;
        if !template[start..].starts_with("{snippet") {
            continue;
        }
        cursor = start + "{snippet".len();
        if template[cursor..]
            .chars()
            .next()
            .is_some_and(|c| c != '}' && !c.is_whitespace())
        {
            continue;
        }
        let rest = &template[cursor..];
        let trimmed = rest.trim_start();
        if trimmed.len() == rest.len() {
            bail!("Snippet reference needs a name attribute");
        }
        let rest = trimmed
            .strip_prefix("name")
            .context("Snippet reference needs a name attribute")?
            .trim_start();
        let rest = rest
            .strip_prefix('=')
            .context("Snippet name needs =")?
            .trim_start();
        let rest = rest
            .strip_prefix('"')
            .context("Snippet name must use double quotes")?;
        cursor = template.len() - rest.len();
        let mut name = String::new();
        loop {
            let ch = template[cursor..]
                .chars()
                .next()
                .context("Unclosed snippet name")?;
            cursor += ch.len_utf8();
            match ch {
                '"' => break,
                '\\' => {
                    let escaped = template[cursor..]
                        .chars()
                        .next()
                        .context("Unclosed snippet escape")?;
                    if !matches!(escaped, '"' | '\\') {
                        bail!("Unsupported snippet escape");
                    }
                    cursor += escaped.len_utf8();
                    name.push(escaped);
                }
                c => name.push(c),
            }
        }
        let rest = template[cursor..].trim_start();
        cursor = template.len() - rest.len();
        if !rest.starts_with('}') && !rest.starts_with('|') {
            bail!("Unsupported snippet reference attributes");
        }
        let chain = modifiers(template, &mut cursor)?;
        if name.trim().is_empty() {
            bail!("Snippet name must not be empty");
        }
        refs.push((start..cursor, name, chain));
        if refs.len() > 128 {
            bail!("Too many snippet references");
        }
    }
    Ok(refs)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct PreparedReference {
    range: Range<usize>,
    modifiers: Vec<Modifier>,
}

/// A snippet with reference boundaries retained for one-pass rendering.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PreparedSnippet {
    text: String,
    references: Vec<PreparedReference>,
}

/// Rendered insertion and caret position measured in UTF-16 units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedExpansion {
    pub text: String,
    pub cursor_utf16: Option<usize>,
}

impl PreparedSnippet {
    /// Validate snippet inputs and structural cursor placement before reading context.
    pub fn preflight_snippet(&self, values: &[String]) -> Result<()> {
        let (arguments, tokens) = parse(&self.text, true)?;
        if arguments.len() != values.len() {
            bail!("Expected {} arguments, got {}", arguments.len(), values.len());
        }
        for (argument, value) in arguments.iter().zip(values) {
            argument.resolved_value(value)?;
        }
        self.cursor_range(&tokens)?;
        Ok(())
    }

    fn cursor_range(&self, tokens: &[Token]) -> Result<Option<Range<usize>>> {
        let mut found = None;
        for gap in ai_gaps(&self.text, tokens) {
            let mut at = gap.start;
            while let Some(offset) = self.text[at..gap.end].find('{') {
                at += offset;
                if let Some((len, _, _, _)) = context_token(&self.text[at..gap.end])? {
                    at += len;
                } else if self.text[at..gap.end].starts_with("{cursor}") {
                    let range = at..at + "{cursor}".len();
                    for reference in &self.references {
                        if (range.start < reference.range.start && reference.range.start < range.end)
                            || (range.start < reference.range.end && reference.range.end < range.end) {
                            bail!("Snippet substitution formed a cursor across a boundary");
                        }
                        if reference.range.start <= range.start && range.end <= reference.range.end
                            && !reference.modifiers.is_empty() {
                            bail!("Cursor inside a modified snippet reference is unsupported");
                        }
                    }
                    if found.replace(range.clone()).is_some() {
                        bail!("A snippet can contain only one cursor");
                    }
                    at = range.end;
                } else {
                    at += 1;
                }
            }
        }
        Ok(found)
    }

    pub fn render_expansion_positioned(&self, values: &[String], date: &str, time: &str, clipboard: Option<&str>) -> Result<RenderedExpansion> {
        self.render_positioned(values, SnippetContext::legacy(date, time), clipboard, true, false)
    }

    pub fn render_expansion_positioned_with_clock(&self, values: &[String], clock: &crate::SnippetClock, clipboard: Option<&str>) -> Result<RenderedExpansion> {
        self.render_positioned(values, SnippetContext::captured(clock), clipboard, true, false)
    }
    pub fn revision(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("prepared snippet serialization cannot fail");
        format!("{:x}", Sha256::digest(bytes))
    }
    pub fn requires_render(&self) -> bool {
        self.text.contains('{') || self.references.iter().any(|r| !r.modifiers.is_empty())
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn arguments(&self) -> Result<Vec<Argument>> {
        parse_arguments(&self.text)
    }
    /// Return distinct Quicklink inputs, including referenced snippet inputs.
    pub fn quicklink_arguments(&self) -> Result<Vec<Argument>> {
        self.uses_selection()?;
        let arguments = self.arguments()?;
        if arguments.len() > 3 {
            bail!("Quicklinks support at most three distinct arguments");
        }
        Ok(arguments)
    }
    /// Validate inputs and all context-free output before accessing native context.
    pub fn preflight_quicklink(&self, values: &[String]) -> Result<()> {
        self.uses_selection()?;
        let (arguments, tokens) = parse(&self.text, true)?;
        if arguments.len() > 3 {
            bail!("Quicklinks support at most three distinct arguments");
        }
        if arguments.len() != values.len() {
            bail!(
                "Expected {} arguments, got {}",
                arguments.len(),
                values.len()
            );
        }
        for (argument, value) in arguments.iter().zip(values) {
            argument.resolved_value(value)?;
        }
        let mut output = String::new();
        let mut cursor = 0;
        for reference in &self.references {
            preflight_range(
                &mut output,
                &self.text,
                cursor..reference.range.start,
                &arguments,
                &tokens,
                values,
                true,
            )?;
            let mut child = String::new();
            preflight_range(
                &mut child,
                &self.text,
                reference.range.clone(),
                &arguments,
                &tokens,
                values,
                false,
            )?;
            append_snippet(
                &mut output,
                &transform(&child, &reference.modifiers, true)?,
                false,
                true,
            )?;
            cursor = reference.range.end;
        }
        preflight_range(
            &mut output,
            &self.text,
            cursor..self.text.len(),
            &arguments,
            &tokens,
            values,
            true,
        )
    }
    /// Return distinct AI template inputs in first-occurrence order.
    pub fn ai_arguments(&self) -> Result<Vec<Argument>> {
        let (arguments, _) = parse_ai(&self.text)?;
        if arguments.len() > 3 {
            bail!("AI templates support at most three distinct arguments");
        }
        Ok(arguments)
    }
    pub fn uses_selection(&self) -> Result<bool> {
        let (_, tokens) = parse(&self.text, true)?;
        validate_selection_seams(&self.text, &tokens, &self.references)?;
        let mut used = false;
        for range in ai_gaps(&self.text, &tokens) {
            scan_ai_gap(&self.text[range], |name, _, _| {
                if name == "selection" {
                    used = true;
                }
                Ok(())
            })?;
        }
        Ok(used)
    }
    /// Detect selection tokens in an AI template without inspecting browser metadata.
    pub fn ai_uses_selection(&self) -> Result<bool> {
        let masked = mask_ai_browser(&self.text)?;
        let (_, tokens) = parse(&masked, true)?;
        validate_ai_seams(&self.text, &tokens, &self.references)?;
        let mut used = false;
        for range in ai_gaps(&masked, &tokens) {
            scan_ai_gap(&masked[range], |name, _, _| { if name == "selection" { used = true; } Ok(()) })?;
        }
        Ok(used)
    }
    pub fn ai_uses_clipboard(&self) -> Result<bool> {
        snippet_template_uses_clipboard(&mask_ai_browser(&self.text)?)
    }
    pub fn ai_uses_clock(&self) -> Result<bool> {
        snippet_template_uses_clock(&mask_ai_browser(&self.text)?)
    }
    /// Validate inputs and context-free output without reading context or creating a UUID.
    pub fn preflight_ai(&self, values: &[String]) -> Result<()> {
        self.preflight_ai_len(values).map(|_| ())
    }
    /// Return the context-free preview size in bytes for combined input checks.
    pub fn preflight_ai_len(&self, values: &[String]) -> Result<usize> {
        self.render_ai_inner(values, None, None, None, &[], true)
            .map(|preview| preview.len())
    }
    pub fn render_ai(
        &self,
        values: &[String],
        clock: Option<&crate::SnippetClock>,
        clipboard: Option<&str>,
        selection: Option<&str>,
    ) -> Result<String> {
        self.render_ai_with_browser(values, clock, clipboard, selection, &[])
    }
    /// Return distinct browser requests in first-occurrence order.
    pub fn browser_tabs(&self) -> Result<Vec<BrowserTabSpec>> {
        let (_, tokens) = parse_ai(&self.text)?;
        validate_ai_seams(&self.text, &tokens, &self.references)?;
        let mut specs = Vec::new();
        for range in ai_gaps(&self.text, &tokens) {
            let mut gap = &self.text[range];
            while let Some(start) = gap.find('{') {
                gap = &gap[start..];
                if let Some((len, spec, _)) = browser_token(gap)? {
                    if !specs.contains(&spec) {
                        specs.push(spec);
                        if specs.len() > 128 { bail!("AI templates support at most 128 browser requests"); }
                    }
                    gap = &gap[len..];
                } else if let Some((len, _)) = selection_token(gap)? { gap = &gap[len..]; }
                else if let Some((len, _, _, _)) = context_token(gap)? { gap = &gap[len..]; }
                else { gap = &gap[1..]; }
            }
        }
        Ok(specs)
    }
    pub fn render_ai_with_browser(
        &self, values: &[String], clock: Option<&crate::SnippetClock>, clipboard: Option<&str>,
        selection: Option<&str>, browser: &[(BrowserTabSpec, String)],
    ) -> Result<String> {
        self.render_ai_inner(values, clock, clipboard, selection, browser, false)
    }
    fn render_ai_inner(
        &self,
        values: &[String],
        clock: Option<&crate::SnippetClock>,
        clipboard: Option<&str>,
        selection: Option<&str>,
        browser: &[(BrowserTabSpec, String)],
        preflight: bool,
    ) -> Result<String> {
        let (arguments, tokens) = parse_ai(&self.text)?;
        self.browser_tabs()?;
        if arguments.len() > 3 {
            bail!("AI templates support at most three distinct arguments");
        }
        if arguments.len() != values.len() {
            bail!(
                "Expected {} arguments, got {}",
                arguments.len(),
                values.len()
            );
        }
        for (argument, value) in arguments.iter().zip(values) {
            argument.resolved_value(value)?;
        }
        validate_ai_seams(&self.text, &tokens, &self.references)?;
        let context = AiContext {
            clock,
            clipboard,
            selection,
            browser,
            preflight,
        };
        let mut result = String::new();
        let mut cursor = 0;
        for reference in &self.references {
            ai_range(
                &mut result,
                &self.text,
                cursor..reference.range.start,
                &arguments,
                &tokens,
                values,
                context,
                true,
            )?;
            let mut child = String::new();
            ai_range(
                &mut child,
                &self.text,
                reference.range.clone(),
                &arguments,
                &tokens,
                values,
                context,
                false,
            )?;
            ai_append(
                &mut result,
                &ai_transform(&child, &reference.modifiers, true)?,
            )?;
            cursor = reference.range.end;
        }
        ai_range(
            &mut result,
            &self.text,
            cursor..self.text.len(),
            &arguments,
            &tokens,
            values,
            context,
            true,
        )?;
        if result.len() > AI_LIMIT {
            bail!("AI template exceeds 40000 bytes");
        }
        Ok(result)
    }
    pub fn render_quicklink(
        &self,
        values: &[String],
        date: &str,
        time: &str,
        clipboard: Option<&str>,
    ) -> Result<String> {
        self.render_quicklink_with_selection(values, date, time, clipboard, None)
    }
    pub fn render_quicklink_with_selection(
        &self,
        values: &[String],
        date: &str,
        time: &str,
        clipboard: Option<&str>,
        selection: Option<&str>,
    ) -> Result<String> {
        self.render_quicklink_inner(
            values,
            SnippetContext::legacy(date, time),
            clipboard,
            selection,
        )
    }
    pub fn render_quicklink_with_clock(
        &self,
        values: &[String],
        clock: &crate::SnippetClock,
        clipboard: Option<&str>,
    ) -> Result<String> {
        self.render_quicklink_with_clock_and_selection(values, clock, clipboard, None)
    }
    pub fn render_quicklink_with_clock_and_selection(
        &self,
        values: &[String],
        clock: &crate::SnippetClock,
        clipboard: Option<&str>,
        selection: Option<&str>,
    ) -> Result<String> {
        self.render_quicklink_inner(
            values,
            SnippetContext::captured(clock),
            clipboard,
            selection,
        )
    }
    fn render_quicklink_inner(
        &self,
        values: &[String],
        context: SnippetContext<'_>,
        clipboard: Option<&str>,
        selection: Option<&str>,
    ) -> Result<String> {
        self.preflight_quicklink(values)?;
        if selection.is_some_and(|s| s.len() > 1024 * 1024) {
            bail!("selected text exceeds 1 MiB");
        }
        let (arguments, tokens) = parse(&self.text, true)?;
        let mut result = String::new();
        let mut cursor = 0;
        for reference in &self.references {
            render_prepared_range(
                &mut result,
                &self.text,
                cursor..reference.range.start,
                &arguments,
                &tokens,
                values,
                context,
                clipboard,
                false,
                true,
                true,
                Some(selection),
            )?;
            let mut child = String::new();
            render_prepared_range(
                &mut child,
                &self.text,
                reference.range.clone(),
                &arguments,
                &tokens,
                values,
                context,
                clipboard,
                false,
                true,
                false,
                Some(selection),
            )?;
            append_snippet(
                &mut result,
                &transform(&child, &reference.modifiers, true)?,
                false,
                true,
            )?;
            cursor = reference.range.end;
        }
        render_prepared_range(
            &mut result,
            &self.text,
            cursor..self.text.len(),
            &arguments,
            &tokens,
            values,
            context,
            clipboard,
            false,
            true,
            true,
            Some(selection),
        )?;
        Ok(result)
    }
    pub fn uses_clipboard(&self) -> Result<bool> {
        snippet_template_uses_clipboard(&self.text)
    }
    pub fn uses_clock(&self) -> Result<bool> {
        snippet_template_uses_clock(&self.text)
    }
    pub fn render_copy(
        &self,
        values: &[String],
        date: &str,
        time: &str,
        clipboard: Option<&str>,
    ) -> Result<String> {
        self.render(
            values,
            SnippetContext::legacy(date, time),
            clipboard,
            false,
            false,
        )
    }
    pub fn render_expansion(
        &self,
        values: &[String],
        date: &str,
        time: &str,
        clipboard: Option<&str>,
    ) -> Result<String> {
        self.render(
            values,
            SnippetContext::legacy(date, time),
            clipboard,
            true,
            false,
        )
    }
    /// Render with one captured instant, locale, and time zone.
    pub fn render_copy_with_clock(
        &self,
        values: &[String],
        clock: &crate::SnippetClock,
        clipboard: Option<&str>,
    ) -> Result<String> {
        self.render(
            values,
            SnippetContext::captured(clock),
            clipboard,
            false,
            false,
        )
    }
    /// Render automatic expansion with one captured clock and its normal size limit.
    pub fn render_expansion_with_clock(
        &self,
        values: &[String],
        clock: &crate::SnippetClock,
        clipboard: Option<&str>,
    ) -> Result<String> {
        self.render(
            values,
            SnippetContext::captured(clock),
            clipboard,
            true,
            false,
        )
    }
    fn render(
        &self,
        values: &[String],
        context: SnippetContext<'_>,
        clipboard: Option<&str>,
        bounded: bool,
        quicklink: bool,
    ) -> Result<String> {
        Ok(self.render_positioned(values, context, clipboard, bounded, quicklink)?.text)
    }
    fn render_positioned(
        &self,
        values: &[String],
        context: SnippetContext<'_>,
        clipboard: Option<&str>,
        bounded: bool,
        quicklink: bool,
    ) -> Result<RenderedExpansion> {
        let (arguments, tokens) = parse(&self.text, true)?;
        if quicklink && arguments.len() > 3 {
            bail!("Quicklinks support at most three distinct arguments");
        }
        if arguments.len() != values.len() {
            bail!(
                "Expected {} arguments, got {}",
                arguments.len(),
                values.len()
            );
        }
        let marker = if quicklink { None } else { self.cursor_range(&tokens)? };
        let mut cursor_utf16 = None;
        let mut result = String::new();
        let mut cursor = 0;
        for reference in &self.references {
            render_cursor_range(
                &mut result,
                &self.text,
                cursor..reference.range.start,
                &arguments,
                &tokens,
                values,
                context,
                clipboard,
                bounded,
                quicklink,
                quicklink,
                marker.as_ref(),
                &mut cursor_utf16,
            )?;
            let mut child = String::new();
            let mut child_cursor = None;
            render_cursor_range(
                &mut child,
                &self.text,
                reference.range.clone(),
                &arguments,
                &tokens,
                values,
                context,
                clipboard,
                bounded,
                quicklink || !reference.modifiers.is_empty(),
                false,
                marker.as_ref(),
                &mut child_cursor,
            )?;
            if let Some(offset) = child_cursor {
                cursor_utf16 = Some(result.encode_utf16().count() + offset);
            }
            append_snippet(
                &mut result,
                &transform(&child, &reference.modifiers, quicklink)?,
                bounded,
                quicklink,
            )?;
            cursor = reference.range.end;
        }
        render_cursor_range(
            &mut result,
            &self.text,
            cursor..self.text.len(),
            &arguments,
            &tokens,
            values,
            context,
            clipboard,
            bounded,
            quicklink,
            quicklink,
            marker.as_ref(),
            &mut cursor_utf16,
        )?;
        if bounded && (result.is_empty() || result.encode_utf16().count() > 16_384) {
            bail!("rendered expansion must contain 1–16384 UTF-16 units");
        }
        Ok(RenderedExpansion { text: result, cursor_utf16 })
    }
}

const AI_LIMIT: usize = 40_000;

fn selection_token(gap: &str) -> Result<Option<(usize, Vec<Modifier>)>> {
    let Some(rest) = gap.strip_prefix("{selection") else {
        return Ok(None);
    };
    if !rest.starts_with('}') && !rest.starts_with('|') && !rest.starts_with(char::is_whitespace) {
        return Ok(None);
    }
    let mut cursor = "{selection".len();
    let trimmed = rest.trim_start();
    cursor += rest.len() - trimmed.len();
    if !trimmed.starts_with('}') && !trimmed.starts_with('|') {
        return Ok(None);
    }
    let chain = modifiers(gap, &mut cursor)?;
    Ok(Some((cursor, chain)))
}

fn ai_gaps<'a>(text: &'a str, tokens: &'a [Token]) -> impl Iterator<Item = Range<usize>> + 'a {
    let mut cursor = 0;
    tokens
        .iter()
        .map(|token| token.range.clone())
        .chain(std::iter::once(text.len()..text.len()))
        .map(move |range| {
            let gap = cursor..range.start;
            cursor = range.end;
            gap
        })
}

fn scan_ai_gap(
    mut gap: &str,
    mut visit: impl FnMut(&str, usize, &[Modifier]) -> Result<()>,
) -> Result<()> {
    while let Some(start) = gap.find('{') {
        gap = &gap[start..];
        if let Some((len, chain)) = selection_token(gap)? {
            visit("selection", len, &chain)?;
            gap = &gap[len..];
        } else if let Some((len, name, chain, _)) = context_token(gap)? {
            visit(name, len, &chain)?;
            gap = &gap[len..];
        } else {
            gap = &gap[1..];
        }
    }
    Ok(())
}

fn validate_selection_seams(text: &str, tokens: &[Token], references: &[PreparedReference]) -> Result<()> {
    for gap in ai_gaps(text, tokens) {
        let mut at = gap.start;
        while let Some(offset) = text[at..gap.end].find('{') {
            at += offset;
            if let Some((len, _)) = selection_token(&text[at..gap.end])? {
                let end = at + len;
                if references.iter().any(|r| (at < r.range.start && r.range.start < end) || (at < r.range.end && r.range.end < end)) {
                    bail!("Snippet substitution formed a template token across a boundary");
                }
                at = end;
            } else if let Some((len, _, _, _)) = context_token(&text[at..gap.end])? { at += len; }
            else { at += 1; }
        }
    }
    Ok(())
}

fn validate_ai_seams(text: &str, tokens: &[Token], references: &[PreparedReference]) -> Result<()> {
    for gap in ai_gaps(text, tokens) {
        let mut at = gap.start;
        while let Some(offset) = text[at..gap.end].find('{') {
            at += offset;
            if let Some(len) = browser_token(&text[at..gap.end])?.map(|x| x.0).or(selection_token(&text[at..gap.end])?.map(|x| x.0)) {
                let end = at + len;
                if references.iter().any(|r| {
                    (at < r.range.start && r.range.start < end)
                        || (at < r.range.end && r.range.end < end)
                }) {
                    bail!("Snippet substitution formed a template token across a boundary");
                }
                at = end;
            } else if let Some((len, _, _, _)) = context_token(&text[at..gap.end])? {
                at += len;
            } else {
                at += 1;
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct AiContext<'a> {
    clock: Option<&'a crate::SnippetClock>,
    clipboard: Option<&'a str>,
    selection: Option<&'a str>,
    browser: &'a [(BrowserTabSpec, String)],
    preflight: bool,
}
fn ai_append(output: &mut String, value: &str) -> Result<()> {
    if value.len() > (1024 * 1024usize).saturating_sub(output.len()) {
        bail!("AI template intermediate exceeds 1 MiB");
    }
    output.push_str(value);
    Ok(())
}
fn ai_transform(value: &str, chain: &[Modifier], quoted: bool) -> Result<String> {
    let value = transform(value, chain, false)?;
    if quoted && !chain.contains(&Modifier::Raw) {
        Ok(format!("\"\"\"{value}\"\"\""))
    } else {
        Ok(value)
    }
}
fn ai_gap(output: &mut String, mut gap: &str, context: AiContext<'_>, quoted: bool) -> Result<()> {
    while let Some(start) = gap.find('{') {
        ai_append(output, &gap[..start])?;
        gap = &gap[start..];
        if let Some((len, spec, chain)) = browser_token(gap)? {
            if !context.preflight {
                let value = &context.browser.iter().find(|(key, _)| key == &spec)
                    .context("browser tab content is unavailable")?.1;
                if value.len() > AI_LIMIT { bail!("AI template exceeds 40000 bytes"); }
                ai_append(output, &ai_transform(value, &chain, quoted)?)?;
            }
            gap = &gap[len..];
            continue;
        }
        let selection = selection_token(gap)?;
        let token = if let Some((len, chain)) = selection {
            Some((len, "selection", chain, DateSpec::default()))
        } else {
            context_token(gap)?
        };
        if let Some((len, name, chain, spec)) = token {
            if !context.preflight {
                let value = match name {
                    "selection" => context
                        .selection
                        .context("selected text is unavailable")?
                        .to_owned(),
                    "clipboard" => context
                        .clipboard
                        .context("clipboard text is unavailable")?
                        .to_owned(),
                    "uuid" => uuid::Uuid::new_v4().to_string().to_uppercase(),
                    "calc" | "calculator" => eval_calc_placeholder(&spec)?,
                    _ => {
                        use crate::date_formats::DateKind;
                        let kind = match name {
                            "date" => DateKind::Date,
                            "time" => DateKind::Time,
                            "day" => DateKind::Day,
                            _ => DateKind::DateTime,
                        };
                        SnippetContext::captured(context.clock.context("clock is unavailable")?)
                            .render_date(&spec, kind)?
                    }
                };
                ai_append(output, &ai_transform(&value, &chain, quoted)?)?;
            }
            gap = &gap[len..];
        } else {
            ai_append(output, "{")?;
            gap = &gap[1..];
        }
    }
    ai_append(output, gap)
}
#[allow(clippy::too_many_arguments)]
fn ai_range(
    output: &mut String,
    text: &str,
    range: Range<usize>,
    arguments: &[Argument],
    tokens: &[Token],
    values: &[String],
    context: AiContext<'_>,
    quoted: bool,
) -> Result<()> {
    let mut cursor = range.start;
    for token in tokens
        .iter()
        .filter(|token| token.range.start >= range.start && token.range.end <= range.end)
    {
        ai_gap(output, &text[cursor..token.range.start], context, quoted)?;
        ai_append(
            output,
            &ai_transform(
                arguments[token.index].resolved_value(&values[token.index])?,
                &token.modifiers,
                quoted,
            )?,
        )?;
        cursor = token.range.end;
    }
    ai_gap(output, &text[cursor..range.end], context, quoted)
}

// Context placeholders are omitted here; they are validated and rendered after native reads.
fn preflight_gap(output: &mut String, mut gap: &str) -> Result<()> {
    while let Some(start) = gap.find('{') {
        append_snippet(output, &gap[..start], false, true)?;
        gap = &gap[start..];
        if let Some((len, _)) = selection_token(gap)? {
            gap = &gap[len..];
        } else if let Some((len, _, _, _)) = context_token(gap)? {
            gap = &gap[len..];
        } else {
            append_snippet(output, "{", false, true)?;
            gap = &gap[1..];
        }
    }
    append_snippet(output, gap, false, true)
}

fn preflight_range(
    output: &mut String,
    text: &str,
    range: Range<usize>,
    arguments: &[Argument],
    tokens: &[Token],
    values: &[String],
    quicklink: bool,
) -> Result<()> {
    let mut cursor = range.start;
    for token in tokens
        .iter()
        .filter(|token| token.range.start >= range.start && token.range.end <= range.end)
    {
        preflight_gap(output, &text[cursor..token.range.start])?;
        let value = arguments[token.index].resolved_value(&values[token.index])?;
        append_snippet(
            output,
            &transform(value, &token.modifiers, quicklink)?,
            false,
            true,
        )?;
        cursor = token.range.end;
    }
    preflight_gap(output, &text[cursor..range.end])
}

#[allow(clippy::too_many_arguments)]
fn render_cursor_range(
    result: &mut String, text: &str, range: Range<usize>, arguments: &[Argument],
    tokens: &[Token], values: &[String], context: SnippetContext<'_>, clipboard: Option<&str>,
    bounded: bool, intermediate: bool, quicklink: bool, marker: Option<&Range<usize>>,
    cursor_utf16: &mut Option<usize>,
) -> Result<()> {
    if let Some(marker) = marker.filter(|m| range.start <= m.start && m.end <= range.end) {
        render_prepared_range(result, text, range.start..marker.start, arguments, tokens, values, context, clipboard, bounded, intermediate, quicklink, None)?;
        *cursor_utf16 = Some(result.encode_utf16().count());
        render_prepared_range(result, text, marker.end..range.end, arguments, tokens, values, context, clipboard, bounded, intermediate, quicklink, None)
    } else {
        render_prepared_range(result, text, range, arguments, tokens, values, context, clipboard, bounded, intermediate, quicklink, None)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_prepared_range(
    result: &mut String,
    text: &str,
    range: Range<usize>,
    arguments: &[Argument],
    tokens: &[Token],
    values: &[String],
    context: SnippetContext<'_>,
    clipboard: Option<&str>,
    bounded: bool,
    intermediate: bool,
    quicklink: bool,
    selection: Option<Option<&str>>,
) -> Result<()> {
    let mut cursor = range.start;
    for token in tokens
        .iter()
        .filter(|token| token.range.start >= range.start && token.range.end <= range.end)
    {
        render_gap(
            result,
            &text[cursor..token.range.start],
            context,
            clipboard,
            bounded,
            intermediate,
            quicklink,
            selection,
        )?;
        let value = arguments[token.index].resolved_value(&values[token.index])?;
        append_snippet(
            result,
            &transform(value, &token.modifiers, quicklink)?,
            bounded,
            intermediate,
        )?;
        cursor = token.range.end;
    }
    render_gap(
        result,
        &text[cursor..range.end],
        context,
        clipboard,
        bounded,
        intermediate,
        quicklink,
        selection,
    )
}

impl crate::Store {
    /// Resolve uniquely named leaf snippets before parsing template arguments.
    pub fn resolve_snippet_references(&self, template: &str) -> Result<String> {
        if !template.contains("{snippet") {
            return Ok(template.to_owned());
        }
        let catalog = self
            .list()?
            .into_iter()
            .filter(|entry| entry.kind == crate::EntryKind::Snippet)
            .collect::<Vec<_>>();
        Self::resolve_snippet_references_in(template, &catalog)
    }

    pub fn prepare_snippet(&self, template: &str) -> Result<PreparedSnippet> {
        let catalog = if template.contains("{snippet") {
            self.list()?
                .into_iter()
                .filter(|entry| entry.kind == crate::EntryKind::Snippet)
                .collect()
        } else {
            Vec::new()
        };
        Self::prepare_snippet_in(template, &catalog)
    }

    /// Prepare an AI prompt, treating browser placeholder attributes as literal metadata.
    pub fn prepare_ai_template(&self, template: &str) -> Result<PreparedSnippet> {
        let catalog = if template.contains("{snippet") {
            self.list()?.into_iter().filter(|entry| entry.kind == crate::EntryKind::Snippet).collect()
        } else { Vec::new() };
        Self::prepare_template_in(template, &catalog, true)
    }

    pub(crate) fn resolve_snippet_references_in(
        template: &str,
        catalog: &[crate::Entry],
    ) -> Result<String> {
        let prepared = Self::prepare_snippet_in(template, catalog)?;
        if prepared
            .references
            .iter()
            .any(|reference| !reference.modifiers.is_empty())
        {
            bail!("Snippet reference modifiers require prepared rendering");
        }
        Ok(prepared.text)
    }

    pub(crate) fn prepare_snippet_in(
        template: &str,
        catalog: &[crate::Entry],
    ) -> Result<PreparedSnippet> {
        Self::prepare_template_in(template, catalog, false)
    }

    fn prepare_template_in(template: &str, catalog: &[crate::Entry], ai: bool) -> Result<PreparedSnippet> {
        if !template.contains("{snippet") {
            return Ok(PreparedSnippet {
                text: template.to_owned(),
                references: Vec::new(),
            });
        }
        let masked = if ai { mask_ai_browser(template)? } else { template.to_owned() };
        let refs = snippet_references(&masked)?;
        if refs.is_empty() {
            return Ok(PreparedSnippet {
                text: template.to_owned(),
                references: Vec::new(),
            });
        }
        let mut references = Vec::new();
        let mut result = String::new();
        let mut seams = Vec::new();
        let mut cursor = 0;
        for (range, name, chain) in refs {
            let mut matching = catalog.iter().filter(|entry| entry.title == name);
            let child = matching
                .next()
                .with_context(|| format!("Snippet not found: {name}"))?;
            if matching.next().is_some() {
                bail!("Ambiguous snippet name: {name}");
            }
            let child_masked = if ai { mask_ai_browser(&child.target)? } else { child.target.clone() };
            if !snippet_references(&child_masked)?.is_empty() {
                bail!("Nested snippet references are not supported");
            }
            for (index, part) in [&template[cursor..range.start], child.target.as_str()]
                .into_iter()
                .enumerate()
            {
                let start = result.len();
                if part.len() > (1024 * 1024usize).saturating_sub(result.len()) {
                    bail!("Resolved snippet exceeds 1 MiB");
                }
                result.push_str(part);
                if index == 1 {
                    references.push(PreparedReference {
                        range: start..result.len(),
                        modifiers: chain.clone(),
                    });
                }
                seams.push(result.len());
            }
            cursor = range.end;
        }
        let tail = &template[cursor..];
        if tail.len() > (1024 * 1024usize).saturating_sub(result.len()) {
            bail!("Resolved snippet exceeds 1 MiB");
        }
        result.push_str(tail);
        let crosses = |r: &Range<usize>| seams.iter().any(|&s| r.start < s && s < r.end);
        let masked_result = if ai { mask_ai_browser(&result)? } else { result.clone() };
        let arguments = argument_tokens(&masked_result)?;
        if arguments.iter().any(|token| crosses(&token.range))
            || snippet_references(&masked_result)?
                .iter()
                .any(|(range, _, _)| crosses(range))
        {
            bail!("Snippet substitution formed a template token across a boundary");
        }
        let mut at = 0;
        while let Some(offset) = masked_result[at..].find('{') {
            at += offset;
            if let Some(argument) = arguments.iter().find(|token| token.range.contains(&at)) {
                at = argument.range.end;
                continue;
            }
            if let Some((len, _, _, _)) = context_token(&masked_result[at..])? {
                if crosses(&(at..at + len)) {
                    bail!("Snippet substitution formed a template token across a boundary");
                }
                at += len;
            } else {
                at += 1;
            }
        }
        Ok(PreparedSnippet {
            text: result,
            references,
        })
    }
}

/// Expand `{snippet name="..."}` references recursively with explicit depth/size caps and cycle rejection.
pub fn expand_nested_snippets_bounded<F>(
    body: &str,
    max_depth: usize,
    mut lookup: F,
) -> Result<String>
where
    F: FnMut(&str) -> Result<Option<String>>,
{
    const MAX_EXPANDED_BYTES: usize = 128 * 1024;
    let max_depth = max_depth.min(8);

    fn expand_inner<F>(
        input: &str,
        depth: usize,
        max_depth: usize,
        stack: &mut Vec<String>,
        lookup: &mut F,
    ) -> Result<String>
    where
        F: FnMut(&str) -> Result<Option<String>>,
    {
        if !input.contains("{snippet") {
            anyhow::ensure!(
                input.len() <= MAX_EXPANDED_BYTES,
                "Expanded snippet exceeds 128 KiB limit"
            );
            return Ok(input.to_owned());
        }
        let refs = snippet_references(input)?;
        if refs.is_empty() {
            return Ok(input.to_owned());
        }
        if depth >= max_depth {
            bail!("Nested snippet depth exceeds maximum of {max_depth}");
        }
        let mut out = String::new();
        let mut cursor = 0usize;
        for (range, name, modifiers) in refs {
            anyhow::ensure!(
                modifiers.is_empty(),
                "Modifiers are not supported in bounded nested snippet expansion"
            );
            if stack.iter().any(|existing| existing == &name) {
                bail!("Cycle detected in nested snippet reference: {name}");
            }
            let tail = &input[cursor..range.start];
            anyhow::ensure!(
                out.len() + tail.len() <= MAX_EXPANDED_BYTES,
                "Expanded snippet exceeds 128 KiB limit"
            );
            out.push_str(tail);

            let child = lookup(&name)?.with_context(|| format!("Snippet not found: {name}"))?;
            stack.push(name);
            let expanded_child = expand_inner(&child, depth + 1, max_depth, stack, lookup)?;
            stack.pop();

            anyhow::ensure!(
                out.len() + expanded_child.len() <= MAX_EXPANDED_BYTES,
                "Expanded snippet exceeds 128 KiB limit"
            );
            out.push_str(&expanded_child);
            cursor = range.end;
        }
        let tail = &input[cursor..];
        anyhow::ensure!(
            out.len() + tail.len() <= MAX_EXPANDED_BYTES,
            "Expanded snippet exceeds 128 KiB limit"
        );
        out.push_str(tail);
        Ok(out)
    }

    let mut stack = Vec::new();
    expand_inner(body, 0, max_depth, &mut stack, &mut lookup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_cursor_is_structural_and_counts_utf16() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "child", "child", "🍵{cursor}終");
        let prepared = store.prepare_snippet(r#"A{argument default="{cursor}"}{snippet name="child"}Z"#).unwrap();
        let rendered = prepared.render_expansion_positioned(&["".into()], "", "", None).unwrap();
        assert_eq!(rendered.text, "A{cursor}🍵終Z");
        assert_eq!(rendered.cursor_utf16, Some(11));
        assert_eq!(prepared.render_copy(&["".into()], "", "", None).unwrap(), rendered.text);
        assert_eq!(render_snippet_copy("a{cursor}b", &[], "", "", None).unwrap(), "ab");
        let literal = store.prepare_snippet("{argument}").unwrap();
        assert_eq!(literal.render_expansion_positioned(&["{cursor}".into()], "", "", None).unwrap().cursor_utf16, None);
    }

    #[test]
    fn snippet_cursor_rejects_duplicates_and_reference_transforms_before_context() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "child", "child", "{clipboard}{cursor}");
        let duplicate = store.prepare_snippet(r#"{cursor}{snippet name="child"}"#).unwrap();
        assert!(duplicate.preflight_snippet(&[]).is_err());
        let modified = store.prepare_snippet(r#"{snippet name="child" | uppercase}"#).unwrap();
        assert!(modified.preflight_snippet(&[]).is_err());
        let plain = store.prepare_snippet("{cursor}{argument}").unwrap();
        assert!(plain.preflight_snippet(&[String::new()]).is_err());
        assert_eq!(plain.render_quicklink(&["x".into()], "", "", None).unwrap(), "{cursor}x");
        assert_eq!(plain.render_ai(&["x".into()], None, None, None).unwrap(), "{cursor}\"\"\"x\"\"\"");
    }

    #[test]
    fn snippet_cursor_boundaries_and_opaque_clipboard() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        for (template, text, offset) in [
            ("{cursor}end", "end", Some(0)),
            ("e\u{301}{cursor}", "e\u{301}", Some(2)),
            ("plain", "plain", None),
            ("{cursor | uppercase}", "{cursor | uppercase}", None),
        ] {
            let value = store.prepare_snippet(template).unwrap().render_expansion_positioned(&[], "", "", None).unwrap();
            assert_eq!((value.text.as_str(), value.cursor_utf16), (text, offset));
        }
        let value = store.prepare_snippet("{clipboard}{cursor}x").unwrap()
            .render_expansion_positioned(&[], "", "", Some("{cursor}🍵")).unwrap();
        assert_eq!((value.text.as_str(), value.cursor_utf16), ("{cursor}🍵x", Some(10)));
        let full = format!("{}{cursor}", "x".repeat(16_384), cursor="{cursor}");
        assert_eq!(store.prepare_snippet(&full).unwrap().render_expansion_positioned(&[], "", "", None).unwrap().cursor_utf16, Some(16_384));
        assert!(store.prepare_snippet(&format!("x{full}")).unwrap().render_expansion_positioned(&[], "", "", None).is_err());
        add_snippet(&store, "cursor", "cursor", "{cursor}");
        assert!(store.prepare_snippet(r#"{snippet name="cursor"}{snippet name="cursor"}"#).unwrap().preflight_snippet(&[]).is_err());
        add_snippet(&store, "part", "part", "cursor}");
        assert!(store.prepare_snippet(r#"{{snippet name="part"}"#).unwrap().preflight_snippet(&[]).is_err());
    }

    fn add_snippet(store: &crate::Store, id: &str, name: &str, body: &str) {
        store
            .upsert(&crate::Entry {
                id: id.into(),
                kind: crate::EntryKind::Snippet,
                title: name.into(),
                subtitle: String::new(),
                target: body.into(),
            })
            .unwrap();
    }

    #[test]
    fn quicklinks_do_not_interpret_snippet_format_syntax() {
        let template =
            r#"https://example.com/{date format="QQQ"}/{clipboard | unknown}/{argument}"#;
        assert_eq!(parse_quicklink_arguments(template).unwrap().len(), 1);
        assert_eq!(
            render_quicklink_arguments(template, &["a b".into()]).unwrap(),
            r#"https://example.com/{date format="QQQ"}/{clipboard | unknown}/a%20b"#
        );
        assert_eq!(
            substitute_arguments(template, &["a b".into()]).unwrap(),
            r#"https://example.com/{date format="QQQ"}/{clipboard | unknown}/a b"#
        );
        let literal = r#"https://example.com/{date format="'{argument}'"}"#;
        assert_eq!(parse_quicklink_arguments(literal).unwrap().len(), 1);
        assert_eq!(
            render_quicklink_arguments(literal, &["x".into()]).unwrap(),
            r#"https://example.com/{date format="'x'"}"#
        );
    }

    #[test]
    fn reference_names_keep_date_format_syntax_literal() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "1", r#"{date format="QQQQQ"}"#, "plain");
        let prepared = store
            .prepare_snippet(r#"{snippet name="{date format=\"QQQQQ\"}"}"#)
            .unwrap();
        assert_eq!(prepared.render_copy(&[], "D", "T", None).unwrap(), "plain");
    }

    #[test]
    fn locale_attributes_validate_before_context_and_preserve_other_syntax() {
        for name in ["date", "time", "day", "datetime"] {
            for attributes in [
                r#"locale="en_US""#,
                r#"locale="zz-ZZ""#,
                r#"locale="""#,
                r#"locale=en-US"#,
                r#"locale="fr-FR" locale="en-US""#,
                r#"locale="en-US" format="yyyy""#,
                r#"format="yyyy" locale="en-US""#,
                r#"locale="en-US"offset=+1d"#,
                r#"locale="{clipboard}""#,
                r#"locale="en-US} {clipboard}"#,
            ] {
                let template = format!("{{{name} {attributes}}}");
                assert!(
                    snippet_template_uses_clock(&template).is_err(),
                    "{template}"
                );
                assert!(
                    snippet_template_uses_clipboard(&template).is_err(),
                    "{template}"
                );
            }
            for attributes in [
                "",
                r#" locale="fr-FR""#,
                r#" offset=-3d"#,
                r#" locale="en-US-u-hc-h23" offset="+1h""#,
                r#" offset="+1h" locale="fr-FR""#,
                r#" format="yyyy-MM-dd""#,
            ] {
                let template = format!("{{{name}{attributes}}}");
                assert!(
                    snippet_template_uses_clock(&template).unwrap(),
                    "{template}"
                );
                assert!(
                    !snippet_template_uses_clipboard(&template).unwrap(),
                    "{template}"
                );
            }
            let unknown = format!(r#"{{{name} locale="fr-FR" other="x"}}"#);
            assert!(!snippet_template_uses_clock(&unknown).unwrap());
            assert_eq!(
                render_snippet_copy(&unknown, &[], "D", "T", None).unwrap(),
                unknown
            );
            let nested = format!(r#"{{{name} other="{{clipboard}}"}}"#);
            assert!(snippet_template_uses_clock(&nested).is_err());
        }
    }

    #[test]
    fn locale_day_and_datetime_render_references_without_reinterpreting_values() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "locale-child",
            "Locale child",
            r#"{day locale="fr-FR" offset=+1d} {date locale="fr-FR"}"#,
        );
        let template = r#"{snippet name="Locale child" | uppercase}; {datetime format="yyyy-MM-dd HH:mm" offset="+1d +1h"}; {argument default="{day locale=invalid}"}"#;
        let prepared = store.prepare_snippet(template).unwrap();
        add_snippet(&store, "locale-child", "Locale child", "changed");
        let clock =
            crate::SnippetClock::from_rfc3339("2024-01-31T23:45:00Z", "UTC", "en-US").unwrap();
        let expected = "JEUDI 31 JANV. 2024; 2024-02-02 00:45; {day locale=invalid}";
        assert_eq!(
            prepared
                .render_copy_with_clock(&[String::new()], &clock, None)
                .unwrap(),
            expected
        );
        assert_eq!(
            prepared
                .render_expansion_with_clock(&[String::new()], &clock, None)
                .unwrap(),
            expected
        );
        let inert = store
            .prepare_snippet(r#"{argument name="{day}" default="{datetime locale=bad}"}"#)
            .unwrap();
        assert!(!inert.uses_clock().unwrap());
        assert_eq!(
            inert.render_copy(&[String::new()], "", "", None).unwrap(),
            "{datetime locale=bad}"
        );
        assert_eq!(
            inert
                .render_copy(&["{day locale=bad}".into()], "", "", None)
                .unwrap(),
            "{day locale=bad}"
        );
    }

    #[test]
    fn custom_formats_use_one_context_and_literal_values() {
        let clock = crate::SnippetClock::from_rfc3339(
            "2024-01-31T23:45:06.123-08:00",
            "America/Los_Angeles",
            "en-US",
        )
        .unwrap();
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        let template = r#"{date format="yyyy-MM-dd'T'HH:mm:ss.SSS Z" offset="+1M +2h"} {time offset="+1M +2h" format="MMMM d h:mm a" | uppercase} {date format="QQQQ" offset="+3M" | uppercase} {argument default="{date format=bad}"}"#;
        let prepared = store.prepare_snippet(template).unwrap();
        let expected =
            "2024-03-01T01:45:06.123 -0800 MARCH 1 1:45 AM 2ND QUARTER {date format=bad}";
        assert!(prepared.uses_clock().unwrap());
        assert!(!prepared.uses_clipboard().unwrap());
        assert_eq!(
            prepared
                .render_copy_with_clock(&[String::new()], &clock, None)
                .unwrap(),
            expected
        );
        assert_eq!(
            prepared
                .render_expansion_with_clock(&[String::new()], &clock, None)
                .unwrap(),
            expected
        );
        assert_eq!(
            render_snippet_copy(
                r#"{date format="yyyy-MM-dd" offset="+1d"}"#,
                &[],
                "2024-02-28",
                "23:00:00",
                None
            )
            .unwrap(),
            "2024-02-29"
        );
    }

    #[test]
    fn format_literals_are_opaque_to_all_template_scanners() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        let clock = crate::SnippetClock::from_local_strings("2024-01-02", "03:04:05").unwrap();
        let template =
            r#"{date format="'{clipboard} {argument} {snippet name=\"Missing\"}' yyyy ''"}"#;
        let prepared = store.prepare_snippet(template).unwrap();
        assert!(prepared.arguments().unwrap().is_empty());
        assert!(!prepared.uses_clipboard().unwrap());
        assert_eq!(
            prepared.render_copy_with_clock(&[], &clock, None).unwrap(),
            "{clipboard} {argument} {snippet name=\"Missing\"} 2024 '"
        );
        let template = r#"{argument default="{date format=bad} {snippet name=\"Missing\"}"}"#;
        let prepared = store.prepare_snippet(template).unwrap();
        assert!(!prepared.uses_clock().unwrap());
        assert_eq!(
            prepared
                .render_copy(&[String::new()], "D", "T", None)
                .unwrap(),
            r#"{date format=bad} {snippet name="Missing"}"#
        );
    }

    #[test]
    fn formats_validate_before_context_and_never_partly_apply_unknown_attributes() {
        for template in [
            r#"{date format=yyyy}"#,
            r#"{date format="QQQQQ"}"#,
            r#"{date format="yyyy" format="MM"}"#,
            r#"{date format="yyyy"offset="+1d"}"#,
            r#"{date format="yyyy} {date format="MM"}"#,
            r#"{date format="'unclosed"}"#,
            r#"{date format="{clipboard}"}"#,
        ] {
            assert!(snippet_template_uses_clock(template).is_err(), "{template}");
            assert!(
                snippet_template_uses_clipboard(template).is_err(),
                "{template}"
            );
        }
        let unsupported = r#"{date format="yyyy" other="en-US"} {time other="x" format="HH"}"#;
        assert!(!snippet_template_uses_clock(unsupported).unwrap());
        assert_eq!(
            render_snippet_copy(unsupported, &[], "D", "T", None).unwrap(),
            unsupported
        );
        let escaped = r#"{date format="'say \"hi\"' yyyy"}"#;
        assert_eq!(
            render_snippet_copy(escaped, &[], "2024-01-01", "00:00:00", None).unwrap(),
            "say \"hi\" 2024"
        );
    }

    #[test]
    fn formatted_references_keep_snapshot_modifiers_and_token_boundaries() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "1",
            "child",
            r#"{date format="MMMM d" offset="+1M"} {argument}"#,
        );
        let prepared = store
            .prepare_snippet(r#"{snippet name="child" | uppercase}"#)
            .unwrap();
        let revision = prepared.revision();
        add_snippet(&store, "1", "child", "changed");
        let clock = crate::SnippetClock::from_local_strings("2024-01-31", "23:00:00").unwrap();
        assert_eq!(
            prepared
                .render_copy_with_clock(&["{clipboard}".into()], &clock, None)
                .unwrap(),
            "FEBRUARY 29 {CLIPBOARD}"
        );
        assert_ne!(
            revision,
            store
                .prepare_snippet(r#"{snippet name="child" | uppercase}"#)
                .unwrap()
                .revision()
        );
        add_snippet(&store, "2", "prefix", "{date");
        assert!(store
            .prepare_snippet(r#"{snippet name="prefix"} format="yyyy"}"#)
            .is_err());
    }

    #[test]
    fn date_time_offsets_apply_sequentially_and_preserve_literal_values() {
        let template = r#"{date offset="+1M +1y -2d"} {time offset="+3h +30m"} {date offset=-3d} {argument name="x"}"#;
        let value = r#"{date offset="+1d"}"#.to_string();
        assert_eq!(
            render_snippet_copy(template, std::slice::from_ref(&value), "2024-01-31", "22:45:00", None)
                .unwrap(),
            format!("2025-02-26 02:15:00 2024-01-28 {value}")
        );
        assert_eq!(
            render_snippet_copy(
                r#"{date offset="+1y"}"#,
                &[],
                "2024-02-29",
                "00:00:00",
                None
            )
            .unwrap(),
            "2025-02-28"
        );
        assert_eq!(
            render_snippet_copy(
                r#"{date offset="-1m"} {time offset="-1m"}"#,
                &[],
                "2024-01-01",
                "00:00:00",
                None
            )
            .unwrap(),
            "2023-12-31 23:59:00"
        );
        assert_eq!(
            render_snippet_copy("{date} {time}", &[], "fake date", "fake time", None).unwrap(),
            "fake date fake time"
        );
    }

    #[test]
    fn date_time_offset_validation_and_unknown_attributes() {
        for bad in [
            r#"{date offset=""}"#,
            r#"{date offset="1d"}"#,
            r#"{date offset="+1D"}"#,
            r#"{date offset="+1s"}"#,
            r#"{date offset="+1d" offset="+2d"}"#,
            r#"{date offset="+1d}"#,
            "{date offset=+1d",
            r#"{time offset="+999999999999999999999999999999h"}"#,
            r#"{date offset="+1000001d"}"#,
        ] {
            assert!(
                render_snippet_copy(bad, &[], "2024-01-01", "00:00:00", None).is_err(),
                "{bad}"
            );
        }
        let too_many = format!("{{date offset=\"{}\"}}", vec!["+1d"; 33].join(" "));
        assert!(render_snippet_copy(&too_many, &[], "2024-01-01", "00:00:00", None).is_err());
        assert!(render_snippet_copy(
            r#"{date offset="+1000000y"}"#,
            &[],
            "2024-01-01",
            "00:00:00",
            None
        )
        .is_err());
        let unsupported = r#"{date offset="+1d" other="en"} {time other="en"}"#;
        assert_eq!(
            render_snippet_copy(unsupported, &[], "bad", "bad", None).unwrap(),
            unsupported
        );
        assert!(!snippet_template_uses_clock(unsupported).unwrap());
        assert!(snippet_template_uses_clock(r#"{date offset="+1d"}"#).unwrap());
        assert!(
            !snippet_template_uses_clock(r#"{argument default="{date offset=\"+1d\"}"}"#).unwrap()
        );
    }

    #[test]
    fn unsupported_date_attributes_cannot_expose_nested_context() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        for template in [
            r#"{date format="{clipboard}"}"#,
            r#"{date offset="+1d" format="{clipboard}"}"#,
            r#"{time format="{argument name=\"x\"}"}"#,
        ] {
            assert!(
                snippet_template_uses_clipboard(template).is_err(),
                "{template}"
            );
            assert!(snippet_template_uses_clock(template).is_err(), "{template}");
            assert!(
                render_snippet_copy(template, &[], "2024-01-01", "00:00:00", None).is_err(),
                "{template}"
            );
            let prepared = store.prepare_snippet(template).unwrap();
            assert!(prepared.uses_clipboard().is_err(), "{template}");
            assert!(
                prepared
                    .render_copy(&[], "2024-01-01", "00:00:00", None)
                    .is_err(),
                "{template}"
            );
        }
        let malformed = r#"{date offset="+1d} {date offset="+2d"}"#;
        assert!(snippet_template_uses_clock(malformed).is_err());
        assert!(render_snippet_copy(malformed, &[], "2024-01-01", "00:00:00", None).is_err());
        let spaced = "{date offset =+1d}";
        assert_eq!(
            render_snippet_copy(spaced, &[], "bad", "bad", None).unwrap(),
            spaced
        );
        add_snippet(&store, "1", "child", r#"{date format="{clipboard}"}"#);
        assert!(store.prepare_snippet(r#"{snippet name="child"}"#).is_err());
    }

    #[test]
    fn date_offset_reference_modifiers_and_seams() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "1",
            "child",
            r#"{date offset="+1M" | json-stringify}"#,
        );
        let p = store
            .prepare_snippet(r#"{snippet name="child" | uppercase}"#)
            .unwrap();
        assert!(p.uses_clock().unwrap());
        assert_eq!(
            p.render_expansion(&[], "2024-01-31", "00:00:00", None)
                .unwrap(),
            "\"2024-02-29\""
        );
        add_snippet(&store, "2", "part", "te offset=+1d}");
        assert!(store
            .prepare_snippet(r#"{da{snippet name="part"}"#)
            .is_err());
    }

    #[test]
    fn prepared_references_render_children_before_per_occurrence_modifiers() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "1",
            "child",
            r#"{argument name="who"} {clipboard} {date}"#,
        );
        let template = r#"{argument name="who"}: {snippet name="child" | uppercase} / {snippet name="child" | lowercase}"#;
        let prepared = store.prepare_snippet(template).unwrap();
        assert_eq!(prepared.arguments().unwrap().len(), 1);
        assert!(prepared.uses_clipboard().unwrap());
        assert!(prepared.uses_clock().unwrap());
        assert_eq!(
            prepared
                .render_copy(&["{date}".into()], "Today", "", Some("Clip"))
                .unwrap(),
            "{date}: {DATE} CLIP TODAY / {date} clip today"
        );
        assert!(prepared.render_copy(&["a".into()], "", "", None).is_err());
        assert!(store.resolve_snippet_references(template).is_err());
        assert!(store
            .prepare_snippet(r#"{snippet name="child" | bogus}"#)
            .is_err());
    }

    #[test]
    fn ai_browser_context_is_validated_and_rendered_once() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "1", "page", r#"{browser-tab format="text" selector="a.title" | trim}"#);
        let p = store.prepare_snippet(r#"{argument name="x"} {browser-tab} {snippet name="page" | uppercase} {browser-tab format="markdown" | raw}"#).unwrap();
        let specs = p.browser_tabs().unwrap();
        assert_eq!(specs, vec![BrowserTabSpec { format: "markdown".into(), selector: None }, BrowserTabSpec { format: "text".into(), selector: Some("a.title".into()) }]);
        assert!(p.preflight_ai(&["{browser-tab}".into()]).is_ok());
        assert!(p.render_ai(&["x".into()], None, None, None).is_err());
        let values = vec![(specs[0].clone(), "{selection}".into()), (specs[1].clone(), " page ".into())];
        assert_eq!(p.render_ai_with_browser(&["{browser-tab}".into()], None, None, None, &values).unwrap(), r#""""{browser-tab}""" """{selection}""" """PAGE""" {selection}"#);
        let oversized = vec![(specs[0].clone(), " ".repeat(40_001)), values[1].clone()];
        assert!(p.render_ai_with_browser(&["x".into()], None, None, None, &oversized).is_err());
        assert!(p.render_copy(&["x".into()], "", "", None).unwrap().contains("{browser-tab}"));
        assert!(p.render_quicklink(&["x".into()], "", "", None).unwrap().contains("{browser-tab}"));
        for bad in [r#"{browser-tab format="xml"}"#, r#"{browser-tab format="text" format="html"}"#, r#"{browser-tab selector=""}"#, "{browser-tab foo=bar}", "{browser-tab | bogus}", "{browser-tab"] {
            let bad = store.prepare_snippet(bad).unwrap();
            assert!(bad.browser_tabs().is_err(), "{bad:?}");
            assert!(bad.preflight_ai(&[]).is_err());
        }
        add_snippet(&store, "2", "seam", "tab}");
        let seam = store.prepare_snippet(r#"{browser-{snippet name="seam"}"#).unwrap();
        assert!(seam.browser_tabs().is_err());
        assert!(seam.preflight_ai(&[]).is_err());
    }

    #[test]
    fn ai_browser_metadata_is_opaque_and_bounded() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        let source = r#"{browser-tab format="text" selector="[data-x=\"{argument} {snippet name=\"missing\"} {selection} {clipboard} {date}\"]"}"#;
        let p = store.prepare_ai_template(source).unwrap();
        assert!(p.ai_arguments().unwrap().is_empty());
        assert!(!p.ai_uses_selection().unwrap());
        assert!(!p.ai_uses_clipboard().unwrap());
        assert!(!p.ai_uses_clock().unwrap());
        let specs = p.browser_tabs().unwrap();
        assert_eq!(specs.len(), 1);
        assert!(specs[0].selector.as_ref().unwrap().contains("{argument}"));
        assert!(p.preflight_ai(&[]).is_ok());
        assert_eq!(p.render_ai_with_browser(&[], None, None, None, &[(specs[0].clone(), "ok".into())]).unwrap(), "\"\"\"ok\"\"\"");
        for source in ["https://x/{browser-tab | bogus}", r#"https://x/{browser-tab format="xml"}"#] {
            let q = store.prepare_snippet(source).unwrap();
            assert!(q.quicklink_arguments().is_ok());
            assert!(q.preflight_quicklink(&[]).is_ok());
            assert_eq!(q.render_quicklink(&[], "", "", None).unwrap(), source);
        }
        add_snippet(&store, "3", "{browser-tab}", "first");
        add_snippet(&store, "4", "{browser-tab | bogus} \"quoted\"", "second");
        let named = store.prepare_ai_template(r#"{snippet name="{browser-tab}"} {snippet name="{browser-tab | bogus} \"quoted\""}"#).unwrap();
        assert!(named.browser_tabs().unwrap().is_empty());
        assert_eq!(named.render_ai(&[], None, None, None).unwrap(), "\"\"\"first\"\"\" \"\"\"second\"\"\"");
        let many = (0..129).map(|i| format!(r#"{{browser-tab selector=".x{i}"}}"#)).collect::<String>();
        let p = store.prepare_ai_template(&many).unwrap();
        assert!(p.browser_tabs().is_err());
        assert!(p.preflight_ai(&[]).is_err());
    }

    #[test]
    fn ai_fields_quote_once_and_keep_snippet_selection_literal() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "1",
            "child",
            r#"hello {argument name="x"} {selection} {date}"#,
        );
        let p = store.prepare_snippet(r#"{argument name="x"} / {selection | uppercase} / {clipboard | raw} / {snippet name="child" | uppercase} / {snippet name="child" | raw}"#).unwrap();
        assert_eq!(p.ai_arguments().unwrap().len(), 1);
        assert!(p.uses_selection().unwrap());
        assert!(p.uses_clipboard().unwrap());
        assert!(p.uses_clock().unwrap());
        let clock =
            crate::SnippetClock::from_rfc3339("2024-01-02T12:00:00Z", "UTC", "en-US").unwrap();
        let rendered = p
            .render_ai(
                &["{selection}".into()],
                Some(&clock),
                Some("clip"),
                Some("écho"),
            )
            .unwrap();
        assert_eq!(
            rendered,
            r#""""{selection}""" / """ÉCHO""" / clip / """HELLO {SELECTION} ÉCHO JAN 2, 2024""" / hello {selection} écho Jan 2, 2024"#
        );
        assert!(p
            .render_ai(&["x".into()], Some(&clock), None, Some("s"))
            .is_err());
        assert!(p
            .render_ai(&["x".into()], Some(&clock), Some("c"), None)
            .is_err());
        assert!(p
            .render_ai(&["x".into()], None, Some("c"), Some("s"))
            .is_err());
        assert!(p.preflight_ai(&["x".into()]).is_ok());
        assert!(p
            .render_copy(&["x".into()], "date", "time", Some("c"))
            .unwrap()
            .contains("{selection}"));
        assert!(p
            .render_quicklink(&["x".into()], "date", "time", Some("c"))
            .is_err());
    }
    #[test]
    fn ai_reference_snapshot_and_raw_transform_boundaries() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "1",
            "child",
            r#"{argument name="x" | raw | percent-encode}"#,
        );
        let template = r#"{argument name="x" | raw | json-stringify} {snippet name="child"} {snippet name="child" | raw}"#;
        let prepared = store.prepare_snippet(template).unwrap();
        add_snippet(&store, "1", "child", "new content");
        let rendered = prepared
            .render_ai(&["a b".into()], None, None, None)
            .unwrap();
        assert_eq!(rendered, "\"a b\" \"\"\"a%20b\"\"\" a%20b");
        assert!(store
            .prepare_snippet(template)
            .unwrap()
            .render_ai(&["a b".into()], None, None, None)
            .unwrap()
            .contains("new content"));
    }

    #[test]
    fn ai_preflight_checks_arguments_seams_and_limits() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        let p = store
            .prepare_snippet(r#"{argument options="yes,no"} {selection} {uuid}"#)
            .unwrap();
        assert!(p.preflight_ai(&[]).is_err());
        assert!(p.preflight_ai(&["wrong".into()]).is_err());
        assert!(p.preflight_ai(&["yes".into()]).is_ok());
        assert!(p
            .render_ai(&["yes".into()], None, None, Some(&"a".repeat(40_000)))
            .is_err());
        assert!(store
            .prepare_snippet("{argument}{argument}{argument}{argument}")
            .unwrap()
            .ai_arguments()
            .is_err());
        assert!(store
            .prepare_snippet("{selection | bogus}")
            .unwrap()
            .preflight_ai(&[])
            .is_err());
        let p = store.prepare_snippet(r#"{argument}"#).unwrap();
        assert!(p.preflight_ai(&["x".repeat(40_000)]).is_err());
        assert_eq!(
            p.render_ai(&["a\"\"\"b".into()], None, None, None).unwrap(),
            "\"\"\"a\"\"\"b\"\"\""
        );
        add_snippet(&store, "1", "seam", "ection}");
        let p = store
            .prepare_snippet(r#"{sel{snippet name="seam"}"#)
            .unwrap();
        assert!(p.preflight_ai(&[]).is_err());
    }

    #[test]
    fn quicklink_selection_supports_references_and_opaque_values() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "1", "child", "child {selection} {clipboard}");
        let p = store.prepare_snippet(r#"https://x/{selection}/{selection | raw}/{selection | uppercase}/{snippet name="child"}/{snippet name="child" | raw}/{argument}"#).unwrap();
        assert!(p.uses_selection().unwrap());
        assert!(p.preflight_quicklink(&["{selection}".into()]).is_ok());
        assert!(p
            .render_quicklink(&["x".into()], "", "", Some("c"))
            .is_err());
        let result = p
            .render_quicklink_with_selection(
                &["{selection}".into()],
                "",
                "",
                Some("{selection}"),
                Some("é &"),
            )
            .unwrap();
        assert_eq!(result, "https://x/%C3%A9%20%26/é &/%C3%89%20%26/child%20%C3%A9%20%26%20%7Bselection%7D/child é & {selection}/%7Bselection%7D");
        assert!(p
            .render_quicklink_with_selection(
                &["x".into()],
                "",
                "",
                Some("c"),
                Some(&"x".repeat(1024 * 1024 + 1))
            )
            .is_err());
        assert!(p
            .render_quicklink_with_selection(&["x".into()], "", "", Some("c"), Some(""))
            .is_ok());
        let clock =
            crate::SnippetClock::from_rfc3339("2024-01-02T12:00:00Z", "UTC", "en-US").unwrap();
        let simple = store.prepare_snippet("{selection}").unwrap();
        assert_eq!(
            simple
                .render_quicklink_with_clock_and_selection(
                    &[],
                    &clock,
                    None,
                    Some("{date}{selection}{argument}")
                )
                .unwrap(),
            "%7Bdate%7D%7Bselection%7D%7Bargument%7D"
        );
        assert!(simple
            .render_quicklink_with_selection(&[], "", "", None, Some(&" ".repeat(400_000)))
            .is_err());
        assert!(p
            .render_copy(&["x".into()], "", "", Some("c"))
            .unwrap()
            .contains("{selection}"));
        add_snippet(&store, "2", "seam", "lection}");
        let seam = store
            .prepare_snippet(r#"{se{snippet name="seam"}"#)
            .unwrap();
        assert!(seam.quicklink_arguments().is_err());
        assert!(seam.preflight_quicklink(&[]).is_err());
        let invalid = store.prepare_snippet("{selection | nonsense}").unwrap();
        assert!(invalid.preflight_quicklink(&[]).is_err());
        assert_eq!(
            quicklink_template_probe("https://x/{selection | uppercase}").unwrap(),
            "https://x/probe"
        );
        assert!(quicklink_template_probe("https://x/{selection | nonsense}").is_err());
    }

    #[test]
    fn quicklink_preflight_rejects_values_before_context() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "1",
            "child",
            r#"{argument name="value"} {clipboard} {uuid}"#,
        );
        let p = store
            .prepare_snippet(r#"https://example.test/{date}/{snippet name="child" | uppercase}"#)
            .unwrap();
        assert!(p.preflight_quicklink(&[]).is_err());
        assert!(p.preflight_quicklink(&[String::new()]).is_err());
        assert!(p.preflight_quicklink(&["x".repeat(1024 * 1024)]).is_err());
        assert!(p.preflight_quicklink(&["hello".into()]).is_ok());
        let p = store
            .prepare_snippet(r#"https://example.test/{argument | percent-encode}/{clipboard}"#)
            .unwrap();
        assert!(p.preflight_quicklink(&[" ".repeat(400_000)]).is_err());
    }

    #[test]
    fn quicklink_probe_is_static_and_validates_syntax() {
        let template = r#"https://example.test/{snippet name="{clipboard}"}/{date locale="fr-FR"}/{clipboard}/{argument name="x" options="one,two"}"#;
        let probe = quicklink_template_probe(template).unwrap();
        assert!(probe.starts_with("https://example.test/probe/probe/probe/"));
        assert!(quicklink_template_probe(r#"https://example.test/{date offset="bad"}"#).is_err());
        assert!(quicklink_template_probe(r#"https://example.test/{snippet name=bad}"#).is_err());
        assert!(quicklink_template_probe(
            "https://example.test/{argument}{argument}{argument}{argument}"
        )
        .is_err());
        assert_eq!(
            quicklink_template_probe(" https://example.test/{uuid} ").unwrap(),
            " https://example.test/probe "
        );
    }

    #[test]
    fn prepared_quicklink_encodes_references_once_and_keeps_snapshot() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "1", "child", r#"京都 {argument name="who"} {date}"#);
        let prepared = store.prepare_snippet(r#"https://x/?root={argument name="who"}&child={snippet name="child"}&raw={snippet name="child" | raw}&escaped={snippet name="child" | percent-encode}"#).unwrap();
        assert_eq!(prepared.quicklink_arguments().unwrap().len(), 1);
        assert!(prepared.uses_clock().unwrap());
        let result = prepared
            .render_quicklink(&["a & {date}".into()], "2024-01-02", "03:04:05", None)
            .unwrap();
        assert_eq!(result, "https://x/?root=a%20%26%20%7Bdate%7D&child=%E4%BA%AC%E9%83%BD%20a%20%26%20%7Bdate%7D%202024-01-02&raw=京都 a & {date} 2024-01-02&escaped=%25E4%25BA%25AC%25E9%2583%25BD%2520a%2520%2526%2520%257Bdate%257D%25202024-01-02");
        assert_eq!(
            prepared
                .render_copy(&["a".into()], "today", "", None)
                .unwrap()
                .split("&child=")
                .nth(1)
                .unwrap()
                .split('&')
                .next()
                .unwrap(),
            "京都 a today"
        );
        assert_eq!(prepared.revision(), prepared.clone().revision());
    }

    #[test]
    fn prepared_quicklink_validates_context_arguments_and_boundaries() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "1",
            "child",
            r#"{argument name="a"} {argument name="b"} {clipboard}"#,
        );
        let p = store
            .prepare_snippet(r#"{argument name="c"} {snippet name="child"}"#)
            .unwrap();
        assert_eq!(p.quicklink_arguments().unwrap().len(), 3);
        assert!(p.uses_clipboard().unwrap());
        assert!(p
            .render_quicklink(&["1".into(), "2".into(), "3".into()], "", "", None)
            .is_err());
        assert!(p
            .render_quicklink(&["1".into()], "", "", Some("x"))
            .is_err());
        let four = store
            .prepare_snippet(r#"{argument name="c"} {argument name="d"} {snippet name="child"}"#)
            .unwrap();
        assert!(four.quicklink_arguments().is_err());
        assert!(four.render_quicklink(&[], "", "", None).is_err());
        assert!(store
            .prepare_snippet(r#"{snippet name="missing"}"#)
            .is_err());
        add_snippet(&store, "2", "nested", r#"{snippet name="child"}"#);
        assert!(store.prepare_snippet(r#"{snippet name="nested"}"#).is_err());
        add_snippet(&store, "3", "seam", "te}");
        assert!(store
            .prepare_snippet(r#"{da{snippet name="seam"}"#)
            .is_err());
        let p = store.prepare_snippet(r#"{snippet name="child"}"#).unwrap();
        assert!(p
            .render_quicklink(&["x".repeat(1024 * 1024), "b".into()], "", "", Some("c"))
            .is_err());
    }

    #[test]
    fn prepared_reference_intermediate_limit_and_revision() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "1", "child", "{argument}");
        let upper = store
            .prepare_snippet(r#"{snippet name="child" | uppercase}"#)
            .unwrap();
        let lower = store
            .prepare_snippet(r#"{snippet name="child" | lowercase}"#)
            .unwrap();
        assert_eq!(upper.text(), lower.text());
        assert_ne!(upper.revision(), lower.revision());
        assert!(upper
            .render_copy(&["a".repeat(1024 * 1024 + 1)], "", "", None)
            .is_err());
        assert!(upper
            .render_expansion(&["a".repeat(16385)], "", "", None)
            .is_err());
        let unmodified = store.prepare_snippet(r#"{snippet name="child"}"#).unwrap();
        assert_eq!(
            unmodified
                .render_copy(&["a".repeat(1024 * 1024 + 1)], "", "", None)
                .unwrap()
                .len(),
            1024 * 1024 + 1
        );
    }

    #[test]
    fn leaf_references_resolve_and_preserve_dynamic_tokens() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(
            &store,
            "1",
            "子\"項",
            "Hello {date} {argument name=\"who\"}",
        );
        let input = r#"x {snippet name="子\"項"} {argument default="{snippet name=\"ignore\"}"}"#;
        let resolved = store.resolve_snippet_references(input).unwrap();
        assert!(resolved.starts_with("x Hello {date}"));
        assert!(resolved.contains(r#"{snippet name=\"ignore\"}"#));
        assert_eq!(parse_arguments(&resolved).unwrap().len(), 2);
        assert_eq!(store.resolve_snippet_references("").unwrap(), "");
        assert_eq!(
            store
                .resolve_snippet_references(&"x".repeat(1024 * 1024 + 1))
                .unwrap()
                .len(),
            1024 * 1024 + 1
        );
    }

    #[test]
    fn reference_name_can_contain_argument_syntax() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "1", "{argument broken}", "ok");
        assert_eq!(
            store
                .resolve_snippet_references(r#"{snippet name="{argument broken}"}"#)
                .unwrap(),
            "ok"
        );
    }

    #[test]
    fn reference_names_and_argument_defaults_remain_opaque() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        let name = "{argument unfinished \\\"";
        add_snippet(&store, "1", name, "ok");
        let reference = format!("{{snippet name={}}}", serde_json::to_string(name).unwrap());
        assert_eq!(store.resolve_snippet_references(&reference).unwrap(), "ok");
        let literal = r#"{argument default="{snippet name=\"missing\"}"}"#;
        assert_eq!(store.resolve_snippet_references(literal).unwrap(), literal);
    }

    #[test]
    fn references_reject_missing_ambiguous_nested_and_limits() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        assert!(store
            .resolve_snippet_references(r#"{snippet name="missing"}"#)
            .is_err());
        add_snippet(&store, "1", "same", "a");
        add_snippet(&store, "2", "same", "b");
        assert!(store
            .resolve_snippet_references(r#"{snippet name="same"}"#)
            .is_err());
        add_snippet(&store, "3", "nested", r#"{snippet name="nested"}"#);
        assert!(store
            .resolve_snippet_references(r#"{snippet name="nested"}"#)
            .is_err());
        add_snippet(&store, "4", "one", "a");
        assert!(store
            .resolve_snippet_references(&r#"{snippet name="one"}"#.repeat(129))
            .is_err());
        assert!(store
            .resolve_snippet_references(&format!(
                "{}{}",
                "x".repeat(1024 * 1024),
                r#"{snippet name="one"}"#
            ))
            .is_err());
    }

    #[test]
    fn substitution_cannot_form_tokens_across_boundaries() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "1", "end", "te}");
        add_snippet(&store, "2", "argument", "ument name=\"x\"}");
        add_snippet(&store, "3", "reference", "ppet name=\"x\"}");
        add_snippet(&store, "4", "close", "ument}");
        assert!(store
            .resolve_snippet_references(r#"{snippetname="{arg{snippet name="close"}"}"#)
            .is_err());
        for input in [
            r#"{da{snippet name="end"}"#,
            r#"{arg{snippet name="argument"}"#,
            r#"{sni{snippet name="reference"}"#,
        ] {
            assert!(store.resolve_snippet_references(input).is_err(), "{input}");
        }
    }

    #[test]
    fn argument_options_parse_and_validate_across_renderers() {
        let template = r#"{argument name="tone" options=" happy, 你好 & %, {date}, happy " default="outside"}|{argument name="tone" options=" happy, 你好 & %, {date}, happy " default="outside"}"#;
        let fields = parse_arguments(template).unwrap();
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].options, ["happy", "你好 & %", "{date}", "happy"]);
        assert_eq!(
            substitute_arguments(template, &["".into()]).unwrap(),
            "outside|outside"
        );
        assert_eq!(
            render_snippet_copy(template, &["{date}".into()], "TODAY", "", None).unwrap(),
            "{date}|{date}"
        );
        assert_eq!(
            render_snippet_template(template, &["你好 & %".into()], "", "", None).unwrap(),
            "你好 & %|你好 & %"
        );
        assert_eq!(
            render_quicklink_arguments(template, &["你好 & %".into()]).unwrap(),
            "%E4%BD%A0%E5%A5%BD%20%26%20%25|%E4%BD%A0%E5%A5%BD%20%26%20%25"
        );
        assert!(substitute_arguments(template, &["invalid".into()]).is_err());
        assert!(render_snippet_copy(template, &["invalid".into()], "", "", None).is_err());
        assert!(render_snippet_template(template, &["invalid".into()], "", "", None).is_err());
        assert!(render_quicklink_arguments(template, &["invalid".into()]).is_err());
        let required = r#"{argument options="one, two"}"#;
        assert!(render_snippet_copy(required, &["".into()], "", "", None).is_err());
    }

    #[test]
    fn malformed_and_conflicting_argument_options_are_rejected() {
        for template in [
            r#"{argument options=""}"#,
            r#"{argument options="one, ,two"}"#,
            r#"{argument options="one,"}"#,
            r#"{argument options="one" options="two"}"#,
            r#"{argument name="x" options="one"}{argument name="x" options="two"}"#,
        ] {
            assert!(parse_arguments(template).is_err(), "{template}");
        }
        let escaped = r#"{argument options="say \"hi\", a\\b"}"#;
        assert_eq!(
            parse_arguments(escaped).unwrap()[0].options,
            ["say \"hi\"", "a\\b"]
        );
    }

    #[test]
    fn modifiers_apply_in_order_per_occurrence_without_recursive_rendering() {
        let template =
            r#"{argument name="x" | trim | uppercase}/{argument name="x" | json-stringify}"#;
        let value = " 你好 {date} \"x\" ";
        assert_eq!(parse_arguments(template).unwrap().len(), 1);
        assert_eq!(
            substitute_arguments(template, &[value.into()]).unwrap(),
            "你好 {DATE} \"X\"/\" 你好 {date} \\\"x\\\" \""
        );
        assert_eq!(
            render_snippet_copy(template, &[value.into()], "NOW", "", None).unwrap(),
            substitute_arguments(template, &[value.into()]).unwrap()
        );
        assert_eq!(
            render_quicklink_arguments(
                r#"{argument | trim | uppercase | raw}"#,
                &[" a & b ".into()]
            )
            .unwrap(),
            "A & B"
        );
        assert_eq!(
            render_quicklink_arguments(r#"{argument | percent-encode}"#, &["a b".into()]).unwrap(),
            "a%2520b"
        );
        assert_eq!(
            render_quicklink_arguments(r#"{argument | percent-encode | raw}"#, &["a b".into()])
                .unwrap(),
            "a%20b"
        );
        assert_eq!(
            render_snippet_copy(
                "{clipboard | trim | uppercase}|{date | lowercase}",
                &[],
                "TODAY",
                "",
                Some(" a {date} ")
            )
            .unwrap(),
            "A {DATE}|today"
        );
        assert!(snippet_template_uses_clipboard("{clipboard | trim}").unwrap());
        assert!(snippet_template_uses_clock("{time | uppercase}").unwrap());
        assert!(
            !snippet_template_uses_clipboard(r#"{argument default="{clipboard | trim}"}"#).unwrap()
        );
        assert!(render_snippet_copy("{clipboard | trim}", &[], "", "", None).is_err());
    }

    #[test]
    fn modifier_order_raw_unicode_and_quoted_attributes() {
        let input = ["  straße  ".to_string()];
        assert_eq!(
            substitute_arguments("{argument | trim | json-stringify}", &input).unwrap(),
            "\"straße\""
        );
        assert_eq!(
            substitute_arguments("{argument | json-stringify | trim}", &input).unwrap(),
            "\"  straße  \""
        );
        for template in [
            "{argument | raw | percent-encode}",
            "{argument | percent-encode | raw}",
        ] {
            assert_eq!(
                render_quicklink_arguments(template, &["a b".into()]).unwrap(),
                "a%20b"
            );
        }
        assert_eq!(
            substitute_arguments("{argument | uppercase}", &["straße".into()]).unwrap(),
            "STRASSE"
        );
        assert_eq!(
            substitute_arguments("{argument | lowercase}", &["ÉCOLE".into()]).unwrap(),
            "école"
        );
        let quoted = r#"{argument default=" a | b " options=" a | b, other" | trim}"#;
        assert_eq!(
            parse_arguments(quoted).unwrap()[0].options,
            ["a | b", "other"]
        );
        assert_eq!(substitute_arguments(quoted, &["".into()]).unwrap(), "a | b");
        assert_eq!(
            substitute_arguments(quoted, &["a | b".into()]).unwrap(),
            "a | b"
        );
        assert!(
            substitute_arguments("{argument | uppercase}", &["a".repeat(1024 * 1024 + 1)]).is_err()
        );
    }

    #[test]
    fn modifiers_reject_invalid_chains_and_validate_before_transform() {
        for template in [
            "{argument |}",
            "{argument | unknown}",
            "{argument | trim |}",
            "{argument | trim",
            "{date | unknown}",
            "{clipboard |}",
        ] {
            assert!(
                render_snippet_copy(template, &[], "", "", None).is_err(),
                "{template}"
            );
        }
        for template in [
            "{argument |}",
            "{argument | unknown}",
            "{argument | trim |}",
            "{argument | trim",
        ] {
            assert!(parse_arguments(template).is_err(), "{template}");
        }
        let template = r#"{argument options="yes, no" | lowercase}"#;
        assert!(render_quicklink_arguments(template, &["YES".into()]).is_err());
        assert_eq!(
            render_quicklink_arguments(template, &["yes".into()]).unwrap(),
            "yes"
        );
        let amplified = " ".repeat(220_000);
        assert!(render_snippet_copy(
            "{clipboard | percent-encode | percent-encode}",
            &[],
            "",
            "",
            Some(&amplified)
        )
        .is_err());
        let large = "a".repeat(1024 * 1024 + 1);
        assert_eq!(
            render_snippet_copy("{clipboard}", &[], "", "", Some(&large)).unwrap(),
            large
        );
        assert!(render_snippet_template(
            "{clipboard | uppercase}",
            &[],
            "",
            "",
            Some(&"a".repeat(20_000))
        )
        .is_err());
        assert_eq!(
            render_snippet_copy("{other | uppercase}", &[], "", "", None).unwrap(),
            "{other | uppercase}"
        );
    }

    #[test]
    fn modified_context_tokens_cannot_form_across_reference_seams() {
        let store = crate::Store::open(std::path::Path::new(":memory:")).unwrap();
        add_snippet(&store, "1", "suffix", "te | uppercase}");
        assert!(store
            .resolve_snippet_references(r#"{da{snippet name="suffix"}"#)
            .is_err());
        add_snippet(&store, "2", "other", "ok");
        assert!(store
            .resolve_snippet_references(r#"{snippet name="other" | uppercase}"#)
            .is_err());
    }

    #[test]
    fn quicklink_arguments_encode_values_and_defaults_once() {
        let template = r#"https://example.com/%2F?q={argument name="q"}&again={argument name="q"}&d={argument name="d" default="{date} & %"}"#;
        assert_eq!(parse_quicklink_arguments(template).unwrap().len(), 2);
        assert_eq!(render_quicklink_arguments(template, &["京都 /?%~{argument}".into(), "".into()]).unwrap(),
            "https://example.com/%2F?q=%E4%BA%AC%E9%83%BD%20%2F%3F%25~%7Bargument%7D&again=%E4%BA%AC%E9%83%BD%20%2F%3F%25~%7Bargument%7D&d=%7Bdate%7D%20%26%20%25");
        assert_eq!(
            render_quicklink_arguments("x-{argument}", &["AZaz09-._~".into()]).unwrap(),
            "x-AZaz09-._~"
        );
    }

    #[test]
    fn quicklink_arguments_validate_count_required_values_and_limit() {
        assert!(render_quicklink_arguments("{argument}", &[]).is_err());
        assert!(render_quicklink_arguments("{argument}", &["".into()]).is_err());
        assert!(parse_quicklink_arguments("{argument name=unquoted}").is_err());
        assert!(render_quicklink_arguments("{argument name=unquoted}", &[]).is_err());
        let three = "{argument}{argument}{argument}";
        assert_eq!(parse_quicklink_arguments(three).unwrap().len(), 3);
        assert_eq!(
            render_quicklink_arguments(three, &["1".into(), "2".into(), "3".into()]).unwrap(),
            "123"
        );
        let four = "{argument}{argument}{argument}{argument}";
        assert!(parse_quicklink_arguments(four).is_err());
        assert!(render_quicklink_arguments(
            four,
            &["1".into(), "2".into(), "3".into(), "4".into()]
        )
        .is_err());
        assert_eq!(
            render_quicklink_arguments("literal {date} %20", &[]).unwrap(),
            "literal {date} %20"
        );
    }

    #[test]
    fn snippet_copy_is_unbounded_and_inserted_values_are_literal() {
        assert_eq!(render_snippet_copy("", &[], "", "", None).unwrap(), "");
        let large = "😀".repeat(40_000);
        assert_eq!(
            render_snippet_copy("{clipboard}", &[], "", "", Some(&large)).unwrap(),
            large
        );
        assert!(render_snippet_template("", &[], "", "", None).is_err());
        assert!(render_snippet_template("{clipboard}", &[], "", "", Some(&large)).is_err());
        let rendered = render_snippet_copy(
            r#"{argument default="{uuid}"}|{argument}|{clipboard}|{uuid}"#,
            &[String::new(), "{date}".into()],
            "D",
            "T",
            Some("{time}"),
        )
        .unwrap();
        let parts: Vec<_> = rendered.split('|').collect();
        assert_eq!(&parts[..3], &["{uuid}", "{date}", "{time}"]);
        assert!(uuid::Uuid::parse_str(parts[3]).is_ok());
    }

    #[test]
    fn snippet_clock_detection_only_checks_original_tokens() {
        assert!(snippet_template_uses_clock("{date}").unwrap());
        assert!(snippet_template_uses_clock("before {time} after").unwrap());
        assert!(
            !snippet_template_uses_clock(r#"{argument name="{date}" default="{time}"}{uuid}"#)
                .unwrap()
        );
        assert!(!snippet_template_uses_clock("{uuid}").unwrap());
        assert!(snippet_template_uses_clock("{argument").is_err());
    }

    #[test]
    fn snippet_uuid_tokens_are_unique_and_values_stay_literal() {
        let output =
            render_snippet_template("{uuid}/{uuid}/{argument}", &["{uuid}".into()], "", "", None)
                .unwrap();
        let parts: Vec<_> = output.split('/').collect();
        assert_eq!(parts.len(), 3);
        for value in &parts[..2] {
            let parsed = uuid::Uuid::parse_str(value).unwrap();
            assert_eq!(*value, parsed.to_string().to_uppercase());
            assert_eq!(parsed.get_version_num(), 4);
        }
        assert_ne!(parts[0], parts[1]);
        assert_eq!(parts[2], "{uuid}");
        assert_ne!(
            output,
            render_snippet_template("{uuid}/{uuid}/{argument}", &["{uuid}".into()], "", "", None,)
                .unwrap()
        );
        assert_eq!(
            render_snippet_template(
                r#"{clipboard}/{argument default="{uuid}"}/{uuid"#,
                &[String::new()],
                "",
                "",
                Some("{uuid}"),
            )
            .unwrap(),
            "{uuid}/{uuid}/{uuid"
        );
        assert!(render_snippet_template("{uuid}{argument", &[], "", "", None).is_err());
        assert_eq!(
            render_snippet_template(&format!("{}{{uuid}}", "😀".repeat(8174)), &[], "", "", None)
                .unwrap()
                .encode_utf16()
                .count(),
            16_384
        );
        assert!(render_snippet_template(
            &format!("{}{{uuid}}", "😀".repeat(8175)),
            &[],
            "",
            "",
            None
        )
        .is_err());
        let many = format!("{}😀😀", "{uuid}".repeat(455));
        assert_eq!(
            render_snippet_template(&many, &[], "", "", None)
                .unwrap()
                .encode_utf16()
                .count(),
            16_384
        );
        assert!(render_snippet_template(&(many + "x"), &[], "", "", None).is_err());
    }

    #[test]
    fn repeated_arguments_share_input_and_keep_first_occurrence_order() {
        let template = r#"{argument name="City" placeholder="Where?"}/{argument name="Day" default=""}/{argument name="City" placeholder="Where?"}"#;
        let fields = parse_arguments(template).unwrap();
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].name, "City");
        assert_eq!(fields[1].name, "Day");
        assert_eq!(
            substitute_arguments(template, &["京都".into(), "".into()]).unwrap(),
            "京都//京都"
        );
        assert!(substitute_arguments(template, &["missing".into()]).is_err());
    }

    #[test]
    fn unnamed_arguments_are_distinct_and_defaults_make_empty_values_optional() {
        let template =
            r#"{argument}/{argument default="tea & 🍵"}/{argument name="Argument 1" default=""}"#;
        assert_eq!(parse_arguments(template).unwrap().len(), 3);
        assert!(substitute_arguments(template, &["".into(), "".into(), "".into()]).is_err());
        assert_eq!(
            substitute_arguments(template, &["one".into(), "".into(), "".into()]).unwrap(),
            "one/tea & 🍵/"
        );
    }

    #[test]
    fn quoted_attributes_support_unicode_delimiters_and_escapes() {
        let template =
            r#"你好 {argument placeholder="A } B \"C\"" name = "城市 🏙"}! {literal} {arguments}"#;
        let fields = parse_arguments(template).unwrap();
        assert_eq!(fields[0].name, "城市 🏙");
        assert_eq!(fields[0].placeholder, "A } B \"C\"");
        assert_eq!(
            substitute_arguments(template, &["🍵 & tea".into()]).unwrap(),
            "你好 🍵 & tea! {literal} {arguments}"
        );
    }

    #[test]
    fn malformed_arguments_fail_without_partial_substitution() {
        for template in [
            "{argument",
            r#"{argument name=" "}"#,
            r#"{argument name="A""#,
            r#"{argument name=A}"#,
            r#"{argument name="A"name="B"}"#,
            r#"{argument name="A" name="B"}"#,
            r#"{argument name="A" unknown="B"}"#,
            r#"{argument name="A" placeholder="\q"}"#,
            r#"{argument name="A"}/{argument name="A" placeholder="different"}"#,
        ] {
            assert!(parse_arguments(template).is_err(), "{template}");
            assert!(substitute_arguments(template, &[]).is_err(), "{template}");
        }
    }

    #[test]
    fn substituted_values_are_literal_and_whitespace_is_preserved() {
        let template = "  {argument name=\"Text\"}\n";
        let value = " {argument name=\"Text\"} $() & # % ";
        assert_eq!(
            substitute_arguments(template, &[value.into()]).unwrap(),
            format!("  {value}\n")
        );
        assert_eq!(substitute_arguments("{literal}", &[]).unwrap(), "{literal}");
    }

    #[test]
    fn snippet_templates_render_original_tokens_once() {
        let template = r#"{date}|{time}|{clipboard}|{argument name="A" default="{date}"}|{argument name="A" default="{date}"}|{unknown}"#;
        assert!(snippet_template_uses_clipboard(template).unwrap());
        assert_eq!(
            render_snippet_template(template, &[String::new()], "D", "T", Some("{time}")).unwrap(),
            "D|T|{time}|{date}|{date}|{unknown}"
        );
        assert_eq!(
            render_snippet_template(template, &["{clipboard}".into()], "D", "T", Some("C"))
                .unwrap(),
            "D|T|C|{clipboard}|{clipboard}|{unknown}"
        );
        assert!(render_snippet_template(template, &[String::new()], "D", "T", None).is_err());
        assert!(render_snippet_template(template, &[], "D", "T", Some("C")).is_err());
    }

    #[test]
    fn snippet_clipboard_detection_ignores_argument_attributes_and_enforces_limits() {
        let template = r#"{argument default="{clipboard}"}"#;
        assert!(!snippet_template_uses_clipboard(template).unwrap());
        assert_eq!(
            render_snippet_template(template, &[String::new()], "", "", None).unwrap(),
            "{clipboard}"
        );
        assert!(snippet_template_uses_clipboard("{argument").is_err());
        assert!(render_snippet_template("{clipboard}", &[], "", "", Some("")).is_err());
        assert!(
            render_snippet_template("{clipboard}", &[], "", "", Some(&"😀".repeat(8193))).is_err()
        );
        assert!(
            render_snippet_template("{clipboard}", &[], "", "", Some(&"😀".repeat(8192))).is_ok()
        );
    }

    #[test]
    fn snippet_render_rejects_oversized_repeated_and_single_values() {
        let clipboard = "x".repeat(16_384);
        assert!(
            render_snippet_template(&"{clipboard}".repeat(100), &[], "", "", Some(&clipboard))
                .is_err()
        );
        assert!(
            render_snippet_template("{argument}", &["x".repeat(65_537)], "", "", None).is_err()
        );
        assert!(render_snippet_template("{date}", &[], &"x".repeat(65_537), "", None).is_err());
        assert!(render_snippet_template(&"{".repeat(65_537), &[], "", "", None).is_err());
    }

    #[test]
    fn calculator_placeholder_evaluates_math_units_modifiers_and_rejects_invalid() {
        assert_eq!(
            render_snippet_template("{calc 2 + 2}", &[], "", "", None).unwrap(),
            "4"
        );
        assert_eq!(
            render_snippet_template(r#"{calculator expression="sqrt(16)"}"#, &[], "", "", None)
                .unwrap(),
            "4"
        );
        let miles = render_snippet_template("{calculator 10 km to miles}", &[], "", "", None)
            .unwrap();
        assert!(miles.contains("6.21"), "unexpected unit result: {miles}");
        let upper = render_snippet_template("{calc 10 km to miles | uppercase}", &[], "", "", None)
            .unwrap();
        assert!(upper.contains("6.21") && upper == upper.to_uppercase());
        assert_eq!(
            render_snippet_template("{calculate}", &[], "", "", None).unwrap(),
            "{calculate}"
        );
        assert!(!snippet_template_uses_clipboard("{calc 2 + 2}").unwrap());
        for bad in [
            "{calc}",
            "{calculator}",
            "{calc   }",
            r#"{calc expression=""}"#,
            "{calc 1 + 2",
            "{calc invalid???}",
        ] {
            assert!(
                render_snippet_template(bad, &[], "", "", None).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn bounded_nested_snippet_expansion_enforces_depth_and_cycles() {
        let mut snippets = std::collections::HashMap::new();
        snippets.insert("a", r#"A -> {snippet name="b"}"#);
        snippets.insert("b", r#"B -> {snippet name="c"}"#);
        snippets.insert("c", "END");
        snippets.insert("cyc1", r#"{snippet name="cyc2"}"#);
        snippets.insert("cyc2", r#"{snippet name="cyc1"}"#);

        let expanded = expand_nested_snippets_bounded(r#"Start {snippet name="a"}"#, 4, |name| {
            Ok(snippets.get(name).map(|s| (*s).to_owned()))
        })
        .unwrap();
        assert_eq!(expanded, "Start A -> B -> END");

        // Depth limit (max_depth = 2 rejects 3 levels)
        assert!(
            expand_nested_snippets_bounded(r#"Start {snippet name="a"}"#, 2, |name| {
                Ok(snippets.get(name).map(|s| (*s).to_owned()))
            })
            .is_err()
        );

        // Cycle rejection
        assert!(
            expand_nested_snippets_bounded(r#"{snippet name="cyc1"}"#, 4, |name| {
                Ok(snippets.get(name).map(|s| (*s).to_owned()))
            })
            .is_err()
        );
    }
}
