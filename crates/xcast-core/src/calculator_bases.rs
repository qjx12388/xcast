use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

/// Convert an explicitly requested integer base without claiming ordinary searches.
pub(crate) fn calculate(input: &str) -> Option<String> {
    if input.len() > 512 { return None; }
    if claims(input) || input.rsplit_once(" to ").is_some_and(|(expression, _)| crate::calculator_functions::claims(expression)) { return arithmetic(input); }
    let words: Vec<_> = input.split_whitespace().collect();
    let (number, target) = match words.as_slice() {
        [number, "to", "hex" | "hexadecimal"] => (*number, 16),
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
        else if byte == b'0' && matches!((bytes.get(i + 1), bytes.get(i + 2)),
            (Some(b'x' | b'X'), Some(b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F'))
            | (Some(b'b' | b'B'), Some(b'0'..=b'1'))
            | (Some(b'o' | b'O'), Some(b'0'..=b'7')))
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) { return true; }
    }
    false
}

#[derive(Clone, Debug)]
enum Token { Number(BigRational, Option<u32>), Op(char), Left, Right, Comma, Function(&'static str) }

fn arithmetic(input: &str) -> Option<String> {
    let (expression, target, convert_degrees) = if let Some((left, right)) = input.rsplit_once(" to ") {
        let target = match right {
            "hex" | "hexadecimal" => 16, "binary" => 2, "octal" => 8, "decimal" => 10, "deg" => 10,
            _ => right.strip_prefix("base ")?.parse().ok()?,
        };
        if !(2..=36).contains(&target) { return None; }
        (left, Some(target), right == "deg")
    } else { (input, None, false) };
    let mut tokens = Vec::new();
    let mut i = 0;
    let bytes = expression.as_bytes();

    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() { i += 1; continue; }
        if bytes[i].is_ascii_digit() || bytes[i] == b'.' {
            let start = i;
            let base = if bytes[i..].starts_with(b"0x") || bytes[i..].starts_with(b"0X") { Some(16) }
                else if bytes[i..].starts_with(b"0b") || bytes[i..].starts_with(b"0B") { Some(2) }
                else if bytes[i..].starts_with(b"0o") || bytes[i..].starts_with(b"0O") { Some(8) } else { None };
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
        else if let Some(name) = ["average", "asinh", "acosh", "atanh", "round", "floor", "log10", "log2", "sinh", "cosh", "tanh", "asin", "acos", "atan", "sqrt", "cbrt", "ceil", "abs", "min", "max", "sum", "sin", "cos", "tan", "exp", "log", "gcd", "avg", "ln"].into_iter().find(|name| bytes[i..].starts_with(name.as_bytes())) {
            tokens.push(Token::Function(if name == "avg" { "average" } else { name })); i += name.len();
        }
        else if let Some(name) = ["tau", "phi", "pi", "e", "π"].into_iter().find(|name| {
            bytes[i..].starts_with(name.as_bytes()) && bytes.get(i + name.len()).is_none_or(|next| !next.is_ascii_alphanumeric() && *next != b'_')
        }) {
            tokens.push(Token::Number(crate::calculator_functions::constant(if name == "π" { "pi" } else { name })?, None)); i += name.len();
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
    let (value, base, angle) = parser.expr(0, 0)?;
    if parser.pos != parser.tokens.len() { return None; }
    if value.is_integer() { value.to_integer().to_i128()?; }
    if convert_degrees {
        if !angle { return None; }
        let degrees = crate::calculator_functions::in_unit(&value, "rad", "deg")?;
        return Some(format!("{}°", crate::calculator_money::format_number(&degrees)?));
    }
    let explicit_target = target.is_some();
    let target = target.unwrap_or(if value.is_integer() { base.unwrap_or(10) } else { 10 });
    if target == 10 {
        let formatted = crate::calculator_money::format_number(&crate::calculator_money::decimal_value(value)?)?;
        return Some(if angle && !explicit_target { format!("{formatted} rad") } else { formatted });
    }
    if !value.is_integer() { return None; }
    let value = value.to_integer().to_i128()?;
    let result = BigInt::from(value as u128).to_str_radix(target).to_ascii_uppercase();
    Some(match target { 2 => format!("0b{result}"), 8 => format!("0o{result}"), 16 => format!("0x{result}"), _ => result })
}

struct BaseParser { tokens: Vec<Token>, pos: usize }
impl BaseParser {
    fn expr(&mut self, min: u8, depth: usize) -> Option<(BigRational, Option<u32>, bool)> {
        if depth > 32 { return None; }
        let token = self.tokens.get(self.pos)?.clone(); self.pos += 1;
        let (mut left, mut base, mut angle) = match token {
            Token::Number(n, base) => (n, base, false),
            Token::Op(op @ ('+' | '-')) => { let (n, base, angle) = self.expr(25, depth + 1)?; (if op == '-' { -n } else { n }, base, angle) },
            Token::Left => {
                let (n, base, angle) = self.expr(0, depth + 1)?;
                if !matches!(self.tokens.get(self.pos), Some(Token::Right)) { return None; } self.pos += 1;
                (n, base, angle)
            }
            Token::Function(name) => {
                if !matches!(self.tokens.get(self.pos), Some(Token::Left)) { return None; } self.pos += 1;
                let (n, base, _) = self.expr(0, depth + 1)?;
                let mut args = vec![n];
                while matches!(self.tokens.get(self.pos), Some(Token::Comma)) {
                    self.pos += 1;
                    let (next, _, _) = self.expr(0, depth + 1)?;
                    args.push(next);
                    if args.len() > 64 { return None; }
                }
                if !matches!(self.tokens.get(self.pos), Some(Token::Right)) { return None; } self.pos += 1;
                let result = crate::calculator_functions::call(name, &args)?;
                let base = if matches!(name, "abs" | "min" | "max" | "sum" | "average" | "gcd" | "round") { base } else { None };
                (result, base, matches!(name, "asin" | "acos" | "atan"))
            }
            _ => return None,
        };
        loop {
            let Some(Token::Op(op)) = self.tokens.get(self.pos).cloned() else { break; };
            let bp = match op { '|' => 1, '~' => 2, '&' => 3, '<' | '>' => 5, '+' | '-' => 10, '*' | '/' | '%' => 20, '^' => 30, _ => return None };
            if bp < min { break; }
            self.pos += 1;
            if op == '%' && matches!(self.tokens.get(self.pos), Some(Token::Op('+' | '-') | Token::Left)) { return None; }
            let (right, right_base, right_angle) = self.expr(if op == '^' { bp } else { bp + 1 }, depth + 1)?;
            angle |= right_angle;
            base = if matches!(op, '/' | '^') || (op == '%' && right_base.is_some()) { None } else { base.or(right_base) };
            crate::calculator_money::decimal_value(left.clone())?;
            crate::calculator_money::decimal_value(right.clone())?;
            left = match op {
                '+' => left + right, '-' => left - right, '*' => left * right,
                '/' if !right.is_zero() => left / right,
                '%' if right > BigRational::zero() => { let q = (&left / &right).floor().to_integer(); left - right * BigRational::from_integer(q) },
                '^' if right.is_integer() => crate::calculator_money::integer_power(&left, right.to_integer().to_i32()?)?,
                '^' => crate::calculator_functions::float(left.to_f64()?.powf(right.to_f64()?))?,
                '&' | '|' | '~' if left.is_integer() && right.is_integer() => {
                    let a = left.to_integer().to_i128()?; let b = right.to_integer().to_i128()?;
                    BigRational::from_integer(BigInt::from(match op { '&' => a & b, '|' => a | b, _ => a ^ b }))
                }
                '<' | '>' if left.is_integer() && right.is_integer() => {
                    let a = left.to_integer().to_i128()?;
                    let shift = if right.is_negative() { 0 } else { right.to_integer().to_u32()? };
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
        Some((left, base, angle))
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
    fn function_and_constant_conversions() {
        for (input, expected) in [("asin(0x1) to deg", "90°"), ("asin(0x1) to decimal", "1.5707963268"), ("asin(0) to hex", "0x0"), ("asin(0x0)-1 to hex", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"), ("255 to hexadecimal", "0xFF"), ("0x1+pi", "4.1415926536"), ("sin(0x1+pi)", "-0.8414709848")] {
            assert_eq!(calculate(input).as_deref(), Some(expected), "{input}");
        }
        assert_eq!(calculate("asin(0x1) to hex"), None);
        assert_eq!(calculate("0x1 to deg"), None);
        assert_eq!(calculate("asin(0x1) to base 0"), None);
        assert_eq!(calculate("0x1+π").as_deref(), Some("4.1415926536"));
    }

    #[test]
    fn arithmetic_with_base_literals() {
        for (input, expected) in [("asin(0x1)", "1.5707963268 rad"), ("asin(0x1)+1", "2.5707963268 rad"),
            ("sin(asin(0x1))", "1"), ("exp(0x1)", "2.7182818285"), ("log2(0x8)", "3")] {
            assert_eq!(calculate(input).as_deref(), Some(expected), "{input}");
        }
        for (input, expected) in [("0xFF+1", "0x100"), ("0b1010+1", "0b1011"), ("0o10+1", "0o11"), ("1+0xFF", "0x100"), ("0x10+0b10", "0x12"), ("0b10+0x10", "0b10010"), ("0x10/2", "8"), ("0x10/3", "5.3333333333"), ("0x10%3", "0x1"), ("0x2^3", "8"), ("-0xF+1", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF2"), ("0xF-16", "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"), ("0xF & 0x3", "0x3"), ("0xF | 0x3", "0xF"), ("0xF xor 0x3", "0xC"), ("(0xF+1)*2", "0x20"), ("abs(-0xF)", "0xF"), ("(0xF+1) to decimal", "16"), ("0xF+1 to binary", "0b10000")] {
            assert_eq!(calculate(input).as_deref(), Some(expected), "{input}");
        }
        for input in ["0x+1", "0xG+1", "0b2+1", "0xF/0", "0xF+", "0xF+1 trailing", "0xF to base 1", "0xF^(1000)"] {
            assert_eq!(calculate(input), None, "{input}");
        }
        assert_eq!(calculate(&format!("{}0x1{}", "(".repeat(33), ")".repeat(33))), None);
        assert!(!super::claims("len(\"0xFF\")"));
        assert!(!super::claims("max(1ounce,0oz)"));
        assert_eq!(crate::search::calculator_entry("max(1ounce,0oz)").map(|entry| entry.target).as_deref(), Some("1 oz"));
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
        assert_eq!(calculate("0x1+1e-1").as_deref(), Some("1.1"));
        assert_eq!(calculate("0x1+.5").as_deref(), Some("1.5"));
        assert_eq!(calculate("0XFF+1").as_deref(), Some("0x100"));
        assert_eq!(calculate("0x4^.5").as_deref(), Some("2"));
        for (input, expected) in [("0x8<<-1", "0x8"), ("0x8>>-2", "0x8"), ("0x8<<-1000", "0x8"), ("0B10+1", "0b11"), ("0O10+1", "0o11"), ("0x1+.5 to decimal", "1.5"), ("average(0x1,2)", "1.5"), ("round(0x1/2,1)", "0.5"), ("sum(0x1,0.5)", "1.5"), ("floor(0x10)+0x1", "0x11"), ("0x9^0.5", "3"), ("0x4^-0.5", "0.5"), ("0x2^0.5", "1.4142135624"), ("0x4^1.5", "8")] { assert_eq!(calculate(input).as_deref(), Some(expected), "{input}"); }
        assert_eq!(calculate("0x1+.5 to hex"), None);
        assert_eq!(calculate("0x2^0.5-1.4142135623731").as_deref(), Some("0"));
        assert_eq!(calculate("(0x10^0.1)*100000000000000").as_deref(), Some("131.9507910773T"));
        assert_eq!(calculate("0xFFFFFFFFFFFFFFFFFFFFFFFF+0.4").as_deref(), Some("0xFFFFFFFFFFFFFFFFFFFFFFFF"));
        for input in ["(0xFFFFFFFFFFFFFFFFFFFFFFFF+1)-1", "(0xFFFFFFFFFFFFFFFFFFFFFFFF+1)/2", "(0x1<<96)-1", "(0x1<<96)&0xFF", "(0x1<<96)>>1", "0xFFFFFFFFFFFFFFFFFFFFFFFF+0.5", "0xFFFFFFFFFFFFFFFFFFFFFFFF*2/2", "0x1000000000000000000000000-1"] { assert_eq!(calculate(input), None, "{input}"); }
        assert_eq!(calculate("-0x1%2").as_deref(), Some("0x1"));
        for (input, expected) in [("0xF%0x3", "0"), ("0x5%0x2", "1"), ("5%0x2", "1"), ("0b101%0x2", "1"), ("0x5%0b10", "1"), ("-0x5%0x2", "1"), ("0x5%2", "0x1"), ("0x5%2.0", "0x1")] { assert_eq!(calculate(input).as_deref(), Some(expected), "{input}"); }
        for input in ["-0x1%(-2)", "0x1%(-2)", "-0x5%(-2)", "0x1%+2", "0x1%-2", "0x1%(-0x2)", "0x1%(-.5)", "0x5%(2)", "0x5%(1+1)", "0x5%(0x2)"] { assert_eq!(calculate(input), None, "{input}"); }
        assert_eq!(calculate("0x1<<126").as_deref(), Some("0x40000000000000000000000000000000"));
        assert_eq!(calculate("0x1<<127"), None);
        assert_eq!(calculate("(-0x1)<<127").as_deref(), Some("0x80000000000000000000000000000000"));
        for (input, expected) in [("average(0x10,0x20)", "0x18"), ("avg(0x10,0x20)", "0x18"), ("gcd(0x10,0x18)", "0x8"), ("average(0x10,16)", "0x10"), ("average(16,0x10)", "16"), ("average(0x4,2)", "0x3"), ("average(2,0x4)", "3"), ("gcd(0x6,4)", "0x2"), ("gcd(6,0x4)", "2"), ("floor(0x10)", "16"), ("ceil(0x10)", "16"), ("floor(0xF/2)", "7"), ("ceil(0xF/2)", "8"), ("round(0x10)", "0x10")] {
            assert_eq!(calculate(input).as_deref(), Some(expected), "{input}");
        }
        for input in ["(0x1<<96)+0", "abs(0x1<<96)", "-0xFFFFFFFFFFFFFFFFFFFFFFFF-1"] { assert_eq!(calculate(input), None, "{input}"); }
    }
}
