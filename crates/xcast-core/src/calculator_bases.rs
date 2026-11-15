use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::ToPrimitive;

/// Convert an explicitly requested integer base without claiming ordinary searches.
pub(crate) fn calculate(input: &str) -> Option<String> {
    if input.len() > 512 { return None; }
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
    }
}
