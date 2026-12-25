use num_bigint::{BigInt, Sign};
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

#[derive(Clone, Debug, PartialEq)]
enum Token { Number(BigRational), Currency(&'static str), Word(String), Op(char), Left, Right }

fn checked(v: BigRational) -> Option<BigRational> {
    decimal_value(v)
}

/// Observed decimal domain: a 96-bit coefficient, scale 0–28, ties to even.
pub(crate) fn decimal_value(value: BigRational) -> Option<BigRational> {
    if value.numer().bits() > 4096 || value.denom().bits() > 4096 { return None; }
    if value.is_integer() { return (value.numer().bits() <= 96).then_some(value); }
    for places in (0..=28).rev() {
        let scale = BigInt::from(10).pow(places);
        let scaled = value.abs() * BigRational::from_integer(scale.clone());
        let mut coefficient = scaled.to_integer();
        let remainder = scaled.numer() % scaled.denom();
        let twice = remainder * 2;
        if twice > *scaled.denom() || (twice == *scaled.denom() && &coefficient % 2 != BigInt::zero()) { coefficient += 1; }
        if coefficient.bits() <= 96 {
            if value.is_negative() { coefficient = -coefficient; }
            return Some(BigRational::new(coefficient, scale));
        }
    }
    None
}

pub(crate) fn integer_power(base: &BigRational, exponent: i32) -> Option<BigRational> {
    let magnitude = u64::from(exponent.unsigned_abs());
    if magnitude > 1024 || (base.is_zero() && exponent < 0)
        || base.numer().bits().saturating_mul(magnitude) > 4096
        || base.denom().bits().saturating_mul(magnitude) > 4096 { return None; }
    Some(base.pow(exponent))
}

pub(crate) fn number(raw: &str) -> Option<BigRational> {
    let (mantissa, exp) = match raw.find(['e', 'E']) {
        Some(i) => (&raw[..i], raw[i + 1..].parse::<i32>().ok()?),
        None => (raw, 0),
    };
    if exp.unsigned_abs() > 1000 { return None; }
    let mut parts = mantissa.split('.');
    let whole = parts.next()?;
    let fraction = parts.next().unwrap_or("");
    if parts.next().is_some() || (whole.is_empty() && fraction.is_empty()) || !fraction.bytes().all(|c| c.is_ascii_digit()) { return None; }
    if whole.contains(',') {
        let groups: Vec<_> = whole.split(',').collect();
        if groups[0].is_empty() || groups[0].len() > 3 || groups.iter().skip(1).any(|g| g.len() != 3) || groups.iter().any(|g| !g.bytes().all(|c| c.is_ascii_digit())) { return None; }
    } else if !whole.bytes().all(|c| c.is_ascii_digit()) { return None; }
    let digits = format!("{}{}", whole.replace(',', ""), fraction);
    let n = BigInt::parse_bytes(digits.as_bytes(), 10)?;
    let scale = fraction.len() as i32 - exp;
    let power = BigInt::from(10).pow(scale.unsigned_abs());
    let value = if scale >= 0 { BigRational::new(n, power) } else { BigRational::from_integer(n * power) };
    (value.numer().bits() <= 4096 && value.denom().bits() <= 4096).then_some(value)
}

fn lex(input: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let c = input[i..].chars().next()?;
        if c.is_whitespace() { i += c.len_utf8(); continue; }
        if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < input.len() && matches!(input.as_bytes()[i], b'0'..=b'9' | b'.' | b',') { i += 1; }
            if i + 1 < input.len() && matches!(input.as_bytes()[i], b'e' | b'E') && (input.as_bytes()[i + 1].is_ascii_digit() || matches!(input.as_bytes()[i + 1], b'+' | b'-')) {
                i += 1;
                if i < input.len() && matches!(input.as_bytes()[i], b'+' | b'-') { i += 1; }
                while i < input.len() && input.as_bytes()[i].is_ascii_digit() { i += 1; }
            }
            tokens.push(Token::Number(checked(number(&input[start..i])?)?));
        } else if c.is_ascii_alphabetic() {
            let start = i;
            while i < input.len() && input.as_bytes()[i].is_ascii_alphabetic() { i += 1; }
            let word = input[start..i].to_ascii_lowercase();
            tokens.push(match word.as_str() { "usd" => Token::Currency("$"), "eur" => Token::Currency("€"), "gbp" => Token::Currency("£"), "jpy" => Token::Currency("¥"), "split" | "of" | "off" | "tip" | "on" | "vat" | "in" | "decrease" | "from" => Token::Word(word), _ => return None });
        } else {
            i += c.len_utf8();
            tokens.push(match c { '$' => Token::Currency("$"), '€' => Token::Currency("€"), '£' => Token::Currency("£"), '¥' => Token::Currency("¥"), '+' | '-' | '*' | '/' | '%' | '^' => Token::Op(c), '(' => Token::Left, ')' => Token::Right, _ => return None });
        }
        if tokens.len() > 256 { return None; }
    }
    Some(tokens)
}

