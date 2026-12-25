//! Offline CSS Color 4 calculator engine delegating all parsing, color-space math,
//! transformations, WCAG 2.1 contrast, and formatting to `crate::colors`.

use crate::colors::{
    format_color_syntax, format_wcag_contrast, parse_color_detailed, parse_opacity_value,
    ColorSyntax, RgbaColor,
};

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    hb.windows(nb.len())
        .any(|w| w.eq_ignore_ascii_case(nb))
}

fn starts_with_ascii_ci(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

pub(crate) fn may_be_color_expression(input: &str) -> bool {
    if input.bytes().any(|b| matches!(b, b'#' | b'(' | b'@')) {
        return true;
    }
    [" to ", " in ", " as ", " vs ", " at "]
        .into_iter()
        .any(|sep| contains_ascii_ci(input, sep))
        || ["contrast ", "invert ", "complement ", "mix "]
            .into_iter()
            .any(|prefix| starts_with_ascii_ci(input, prefix))
}

pub(crate) fn calculate(query: &str) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty()
        || trimmed.len() > 256
        || trimmed.contains(['\n', '\r', ';'])
        || !may_be_color_expression(trimmed)
    {
        return None;
    }

    if let Some(contrast) = try_contrast(trimmed) {
        return Some(contrast);
    }

    let (source_str, explicit_target) = split_target(trimmed);
    let allow_bare_named = explicit_target.is_some();
    let (color, source_syntax, transformed) = eval_color_expr(source_str.trim(), allow_bare_named)?;

    let target = explicit_target.unwrap_or(if transformed {
        ColorSyntax::Hex
    } else {
        match source_syntax {
            ColorSyntax::Hex => ColorSyntax::Rgb,
            _ => ColorSyntax::Hex,
        }
    });

    Some(format_color_syntax(color, target, true))
}

fn split_target(input: &str) -> (&str, Option<ColorSyntax>) {
    let lower = input.to_ascii_lowercase();
    for sep in [" to ", " in ", " as "] {
        if let Some(pos) = rfind_top_level(&lower, sep) {
            let lhs = input[..pos].trim();
            let rhs = lower[pos + sep.len()..].trim();
            if let Some(fmt) = ColorSyntax::parse_target(rhs) {
                if !lhs.is_empty() {
                    return (lhs, Some(fmt));
                }
            }
        }
    }
    (input, None)
}

fn try_contrast(input: &str) -> Option<String> {
    let lower = input.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("contrast ")
        .map(|_| input["contrast ".len()..].trim())
    {
        let (a_str, b_str) = split_two_colors(rest)?;
        let (c1, _, _) = eval_color_expr(a_str, true)?;
        let (c2, _, _) = eval_color_expr(b_str, true)?;
        return Some(format_wcag_contrast(c1, c2));
    }
    if let Some(inner) = strip_call_case_insensitive(input, "contrast") {
        let (a_str, b_str) = split_two_colors(inner)?;
        let (c1, _, _) = eval_color_expr(a_str, true)?;
        let (c2, _, _) = eval_color_expr(b_str, true)?;
        return Some(format_wcag_contrast(c1, c2));
    }
    if let Some(pos) = find_top_level(&lower, " vs ") {
        let lhs = input[..pos].trim();
        let rhs = input[pos + " vs ".len()..].trim();
        let (c1, _, _) = eval_color_expr(lhs, true)?;
        let (c2, _, _) = eval_color_expr(rhs, true)?;
        return Some(format_wcag_contrast(c1, c2));
    }
    None
}

