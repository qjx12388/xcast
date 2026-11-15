use evalexpr::{Node, Operator, Value};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{FromPrimitive, Signed, ToPrimitive, Zero};

type Number = BigRational;

fn checked(value: Number) -> Option<Number> {
    (value.numer().bits() <= 4096 && value.denom().bits() <= 4096
        && value.to_f64()?.is_finite()).then_some(value)
}

fn float(value: f64) -> Option<Number> {
    checked(Number::from_f64(value)?)
}

fn power(base: Number, exponent: Number) -> Option<Number> {
    if exponent.is_integer() {
        if let Some(n) = exponent.to_integer().to_i32().filter(|n| n.unsigned_abs() <= 1024) {
            if n < 0 && base.is_zero() { return None; }
            return checked(base.pow(n));
        }
    }
    float(base.to_f64()?.powf(exponent.to_f64()?))
}

fn round(value: &Number, precision: i32) -> Option<Number> {
    if !(-308..=308).contains(&precision) { return None; }
    let factor = Number::from_integer(BigInt::from(10).pow(precision.unsigned_abs()));
    let scaled = if precision >= 0 { value * &factor } else { value / &factor };
    let mut whole = scaled.to_integer();
    let fraction = (&scaled - Number::from_integer(whole.clone())).abs();
    if fraction * BigInt::from(2) >= Number::from_integer(1.into()) {
        whole += if scaled.is_negative() { -1 } else { 1 };
    }
    checked(if precision >= 0 { Number::from_integer(whole) / factor }
        else { Number::from_integer(whole) * factor })
}

fn call(name: &str, args: &[Number]) -> Option<Number> {
    let unary = || (args.len() == 1).then(|| &args[0]);
    match name {
        "abs" => checked(unary()?.abs()),
        "floor" => checked(Number::from_integer(unary()?.floor().to_integer())),
        "ceil" => checked(Number::from_integer(unary()?.ceil().to_integer())),
        "round" if (1..=2).contains(&args.len()) => {
            let precision = if args.len() == 2 {
                if !args[1].is_integer() { return None; }
                args[1].to_integer().to_i32()?
            } else { 0 };
            round(&args[0], precision)
        }
        "sqrt" | "sin" | "cos" | "log" | "ln" => {
            let n = unary()?.to_f64()?;
            float(match name { "sqrt" => n.sqrt(), "sin" => n.sin(), "cos" => n.cos(),
                "log" => n.log10(), "ln" => n.ln(), _ => unreachable!() })
        }
        "min" | "max" if !args.is_empty() => {
            let mut result = args[0].clone();
            for n in &args[1..] {
                if (name == "min" && n < &result) || (name == "max" && n > &result) { result = n.clone(); }
            }
            Some(result)
        }
        "sum" | "average" if args.len() >= 2 => {
            let mut result = Number::zero();
            for n in args { result = checked(result + n)?; }
            if name == "average" { result /= BigInt::from(args.len()); }
            checked(result)
        }
        "gcd" if args.len() >= 2 && args.iter().all(Number::is_integer) => {
            let mut a = args[0].to_integer().abs();
            for arg in &args[1..] {
                let mut b = arg.to_integer().abs();
                while !b.is_zero() { let r = &a % &b; a = b; b = r; }
            }
            checked(Number::from_integer(a))
        }
        _ => None,
    }
}

fn evaluate(node: &Node, depth: usize, used_function: &mut bool) -> Option<Number> {
    if depth > 32 { return None; }
    let next = depth + 1;
    let value = match (node.operator(), node.children()) {
        (Operator::Const { value: Value::Int(n) }, []) => Number::from_integer((*n).into()),
        // shortcut: evalexpr parses decimal literals as f64, so digits beyond its precision are lost; retain source literals when replacing the parser.
        (Operator::Const { value: Value::Float(n) }, []) => crate::calculator_money::number(&n.to_string())?,
        (Operator::VariableIdentifierRead { identifier }, []) if identifier == "pi" => float(std::f64::consts::PI)?,
        (Operator::RootNode, [child]) => evaluate(child, next, used_function)?,
        (Operator::Neg, [child]) => -evaluate(child, next, used_function)?,
        (Operator::FunctionIdentifier { identifier }, [child]) => {
            *used_function = true;
            let child = if matches!(child.operator(), Operator::RootNode) && child.children().len() == 1 { &child.children()[0] } else { child };
            let children = if matches!(child.operator(), Operator::Tuple) { child.children() } else { std::slice::from_ref(child) };
            if children.len() > 64 { return None; }
            let args = children.iter().map(|child| evaluate(child, next, used_function)).collect::<Option<Vec<_>>>()?;
            call(identifier, &args)?
        }
        (Operator::Exp, [left, right]) => {
            fn chain(node: &Node, exponent: Number, depth: usize, used: &mut bool) -> Option<Number> {
                if depth > 32 { return None; }
                if let (Operator::Exp, [base, next]) = (node.operator(), node.children()) {
                    let exponent = power(evaluate(next, depth + 1, used)?, exponent)?;
                    chain(base, exponent, depth + 1, used)
                } else { power(evaluate(node, depth + 1, used)?, exponent) }
            }
            let exponent = evaluate(right, next, used_function)?;
            chain(left, exponent, next, used_function)?
        }
        (operator, [left, right]) => {
            let left = evaluate(left, next, used_function)?;
            let right = evaluate(right, next, used_function)?;
            match operator {
                Operator::Add => left + right,
                Operator::Sub => left - right,
                Operator::Mul => left * right,
                Operator::Div if !right.is_zero() => left / right,
                Operator::Mod if !right.is_zero() => {
                    let quotient = (&left / &right).to_integer();
                    left - right * quotient
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    checked(value)
}

pub(crate) fn claims(expression: &str) -> bool {
    let bytes = expression.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' { i = (i + 2).min(bytes.len()); }
                else if bytes[i] == b'"' { i += 1; break; }
                else { i += 1; }
            }
        } else if bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b':') {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b':')) { i += 1; }
            let word = &expression[start..i];
            let mut next = i;
            while next < bytes.len() && bytes[next].is_ascii_whitespace() { next += 1; }
            if bytes.get(next) == Some(&b'(') && matches!(word, "sqrt" | "abs" | "round" | "floor" | "ceil" | "sin" | "cos" | "log" | "ln" | "min" | "max" | "sum" | "average" | "gcd") { return true; }
        } else { i += 1; }
    }
    false
}