struct Parser { tokens: Vec<Token>, pos: usize, currency: Option<&'static str>, split: bool, phrase: bool, postfix: bool }
impl Parser {
    fn word(&mut self, s: &str) -> bool {
        if matches!(self.tokens.get(self.pos), Some(Token::Word(w)) if w == s) { self.pos += 1; true } else { false }
    }
    fn marker(&mut self) -> Option<bool> {
        if let Some(Token::Currency(c)) = self.tokens.get(self.pos) {
            if self.currency.is_some_and(|old| old != *c) { return None; }
            self.currency = Some(*c); self.pos += 1; Some(true)
        } else { Some(false) }
    }
    fn expr(&mut self, min: u8, depth: usize) -> Option<(BigRational, bool, bool)> {
        if depth > 32 { return None; }
        let prefix = self.marker()?;
        let (mut left, mut money, mut percent) = match self.tokens.get(self.pos)?.clone() {
            Token::Number(n) => { self.pos += 1; (n, false, false) },
            Token::Op(op @ ('+' | '-')) => { self.pos += 1; let (n, money, percent) = self.expr(25, depth + 1)?; (if op == '-' { -n } else { n }, money, percent) },
            Token::Left => { self.pos += 1; let n = self.expr(0, depth + 1)?; if self.tokens.get(self.pos) != Some(&Token::Right) { return None; } self.pos += 1; n },
            _ => return None,
        };
        let suffix = self.marker()?;
        if (prefix && suffix) || (money && (prefix || suffix)) { return None; }
        money |= prefix || suffix;
        while let Some(token) = self.tokens.get(self.pos).cloned() {
            if let Token::Word(kind) = &token {
                if ["off", "tip", "vat", "decrease"].contains(&kind.as_str()) && (kind != "off" || percent) {
                    if 20 < min { break; }
                    if !percent || money { return None; }
                    self.phrase = true;
                    self.pos += 1;
                    match kind.as_str() { "tip" if !self.word("on") => return None, "vat" if !self.word("in") => return None, "decrease" if !self.word("from") => return None, _ => {} }
                    let (amount, amount_money, _) = self.expr(0, depth + 1)?;
                    money = amount_money;
                    let portion = checked(amount.clone() * left.clone())?;
                    left = checked(match kind.as_str() { "off" | "decrease" => amount - portion, "tip" => amount + portion, "vat" => { let d = BigRational::from_integer(1.into()) + left.clone(); if d.is_zero() { return None; } amount * left.clone() / d }, _ => return None })?;
                    percent = false;
                    continue;
                }
            }
            if token == Token::Op('%') && !matches!(self.tokens.get(self.pos + 1), Some(Token::Number(_) | Token::Currency(_) | Token::Left)) {
                if 40 < min { break; }
                if money { return None; }
                self.pos += 1;
                self.postfix = true;
                if !percent { left = checked(left / BigRational::from_integer(100.into()))?; }
                percent = true;
                continue;
            }
            let (op, bp) = match token { Token::Op(c @ ('+' | '-')) => (c, 10), Token::Op(c @ ('*' | '/' | '%')) => (c, 20), Token::Op('^') => ('^', 30), Token::Word(ref w) if w == "split" => ('s', 1), Token::Word(ref w) if w == "of" => ('o', 1), Token::Word(ref w) if w == "off" => ('r', 1), _ => break };
            if bp < min { break; }
            if op == 'o' && self.tokens.get(self.pos - 1) != Some(&Token::Op('%')) { return None; }
            if op == 'r' && (!self.postfix || money || !matches!(self.tokens.get(self.pos - 1), Some(Token::Op('%') | Token::Right))) { return None; }
            self.pos += 1;
            if matches!(op, 'o' | 'r') { self.phrase = true; }
            if op == 's' { self.split = true; }
            let (mut right, right_money, right_percent) = self.expr(if op == 's' { 20 } else if matches!(op, 'o' | 'r') { 0 } else if op == '^' { bp } else { bp + 1 }, depth + 1)?;
            if (matches!(op, '/' | 's' | '%' | '^') && right_money) || (op == '*' && money && right_money) || (op == '^' && money) { return None; }
            if matches!(op, '+' | '-') && right_percent && !percent { right = checked(left.clone() * right)?; }
            money = op != 'r' && (money || right_money);
            // Direct rates add relatively; multiplication and division retain only observed percent types.
            percent = match op { '+' | '-' | '*' => percent && right_percent, '/' => percent && !right_percent, 'r' => true, _ => false };
            left = checked(match op {
                '+' => left + right, '-' => left - right, '*' | 'o' => left * right,
                '/' | 's' | 'r' if !right.is_zero() => left / right,
                '%' if !right.is_zero() => { let q = (&left / &right).floor(); left - right * q },
                '^' => { if !right.is_integer() { return None; } integer_power(&left, right.to_integer().to_i32()?)? },
                _ => return None,
            })?;
        }
        Some((left, money, percent))
    }
}

pub(crate) fn calculate(expression: &str) -> Option<String> {
    calculate_inner(expression, false)
        .or_else(|| try_eval_space_separated_currency_sum(expression))
}

fn parse_standalone_money_token(token: &str) -> Option<(BigRational, &'static str)> {
    let symbol_for_code = |code: &str| match code {
        "usd" => Some("$"),
        "eur" => Some("€"),
        "gbp" => Some("£"),
        "jpy" => Some("¥"),
        _ => None,
    };
    let (num_part, symbol) = if let Some(rest) = token.strip_prefix('$') {
        (rest, "$")
    } else if let Some(rest) = token.strip_prefix('€') {
        (rest, "€")
    } else if let Some(rest) = token.strip_prefix('£') {
        (rest, "£")
    } else if let Some(rest) = token.strip_prefix('¥') {
        (rest, "¥")
    } else if let Some(rest) = token.strip_suffix('$') {
        (rest, "$")
    } else if let Some(rest) = token.strip_suffix('€') {
        (rest, "€")
    } else if let Some(rest) = token.strip_suffix('£') {
        (rest, "£")
    } else if let Some(rest) = token.strip_suffix('¥') {
        (rest, "¥")
    } else if token.len() > 3 && token.is_ascii() {
        let head = token[..3].to_ascii_lowercase();
        let tail = token[token.len() - 3..].to_ascii_lowercase();
        if let Some(sym) = symbol_for_code(&head) {
            (&token[3..], sym)
        } else {
            let sym = symbol_for_code(&tail)?;
            (&token[..token.len() - 3], sym)
        }
    } else {
        return None;
    };
    if num_part.is_empty()
        || !num_part
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b','))
    {
        return None;
    }
    Some((checked(number(num_part)?)?, symbol))
}

