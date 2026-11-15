//! Numerical building blocks for postfix factorial. Parsing and presentation are
//! deliberately separate: callers must propagate this value through an expression.
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Decimal { value: BigRational, negative_zero: bool },
    Extended(f64), // finite, outside the bounded decimal domain
    Infinity { negative: bool },
}

impl Value {
    pub(crate) fn decimal(value: BigRational, negative_zero: bool) -> Self {
        Self::Decimal { negative_zero: value.is_zero() && negative_zero, value }
    }

    fn from_float(value: f64) -> Option<Self> {
        if value.is_nan() { return None; }
        if value.is_infinite() { return Some(Self::Infinity { negative: value.is_sign_negative() }); }
        // The existing calculator uses 15 significant decimal digits for native
        // floating results. Retain wider finite results outside its decimal domain.
        let text = format!("{value:.14e}");
        let (negative, unsigned) = text.strip_prefix('-').map_or((false, text.as_str()), |s| (true, s));
        if let Some(mut decimal) = crate::calculator_money::number(unsigned) {
            if negative { decimal = -decimal; }
            if let Some(bounded) = crate::calculator_money::decimal_value(decimal.clone()) {
                if !bounded.is_zero() || decimal.is_zero() { return Some(Self::decimal(bounded, value.is_sign_negative())); }
            }
        }
        Some(Self::Extended(value))
    }

    fn as_float(&self) -> Option<f64> {
        match self {
            Self::Decimal { value, negative_zero } => {
                let value = value.to_f64()?;
                Some(if *negative_zero { -0.0 } else { value })
            },
            Self::Extended(value) => Some(*value),
            Self::Infinity { negative } => Some(if *negative { f64::NEG_INFINITY } else { f64::INFINITY }),
        }
    }

    /// `gamma` supplies a platform-independent Γ implementation (e.g. libm).
    /// The caller must not silently replace it with an approximation without
    /// validating the resulting decimal rounding against reference observations.
    pub(crate) fn factorial(&self, gamma: impl Fn(f64) -> f64) -> Option<Self> {
        let n = self.as_float()?;
        if n.is_sign_negative() || !n.is_finite() { return None; }
        if let Self::Decimal { value, .. } = self {
            if value.is_integer() {
                if let Some(count) = value.to_integer().to_u32() {
                    if count <= 27 {
                        let exact = (2..=count).fold(BigInt::from(1), |n, i| n * i);
                        return Some(Self::decimal(BigRational::from_integer(exact), false));
                    }
                    // Native reports infinity for values near 171, but rejects
                    // enormous arguments. The latter boundary remains unmeasured.
                    if count <= 170 {
                        let result = (2..=count).fold(1.0, |n, i| n * f64::from(i));
                        return Self::from_float(result);
                    }
                }
            }
        }
        // shortcut: f64 gamma only matches the captured rounding corpus; upgrade if broader differential probes expose precision loss.
        Self::from_float(gamma(n + 1.0))
    }

    pub(crate) fn negate(self) -> Self {
        match self {
            Self::Decimal { value, negative_zero } => {
                let zero = value.is_zero();
                Self::decimal(-value, zero && !negative_zero)
            },
            Self::Extended(value) => Self::Extended(-value),
            Self::Infinity { negative } => Self::Infinity { negative: !negative },
        }
    }

    /// Arithmetic explicitly retains infinities and rejects NaN. Decimal-only
    /// arithmetic follows the existing checked decimal domain.
    pub(crate) fn binary(self, op: char, right: Self) -> Option<Self> {
        if let (Self::Decimal { value: left, .. }, Self::Decimal { value: right, .. }) = (&self, &right) {
            let value = match op {
                '+' => left + right, '-' => left - right, '*' => left * right,
                '/' if !right.is_zero() => left / right,
                '^' => crate::calculator_functions::power(left.clone(), right.clone())?,
                '%' if !right.is_zero() => {
                    let quotient = (left / right).floor().to_integer();
                    left - right * quotient
                },
                _ => return None,
            };
            return Some(Self::decimal(crate::calculator_money::decimal_value(value)?, false));
        }
        let (left, right) = (self.as_float()?, right.as_float()?);
        let result = match op {
            '+' => left + right, '-' => left - right, '*' => left * right,
            '/' if right != 0.0 => left / right,
            '^' => left.powf(right),
            _ => return None,
        };
        Self::from_float(result)
    }
}

