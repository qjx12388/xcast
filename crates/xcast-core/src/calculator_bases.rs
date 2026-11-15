use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{ToPrimitive, Zero};

/// Convert an explicitly requested integer base without claiming ordinary searches.
pub(crate) fn calculate(input: &str) -> Option<String> {
    if input.len() > 512 { return None; }
    if claims(input) { return arithmetic(input); }
    let words: Vec<_> = input.split_whitespace().collect();
    let (number, target) = match words.as_slice() {
        [number, "to", "hex"] => (*number, 16),
        [number, "to", "binary"] => (*number, 2),
        [number, "to", "octal"] => (*number, 8),
        [number, "to", "decimal"] => (*number, 10),
        [number, "to", "base", base] => (*number, base.parse::<u32>().ok()?),
        _ => return None,
    };
    if !(2..=36).contains(&target) { return None; }
    let (negative, unsigned) = match number.strip_prefix('-') {
        Some(number) => (true, number),
        None => (false, number),
    };
    let (digits, source) = if let Some(digits) = unsigned.strip_prefix("0x") { (digits, 16) }
        else if let Some(digits) = unsigned.strip_prefix("0b") { (digits, 2) }
        else if let Some(digits) = unsigned.strip_prefix("0o") { (digits, 8) }
        else { (unsigned, 10) };
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_hexdigit()) { return None; }
    let magnitude = BigInt::parse_bytes(digits.as_bytes(), source)?;
    if source == 10 && magnitude.bits() > 96 { return None; }
    let value = if negative { -magnitude } else { magnitude };
    // shortcut: accept signed 128-bit inputs until Raycast's exact limits are measured.
    let bounded = value.to_i128()?;
    if target == 10 {
        return crate::calculator_money::format_number(&BigRational::from_integer(value));
    }
    let result = BigInt::from(bounded as u128).to_str_radix(target).to_ascii_uppercase();
    Some(match target {
        16 => format!("0x{result}"),
        2 => format!("0b{result}"),
        8 => format!("0o{result}"),
        _ => result,
    })
}

/// Recognize base literals without claiming names such as `box`.
pub(crate) fn claims(input: &str) -> bool {
    let bytes = input.as_bytes();
    let (mut quoted, mut escaped) = (false, false);
    for (i, byte) in bytes.iter().copied().enumerate() {
        if quoted {
            if escaped { escaped = false; }
            else if byte == b'\\' { escaped = true; }
            else if byte == b'"' { quoted = false; }
        } else if byte == b'"' { quoted = true; }
        else if byte == b'0' && bytes.get(i + 1).is_some_and(|b| matches!(b, b'x' | b'b' | b'o'))
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) { return true; }
    }
    false
}

#[derive(Clone, Debug)]
enum Token { Number(BigRational, Option<u32>), Op(char), Left, Right, Comma, Function(&'static str) }

fn arithmetic(input: &str) -> Option<String> {
    let (expression, target) = if let Some((left, right)) = input.rsplit_once(" to ") {
        let target = match right {
            "hex" => 16, "binary" => 2, "octal" => 8, "decimal" => 10,
            _ => right.strip_prefix("base ")?.parse().ok()?,
        };
        if !(2..=36).contains(&target) { return None; }
        (left, Some(target))
    } else { (input, None) };
    let mut tokens = Vec::new();
    let mut i = 0;
    let bytes = expression.as_bytes();

    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() { i += 1; continue; }
        if bytes[i].is_ascii_digit() {
            let start = i;
            let base = if bytes[i..].starts_with(b"0x") { Some(16) }
                else if bytes[i..].starts_with(b"0b") { Some(2) }
                else if bytes[i..].starts_with(b"0o") { Some(8) } else { None };
            if base.is_some() {
                i += 2;
                while i < bytes.len() && bytes[i].is_ascii_alphanumeric() { i += 1; }
            } else {
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') { i += 1; }
                if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
                    i += 1;
                    if i < bytes.len() && matches!(bytes[i], b'+' | b'-') { i += 1; }
                    while i < bytes.len() && bytes[i].is_ascii_digit() { i += 1; }
                }
            }
            let digits = &expression[start + if base.is_some() { 2 } else { 0 }..i];
            let number = if let Some(base) = base {
                let number = BigInt::parse_bytes(digits.as_bytes(), base)?;
                if number.bits() > 96 { return None; }
                BigRational::from_integer(number)
            } else { crate::calculator_money::decimal_value(crate::calculator_money::number(digits)?)? };
            tokens.push(Token::Number(number, base));
        } else if bytes[i..].starts_with(b"xor") { tokens.push(Token::Op('~')); i += 3; }
        else if bytes[i..].starts_with(b"<<") { tokens.push(Token::Op('<')); i += 2; }
        else if bytes[i..].starts_with(b">>") { tokens.push(Token::Op('>')); i += 2; }
        else if let Some(name) = ["average", "round", "floor", "sqrt", "ceil", "abs", "min", "max", "sum", "sin", "cos", "log", "gcd", "ln"].into_iter().find(|name| bytes[i..].starts_with(name.as_bytes())) {
            tokens.push(Token::Function(name)); i += name.len();
        }
        else {
            tokens.push(match bytes[i] {
                b'+' | b'-' | b'*' | b'/' | b'%' | b'^' | b'&' | b'|' => Token::Op(bytes[i] as char),
                b'(' => Token::Left, b')' => Token::Right, b',' => Token::Comma, _ => return None,
            });
            i += 1;
        }
        if tokens.len() > 256 { return None; }
    }
    let mut parser = BaseParser { tokens, pos: 0 };
    let (value, base) = parser.expr(0, 0)?;
    if parser.pos != parser.tokens.len() { return None; }
    if value.is_integer() { value.to_integer().to_i128()?; }
    let target = target.unwrap_or(base.unwrap_or(10));
    if target == 10 { return crate::calculator_money::format_number(&crate::calculator_money::decimal_value(value)?); }
    if !value.is_integer() { return None; }
    let value = value.to_integer().to_i128()?;
    let result = BigInt::from(value as u128).to_str_radix(target).to_ascii_uppercase();
    Some(match target { 2 => format!("0b{result}"), 8 => format!("0o{result}"), 16 => format!("0x{result}"), _ => result })
}

