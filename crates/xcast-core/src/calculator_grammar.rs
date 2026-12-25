use std::borrow::Cow;

/// Normalize numeric commas in expressions already identified as calculator input.
/// Returns `None` for malformed numeric grouping or excessive input/nesting.
pub(crate) fn normalize_commas(input: &str) -> Option<Cow<'_, str>> {
    if input.len() > 512 { return None; }
    if !input
        .bytes()
        .any(|b| matches!(b, b',' | b'(' | b')' | b'"'))
    {
        return Some(Cow::Borrowed(input));
    }
    #[derive(Clone, Copy)]
    enum Context { Number, List, Opaque }
    let mut stack = vec![Context::Number];
    let mut output = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    let mut word = String::new();
    let mut word_start = 0;
    let mut word_spaced = false;
    let mut quoted = false;
    let mut escaped = false;
    while let Some((start, ch)) = chars.next() {
        if quoted {
            output.push(ch);
            if escaped { escaped = false; } else if ch == '\\' { escaped = true; } else if ch == '"' { quoted = false; }
            continue;
        }
        if ch == '"' {
            // Treat `"` immediately following a digit (and not followed by alphanumeric text)
            // as an inch unit quote (`35"`, `5'10" to cm`) rather than a string literal delimiter.
            let is_inch_quote = output.as_bytes().last().is_some_and(u8::is_ascii_digit)
                && !chars
                    .peek()
                    .is_some_and(|(_, next)| next.is_alphanumeric() || *next == '"');
            if is_inch_quote {
                output.push(ch);
                word.clear();
                continue;
            }
            quoted = true;
            output.push(ch);
            word.clear();
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' || ((ch.is_ascii_digit() || ch == ':') && !word.is_empty()) {
            if word_spaced { word.clear(); word_spaced = false; }
            if word.is_empty() { word_start = output.len(); }
            word.push(ch);
            output.push(ch);
            continue;
        }
        if ch == '(' {
            if stack.len() > 32 { return None; }
            let lower = word.to_ascii_lowercase();
            let known = matches!(lower.as_str(), "sum" | "average" | "avg" | "min" | "max" | "gcd" | "round" | "sqrt" | "cbrt" | "abs" | "floor" | "ceil" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" | "exp" | "log" | "log10" | "log2" | "ln");
            if known && !matches!(stack.last(), Some(Context::Opaque)) {
                output.replace_range(word_start..word_start + word.len(), &lower);
            }
            let context = if matches!(stack.last(), Some(Context::Opaque)) { Context::Opaque }
                else if word.is_empty() { Context::Number }
                else if matches!(lower.as_str(), "sum" | "average" | "avg" | "min" | "max" | "gcd" | "round") { Context::List }
                else if matches!(lower.as_str(), "sqrt" | "cbrt" | "abs" | "floor" | "ceil" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" | "exp" | "log" | "log10" | "log2" | "ln") { Context::Number }
                else { Context::Opaque };
            stack.push(context); output.push(ch); word.clear(); continue;
        }
        if ch == ')' {
            if stack.len() == 1 { return None; }
            stack.pop(); output.push(ch); word.clear(); continue;
        }
        if ch.is_ascii_digit() && word.is_empty() && !matches!(stack.last(), Some(Context::Opaque | Context::List)) {
            // Base-prefixed literals must reach their existing parser unchanged.
            if ch == '0' && matches!(chars.peek(), Some((_, 'x' | 'X' | 'b' | 'B' | 'o' | 'O'))) {
                output.push(ch); word.clear(); continue;
            }
            let mut end = start + 1;
            while let Some(&(i, next)) = chars.peek() {
                if next.is_ascii_digit() || next == '.' || (next == ',' && input.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit)) {
                    chars.next(); end = i + next.len_utf8();
                } else { break; }
            }
            let number = &input[start..end];
            if number.contains(',') {
                let parts: Vec<_> = number.split(',').collect();
                let first = parts[0];
                let grouped = (1..=3).contains(&first.len()) && !first.contains('.') && parts[1..].iter().all(|part| {
                    let mut fields = part.split('.');
                    let integer = fields.next().unwrap_or("");
                    integer.len() == 3 && integer.bytes().all(|b| b.is_ascii_digit()) && fields.next().is_none_or(|fraction| !fraction.is_empty() && fraction.bytes().all(|b| b.is_ascii_digit())) && fields.next().is_none()
                });
                if grouped {
                    if parts[..parts.len()-1].iter().any(|part| part.contains('.')) { return None; }
                    output.extend(number.chars().filter(|&c| c != ','));
                } else if parts.len() == 2 && !number.contains('.') {
                    output.push_str(first); output.push('.'); output.push_str(parts[1]);
                } else { return None; }
            } else { output.push_str(number); }
            word.clear(); continue;
        }
        output.push(ch);
        if ch.is_whitespace() { word_spaced = !word.is_empty(); } else { word.clear(); word_spaced = false; }
    }
    if quoted || stack.len() != 1 { return None; }
    Some(Cow::Owned(output))
}

