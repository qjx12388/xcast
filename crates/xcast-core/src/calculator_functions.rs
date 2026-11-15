use evalexpr::{Node, Operator, Value};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

type Number = BigRational;

pub(crate) fn constant(name: &str) -> Option<Number> {
    crate::calculator_money::number(match name {
        "pi" => "3.1415926535897932384626433833",
        "e" => "2.7182818284590452353602874714",
        "tau" => "6.2831853071795864769252867666",
        "phi" => "1.6180339887498948482045868344",
        _ => return None,
    })
}

fn known_function(name: &str) -> bool {
    matches!(name, "sqrt" | "cbrt" | "abs" | "round" | "floor" | "ceil" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" | "exp" | "log" | "log10" | "log2" | "ln" | "min" | "max" | "sum" | "average" | "avg" | "gcd")
}

fn checked(value: Number) -> Option<Number> {
    crate::calculator_money::decimal_value(value)
}

pub(crate) fn float(value: f64) -> Option<Number> {
    if !value.is_finite() { return None; }
    // Native floating results convert to decimal at 15 significant digits.
    let text = format!("{value:.14e}");
    let value = if let Some(unsigned) = text.strip_prefix('-') { -crate::calculator_money::number(unsigned)? }
        else { crate::calculator_money::number(&text)? };
    checked(value)
}

pub(crate) fn power(base: Number, exponent: Number) -> Option<Number> {
    if exponent.is_integer() {
        return checked(crate::calculator_money::integer_power(&base, exponent.to_integer().to_i32()?)?);
    }
    float(base.to_f64()?.powf(exponent.to_f64()?))
}

fn round(value: &Number, precision: i32) -> Option<Number> {
    if precision >= 28 { return checked(value.clone()); }
    if precision < -28 { return None; }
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

pub(crate) fn call(name: &str, args: &[Number]) -> Option<Number> {
    let unary = || (args.len() == 1).then(|| &args[0]);
    match name {
        "abs" => checked(unary()?.abs()),
        "floor" | "ceil" => {
            let n = unary()?.to_f64()?;
            let n = if name == "floor" { n.floor() } else { n.ceil() };
            float(n)
        },
        "round" if (1..=2).contains(&args.len()) => {
            let precision = if args.len() == 2 {
                if !args[1].is_integer() { return None; }
                args[1].to_integer().to_i32()?
            } else { 0 };
            round(&args[0], precision)
        }
        "sqrt" | "cbrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" | "exp" | "log" | "log10" | "log2" | "ln" => {
            let n = unary()?.to_f64()?;
            let result = match name { "sqrt" => n.sqrt(), "cbrt" => n.cbrt(), "sin" => n.sin(), "cos" => n.cos(), "tan" => n.tan(),
                "asin" => n.asin(), "acos" => n.acos(), "atan" => n.atan(), "sinh" => n.sinh(), "cosh" => n.cosh(), "tanh" => n.tanh(),
                "asinh" => n.asinh(), "acosh" => n.acosh(), "atanh" => n.atanh(), "exp" => n.exp(),
                "log" | "log10" => n.log10(), "log2" => n.log2(), "ln" => n.ln(), _ => unreachable!() };
            if matches!(name, "sin" | "cos" | "tan") && result.abs() < 1e-14 { Some(Number::zero()) }
            else { float(result) }
        }
        "min" | "max" if !args.is_empty() => {
            let mut result = args[0].clone();
            for n in &args[1..] {
                if (name == "min" && n < &result) || (name == "max" && n > &result) { result = n.clone(); }
            }
            Some(result)
        }
        "sum" | "average" | "avg" if args.len() >= 2 => {
            let mut result = Number::zero();
            for n in args { result = checked(result + n)?; }
            if name == "average" || name == "avg" { result /= BigInt::from(args.len()); }
            checked(result)
        }
        "gcd" if args.len() >= 2 => {
            let denominator = args.iter().fold(BigInt::from(1), |d, n| {
                let mut a = d.clone();
                let mut b = n.denom().clone();
                while !b.is_zero() { let r = &a % &b; a = b; b = r; }
                d / a * n.denom()
            });
            let mut a = (args[0].numer() * (&denominator / args[0].denom())).abs();
            for arg in &args[1..] {
                let mut b = (arg.numer() * (&denominator / arg.denom())).abs();
                while !b.is_zero() { let r = &a % &b; a = b; b = r; }
            }
            checked(Number::new(a, denominator))
        }
        _ => None,
    }
}

pub(crate) fn exact_tree(input: &str) -> Option<(Node, std::collections::HashMap<String, Number>)> {
    if input.len() > 512 { return None; }
    let replaced = input.replace('π', "pi");
    let input = replaced.as_str();
    let mut prefix = "xcastliteral".to_owned();
    while input.contains(&prefix) { prefix.push('x'); }
    let bytes = input.as_bytes();
    let (mut i, mut last) = (0, 0);
    let mut rewritten = String::new();
    let mut literals = std::collections::HashMap::new();
    while i < bytes.len() {
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' { i = (i + 2).min(bytes.len()); }
                else if bytes[i] == b'"' { i += 1; break; }
                else { i += 1; }
            }
        } else if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b':')) { i += 1; }
        } else if bytes[i].is_ascii_digit() || (bytes[i] == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let start = i;
            let radix = if bytes[i..].starts_with(b"0x") || bytes[i..].starts_with(b"0X") { Some(16) }
                else if bytes[i..].starts_with(b"0b") || bytes[i..].starts_with(b"0B") { Some(2) }
                else if bytes[i..].starts_with(b"0o") || bytes[i..].starts_with(b"0O") { Some(8) } else { None };
            if let Some(radix) = radix {
                i += 2;
                while i < bytes.len() && (bytes[i] as char).to_digit(radix).is_some() { i += 1; }
            } else { while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') { i += 1; } }
            if radix.is_none() && i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
                i += 1;
                if i < bytes.len() && matches!(bytes[i], b'+' | b'-') { i += 1; }
                while i < bytes.len() && bytes[i].is_ascii_digit() { i += 1; }
            }
            let number = if let Some(radix) = radix {
                let value = BigInt::parse_bytes(input[start + 2..i].as_bytes(), radix)?;
                if value.bits() > 96 { return None; }
                Number::from_integer(value)
            } else { checked(crate::calculator_money::number(&input[start..i])?)? };
            if literals.len() >= 256 { return None; }
            let name = format!("{prefix}{}", literals.len());
            rewritten.push_str(&input[last..start]);
            rewritten.push_str(&name);
            literals.insert(name, number);
            last = i;
        } else { i += 1; }
    }
    rewritten.push_str(&input[last..]);
    Some((evalexpr::build_operator_tree(&rewritten).ok()?, literals))
}