struct BaseParser { tokens: Vec<Token>, pos: usize }
impl BaseParser {
    fn expr(&mut self, min: u8, depth: usize) -> Option<(BigRational, Option<u32>)> {
        if depth > 32 { return None; }
        let token = self.tokens.get(self.pos)?.clone(); self.pos += 1;
        let (mut left, mut base) = match token {
            Token::Number(n, base) => (n, base),
            Token::Op(op @ ('+' | '-')) => { let (n, base) = self.expr(25, depth + 1)?; (if op == '-' { -n } else { n }, base) },
            Token::Left => {
                let (n, base) = self.expr(0, depth + 1)?;
                if !matches!(self.tokens.get(self.pos), Some(Token::Right)) { return None; } self.pos += 1;
                (n, base)
            }
            Token::Function(name) => {
                if !matches!(self.tokens.get(self.pos), Some(Token::Left)) { return None; } self.pos += 1;
                let (n, base) = self.expr(0, depth + 1)?;
                let mut args = vec![n];
                while matches!(self.tokens.get(self.pos), Some(Token::Comma)) {
                    self.pos += 1;
                    let (next, _) = self.expr(0, depth + 1)?;
                    args.push(next);
                    if args.len() > 64 { return None; }
                }
                if !matches!(self.tokens.get(self.pos), Some(Token::Right)) { return None; } self.pos += 1;
                let result = crate::calculator_functions::call(name, &args)?;
                // shortcut: only abs/min/max/sum base propagation is native-verified.
                let base = if matches!(name, "abs" | "min" | "max" | "sum" | "average" | "gcd" | "floor" | "ceil") { base } else { None };
                (result, base)
            }
            _ => return None,
        };
        loop {
            let Some(Token::Op(op)) = self.tokens.get(self.pos).cloned() else { break; };
            let bp = match op { '|' => 1, '~' => 2, '&' => 3, '<' | '>' => 5, '+' | '-' => 10, '*' | '/' | '%' => 20, '^' => 30, _ => return None };
            if bp < min { break; }
            self.pos += 1;
            let (right, right_base) = self.expr(if op == '^' { bp } else { bp + 1 }, depth + 1)?;
            base = if matches!(op, '/' | '^') { None } else { base.or(right_base) };
            left = match op {
                '+' => left + right, '-' => left - right, '*' => left * right,
                '/' if !right.is_zero() => left / right,
                '%' if !right.is_zero() => { let q = (&left / &right).to_integer(); left - right * BigRational::from_integer(q) },
                '^' if right.is_integer() => crate::calculator_money::integer_power(&left, right.to_integer().to_i32()?)?,
                '&' | '|' | '~' if left.is_integer() && right.is_integer() => {
                    let a = left.to_integer().to_i128()?; let b = right.to_integer().to_i128()?;
                    BigRational::from_integer(BigInt::from(match op { '&' => a & b, '|' => a | b, _ => a ^ b }))
                }
                '<' | '>' if left.is_integer() && right.is_integer() => {
                    let a = left.to_integer().to_i128()?; let shift = right.to_integer().to_u32()?;
                    if shift >= 128 { return None; }
                    let shifted = if op == '<' { BigInt::from(a) << shift } else { BigInt::from(a >> shift) };
                    shifted.to_i128()?;
                    BigRational::from_integer(shifted)
                }
                _ => return None,
            };
            if matches!(op, '+' | '-' | '*' | '/' | '%' | '^') {
                left = crate::calculator_money::decimal_value(left)?;
            }
            if left.numer().bits() > 4096 || left.denom().bits() > 4096 { return None; }
        }
        Some((left, base))
    }
}