#[cfg(test)]
mod tests {
    use super::normalize_commas;
    #[test]
    fn native_comma_contexts() {
        for (input, expected) in [
            ("1,234+1", "1234+1"), ("1,2+1", "1.2+1"), ("1,234,567.89+1", "1234567.89+1"),
            ("1234,567+1", "1234.567+1"), ("1,2345+1", "1.2345+1"),
            ("Sin(1,2)", "sin(1.2)"), ("SIN (1,2)", "sin (1.2)"),
            ("SUM(1,2)", "sum(1,2)"), ("Round(1,2)", "round(1,2)"),
            ("math::SIN(1,2)", "math::SIN(1,2)"), ("sin(\"SIN(1,2)\")", "sin(\"SIN(1,2)\")"),
            ("sin(1e1,2)", "sin(1e1,2)"), ("1e1,2+1", "1e1,2+1"),
            ("log10(1,2)", "log10(1.2)"), ("sin(1,2)", "sin(1.2)"), ("sin(1,234)", "sin(1234)"),
            ("sum(1,234,2)", "sum(1,234,2)"), ("sum((1,2),3)", "sum((1.2),3)"),
            ("sum(sin(1,2),3)", "sum(sin(1.2),3)"), ("sin(sum(1,2))", "sin(sum(1,2))"),
            ("round((1,2),2)", "round((1.2),2)"), ("foo(1,234)", "foo(1,234)"),
            ("len(\"1,234\")", "len(\"1,234\")"), ("0x1,234+1", "0x1,234+1"),
            ("math::sqrt(1,2)", "math::sqrt(1,2)"), ("s in(1,2)", "s in(1,2)"),
            ("math::sqrt(sin(1,2),sum((1,234),2))", "math::sqrt(sin(1,2),sum((1,234),2))"),
            ("sum(math::sqrt(1,2),sin(1,2))", "sum(math::sqrt(1,2),sin(1.2))"),
            ("sin(math::sqrt(1,2))+1,2", "sin(math::sqrt(1,2))+1.2"),
        ] { assert_eq!(normalize_commas(input).as_deref(), Some(expected), "{input}"); }
        for input in ["1,234,56+1", "1,2,3+1", "1,23.5+1", "1234,567,890", "1.2,3", "1,2.3"] { assert_eq!(normalize_commas(input), None, "{input}"); }
    }
    #[test]
    fn bounds() {
        assert!(normalize_commas(&"1".repeat(513)).is_none());
        assert!(normalize_commas(&format!("{}1{}", "(".repeat(33), ")".repeat(33))).is_none());
        assert!(normalize_commas(&format!("{}1{}", "(".repeat(32), ")".repeat(32))).is_some());
    }
}