pub(crate) fn try_eval_space_separated_currency_sum(expression: &str) -> Option<String> {
    if expression.len() > 512 {
        return None;
    }
    let tokens: Vec<&str> = expression.split_whitespace().collect();
    if !(2..=128).contains(&tokens.len()) {
        return None;
    }
    let mut sum = BigRational::zero();
    let mut currency: Option<&'static str> = None;
    for token in tokens {
        let (amount, sym) = parse_standalone_money_token(token)?;
        if let Some(prev) = currency {
            if prev != sym {
                return None;
            }
        } else {
            currency = Some(sym);
        }
        sum = checked(sum + amount)?;
    }
    format_currency(&sum, currency?)
}

pub(crate) fn arithmetic(expression: &str) -> Option<String> {
    calculate_inner(expression, true)
}

fn calculate_inner(expression: &str, ordinary: bool) -> Option<String> {
    if expression.len() > 512 { return None; }
    let tokens = lex(expression)?;
    let mut parser = Parser { tokens, pos: 0, currency: None, split: false, phrase: false, postfix: false };
    let (value, money, percent) = parser.expr(0, 0)?;
    if parser.pos != parser.tokens.len() || (!ordinary && parser.currency.is_none() && !parser.split && !parser.phrase && !parser.postfix) { return None; }
    if let Some(symbol) = parser.currency.filter(|_| money) {
        format_currency(&value, symbol)
    } else {
        let value = if percent { value * BigRational::from_integer(100.into()) } else { value };
        let number = value.to_f64().filter(|n| n.is_finite())?;
        if ordinary || parser.phrase || parser.postfix {
            let grouped = if percent { format_percentage(&value)? } else { format_number(&value)? };
            Some(if percent { format!("{grouped}%") } else { grouped })
        } else { Some(crate::format_conversion(number)) }
    }
}