#[cfg(test)]
mod tests {
    use super::calculate;

    #[test]
    fn converts_explicit_integer_bases() {
        for (input, expected) in [("255 to hex", "0xFF"), ("255 to binary", "0b11111111"), ("255 to octal", "0o377"), ("0xff to decimal", "255"), ("0xffff to decimal", "65,535"), ("0b1010 to decimal", "10"), ("0o377 to decimal", "255"), ("255 to base 7", "513"), ("255 to base 16", "0xFF"), ("0 to base 2", "0b0"), ("35 to base 36", "Z"), ("-15 to base 16", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF1")] {
            assert_eq!(calculate(input).as_deref(), Some(expected), "{input}");
        }
        for input in ["255 to base 1", "255 to base 37", "0x to decimal", "0xgg to decimal", "255 to hex extra", "10 to apples", "255", "1.5 to hex", "340282366920938463463374607431768211455 to hex"] {
            assert_eq!(calculate(input), None, "{input}");
        }
        assert_eq!(calculate(&format!("{} to hex", "9".repeat(513))), None);
        assert_eq!(calculate("79228162514264337593543950335 to hex").as_deref(), Some("0xFFFFFFFFFFFFFFFFFFFFFFFF"));
        assert_eq!(calculate("79228162514264337593543950336 to hex"), None);
    }

    #[test]
    fn arithmetic_with_base_literals() {
        for (input, expected) in [("0xFF+1", "0x100"), ("0b1010+1", "0b1011"), ("0o10+1", "0o11"), ("1+0xFF", "0x100"), ("0x10+0b10", "0x12"), ("0b10+0x10", "0b10010"), ("0x10/2", "8"), ("0x10/3", "5.3333333333"), ("0x10%3", "0x1"), ("0x2^3", "8"), ("-0xF+1", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF2"), ("0xF-16", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"), ("0xF & 0x3", "0x3"), ("0xF | 0x3", "0xF"), ("0xF xor 0x3", "0xC"), ("(0xF+1)*2", "0x20"), ("abs(-0xF)", "0xF"), ("(0xF+1) to decimal", "16"), ("0xF+1 to binary", "0b10000")] {
            assert_eq!(calculate(input).as_deref(), Some(expected), "{input}");
        }
        for input in ["0x+1", "0xG+1", "0b2+1", "0xF/0", "0xF+", "0xF+1 trailing", "0xF to base 1", "0xF^(1000)"] {
            assert_eq!(calculate(input), None, "{input}");
        }
        assert_eq!(calculate(&format!("{}0x1{}", "(".repeat(33), ")".repeat(33))), None);
        assert!(!super::claims("len(\"0xFF\")"));
        assert_eq!(calculate("0x1000000000000000000000000 to decimal"), None);
        assert_eq!(calculate("0xFFFFFFFFFFFFFFFFFFFFFFFF+1"), None);
        assert_eq!(calculate("0x1<<96 to decimal"), None);
        for (input, expected) in [("0x10/2+1", "9"), ("0x10+4/2", "0x12"), ("1+0x10/2", "9"), ("0x2^3+1", "9"), ("0x2^3^2", "512"), ("0x10>>1", "0x8"), ("0x1<<4", "0x10"), ("0xF&0x3+1", "0x4"), ("0x2&0x1+1", "0x2"), ("min(0xF,2)", "0x2"), ("min(2,0xF)", "2"), ("sum(0xF,1)", "0x10"), ("sqrt(0x10)", "4"), ("round(0xF/2)", "8"), ("max(0b10,0x10)", "0b10000")] {
            assert_eq!(calculate(input).as_deref(), Some(expected), "{input}");
        }
        assert_eq!(calculate("0x1<<128"), None);
        assert_eq!(calculate("sum(0x1)"), None);
        assert_eq!(calculate("round(0xF/2,1)").as_deref(), Some("7.5"));
        assert_eq!(calculate("0x1+1e+1").as_deref(), Some("0xB"));
        assert_eq!(calculate("0x1+1e-1").as_deref(), None);
        assert_eq!(calculate("0x1<<126").as_deref(), Some("0x40000000000000000000000000000000"));
        assert_eq!(calculate("0x1<<127"), None);
        assert_eq!(calculate("(-0x1)<<127").as_deref(), Some("0x80000000000000000000000000000000"));
    }
}