fn split_two_colors(input: &str) -> Option<(&str, &str)> {
    let lower = input.to_ascii_lowercase();
    for sep in [" vs ", " on ", " and ", ","] {
        if let Some(pos) = find_top_level(&lower, sep) {
            let lhs = input[..pos].trim();
            let rhs = input[pos + sep.len()..].trim();
            if !lhs.is_empty() && !rhs.is_empty() {
                return Some((lhs, rhs));
            }
        }
    }
    // Space-separated colors (`contrast #fff #000`, `contrast rgb(255, 255, 255) #000`).
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            c if c.is_whitespace() && depth == 0 => {
                let lhs = input[..idx].trim();
                let rhs = input[idx..].trim();
                if !lhs.is_empty()
                    && !rhs.is_empty()
                    && eval_color_expr(lhs, true).is_some()
                    && eval_color_expr(rhs, true).is_some()
                {
                    return Some((lhs, rhs));
                }
            }
            _ => {}
        }
    }
    None
}

fn eval_color_expr(input: &str, allow_bare_named: bool) -> Option<(RgbaColor, ColorSyntax, bool)> {
    eval_color_expr_depth(input.trim(), allow_bare_named, 0)
}

fn eval_color_expr_depth(
    input: &str,
    allow_bare_named: bool,
    depth: usize,
) -> Option<(RgbaColor, ColorSyntax, bool)> {
    if depth > 8 || input.is_empty() {
        return None;
    }
    let lower = input.to_ascii_lowercase();

    // Opacity adjustment: `<color> at <pct%>` or `<color> @ <pct%>`
    for sep in [" at ", " @ "] {
        if let Some(pos) = rfind_top_level(&lower, sep) {
            let lhs = input[..pos].trim();
            let rhs = input[pos + sep.len()..].trim();
            if !lhs.is_empty() && !rhs.is_empty() {
                let alpha = parse_opacity_value(rhs)?;
                let (base, syntax, _) = eval_color_expr_depth(lhs, true, depth + 1)?;
                return Some((base.with_opacity(alpha), syntax, true));
            }
        }
    }

    // Invert: `invert <color>` or `invert(<color>)`
    if let Some(rest) = lower
        .strip_prefix("invert ")
        .map(|_| input["invert ".len()..].trim())
        .or_else(|| strip_call_case_insensitive(input, "invert"))
    {
        let (base, syntax, _) = eval_color_expr_depth(rest, true, depth + 1)?;
        return Some((base.invert(), syntax, true));
    }

    // Complement: `complement <color>` or `complement(<color>)`
    if let Some(rest) = lower
        .strip_prefix("complement ")
        .map(|_| input["complement ".len()..].trim())
        .or_else(|| strip_call_case_insensitive(input, "complement"))
    {
        let (base, syntax, _) = eval_color_expr_depth(rest, true, depth + 1)?;
        return Some((base.complement(), syntax, true));
    }

    // Mix: `mix [30%] <c1> (and|with) <c2>` or `mix(<c1>, <c2>[, 30%])`
    if let Some(rest) = lower
        .strip_prefix("mix ")
        .map(|_| input["mix ".len()..].trim())
    {
        let mixed = eval_mix_phrase(rest, depth + 1)?;
        return Some((mixed, ColorSyntax::Hex, true));
    }
    if let Some(inner) = strip_call_case_insensitive(input, "mix") {
        let mixed = eval_mix_call(inner, depth + 1)?;
        return Some((mixed, ColorSyntax::Hex, true));
    }

    let parsed = parse_color_detailed(input, allow_bare_named)?;
    Some((parsed.color, parsed.source, false))
}