fn evaluate(node: &Node, depth: usize, used_function: &mut bool, literals: &std::collections::HashMap<String, Number>) -> Option<Number> {
    if depth > 32 { return None; }
    let next = depth + 1;
    let value = match (node.operator(), node.children()) {
        (Operator::Const { value: Value::Int(n) }, []) => Number::from_integer((*n).into()),
        (Operator::VariableIdentifierRead { identifier }, []) if matches!(identifier.as_str(), "pi" | "e" | "tau" | "phi") => {
            constant(identifier)?
        },
        (Operator::VariableIdentifierRead { identifier }, []) => literals.get(identifier)?.clone(),
        (Operator::RootNode, [child]) => evaluate(child, next, used_function, literals)?,
        (Operator::Neg, [child]) => -evaluate(child, next, used_function, literals)?,
        (Operator::FunctionIdentifier { identifier }, [child]) => {
            *used_function = true;
            let child = if matches!(child.operator(), Operator::RootNode) && child.children().len() == 1 { &child.children()[0] } else { child };
            let children = if matches!(child.operator(), Operator::Tuple) { child.children() } else { std::slice::from_ref(child) };
            if children.len() > 64 { return None; }
            let args = children.iter().map(|child| evaluate(child, next, used_function, literals)).collect::<Option<Vec<_>>>()?;
            call(identifier, &args)?
        }
        (Operator::Exp, [left, right]) => {
            fn chain(node: &Node, exponent: Number, depth: usize, used: &mut bool, literals: &std::collections::HashMap<String, Number>) -> Option<Number> {
                if depth > 32 { return None; }
                if let (Operator::Exp, [base, next]) = (node.operator(), node.children()) {
                    let exponent = power(evaluate(next, depth + 1, used, literals)?, exponent)?;
                    chain(base, exponent, depth + 1, used, literals)
                } else { power(evaluate(node, depth + 1, used, literals)?, exponent) }
            }
            let exponent = evaluate(right, next, used_function, literals)?;
            chain(left, exponent, next, used_function, literals)?
        }
        (operator, [left, right]) => {
            let left = evaluate(left, next, used_function, literals)?;
            let right = evaluate(right, next, used_function, literals)?;
            match operator {
                Operator::Add => left + right,
                Operator::Sub => left - right,
                Operator::Mul => left * right,
                Operator::Div if !right.is_zero() => left / right,
                Operator::Mod if !right.is_zero() => {
                    let quotient = (&left / &right).floor().to_integer();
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
    let mut has_constant = false;
    let mut has_operator = false;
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
            if bytes.get(next) == Some(&b'(') && known_function(word) { return true; }
            has_constant |= matches!(word, "pi" | "e" | "tau" | "phi");
        } else if bytes[i..].starts_with("π".as_bytes()) { has_constant = true; i += "π".len(); }
        else { has_operator |= b"+-*/%^".contains(&bytes[i]); i += 1; }
    }
    has_constant && has_operator
}

pub(crate) fn allows_legacy(expression: &str) -> bool {
    fn has_other_function(node: &Node, depth: usize) -> bool {
        if depth > 32 { return false; }
        if let Operator::FunctionIdentifier { identifier } = node.operator() {
            if !known_function(identifier) { return true; }
        }
        node.children().iter().any(|child| has_other_function(child, depth + 1))
    }
    expression.len() <= 512 && evalexpr::build_operator_tree(expression).ok()
        .is_some_and(|node| has_other_function(&node, 0))
}

#[derive(Clone)]
struct Quantity {
    value: Number,
    unit: Option<String>,
    parts: Vec<String>,
    has_quantity: bool,
    percent: bool,
}

fn unit_info(name: &str) -> Option<(u8, Number, Number)> {
    if name == "rad" { return Some((5, Number::from_integer(1.into()), Number::zero())); }
    if name == "deg" { return Some((5, constant("pi")? / BigInt::from(180), Number::zero())); }
    crate::conversion::exact_unit(name)
}

pub(crate) fn in_unit(value: &Number, from: &str, to: &str) -> Option<Number> {
    if let Some(result) = crate::calculator_dimensions::convert_specialized(value, from, to) { return checked(result); }
    let (kind, factor, offset) = unit_info(from)?;
    let (target_kind, target_factor, target_offset) = unit_info(to)?;
    if kind != target_kind { return None; }
    checked((value * factor + offset - target_offset) / target_factor)
}

fn quantity_literal(input: &str) -> Option<Quantity> {
    if let Some((value, unit)) = crate::calculator_dimensions::specialized_quantity(input) {
        return Some(Quantity { value: checked(value)?, unit: Some(unit.clone()), parts: vec![unit], has_quantity: true, percent: false });
    }
    let mut rest = input.trim();
    let mut value = Number::zero();
    let mut units: Vec<String> = Vec::new();
    let negative_compound = rest.starts_with('-');
    while !rest.is_empty() {
        if !units.is_empty() && rest.starts_with(['+', '-']) { return None; }
        let bytes = rest.as_bytes();
        let mut end = usize::from(matches!(bytes.first(), Some(b'-' | b'+')));
        let start = end;
        while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') { end += 1; }
        if end == start { return None; }
        let negative = bytes[0] == b'-';
        let raw = rest[start..end].to_owned();
        let mut amount = crate::calculator_money::number(&raw)?;
        if negative || (negative_compound && !units.is_empty()) { amount = -amount; }
        rest = rest[end..].trim_start();
        let end = rest.char_indices().take_while(|(_, ch)| ch.is_ascii_alphabetic() || *ch == '-' || *ch == '°')
            .map(|(i, ch)| i + ch.len_utf8()).last().unwrap_or(0);
        if end == 0 { return None; }
        let unit = &rest[..end];
        if matches!(unit.to_ascii_lowercase().as_str(), "d" | "in" | "us-gal" | "us-gallon" | "us-gallons" | "imp-gal" | "imperial-gallon" | "imperial-gallons" | "us-fl-oz") { return None; }
        if unit.eq_ignore_ascii_case("k") && units.is_empty() && rest[end..].trim().is_empty() {
            return Some(Quantity { value: checked(amount * BigInt::from(1000))?, unit: None, parts: Vec::new(), has_quantity: true, percent: false });
        }
        let (kind, _, _) = unit_info(unit)?;
        if kind == 3 && !units.is_empty() { return None; }
        if !units.is_empty() && unit_info(&units[0])?.0 == 3 { return None; }
        if let Some(first) = units.first() { value += in_unit(&amount, unit, first)?; }
        else { value = amount; }
        units.push(unit.to_owned());
        if units.len() > 8 { return None; }
        rest = rest[end..].trim_start();
    }
    let unit = units.first()?.clone();
    checked(value.clone())?;
    Some(Quantity { value, unit: Some(unit), parts: units, has_quantity: true, percent: false })
}

fn quantity_expression(input: &str, depth: usize) -> Option<Quantity> {
    if depth > 32 { return None; }
    let input = input.trim();
    if let Some(value) = quantity_literal(input) { return Some(value); }
    if let Some(value) = crate::calculator_dimensions::dimensionless(input) {
        return Some(Quantity { value: checked(value)?, unit: None, parts: Vec::new(), has_quantity: true, percent: false });
    }
    let mut level = 0usize;
    let mut additive = None;
    let mut multiplicative = None;
    let mut exponent = None;
    for (i, byte) in input.bytes().enumerate() {
        match byte {
            b'(' => level += 1,
            b')' => level = level.checked_sub(1)?,
            b'+' | b'-' if level == 0 && i > 0 && !matches!(input.as_bytes()[i - 1], b'e' | b'E')
                && input[..i].bytes().rev().find(|c| !c.is_ascii_whitespace()).is_some_and(|c| !b"+-*/^(,".contains(&c)) => additive = Some((i, byte)),
            b'*' | b'/' if level == 0 && i > 0 && (byte != b'/' || !crate::calculator_dimensions::unit_slash(input, i)) => multiplicative = Some((i, byte)),
            b'%' if level == 0 && i > 0 && i + 1 < input.len() => multiplicative = Some((i, byte)),
            b'^' if level == 0 && i > 0 && exponent.is_none() => exponent = Some(i),
            _ => {}
        }
    }
    if additive.is_none() {
        if let Some((i, byte)) = multiplicative {
            let left = quantity_expression(&input[..i], depth + 1)?;
            let right = quantity_expression(&input[i + 1..], depth + 1)?;
            if left.unit.is_some() && right.unit.is_some() { return None; }
            if matches!(byte, b'/' | b'%') && (right.unit.is_some() || right.value.is_zero()) { return None; }
            if left.has_quantity || right.has_quantity {
                let value = checked(match byte { b'*' => &left.value * &right.value, b'/' => &left.value / &right.value,
                    b'%' => &left.value - &right.value * (&left.value / &right.value).floor().to_integer(), _ => return None })?;
                let percent = if byte == b'*' { left.percent && right.percent } else { left.percent && !right.percent };
                let template = if left.unit.is_some() { left } else { right };
                return Some(Quantity { value, percent, has_quantity: true, ..template });
            }
        }
        if let Some(i) = exponent {
            let left = quantity_expression(&input[..i], depth + 1)?;
            let right = quantity_expression(&input[i + 1..], depth + 1)?;
            if left.unit.is_some() || right.unit.is_some() { return None; }
            if left.has_quantity || right.has_quantity {
                return Some(Quantity { value: power(left.value, right.value)?, unit: None, parts: Vec::new(), has_quantity: true, percent: false });
            }
        }
        if input.starts_with('(') && input.ends_with(')') {
            let mut nesting = 0usize;
            let mut whole = true;
            for (i, byte) in input.bytes().enumerate() {
                match byte { b'(' => nesting += 1, b')' => {
                    nesting = nesting.checked_sub(1)?;
                    if nesting == 0 && i + 1 != input.len() { whole = false; break; }
                }, _ => {} }
            }
            if whole && nesting == 0 { return quantity_expression(&input[1..input.len() - 1], depth + 1); }
        }
        if let Some(rest) = input.strip_prefix('-') {
            let mut value = quantity_expression(rest, depth + 1)?;
            value.value = checked(-value.value)?;
            return Some(value);
        }
        if let Some(rest) = input.strip_prefix('+') { return quantity_expression(rest, depth + 1); }
    }
    if let Some((i, byte)) = additive {
        let mut left = quantity_expression(&input[..i], depth + 1)?;
        let right = quantity_expression(&input[i + 1..], depth + 1)?;
        if left.unit.is_none() && right.unit.is_none() && (left.has_quantity || right.has_quantity) {
            let right_value = if right.percent && !left.percent { checked(&left.value * &right.value)? } else { right.value };
            left.value = checked(if byte == b'+' { left.value + right_value } else { left.value - right_value })?;
            left.percent &= right.percent;
            left.has_quantity = true;
            return Some(left);
        }
        if left.unit.is_some() || right.unit.is_some() {
            let target = left.unit.as_deref().or(right.unit.as_deref())?;
            let right_value = if let Some(unit) = &right.unit { in_unit(&right.value, unit, target)? } else { right.value.clone() };
            left.value = checked(if byte == b'+' { left.value + right_value } else { left.value - right_value })?;
            if left.unit.is_none() && right.unit.is_some() {
                left.unit = right.unit.clone();
                left.parts = right.parts.clone();
            }
            if let (Some(left_unit), Some(right_unit)) = (&left.unit, &right.unit) {
                if unit_info(left_unit).is_some_and(|info| info.0 == 4) && !left.parts.iter().any(|part| part == right_unit) { left.parts.push(right_unit.clone()); }
            }
            left.has_quantity = true;
            return Some(left);
        }
    }
    if let Some(percent) = input.strip_suffix('%') {
        let mut result = quantity_expression(percent, depth + 1)?;
        if result.unit.is_some() { return None; }
        if !result.percent { result.value /= BigInt::from(100); }
        result.percent = true;
        result.has_quantity = true;
        return Some(result);
    }
    if let Some(open) = input.find('(') {
        let name = input[..open].trim();
        if name.bytes().all(|b| b.is_ascii_alphanumeric()) && input.ends_with(')') {
            let body = &input[open + 1..input.len() - 1];
            let mut level = 0usize;
            let mut start = 0;
            let mut args = Vec::new();
            for (i, byte) in body.bytes().enumerate() {
                match byte {
                    b'(' => { level += 1; if level > 32 { return None; } }
                    b')' => level = level.checked_sub(1)?,
                    b',' if level == 0 => {
                        args.push(quantity_expression(&body[start..i], depth + 1)?);
                        if args.len() > 64 { return None; }
                        start = i + 1;
                    }
                    _ => {}
                }
            }
            if level != 0 { return None; }
            args.push(quantity_expression(&body[start..], depth + 1)?);
            if args.len() > 64 { return None; }
            let angle = matches!(name, "asin" | "acos" | "atan");
            let drop_unit = matches!(name, "sin" | "cos" | "tan" | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" | "exp" | "log" | "log10" | "log2" | "ln") || angle;
            if drop_unit && args.len() == 1 {
                let arg = &args[0];
                let value = if matches!(name, "sin" | "cos" | "tan") && arg.unit.as_deref() == Some("deg") {
                    in_unit(&arg.value, "deg", "rad")?
                } else { arg.value.clone() };
                let value = call(name, &[value])?;
                return Some(Quantity { value, unit: angle.then(|| "rad".to_owned()), parts: if angle { vec!["rad".to_owned()] } else { Vec::new() }, has_quantity: true, percent: false });
            }
            if let Some(anchor) = args.iter().find_map(|arg| arg.unit.as_deref()) {
                if !matches!(name, "min" | "max" | "sum" | "average" | "avg" | "gcd" | "abs" | "round" | "floor" | "ceil") { return None; }
                let target = anchor;
                let mut values = Vec::new();
                for (index, arg) in args.iter().enumerate() {
                    if name == "round" && index == 1 && arg.unit.is_some() { return None; }
                    values.push(if let Some(unit) = &arg.unit { in_unit(&arg.value, unit, target)? } else { arg.value.clone() });
                }
                let value = if name == "round" && template_has_multiple_parts(&args[0]) {
                    let last = args[0].parts.last()?;
                    values[0] = in_unit(&values[0], target, last)?;
                    in_unit(&call(name, &values)?, last, target)?
                } else { call(name, &values)? };
                if matches!(name, "floor" | "ceil") {
                    return Some(Quantity { value, unit: None, parts: Vec::new(), has_quantity: true, percent: false });
                }
                return Some(Quantity { value, has_quantity: true, ..args[0].clone() });
            }
            if args.iter().any(|arg| arg.has_quantity) {
                let values = args.iter().map(|arg| arg.value.clone()).collect::<Vec<_>>();
                return Some(Quantity { value: call(name, &values)?, unit: None, parts: Vec::new(), has_quantity: true, percent: false });
            }
        }
    }
    let (tree, literals) = exact_tree(input)?;
    let mut used = false;
    Some(Quantity { value: evaluate(&tree, depth, &mut used, &literals)?, unit: None, parts: Vec::new(), has_quantity: false, percent: false })
}

fn template_has_multiple_parts(quantity: &Quantity) -> bool { quantity.parts.len() > 1 }

fn display_unit(unit: &str, singular: bool) -> &str {
    match unit.to_ascii_lowercase().as_str() {
        "h" | "hr" | "hrs" | "hour" | "hours" => if singular { "hour" } else { "hours" },
        "ft" | "foot" | "feet" => if singular { "foot" } else { "feet" },
        "in" | "inch" | "inches" => if singular { "inch" } else { "inches" },
        "ml" | "milliliter" | "milliliters" => "mL",
        "l" | "liter" | "liters" => "L",
        "mm" | "millimeter" | "millimeters" => "mm",
        "cm" | "centimeter" | "centimeters" => "cm",
        "m" | "meter" | "meters" => "m",
        "km" | "kilometer" | "kilometers" => "km",
        "yd" | "yard" | "yards" => "yd",
        "mi" | "mile" | "miles" => "mi",
        "mg" | "milligram" | "milligrams" => "mg",
        "g" | "gram" | "grams" => "g",
        "kg" | "kilogram" | "kilograms" => "kg",
        "oz" | "ounce" | "ounces" => "oz",
        "lb" | "lbs" | "pound" | "pounds" => "lb",
        "k" | "kelvin" => "K",
        "s" | "sec" | "secs" | "second" | "seconds" => "s",
        "min" | "mins" | "minute" | "minutes" => "min",
        "d" | "day" | "days" => if singular { "day" } else { "days" },
        "c" | "°c" | "celsius" => "°C",
        "f" | "°f" | "fahrenheit" => "°F",
        _ => unit,
    }
}

pub(crate) fn standalone_meters(expression: &str) -> Option<String> {
    let mut quantity = quantity_literal(expression)?;
    let first = quantity.parts.first()?.to_ascii_lowercase();
    if !matches!(first.as_str(), "m" | "meter" | "meters")
        || quantity.parts.len() > 2
        || quantity.parts.get(1).is_some_and(|unit| !unit.eq_ignore_ascii_case("cm")) {
        return None;
    }
    quantity.value = in_unit(&quantity.value, &first, "ft")?;
    quantity.unit = Some("ft".to_owned());
    quantity.parts = vec!["ft".to_owned(), "in".to_owned()];
    format_quantity(&quantity, false)
}

pub(crate) fn quantity_calculate(expression: &str) -> Option<String> {
    let (body, destination) = if let Some((body, dest)) = expression.rsplit_once(" to ") {
        (body, Some(dest.trim()))
    } else { (expression, None) };
    let (mut result, trailing_plus) = if let Some(result) = quantity_expression(body, 0) {
        (result, false)
    } else {
        let prefix = destination.is_none().then(|| body.trim_end().strip_suffix('+')).flatten()?;
        let result = quantity_expression(prefix, 0)?;
        if result.unit.is_none() { return None; }
        (result, true)
    };
    if !result.has_quantity { return None; }
    if result.unit.is_none() && destination.is_none() {
        if result.percent {
            let points = &result.value * BigInt::from(100);
            return Some(format!("{}%", crate::calculator_money::format_percentage(&points)?));
        }
        return crate::calculator_money::format_number(&result.value);
    }
    let source = result.unit.as_ref()?.clone();
    if let Some(dest) = destination {
        result.value = in_unit(&result.value, &source, dest)?;
        result.parts = vec![dest.to_owned()];
        result.unit = Some(dest.to_owned());
    }
    format_quantity(&result, trailing_plus || destination.is_some() || quantity_literal(body).is_none())
}

fn format_quantity(result: &Quantity, evaluated: bool) -> Option<String> {
    let first = result.unit.as_deref()?;
    if result.parts.len() == 1 {
        if let Some(label) = crate::calculator_dimensions::specialized_unit(first) { return Some(format!("{} {label}", crate::calculator_money::format_specialized_unit(&result.value)?)); }
        let number = if evaluated { crate::calculator_money::format_specialized_unit(&result.value)? }
            else { crate::calculator_money::format_number(&result.value)? };
        if first == "deg" { return Some(format!("{number}°")); }
        return Some(format!("{number} {}", display_unit(first, result.value.abs() == Number::from_integer(1.into()))));
    }
    let sign = if result.value.is_negative() { "-" } else { "" };
    let mut remaining = result.value.abs();
    let mut output = Vec::new();
    for (index, unit) in result.parts.iter().enumerate() {
        let current = in_unit(&remaining, first, unit)?;
        let part = if index + 1 == result.parts.len() { current } else { current.floor() };
        remaining -= in_unit(&part, unit, first)?;
        if !part.is_zero() {
            let label = display_unit(unit, part == Number::from_integer(1.into()));
            output.push(format!("{} {}", crate::calculator_money::format_number(&part)?, label));
        }
    }
    if output.is_empty() { output.push(format!("0 {}", display_unit(first, false))); }
    Some(format!("{sign}{}", output.join(" ")))
}

fn numeric_value(expression: &str, functions: bool) -> Option<Number> {
    let (tree, literals) = exact_tree(expression)?;
    let mut used_function = false;
    let result = evaluate(&tree, 0, &mut used_function, &literals)?;
    if !functions && used_function { return None; }
    Some(result)
}

pub(crate) fn value(expression: &str) -> Option<Number> {
    numeric_value(expression, false)
}

pub(crate) fn arithmetic(expression: &str) -> Option<String> {
    crate::calculator_money::format_number(&numeric_value(expression, true)?)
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
    if let Some(result) = quantity_calculate(expression) { return Some(result); }
    let (tree, literals) = exact_tree(expression)?;
    let mut used_function = false;
    let result = evaluate(&tree, 0, &mut used_function, &literals)?;
    if !used_function && !claims(expression) { return None; }
    crate::calculator_money::format_number(&result)
}

#[cfg(test)]
mod tests {
    use super::{allows_legacy, calculate, claims};

    #[test]
    fn trailing_plus_on_top_level_unit_expression_matches_native() {
        let fixture = include_str!("../../../docs/evidence/2026-11-15-r4-trailing-plus-reference/native.jsonl");
        for line in fixture.lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            if !matches!(input, "1 m/s + 2 m/s +" | "1 m/s + 2 m/s+ " | "1 m/s +" |
                "1 m/s + 2 m/s ++" | "1 m/s + 2 m/s + -" | "1 m/s + 2 m/s + +" |
                "1 m/s + 2 m/s + garbage" | "1 m/s + 2 m/s + to km/h" |
                "(1 m/s + 2 m/s +)" | "(1 m/s + 2 m/s) +" | "1 m/s + (2 m/s +)" |
                "1 m + 2 m +" | "1 m +" | "1 m/s + 2 s +" | "1 m/s + 2 m/s + 3 m/s +") { continue; }
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
        }
    }

    #[test]
    fn normalized_percentages_keep_their_type_through_arithmetic() {
        for (input, expected) in [
            ("((2*pi)%)", "6.2831853072%"),
            ("(((2*pi)%)*2)", "0.1256637061"),
            ("(((2*pi)%)/2)", "3.1415926536%"),
            ("((2*pi)%(3))", "0.2831853072"),
            ("((50%)*pi)", "1.5707963268"),
            ("(2+((50%)*pi))", "3.5707963268"),
            ("(((5%)*(3))*pi)", "0.471238898"),
            ("(2*(3m))", "6 m"),
        ] { assert_eq!(calculate(input).as_deref(), Some(expected), "{input}"); }
    }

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
            ("average(1,2,3)", "2"), ("avg(1,2,3)", "2"), ("sin(pi)", "0"), ("cos(pi/2)", "0"),
            ("sin(5e-15)", "0"), ("sin(1e-14)", "1e-14"), ("gcd(12,18)", "6"),
            ("round(1234,-2)", "1,200"), ("round(1/8,2)", "0.13"),
            ("round(1.005,2)", "1.01"), ("round(-1.5)", "-2"), ("sin(pi/2)", "1"),
            ("sqrt(4)+2^3^2", "514"), ("sum(1/10,2/10)", "0.3"),
        ] { assert_eq!(calculate(expression).as_deref(), Some(expected), "{expression}"); }
    }

    #[test]
    fn measured_functions_constants_and_angles() {
        for (expression, expected) in [
            ("tan(1)", "1.5574077247"), ("asin(1)+1", "2.5707963268 rad"),
            ("sin(asin(1))", "1"), ("asin(1) to deg", "90°"),
            ("sin(90deg)", "1"), ("cos(180deg)", "-1"), ("tan(45deg)", "1"),
            ("cosh(1h)", "1.5430806348"), ("log2(8)", "3"), ("cbrt(-8)", "-2"),
            ("e+0", "2.7182818285"), ("tau+0", "6.2831853072"),
            ("phi+0", "1.6180339887"), ("π+0", "3.1415926536"),
            ("e*1e15-2718281828459045", "0.2353602875"),
        ] { assert_eq!(calculate(expression).as_deref(), Some(expected), "{expression}"); }
        for expression in ["asin(1.1)", "acosh(0)", "atanh(1)", "exp(1000)", "cbrt(1h)"] {
            assert!(calculate(expression).is_none(), "{expression}");
        }
        for expression in ["e", "tau", "phi", "π", "pine+1", "\"pi\"+1"] { assert!(!claims(expression), "{expression}"); }
    }

    #[test]
    fn numeric_literals_keep_source_precision() {
        for (expression, expected) in [
            ("floor(1.99999999999999999)", "2"),
            ("ceil(1.0000000000000001)", "1"),
            ("floor(9007199254740993)-9007199254740993", "-3"),
            ("floor(9007199254740995)-9007199254740995", "5"),
            ("floor(12345678901234567)-12345678901234567", "33"),
            ("floor(1234567890123456)-1234567890123456", "4"),
            ("ceil(-9007199254740993)+9007199254740993", "3"),
            ("floor(9999999999999999)-9999999999999999", "1"),
            ("sqrt(9007199254740993)-94906265.6242516", "0"),
            ("sin(1)*1e15-841470984807897", "0"),
            ("round(9007199254740993,0)-9007199254740993", "0"),
            ("round(1,309)", "1"),
            ("abs((1.0000000000000001-1)*1e16)", "1"),
            ("sum(.5,1e-1,2E+0)", "2.6"),
            ("max(sum(0.1,0.2),0.3)", "0.3"),
        ] { assert_eq!(calculate(expression).as_deref(), Some(expected), "{expression}"); }
        assert_eq!(super::arithmetic("(2^0.5)*1e15-1414213562373100").as_deref(), Some("0"));
        for expression in ["abs(1e+)", "abs(1.2.3)", "abs(xcastliteral0)", "abs(2^4096)", "abs(1^4096)", "round(1,-29)"] {
            assert!(calculate(expression).is_none(), "{expression}");
        }
    }

    #[test]
    fn unit_lists_convert_to_first_units_and_preserve_compound_format() {
        for (expression, expected) in [
            ("sum(1h,30min)", "1.5 hours"), ("average(1h,30min)", "0.75 hours"), ("avg(1h,30min)", "0.75 hours"),
            ("sum(-274C,0C)", "-274 °C"), ("avg(-274C,0C)", "-137 °C"),
            ("max(1day,0day)", "1 day"), ("max(2day,0day)", "2 days"),
            ("max(1meter,0m)", "1 m"), ("max(1liter,0l)", "1 L"),
            ("max(1second,0s)", "1 s"), ("max(1k,0k)", "1,000"),
            ("max(30min,1h)", "60 min"), ("sum(30min,1h)", "90 min"),
            ("sum(1h,sum(30min,15min))", "1.75 hours"),
            ("gcd(60min,30min)", "30 min"), ("sum(1h,2)", "3 hours"),
            ("sum(2,1h)", "3"), ("sum(1h,2,30min)", "3.5 hours"),
            ("sum(1kg,500g)", "1.5 kg"), ("min(1km,500m)", "0.5 km"),
            ("round(1.25h,1)", "1.3 hours"), ("abs(-2h)", "2 hours"),
            ("max(2hours 30min,200min)", "3 hours 20 min"),
            ("sum(2h30min,40min)", "3 hours 10 min"),
            ("max(1h,30min) to min", "60 min"), ("sum(0C,32F)", "0 °C"),
            ("max(0C,40F)", "4.4444444444 °C"),
            ("average(0°C,100°C)", "50 °C"), ("sum(1h,10%)", "1.1 hours"),
            ("round(2h30min)", "2 hours 30 min"),
            ("min(-1h30min,0h)", "-1 hour 30 min"),
            ("max(1h,30min)+30min", "1 hour 30 min"),
            ("max(3h,1h)-1h-1h", "1 hour"),
            ("sum(1h,30min)*2", "3 hours"), ("max(1h,30min)/2", "0.5 hours"),
            ("(sum(1h,30min)+30min)*2", "4 hours"), ("-max(1h,30min)", "-1 hour"),
        ] { assert_eq!(calculate(expression).as_deref(), Some(expected), "{expression}"); }
        for expression in ["max(1h,2kg)", "sum(1m,2s)", "sum(1h,unknown)", "sqrt(4m)", "sum(1h,30min) to kg",
            "sum(1C2F,3C)", "sum(1h,30min)*2h", "2/sum(1h,30min)", "sum(1h,30min)/0",
            "max(1d,0d)", "max(1in,0in)", "sum(1e3m,2m)"] {
            assert!(calculate(expression).is_none(), "{expression}");
        }
    }

    #[test]
    fn rejects_invalid_calls_and_unsafe_expressions() {
        for expression in ["2+2", "unknown(2)", "sqrt(-1)", "sqrt(1/0)", "sqrt(1,2)",
            "sum()", "sum(1)", "average(1)", "round(1,1.5)", "sqrt(4) trailing", "sqrt(4); 1",
            "sqrt(1e309)", "sqrt(4", "sqrt(4))"] {
            assert!(calculate(expression).is_none(), "{expression}");
        }
        assert!(calculate(&format!("sqrt({}1{})", "(".repeat(33), ")".repeat(33))).is_none());
    }
}