pub(crate) fn format_number(value: &BigRational) -> Option<String> {
    let value = decimal_value(value.clone())?;
    format_number_display(&value, -9)
}

pub(crate) fn format_specialized_unit(value: &BigRational) -> Option<String> {
    let value = decimal_value(value.clone())?;
    // Native abbreviates through 100P inclusive, then uses scientific notation based on the output value.
    if value.abs() > BigRational::from_integer(BigInt::from(10).pow(17)) {
        let ten = BigRational::from_integer(10.into());
        let mut scaled = value.clone();
        let mut exponent = 0;
        while scaled.abs() >= ten { scaled /= &ten; exponent += 1; }
        let mut text = trimmed_decimal(&scaled);
        if text.trim_start_matches('-') == "10" {
            exponent += 1;
            text = if value.is_negative() { "-1" } else { "1" }.into();
        }
        return Some(format!("{text}e{exponent}"));
    }
    format_number_display(&value, -7)
}

pub(crate) fn format_percentage(points: &BigRational) -> Option<String> {
    if decimal_value(points.clone()).is_some() { grouped(&trimmed_decimal(points)) }
    else { format_number_display(points, -9) }
}

fn format_number_display(value: &BigRational, scientific_exponent: i32) -> Option<String> {
    if value.is_zero() { return Some("0".into()); }
    let abs = value.abs();
    let mut exponent: i32 = 0;
    let mut mantissa = abs.clone();
    let ten = BigRational::from_integer(10.into());
    let one = BigRational::from_integer(1.into());
    while mantissa >= ten { mantissa /= &ten; exponent += 1; }
    while mantissa < one { mantissa *= &ten; exponent -= 1; }
    if exponent <= scientific_exponent || exponent >= 12 {
        let mut suffix_power = if (12..18).contains(&exponent) { exponent / 3 * 3 } else { exponent };
        let scale = BigRational::from_integer(BigInt::from(10).pow(suffix_power.unsigned_abs()));
        let scaled = if suffix_power >= 0 { value / scale } else { value * scale };
        let mut text = trimmed_decimal(&scaled);
        let carry = if matches!(suffix_power, 12 | 15) { "1000" } else { "10" };
        if text.trim_start_matches('-') == carry {
            suffix_power += if matches!(suffix_power, 12 | 15) { 3 } else { 1 };
            text = if value.is_negative() { "-1" } else { "1" }.into();
        }
        return Some(match suffix_power { 12 => format!("{text}T"), 15 => format!("{text}P"), _ => format!("{text}e{suffix_power}") });
    }
    let text = trimmed_decimal(value);
    // Rounding can cross the abbreviation threshold.
    if text == "1000000000000" { return Some("1T".into()); }
    if text == "-1000000000000" { return Some("-1T".into()); }
    grouped(&text)
}