pub(crate) fn allows_legacy(expression: &str) -> bool {
    fn has_other_function(node: &Node, depth: usize) -> bool {
        if depth > 32 { return false; }
        if let Operator::FunctionIdentifier { identifier } = node.operator() {
            if !matches!(identifier.as_str(), "sqrt" | "abs" | "round" | "floor" | "ceil" | "sin" | "cos" | "log" | "ln" | "min" | "max" | "sum" | "average" | "gcd") { return true; }
        }
        node.children().iter().any(|child| has_other_function(child, depth + 1))
    }
    expression.len() <= 512 && evalexpr::build_operator_tree(expression).ok()
        .is_some_and(|node| has_other_function(&node, 0))
}

pub(crate) fn calculate(expression: &str) -> Option<String> {
    if expression.len() > 512 { return None; }
    let mut nesting = 0usize;
    for byte in expression.bytes() {
        match byte {
            b'(' => { nesting += 1; if nesting > 32 { return None; } }
            b')' => nesting = nesting.checked_sub(1)?,
            _ => {}
        }
    }
    if nesting != 0 { return None; }
    let tree = evalexpr::build_operator_tree(expression).ok()?;
    let mut used_function = false;
    let result = evaluate(&tree, 0, &mut used_function)?;
    if !used_function { return None; }
    crate::calculator_money::format_number(&result)
}

#[cfg(test)]
mod tests {
    use super::{allows_legacy, calculate, claims};

    #[test]
    fn claims_only_function_calls_outside_strings() {
        for input in ["len(\"round\")", "len(\"sqrt(4)\")", "round", "math::sqrt(4)", "len(\"\\\"sqrt(4)\")"] {
            assert!(!claims(input), "{input}");
        }
        for input in ["sum (1)", "2+sqrt(4)"] { assert!(claims(input), "{input}"); }
    }

    #[test]
    fn legacy_fallback_requires_a_different_function_in_the_tree() {
        for input in ["max(len(\"abc\"),2)", "max(math::sqrt(4),2)"] {
            assert!(allows_legacy(input), "{input}");
        }
        for input in ["sum(1)", "sqrt(-1)", "max(\"len(abc)\",2)", "max(len(\"abc\"),2"] {
            assert!(!allows_legacy(input), "{input}");
        }
    }

    #[test]
    fn numeric_functions_and_nested_arithmetic() {
        for (expression, expected) in [
            ("sqrt(4)", "2"), ("sqrt(1/4)", "0.5"), ("abs(-3)", "3"),
            ("round(1.5)", "2"), ("floor(1.9)", "1"), ("ceil(1.1)", "2"),
            ("sin(0)", "0"), ("cos(0)", "1"), ("log(100)", "2"), ("ln(1)", "0"),
            ("min(1,2)", "1"), ("max(1,2)", "2"), ("sum(1,2,3)", "6"),
            ("average(1,2,3)", "2"), ("gcd(12,18)", "6"),
            ("round(1234,-2)", "1,200"), ("round(1/8,2)", "0.13"),
            ("round(1.005,2)", "1.01"), ("round(-1.5)", "-2"), ("sin(pi/2)", "1"),
            ("sqrt(4)+2^3^2", "514"), ("sum(1/10,2/10)", "0.3"),
        ] { assert_eq!(calculate(expression).as_deref(), Some(expected), "{expression}"); }
    }

    #[test]
    fn rejects_invalid_calls_and_unsafe_expressions() {
        for expression in ["2+2", "unknown(2)", "sqrt(-1)", "sqrt(1/0)", "sqrt(1,2)",
            "sum()", "sum(1)", "average(1)", "round(1,1.5)", "gcd(1.5,2)", "sqrt(4) trailing", "sqrt(4); 1",
            "sqrt(1e309)", "sqrt(4", "sqrt(4))"] {
            assert!(calculate(expression).is_none(), "{expression}");
        }
        assert!(calculate(&format!("sqrt({}1{})", "(".repeat(33), ")".repeat(33))).is_none());
    }
}
