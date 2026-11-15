use anyhow::{bail, Context, Result};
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
}

// Read quoted attributes rather than splitting on braces or spaces: both can occur
// inside a name or placeholder. Ranges remain UTF-8 byte offsets in the original.
fn parse(template: &str) -> Result<(Vec<Argument>, Vec<Token>)> {
    let mut tokens = Vec::new();
    let mut arguments: Vec<Argument> = Vec::new();
    let mut named: HashMap<String, usize> = HashMap::new();
    let mut cursor = 0;
    while let Some(offset) = template[cursor..].find("{argument") {
        let start = cursor + offset;
        cursor = start + "{argument".len();
        if template[cursor..]
            .chars()
            .next()
            .is_some_and(|ch| ch != '}' && !ch.is_whitespace())
        {
            continue;
        }
        let mut name = None;
        let mut placeholder = None;
        let mut default = None;
        let mut options = None;
        loop {
            let rest = &template[cursor..];
            let trimmed = rest.trim_start();
            let separated = rest.len() != trimmed.len();
            cursor += rest.len() - trimmed.len();
            if trimmed.starts_with('}') {
                cursor += 1;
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
        });
    }
    Ok((arguments, tokens))
}

/// Distinct arguments in first-occurrence order. Repeated names share one input.
/// Malformed argument tokens are errors; unrelated brace-delimited text is literal.
pub fn parse_arguments(template: &str) -> Result<Vec<Argument>> {
    Ok(parse(template)?.0)
}

/// Parse up to three distinct Quicklink arguments in first-occurrence order.
pub fn parse_quicklink_arguments(template: &str) -> Result<Vec<Argument>> {
    let arguments = parse_arguments(template)?;
    if arguments.len() > 3 {
        bail!("Quicklinks support at most three distinct arguments");
    }
    Ok(arguments)
}

/// Substitute original argument tokens, percent-encoding each resolved value as UTF-8.
pub fn render_quicklink_arguments(template: &str, values: &[String]) -> Result<String> {
    let (arguments, tokens) = parse(template)?;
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
    let encoded = arguments
        .iter()
        .zip(values)
        .map(|(argument, value)| {
            let value = argument.resolved_value(value)?;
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
            Ok(result)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut result = String::new();
    let mut cursor = 0;
    for token in tokens {
        result.push_str(&template[cursor..token.range.start]);
        result.push_str(&encoded[token.index]);
        cursor = token.range.end;
    }
    result.push_str(&template[cursor..]);
    Ok(result)
}

/// Replace original tokens once. Values are never interpreted as new templates;
/// callers must encode values first when substituting into a URL.
pub fn substitute_arguments(template: &str, values: &[String]) -> Result<String> {
    let (arguments, tokens) = parse(template)?;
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
        result.push_str(arguments[token.index].resolved_value(&values[token.index])?);
        cursor = token.range.end;
    }
    result.push_str(&template[cursor..]);
    Ok(result)
}

/// Whether the template contains a clipboard token outside argument attributes.
pub fn snippet_template_uses_clipboard(template: &str) -> Result<bool> {
    snippet_template_uses_any(template, &["{clipboard}"])
}

/// Whether the template contains a date or time token outside argument attributes.
pub fn snippet_template_uses_clock(template: &str) -> Result<bool> {
    snippet_template_uses_any(template, &["{date}", "{time}"])
}

fn snippet_template_uses_any(template: &str, needles: &[&str]) -> Result<bool> {
    let (_, tokens) = parse(template)?;
    let mut cursor = 0;
    for token in &tokens {
        if needles
            .iter()
            .any(|needle| template[cursor..token.range.start].contains(needle))
        {
            return Ok(true);
        }
        cursor = token.range.end;
    }
    Ok(needles
        .iter()
        .any(|needle| template[cursor..].contains(needle)))
}

/// Render only tokens present in the original template; inserted values stay literal.
pub fn render_snippet_template(
    template: &str,
    values: &[String],
    date: &str,
    time: &str,
    clipboard: Option<&str>,
) -> Result<String> {
    render_snippet(template, values, date, time, clipboard, true)
}

/// Render a snippet for copying without the automatic expansion size limit.
pub fn render_snippet_copy(
    template: &str,
    values: &[String],
    date: &str,
    time: &str,
    clipboard: Option<&str>,
) -> Result<String> {
    render_snippet(template, values, date, time, clipboard, false)
}

fn render_snippet(
    template: &str,
    values: &[String],
    date: &str,
    time: &str,
    clipboard: Option<&str>,
    bounded: bool,
) -> Result<String> {
    let (arguments, tokens) = parse(template)?;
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
        render_gap(
            &mut result,
            &template[cursor..token.range.start],
            date,
            time,
            clipboard,
            bounded,
        )?;
        append_snippet(
            &mut result,
            arguments[token.index].resolved_value(&values[token.index])?,
            bounded,
        )?;
        cursor = token.range.end;
    }
    render_gap(
        &mut result,
        &template[cursor..],
        date,
        time,
        clipboard,
        bounded,
    )?;
    if bounded && (result.is_empty() || result.encode_utf16().count() > 16_384) {
        bail!("rendered expansion must contain 1–16384 UTF-16 units");
    }
    Ok(result)
}