fn trimmed_decimal(value: &BigRational) -> String {
    decimal(value, 10).trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn decimal(value: &BigRational, places: u32) -> String {
    let scale = BigInt::from(10).pow(places);
    let scaled = value.abs() * BigRational::from_integer(scale.clone());
    let (n, d) = (scaled.numer(), scaled.denom());
    let mut rounded = n / d;
    if (n % d) * 2 >= *d { rounded += 1; }
    let sign = if value.is_negative() && rounded.sign() != Sign::NoSign { "-" } else { "" };
    let whole = &rounded / &scale;
    if places == 0 { format!("{sign}{whole}") }
    else { format!("{sign}{whole}.{:0width$}", (&rounded % scale), width = places as usize) }
}

fn grouped(text: &str) -> Option<String> {
    use writeable::Writeable;
    thread_local! {
        static FORMATTER: Option<icu_decimal::DecimalFormatter> =
            icu_decimal::DecimalFormatter::try_new(
                icu_locale::locale!("en-US").into(),
                Default::default(),
            )
            .ok();
    }
    let decimal: icu_decimal::input::Decimal = text.parse().ok()?;
    // shortcut: en-US grouping until calculator locale behavior is verified.
    FORMATTER.with(|formatter| {
        formatter
            .as_ref()
            .map(|f| f.format(&decimal).write_to_string().into_owned())
    })
}

fn format_currency(value: &BigRational, symbol: &str) -> Option<String> {
    let rounded = decimal(value, if symbol == "¥" { 0 } else { 2 });
    let text = if !value.is_zero() && matches!(rounded.as_str(), "0" | "0.00") {
        format_number_display(value, -7)?
    } else { grouped(&rounded)? };
    Some(if let Some(unsigned) = text.strip_prefix('-') { format!("-{symbol}{unsigned}") } else { format!("{symbol}{text}") })
}

#[cfg(test)]
mod tests {
    use super::calculate;
    #[test]
    fn money_and_split_exact_arithmetic() {
        for (query, expected) in [("$1 split 8", "$0.13"), ("$1.005 split 1", "$1.01"), ("$2.675 split 1", "$2.68"), ("5% tip on $0.10 split 2", "$0.05"), ("$9007199254740993 split 1", "$9,007,199,254,740,993.00"), ("25% off $40 + $20", "$45.00"), ("25% off $60 split 3+2", "$16.50"), ("$60 split 1+2", "$62.00"), ("$60 split (1+2)", "$20.00"), ("10+5% tip on $80", "$94.00"), ("(10+5)% tip on $80", "$92.00"), ("-1.005 USD split 1", "-$1.01"), ("¥1 split 2", "¥1"), ("$1,200 split 2", "$600.00"), ("2 split 4", "0.5"), ("($40+$20)", "$60.00"), ("60 USD", "$60.00")] { assert_eq!(calculate(query).as_deref(), Some(expected), "{query}"); }
        for (query, expected) in [("$60 split 2*3", "$10.00"), ("2+3 split 5", "1"), ("($60 split 2)*3", "$90.00"), ("20% off $40*2", "$64.00"), ("15% tip on $80 split 2+1", "$47.15"), ("10% of $2+3", "$0.50"), ("(2*10% off $80)+1", "1.0025")] { assert_eq!(calculate(query).as_deref(), Some(expected), "{query}"); }
        for query in ["$1 split 0", "$1 + €2", "$1,20", "$1e9999", "$1 split 2 extra", "$1/0", "$1 ^ 1000", "1+2", "$1 split (1/0)", "$2 * $3", "$2 / $3", "$2 split $3", "$20% of 80"] { assert!(calculate(query).is_none(), "{query}"); }
    }
    #[test]
    fn rejects_oversized_and_malformed_inputs() {
        for query in ["$1,23 split 1", "$1,,000 split 1", "$1.2.3 split 1", "$1e+ split 1", "$1e1001 split 1", "$2^65 split 1", "$0^-1 split 1"] {
            assert!(calculate(query).is_none(), "{query}");
        }
        assert!(calculate(&format!("${}1 split 1", " ".repeat(512))).is_none());
        assert!(calculate(&format!("${}1{} split 1", "(".repeat(33), ")".repeat(33))).is_none());
        assert_eq!(calculate("$1,200.5e-1 split 1").as_deref(), Some("$120.05"));
        assert_eq!(calculate("1EUR split 2").as_deref(), Some("€0.50"));
        assert_eq!(calculate("USD1,728").as_deref(), Some("$1,728.00"));
        assert_eq!(calculate("EUR1,250.50 * 2").as_deref(), Some("€2,501.00"));
        assert_eq!(crate::calculator_entry("USD1,728").unwrap().title, "$1,728.00");
    }

    #[test]
    fn observed_decimal_precision_and_display_boundaries() {
        for (query, expected) in [
            ("1/3", "0.3333333333"), ("2/3", "0.6666666667"),
            ("1/30000000000", "3.3333333333e-11"), ("1/70000000000", "1.4285714286e-11"),
            ("1e-9+0", "1e-9"), ("1e-28+0", "1e-28"), ("1e-29+0", "0"),
            ("1.5e-28+0", "2e-28"), ("2.5e-28+0", "2e-28"), ("9e-29+0", "1e-28"),
            ("(1e-28/2)*10", "0"), ("(3e-28/2)*10", "2e-27"),
            ("(5e-29)*10", "0"), ("(1.0000000000000001-1)*1e16", "1"),
            ("999999999999+0", "999,999,999,999"), ("1e12+0", "1T"),
            ("1e15+0", "1P"), ("1e16+0", "10P"), ("1e18+0", "1e18"),
            ("1.234567890123e12+0", "1.2345678901T"),
            ("999999999999.99999999999+0", "1T"),
            ("9.99999999996e-10+0", "1e-9"), ("9.99999999994e-10+0", "9.9999999999e-10"),
            ("9.99999999996e-9+0", "1e-8"),
            ("99999999999.99999999999+0", "100,000,000,000"),
            ("999999999999999.9999+0", "1P"), ("999999999999999999.9999+0", "1e18"),
            ("79228162514264337593543950335+0", "7.9228162514e28"),
            ("79228162514264337593543950335+0.4", "7.9228162514e28"),
            ("79228162514264337593543950335.1+0", "7.9228162514e28"),
            ("-79228162514264337593543950335-0.1", "-7.9228162514e28"),
        ] { assert_eq!(super::arithmetic(query).as_deref(), Some(expected), "{query}"); }
        for query in ["79228162514264337593543950335+1", "79228162514264337593543950335+0.5", "79228162514264337593543950335.5+0", "-79228162514264337593543950335-0.5", "(79228162514264337593543950335+1)-1", "1e29+0", "1e-100*1e100", "0^-1", "2^1024"] {
            assert!(super::arithmetic(query).is_none(), "{query}");
        }
        assert!(super::integer_power(&super::number("9999999999999999999999999999").unwrap(), 1024).is_none());
    }

    #[test]
    fn space_separated_currency_sum_handles_same_currency_and_rejects_invalid() {
        assert_eq!(calculate("$39.42 $2,035.24").as_deref(), Some("$2,074.66"));
        assert_eq!(calculate("€10 €20.50 €4.50").as_deref(), Some("€35.00"));
        assert_eq!(calculate("¥1,000 ¥250").as_deref(), Some("¥1,250"));
        assert_eq!(calculate("USD10.25 4.75USD").as_deref(), Some("$15.00"));
        assert_eq!(
            crate::calculator_entry("$39.42 $2,035.24").unwrap().title,
            "$2,074.66"
        );
        for invalid in ["$10 €20", "$10 20", "$10", "$10 -$5", "10 20", "$1,20 $3"] {
            assert!(super::try_eval_space_separated_currency_sum(invalid).is_none(), "{invalid}");
        }
    }
}