fn eval_mix_phrase(rest: &str, depth: usize) -> Option<RgbaColor> {
    let lower = rest.to_ascii_lowercase();
    let (lhs_raw, rhs_raw) = [" and ", " with "]
        .into_iter()
        .find_map(|sep| {
            let pos = find_top_level(&lower, sep)?;
            Some((rest[..pos].trim(), rest[pos + sep.len()..].trim()))
        })?;
    if lhs_raw.is_empty() || rhs_raw.is_empty() {
        return None;
    }

    // Check for `<weight> <c1>` (`mix 30% red and blue`)
    if let Some((first_tok, after_tok)) = split_first_top_level_whitespace(lhs_raw) {
        if first_tok.ends_with('%') {
            let weight = parse_opacity_value(first_tok)?;
            let (c1, _, _) = eval_color_expr_depth(after_tok, true, depth + 1)?;
            let (c2, _, _) = eval_color_expr_depth(rhs_raw, true, depth + 1)?;
            return Some(c1.mix(c2, weight));
        }
    }

    // Check for `<c1> <weight>` (`mix red 30% and blue`)
    if let Some((before_tok, last_tok)) = split_last_top_level_whitespace(lhs_raw) {
        if last_tok.ends_with('%') {
            let weight = parse_opacity_value(last_tok)?;
            let (c1, _, _) = eval_color_expr_depth(before_tok, true, depth + 1)?;
            let (c2, _, _) = eval_color_expr_depth(rhs_raw, true, depth + 1)?;
            return Some(c1.mix(c2, weight));
        }
    }

    // Default 50/50 mix (`mix red and blue`)
    let (c1, _, _) = eval_color_expr_depth(lhs_raw, true, depth + 1)?;
    let (c2, _, _) = eval_color_expr_depth(rhs_raw, true, depth + 1)?;
    Some(c1.mix(c2, 0.5))
}

fn eval_mix_call(inner: &str, depth: usize) -> Option<RgbaColor> {
    let args = split_top_level_commas(inner)?;
    match args.as_slice() {
        [a, b] => {
            let (c1, _, _) = eval_color_expr_depth(a, true, depth + 1)?;
            let (c2, _, _) = eval_color_expr_depth(b, true, depth + 1)?;
            Some(c1.mix(c2, 0.5))
        }
        [a, b, c] => {
            if let Some(weight) = parse_opacity_value(a) {
                let (c1, _, _) = eval_color_expr_depth(b, true, depth + 1)?;
                let (c2, _, _) = eval_color_expr_depth(c, true, depth + 1)?;
                Some(c1.mix(c2, weight))
            } else {
                let weight = parse_opacity_value(c)?;
                let (c1, _, _) = eval_color_expr_depth(a, true, depth + 1)?;
                let (c2, _, _) = eval_color_expr_depth(b, true, depth + 1)?;
                Some(c1.mix(c2, weight))
            }
        }
        _ => None,
    }
}

fn strip_call_case_insensitive<'a>(input: &'a str, name: &str) -> Option<&'a str> {
    let bytes = input.as_bytes();
    if bytes.len() < name.len() + 2 {
        return None;
    }
    if !input.get(..name.len())?.eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = &input[name.len()..];
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    // Ensure balanced parens inside call so `invert(a) + invert(b)` does not misparse.
    let mut depth = 0usize;
    for ch in inner.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    (depth == 0).then_some(inner.trim())
}

fn find_top_level(haystack: &str, needle: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, ch) in haystack.char_indices() {
        if depth == 0 && haystack[idx..].starts_with(needle) {
            return Some(idx);
        }
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    None
}

fn rfind_top_level(haystack: &str, needle: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut found = None;
    for (idx, ch) in haystack.char_indices() {
        if depth == 0 && haystack[idx..].starts_with(needle) {
            found = Some(idx);
        }
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    found
}

fn split_first_top_level_whitespace(input: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            c if c.is_whitespace() && depth == 0 => {
                let lhs = input[..idx].trim();
                let rhs = input[idx..].trim();
                if !lhs.is_empty() && !rhs.is_empty() {
                    return Some((lhs, rhs));
                }
            }
            _ => {}
        }
    }
    None
}

fn split_last_top_level_whitespace(input: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    let mut last = None;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            c if c.is_whitespace() && depth == 0 => last = Some(idx),
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let idx = last?;
    let lhs = input[..idx].trim();
    let rhs = input[idx..].trim();
    (!lhs.is_empty() && !rhs.is_empty()).then_some((lhs, rhs))
}