#[cfg(test)]
mod tests {
    use super::Value;
    use num_rational::BigRational;
    fn n(value: i64) -> Value { Value::decimal(BigRational::from_integer(value.into()), false) }
    fn no_gamma(_: f64) -> f64 { panic!("integer factorial should not call gamma") }
    #[test]
    fn exact_integer_and_sign() {
        assert_eq!(n(0).factorial(no_gamma), Some(n(1)));
        assert_eq!(n(3).factorial(no_gamma), Some(n(6)));
        assert_eq!(n(3).factorial(no_gamma).unwrap().factorial(no_gamma), Some(n(720)));
        assert_eq!(n(27).factorial(no_gamma).unwrap(), Value::decimal(BigRational::from_integer("10888869450418352160768000000".parse().unwrap()), false));
        assert_eq!(n(-1).factorial(no_gamma), None);
        assert_eq!(n(0).negate().factorial(no_gamma), None);
    }
    #[test]
    fn fractional_uses_gamma_and_retains_extended_range() {
        let half = Value::decimal(BigRational::new(1.into(), 2.into()), false);
        let result = half.factorial(|x| { assert_eq!(x, 1.5); 0.886226925452758 }).unwrap();
        assert_eq!(result, Value::decimal(crate::calculator_money::number("0.886226925452758").unwrap(), false));
        assert!(matches!(n(28).factorial(no_gamma), Some(Value::Extended(_))));
        assert_eq!(n(171).factorial(|_| f64::INFINITY), Some(Value::Infinity { negative: false }));
    }
    #[test]
    fn infinity_interactions() {
        let infinity = Value::Infinity { negative: false };
        assert_eq!(infinity.clone().binary('+', n(1)), Some(infinity.clone()));
        assert_eq!(n(1).binary('/', infinity.clone()), Some(n(0)));
        assert_eq!(infinity.clone().binary('^', n(0)), Some(n(1)));
        assert_eq!(infinity.clone().binary('-', infinity.clone()), None);
        assert_eq!(n(0).binary('*', infinity.clone()), None);
        assert_eq!(infinity.clone().binary('/', infinity), None);
    }
    #[test]
    fn claims_only_unquoted_postfix_marks() {
        assert!(!super::claims(r#"len("!")"#));
        assert!(!super::claims(r#"len("escaped\"!")"#));
        assert!(super::claims(r#"len("!")+3!"#));
        assert!(!super::claims("if(1!=2,1,0)"));
        assert!(!super::claims("if(!false,1,0)"));
        assert!(!super::claims("if(true && !false,1,0)"));
    }
}

/// Rewrite postfix factorial around a single explicit operand. Implicit
/// multiplication is intentionally rejected here until the shared grammar can
/// provide its binding boundaries: `(2pi)!` and `2*pi!` are not equivalent.
fn rewrite_postfix(input: &str) -> Option<String> {
    let mut output = input.to_owned();
    if output.len() > 512 { return None; }
    for _ in 0..256 {
        let Some(end) = output.find('!') else { return Some(output); };
        let bytes = output.as_bytes();
        let mut stop = end;
        while stop > 0 && bytes[stop - 1].is_ascii_whitespace() { stop -= 1; }
        if stop == 0 { return None; }
        let mut start = stop;
        if bytes[stop - 1] == b')' {
            let mut depth = 1usize;
            start -= 1;
            while start > 0 && depth > 0 {
                start -= 1;
                match bytes[start] { b')' => depth += 1, b'(' => depth -= 1, _ => {} }
                if depth > 32 { return None; }
            }
            if depth != 0 { return None; }
            while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') { start -= 1; }
        } else {
            while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || matches!(bytes[start - 1], b'.' | b'_' )) { start -= 1; }
            // Exponent signs belong to numeric literals, not unary operators.
            if start > 1 && matches!(bytes[start - 1], b'+' | b'-') && matches!(bytes[start - 2], b'e' | b'E') {
                start -= 2;
                while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') { start -= 1; }
            }
        }
        if start == stop || !output.is_char_boundary(start) { return None; }
        let operand = &output[start..stop];
        let normalized = literal_operand(operand).unwrap_or_else(|| operand.to_owned());
        let replacement = format!("xcastfactorial({normalized})");
        output.replace_range(start..=end, &replacement);
    }
    None
}

// shortcut: only measured unit suffixes are accepted here; extend from native evidence.
fn literal_operand(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return Some(format!("({})", literal_operand(inner)?));
    }
    for (prefix, radix) in [("0x", 16), ("0b", 2), ("0o", 8)] {
        if let Some(digits) = trimmed.strip_prefix(prefix) {
            let integer = BigInt::parse_bytes(digits.as_bytes(), radix)?;
            if integer.bits() > 96 { return None; }
            return Some(integer.to_string());
        }
    }
    for suffix in ["km", "h"] {
        if let Some(number) = trimmed.strip_suffix(suffix) {
            crate::calculator_money::number(number.trim())?;
            return Some(number.trim().to_owned());
        }
    }
    None
}

#[derive(Clone)]
struct TypedValue { value: Value, percent: bool }

fn evaluate_tree(node: &evalexpr::Node, literals: &std::collections::HashMap<String, BigRational>, depth: usize) -> Option<TypedValue> {
    use evalexpr::{Operator, Value as EvalValue};
    if depth > 32 { return None; }
    let child = |node: &evalexpr::Node| evaluate_tree(node, literals, depth + 1);
    let plain = |value| Some(TypedValue { value, percent: false });
    match (node.operator(), node.children()) {
        (Operator::Const { value: EvalValue::Int(n) }, []) => plain(Value::decimal(BigRational::from_integer((*n).into()), false)),
        (Operator::VariableIdentifierRead { identifier }, []) => plain(Value::decimal(literals.get(identifier).cloned().or_else(|| crate::calculator_functions::constant(identifier))?, false)),
        (Operator::RootNode, [n]) => child(n),
        (Operator::Neg, [n]) => { let mut n = child(n)?; n.value = n.value.negate(); Some(n) },
        (Operator::FunctionIdentifier { identifier }, [n]) if identifier == "xcastfactorial" => plain(child(n)?.value.factorial(libm::tgamma)?),
        (Operator::FunctionIdentifier { identifier }, [n]) if identifier == "xcastpercent" => {
            let mut n = child(n)?;
            if !n.percent { n.value = n.value.binary('/', Value::decimal(BigRational::from_integer(100.into()), false))?; }
            n.percent = true; Some(n)
        },
        (Operator::FunctionIdentifier { identifier }, [n]) => {
            let n = if matches!(n.operator(), Operator::RootNode) && n.children().len() == 1 { &n.children()[0] } else { n };
            let args = if matches!(n.operator(), Operator::Tuple) { n.children() } else { std::slice::from_ref(n) };
            if args.len() > 64 { return None; }
            let values = args.iter().map(|n| match child(n)?.value { Value::Decimal { value, .. } => Some(value), _ => None }).collect::<Option<Vec<_>>>()?;
            plain(Value::decimal(crate::calculator_functions::call(identifier, &values)?, false))
        }
        (Operator::Exp, [left, right]) => {
            fn chain(node: &evalexpr::Node, exponent: Value, literals: &std::collections::HashMap<String, BigRational>, depth: usize) -> Option<Value> {
                if depth > 32 { return None; }
                if let (Operator::Exp, [base, next]) = (node.operator(), node.children()) {
                    let exponent = evaluate_tree(next, literals, depth + 1)?.value.binary('^', exponent)?;
                    chain(base, exponent, literals, depth + 1)
                } else { evaluate_tree(node, literals, depth + 1)?.value.binary('^', exponent) }
            }
            plain(chain(left, child(right)?.value, literals, depth + 1)?)
        }
        (op, [a, b]) => {
            let op = match op { Operator::Add => '+', Operator::Sub => '-', Operator::Mul => '*', Operator::Div => '/', Operator::Mod => '%', _ => return None };
            let left = child(a)?;
            let mut right = child(b)?;
            if matches!(op, '+' | '-') && right.percent && !left.percent {
                right.value = left.value.clone().binary('*', right.value)?;
            }
            let percent = match op { '+' | '-' | '*' => left.percent && right.percent, '/' => left.percent && !right.percent, _ => false };
            Some(TypedValue { value: left.value.binary(op, right.value)?, percent })
        }
        _ => None,
    }
}

pub(crate) fn claims(input: &str) -> bool {
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in input.char_indices() {
        if escaped { escaped = false; continue; }
        if quoted && c == '\\' { escaped = true; continue; }
        if c == '"' { quoted = !quoted; }
        else if c == '!' && !quoted && input.as_bytes().get(i + 1) != Some(&b'=')
            && input[..i].trim_end().chars().last().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, ')' | '!' | '%')) { return true; }
    }
    false
}

// Normalization encloses each postfix percent in its own parentheses.
fn rewrite_percent(input: &str) -> Option<String> {
    let mut output = input.to_owned();
    loop {
        let Some(end) = output.as_bytes().windows(2).position(|w| w == b"%)") else { return Some(output); };
        let mut depth = 0usize;
        let mut start = None;
        for i in (0..end).rev() {
            match output.as_bytes()[i] {
                b')' => depth += 1,
                b'(' if depth == 0 => { start = Some(i); break; },
                b'(' => depth -= 1,
                _ => {}
            }
        }
        let start = start?;
        let replacement = format!("xcastpercent({})", &output[start + 1..end]);
        output.replace_range(start..end + 2, &replacement);
    }
}

pub(crate) fn calculate(input: &str) -> Option<String> {
    if !claims(input) { return None; }
    let rewritten = match crate::calculator_implicit::normalize(input) {
        Some((normalized, true)) => normalized,
        _ => rewrite_postfix(input)?,
    };
    let rewritten = rewrite_percent(&rewritten)?;
    let (tree, literals) = crate::calculator_functions::exact_tree(&rewritten)?;
    let result = evaluate_tree(&tree, &literals, 0)?;
    if result.percent {
        if let Value::Decimal { value, .. } = result.value {
            return Some(format!("{}%", crate::calculator_money::format_percentage(&(value * BigInt::from(100)))?));
        }
        return None;
    }
    match result.value {
        Value::Decimal { value, .. } => {
            // shortcut: this boundary is observed for factorial results; revisit when the shared formatter models it for all expressions.
            let threshold = BigRational::from_integer(BigInt::from(10u8).pow(17));
            if value.abs() > threshold && value.abs() < &threshold * BigInt::from(10) {
                format_scientific(value.to_f64()?)
            } else { crate::calculator_money::format_number(&value) }
        },
        Value::Infinity { negative } => Some(if negative { "-∞" } else { "∞" }.into()),
        Value::Extended(n) => format_scientific(n),
    }
}

fn format_scientific(n: f64) -> Option<String> {
    let rendered = format!("{n:.10e}");
    let (mantissa, exponent) = rendered.split_once('e')?;
    let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{mantissa}e{}", exponent.parse::<i32>().ok()?))
}