fn render_gap(
    result: &mut String,
    mut gap: &str,
    date: &str,
    time: &str,
    clipboard: Option<&str>,
    bounded: bool,
) -> Result<()> {
    while let Some(start) = gap.find('{') {
        append_snippet(result, &gap[..start], bounded)?;
        gap = &gap[start..];
        let (token, value) = if gap.starts_with("{date}") {
            ("{date}", date)
        } else if gap.starts_with("{time}") {
            ("{time}", time)
        } else if gap.starts_with("{clipboard}") {
            (
                "{clipboard}",
                clipboard.context("clipboard text is unavailable")?,
            )
        } else if gap.starts_with("{uuid}") {
            append_snippet(
                result,
                &uuid::Uuid::new_v4().to_string().to_uppercase(),
                bounded,
            )?;
            gap = &gap["{uuid}".len()..];
            continue;
        } else {
            append_snippet(result, "{", bounded)?;
            gap = &gap[1..];
            continue;
        };
        append_snippet(result, value, bounded)?;
        gap = &gap[token.len()..];
    }
    append_snippet(result, gap, bounded)?;
    Ok(())
}

fn append_snippet(result: &mut String, value: &str, bounded: bool) -> Result<()> {
    if bounded && value.len() > (16_384 * 4usize).saturating_sub(result.len()) {
        bail!("rendered expansion must contain 1–16384 UTF-16 units");
    }
    result.push_str(value);
    Ok(())
}

// Hide braces in quoted reference names from the argument parser while preserving offsets.
fn argument_tokens(template: &str) -> Result<Vec<Token>> {
    let mut masked = template.as_bytes().to_vec();
    let mut cursor = 0;
    while let Some(offset) = template[cursor..].find("{snippet") {
        let start = cursor + offset;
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
    }
    Ok(parse(std::str::from_utf8(&masked)?)?.1)
}

// Parse references only outside argument attributes, which are literal metadata.
fn snippet_references(template: &str) -> Result<Vec<(Range<usize>, String)>> {
    let arguments = argument_tokens(template)?;
    let mut refs = Vec::new();
    let mut cursor = 0;
    while let Some(offset) = template[cursor..].find("{snippet") {
        let start = cursor + offset;
        cursor = start + "{snippet".len();
        if arguments.iter().any(|a| a.range.contains(&start)) {
            continue;
        }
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
        if !rest.starts_with('}') {
            bail!("Unsupported snippet reference attributes");
        }
        cursor += 1;
        if name.trim().is_empty() {
            bail!("Snippet name must not be empty");
        }
        refs.push((start..cursor, name));
        if refs.len() > 128 {
            bail!("Too many snippet references");
        }
    }
    Ok(refs)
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

    pub(crate) fn resolve_snippet_references_in(
        template: &str,
        catalog: &[crate::Entry],
    ) -> Result<String> {
        if !template.contains("{snippet") {
            return Ok(template.to_owned());
        }
        let refs = snippet_references(template)?;
        if refs.is_empty() {
            return Ok(template.to_owned());
        }
        let mut result = String::new();
        let mut seams = Vec::new();
        let mut cursor = 0;
        for (range, name) in refs {
            let mut matching = catalog.iter().filter(|entry| entry.title == name);
            let child = matching
                .next()
                .with_context(|| format!("Snippet not found: {name}"))?;
            if matching.next().is_some() {
                bail!("Ambiguous snippet name: {name}");
            }
            if !snippet_references(&child.target)?.is_empty() {
                bail!("Nested snippet references are not supported");
            }
            for part in [&template[cursor..range.start], child.target.as_str()] {
                if part.len() > (1024 * 1024usize).saturating_sub(result.len()) {
                    bail!("Resolved snippet exceeds 1 MiB");
                }
                result.push_str(part);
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
        let arguments = argument_tokens(&result)?;
        if arguments.iter().any(|token| crosses(&token.range))
            || snippet_references(&result)?
                .iter()
                .any(|(range, _)| crosses(range))
        {
            bail!("Snippet substitution formed a template token across a boundary");
        }
        for token in ["{date}", "{time}", "{clipboard}", "{uuid}"] {
            if result
                .match_indices(token)
                .any(|(start, _)| crosses(&(start..start + token.len())))
            {
                bail!("Snippet substitution formed a template token across a boundary");
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
