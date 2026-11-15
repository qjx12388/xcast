use num_bigint::{BigInt, Sign};
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

#[derive(Clone, Debug, PartialEq)]
enum Token { Number(BigRational), Currency(&'static str), Word(String), Op(char), Left, Right }

fn checked(v: BigRational) -> Option<BigRational> {
    (v.numer().bits() <= 4096 && v.denom().bits() <= 4096).then_some(v)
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
    checked(if scale >= 0 { BigRational::new(n, power) } else { BigRational::from_integer(n * power) })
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
            tokens.push(Token::Number(number(&input[start..i])?));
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
        loop {
            let Some(token) = self.tokens.get(self.pos).cloned() else { break };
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
                '%' if !right.is_zero() => { let q = (&left / &right).to_integer(); left - right * BigRational::from_integer(q) },
                '^' => { if !right.is_integer() { return None; } let n = right.to_integer().to_i32()?; if n.unsigned_abs() > 64 || (left.is_zero() && n < 0) || left.numer().bits() * u64::from(n.unsigned_abs()) > 4096 || left.denom().bits() * u64::from(n.unsigned_abs()) > 4096 { return None; } left.pow(n) },
                _ => return None,
            })?;
        }
        Some((left, money, percent))
    }
}

pub(crate) fn calculate(expression: &str) -> Option<String> {
    calculate_inner(expression, false)
}

pub(crate) fn arithmetic(expression: &str) -> Option<String> {
    calculate_inner(expression, true)
}

fn calculate_inner(expression: &str, ordinary: bool) -> Option<String> {
    if expression.len() > 512 { return None; }
    let tokens = lex(expression)?;
    let unsigned = tokens.iter().position(|token| !matches!(token, Token::Op('+' | '-')))?;
    if matches!(&tokens[unsigned..], [Token::Number(_), Token::Op('%')]) { return None; }
    let mut parser = Parser { tokens, pos: 0, currency: None, split: false, phrase: false, postfix: false };
    let (value, money, percent) = parser.expr(0, 0)?;
    if parser.pos != parser.tokens.len() || (!ordinary && parser.currency.is_none() && !parser.split && !parser.phrase && !parser.postfix) { return None; }
    if let Some(symbol) = parser.currency.filter(|_| money) {
        format_currency(&value, symbol)
    } else {
        let value = if percent { value * BigRational::from_integer(100.into()) } else { value };
        let number = value.to_f64().filter(|n| n.is_finite())?;
        if ordinary || parser.phrase || parser.postfix {
            let grouped = format_number(&value)?;
            Some(if percent { format!("{grouped}%") } else { grouped })
        } else { Some(crate::format_conversion(number)) }
    }
}

pub(crate) fn format_number(value: &BigRational) -> Option<String> {
    let number = value.to_f64().filter(|n| n.is_finite())?;
    // shortcut: tiny-value display retains the existing formatter until native precision is measured.
    let text = if number != 0. && number.abs() < 1e-9 { crate::format_conversion(number) }
        else { decimal(value, 10).trim_end_matches('0').trim_end_matches('.').to_owned() };
    grouped(&text)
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
    let decimal: icu_decimal::input::Decimal = text.parse().ok()?;
    // shortcut: en-US grouping until calculator locale behavior is verified.
    let formatter = icu_decimal::DecimalFormatter::try_new(icu_locale::locale!("en-US").into(), Default::default()).ok()?;
    Some(formatter.format(&decimal).write_to_string().into_owned())
}

fn format_currency(value: &BigRational, symbol: &str) -> Option<String> {
    let text = grouped(&decimal(value, if symbol == "¥" { 0 } else { 2 }))?;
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
    }
}