fn split_top_level_commas(input: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                let part = input[start..idx].trim();
                if part.is_empty() {
                    return None;
                }
                parts.push(part);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let tail = input[start..].trim();
    if tail.is_empty() {
        return None;
    }
    parts.push(tail);
    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_between_hex_rgb_and_hsl() {
        assert_eq!(calculate("#ff5733").as_deref(), Some("rgb(255, 87, 51)"));
        assert_eq!(calculate("#f53").as_deref(), Some("rgb(255, 85, 51)"));
        assert_eq!(calculate("#f538").as_deref(), Some("rgba(255, 85, 51, 0.53)"));
        assert_eq!(calculate("#FF5733 to hsl").as_deref(), Some("hsl(11, 100%, 60%)"));
        assert_eq!(calculate("#f53 as hex").as_deref(), Some("#ff5533"));
        assert_eq!(calculate("rgb(255, 87, 51)").as_deref(), Some("#ff5733"));
        assert_eq!(calculate("rgb(255 87 51) in hsl").as_deref(), Some("hsl(11, 100%, 60%)"));
        assert_eq!(calculate("hsl(11, 100%, 60%)").as_deref(), Some("#ff5833"));
        assert_eq!(calculate("hsl(11deg, 100%, 60%) to rgb").as_deref(), Some("rgb(255, 88, 51)"));
        assert_eq!(calculate("hsl(0, 100%, 50%)").as_deref(), Some("#ff0000"));
        assert_eq!(calculate("rgba(255, 87, 51, 0.5) to hex").as_deref(), Some("#ff573380"));
        assert_eq!(calculate("#ff573380 to rgb").as_deref(), Some("rgba(255, 87, 51, 0.5)"));
        assert_eq!(crate::calculator_entry("#ff5733").unwrap().target, "rgb(255, 87, 51)");
        assert_eq!(
            crate::calculator_entry("= rgb(255, 87, 51) to hsl").unwrap().target,
            "hsl(11, 100%, 60%)"
        );
        assert_eq!(crate::calculator_entry("hsl(0, 100%, 50%)").unwrap().target, "#ff0000");
    }

    #[test]
    fn supports_advanced_color_spaces_named_colors_and_apple_targets() {
        // CSS Color 4 named colors
        assert_eq!(calculate("tomato to hex").as_deref(), Some("#ff6347"));
        assert_eq!(calculate("rebeccapurple to rgb").as_deref(), Some("rgb(102, 51, 153)"));
        assert_eq!(calculate("cornflowerblue in hex").as_deref(), Some("#6495ed"));

        // HWB, HSV/HSB, CMYK, sRGB
        assert_eq!(calculate("hwb(0 0% 0%)").as_deref(), Some("#ff0000"));
        assert_eq!(calculate("#ff0000 to hwb").as_deref(), Some("hwb(0 0% 0%)"));
        assert_eq!(calculate("hsv(120, 100%, 100%)").as_deref(), Some("#00ff00"));
        assert_eq!(calculate("hsb(240, 100%, 100%)").as_deref(), Some("#0000ff"));
        assert_eq!(calculate("#00ff00 to hsv").as_deref(), Some("hsv(120, 100%, 100%)"));
        assert_eq!(calculate("#0000ff to hsb").as_deref(), Some("hsb(240, 100%, 100%)"));
        assert_eq!(calculate("cmyk(0%, 100%, 100%, 0%)").as_deref(), Some("#ff0000"));
        assert_eq!(calculate("#ff0000 to cmyk").as_deref(), Some("cmyk(0%, 100%, 100%, 0%)"));
        assert_eq!(calculate("color(srgb 1 0 0.5)").as_deref(), Some("#ff0080"));
        assert_eq!(calculate("#ff0000 to srgb").as_deref(), Some("color(srgb 1 0 0)"));

        // OKLab / OKLCH / Lab / LCH round-trips
        let oklab = calculate("#ff0000 to oklab").unwrap();
        assert!(oklab.starts_with("oklab(0.628 "), "{oklab}");
        assert_eq!(calculate(&oklab).as_deref(), Some("#ff0000"));

        let oklch = calculate("#ff0000 to oklch").unwrap();
        assert!(oklch.starts_with("oklch(0.628 0.2577 29.23)"), "{oklch}");
        assert_eq!(calculate(&oklch).as_deref(), Some("#ff0000"));

        let lab = calculate("#ff0000 to lab").unwrap();
        assert!(lab.starts_with("lab(54.29% "), "{lab}");
        assert_eq!(calculate(&lab).as_deref(), Some("#ff0000"));

        let lch = calculate("#ff0000 to lch").unwrap();
        assert!(lch.starts_with("lch(54.29% "), "{lch}");
        assert_eq!(calculate(&lch).as_deref(), Some("#ff0000"));

        // NSColor / UIColor / SwiftUI target formats
        assert_eq!(
            calculate("#ff5733 to nscolor").as_deref(),
            Some("NSColor(red: 1.000, green: 0.341, blue: 0.200, alpha: 1.000)")
        );
        assert_eq!(
            calculate("#ff5733 to uicolor").as_deref(),
            Some("UIColor(red: 1.000, green: 0.341, blue: 0.200, alpha: 1.000)")
        );
        assert_eq!(
            calculate("tomato to swiftui").as_deref(),
            Some("Color(red: 1.000, green: 0.388, blue: 0.278)")
        );
    }

    #[test]
    fn supports_opacity_invert_complement_mix_and_wcag_contrast() {
        assert_eq!(calculate("tomato at 50%").as_deref(), Some("#ff634780"));
        assert_eq!(
            calculate("tomato at 50% to rgb").as_deref(),
            Some("rgba(255, 99, 71, 0.5)")
        );
        assert_eq!(calculate("invert #000000").as_deref(), Some("#ffffff"));
        assert_eq!(calculate("invert #ff0000").as_deref(), Some("#00ffff"));
        assert_eq!(calculate("invert white to rgb").as_deref(), Some("rgb(0, 0, 0)"));
        assert_eq!(calculate("complement red").as_deref(), Some("#00ffff"));
        assert_eq!(
            calculate("complement red to hsl").as_deref(),
            Some("hsl(180, 100%, 50%)")
        );
        assert_eq!(calculate("mix 30% red and blue").as_deref(), Some("#4d00b3"));
        assert_eq!(calculate("mix red and blue").as_deref(), Some("#800080"));
        assert_eq!(
            calculate("mix 30% red and blue to rgb").as_deref(),
            Some("rgb(77, 0, 179)")
        );
        assert_eq!(calculate("mix(red, blue, 50%)").as_deref(), Some("#800080"));

        // WCAG 2.1 contrast ratio + rating tiers
        assert_eq!(calculate("contrast #fff #000").as_deref(), Some("21:1 (AAA)"));
        assert_eq!(calculate("#fff vs #000").as_deref(), Some("21:1 (AAA)"));
        assert_eq!(calculate("white vs black").as_deref(), Some("21:1 (AAA)"));
        assert_eq!(calculate("contrast #767676 #ffffff").as_deref(), Some("4.54:1 (AA)"));
        assert_eq!(calculate("#949494 vs #ffffff").as_deref(), Some("3.03:1 (AA Large)"));
        assert_eq!(calculate("contrast #cccccc #ffffff").as_deref(), Some("1.61:1 (Fail)"));
        assert_eq!(
            calculate("contrast rgb(255, 255, 255) rgb(0, 0, 0)").as_deref(),
            Some("21:1 (AAA)")
        );
    }

    #[test]
    fn rejects_invalid_colors_and_unrelated_queries() {
        for bad in [
            "#12",
            "#12345",
            "#zzzzzz",
            "#ff5733 + 1",
            "rgb(300, 0, 0)",
            "rgba(0, 0, 0, 1.5)",
            "rgb(10, 20)",
            "hsl(0, 120%, 50%)",
            "1Password",
            "ff5733",
            "red",
            "orange",
            "tomato at 150%",
            "mix 150% red and blue",
            "contrast #fff notacolor",
        ] {
            assert_eq!(calculate(bad), None, "{bad}");
        }
    }
}
