use anyhow::{bail, Context, Result};
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Argument {
    pub name: String,
    pub placeholder: String,
    pub default: Option<String>,
}

impl Argument {
    pub fn resolved_value<'a>(&'a self, value: &'a str) -> Result<&'a str> {
        if value.is_empty() {
            self.default
                .as_deref()
                .with_context(|| format!("{} is required", self.name))
        } else {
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
                _ => bail!("Unsupported argument attribute: {key}"),
            };
            if attribute.replace(value).is_some() {
                bail!("Duplicate argument attribute: {key}");
            }
        }
        if name.as_ref().is_some_and(|name| name.trim().is_empty()) {
            bail!("Argument name must not be empty");
        }
        let argument = Argument {
            name: name
                .clone()
                .unwrap_or_else(|| format!("Argument {}", arguments.len() + 1)),
            placeholder: placeholder.unwrap_or_default(),
            default,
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

#[cfg(test)]
mod tests {
    use super::*;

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
