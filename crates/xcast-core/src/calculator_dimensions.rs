//! Bounded compound-unit calculations with exact rational factors.
// shortcut: bounded measured dimensional grammar; extend from native observations.
use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive, Zero};

type Number = BigRational;
#[derive(Clone)]
struct Unit { dims: [i8; 3], factor: Number, label: String }
#[derive(Clone)]
struct Quantity { value: Number, unit: Unit }

fn factor(s: &str) -> Option<Number> {
    if let Some((a, b)) = s.split_once('/') {
        let divisor = crate::calculator_money::number(b)?;
        if divisor.is_zero() { return None; }
        Some(crate::calculator_money::number(a)? / divisor)
    }
    else { crate::calculator_money::number(s) }
}
fn unit(text: &str) -> Option<Unit> {
    let raw = text.trim();
    // Preserve SI prefix case distinctions (`mW` milliwatt vs `MW` megawatt, `mWh` vs `MWh`).
    match raw {
        "mW" => return Some(Unit { dims: [2, 1, -3], factor: factor("0.001")?, label: "mW".into() }),
        "MW" => return Some(Unit { dims: [2, 1, -3], factor: factor("1000000")?, label: "MW".into() }),
        "mWh" => return Some(Unit { dims: [2, 1, -2], factor: factor("3.6")?, label: "mWh".into() }),
        "MWh" => return Some(Unit { dims: [2, 1, -2], factor: factor("3600000000")?, label: "MWh".into() }),
        _ => {}
    }
    let normalized = raw.to_lowercase().replace('²', "2").replace('³', "3")
        .replace('^', "").replace(" per ", "/").replace(" / ", "/");
    let normalized = normalized.split_once('/').map_or_else(|| normalized.clone(), |(a, b)| format!("{}/{}", a.trim(), b.trim()));
    let (dims, ratio, label) = match normalized.as_str() {
        "m/s" | "m/second" | "meter/second" | "meters/second" => ([1,0,-1], "1", "m/s"),
        "km/h" | "km/hour" | "kilometer/hour" | "kilometers/hour" => ([1,0,-1], "5/18", if text.to_lowercase().contains(" per ") { "km/hour" } else { "km/h" }),
        "mph" | "mile/hour" | "miles/hour" => ([1,0,-1], "0.44704", "mph"),
        "ft/s" | "feet/second" | "foot/second" => ([1,0,-1], "0.3048", "ft/s"),
        "knot" | "knots" => ([1,0,-1], "463/900", "kn"),
        "m2" | "square meter" | "square meters" | "square metre" | "square metres" | "sq m" => ([2,0,0], "1", "m²"),
        "cm2" | "square centimeter" | "square centimeters" | "square centimetre" | "square centimetres" => ([2,0,0], "0.0001", "cm²"),
        "mm2" => ([2,0,0], "0.000001", "mm²"),
        "in2" | "square inch" | "square inches" | "sq in" => ([2,0,0], "0.00064516", "in²"),
        "ft2" | "square foot" | "square feet" | "sq ft" => ([2,0,0], "0.09290304", "ft²"),
        "km2" | "square kilometer" | "square kilometers" => ([2,0,0], "1000000", "km²"),
        "acre" | "acres" | "ac" => ([2,0,0], "4046.8564224", "ac"),
        "hectare" | "hectares" | "ha" => ([2,0,0], "10000", "ha"),
        "m3" | "cubic meter" | "cubic meters" => ([3,0,0], "1", "m³"),
        "l" | "liter" | "liters" | "litre" | "litres" => ([3,0,0], "0.001", "L"),
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => ([3,0,0], "0.000001", "mL"),
        "us-gal" | "us-gallon" | "us-gallons" => ([3,0,0], "0.003785411784", "us-gal"),
        "imp-gal" | "imperial-gallon" | "imperial-gallons" => ([3,0,0], "0.00454609", "imp-gal"),
        "l/s" | "l/sec" | "l/second" | "liter/s" | "liters/s" | "liter/second" | "liters/second" => ([3,0,-1], "0.001", "L/s"),
        "l/min" | "l/m" | "lpm" | "liter/min" | "liters/min" | "liter/minute" | "liters/minute" => ([3,0,-1], "0.001/60", "L/min"),
        "l/h" | "l/hr" | "l/hour" | "lph" | "liter/h" | "liters/h" | "liter/hour" | "liters/hour" => ([3,0,-1], "0.001/3600", "L/h"),
        "ml/s" | "ml/sec" | "ml/second" | "milliliter/second" | "milliliters/second" => ([3,0,-1], "0.000001", "mL/s"),
        "ml/min" | "ml/minute" | "milliliter/minute" | "milliliters/minute" => ([3,0,-1], "0.000001/60", "mL/min"),
        "ml/h" | "ml/hr" | "ml/hour" | "milliliter/hour" | "milliliters/hour" => ([3,0,-1], "0.000001/3600", "mL/h"),
        "m3/s" | "cubic meter/second" | "cubic meters/second" => ([3,0,-1], "1", "m³/s"),
        "m3/min" | "cubic meter/minute" | "cubic meters/minute" => ([3,0,-1], "1/60", "m³/min"),
        "m3/h" | "m3/hour" | "cubic meter/hour" | "cubic meters/hour" => ([3,0,-1], "1/3600", "m³/h"),
        "gal/s" | "us-gal/s" | "gallon/second" | "gallons/second" => ([3,0,-1], "0.003785411784", "gal/s"),
        "gal/min" | "gpm" | "us-gal/min" | "gallon/min" | "gallons/min" | "gallon/minute" | "gallons/minute" => ([3,0,-1], "0.003785411784/60", "gal/min"),
        "gal/h" | "gph" | "us-gal/h" | "gallon/hour" | "gallons/hour" => ([3,0,-1], "0.003785411784/3600", "gal/h"),
        "imp-gal/min" | "imperial-gallon/minute" => ([3,0,-1], "0.00454609/60", "imp-gal/min"),
        "kg/m3" => ([-3,1,0], "1", "kg/m³"),
        "g/cm3" => ([-3,1,0], "1000", "g/cm³"),
        "lb/ft3" => ([-3,1,0], "0.45359237/0.028316846592", "lb/ft³"),
        "m/s2" => ([1,0,-2], "1", "m/s²"),
        "ft/s2" => ([1,0,-2], "0.3048", "ft/s²"),
        "n" | "newton" | "newtons" => ([1,1,-2], "1", "N"),
        "j" | "joule" | "joules" => ([2,1,-2], "1", "J"),
        "kj" | "kilojoule" | "kilojoules" => ([2,1,-2], "1000", "kJ"),
        "mj" | "megajoule" | "megajoules" => ([2,1,-2], "1000000", "MJ"),
        "wh" | "watt-hour" | "watt-hours" => ([2,1,-2], "3600", "Wh"),
        "kwh" | "kilowatt-hour" | "kilowatt-hours" => ([2,1,-2], "3600000", "kWh"),
        "gwh" | "gigawatt-hour" | "gigawatt-hours" => ([2,1,-2], "3600000000000", "GWh"),
        "cal" | "calorie" | "calories" => ([2,1,-2], "4.184", "cal"),
        "kcal" | "kilocalorie" | "kilocalories" => ([2,1,-2], "4184", "kcal"),
        "mw" | "milliwatt" | "milliwatts" => ([2,1,-3], "0.001", "mW"),
        "w" | "watt" | "watts" | "j/s" => ([2,1,-3], "1", if normalized == "j/s" { "J/s" } else { "W" }),
        "kw" | "kilowatt" | "kilowatts" => ([2,1,-3], "1000", "kW"),
        "megawatt" | "megawatts" => ([2,1,-3], "1000000", "MW"),
        "gw" | "gigawatt" | "gigawatts" => ([2,1,-3], "1000000000", "GW"),
        "horsepower" | "hp" => ([2,1,-3], "745.69987158227022", "hp"),
        "pa" | "n/m2" => ([-1,1,-2], "1", if normalized == "pa" { "Pa" } else { "N/m²" }),
        "kpa" => ([-1,1,-2], "1000", "kPa"),
        "bar" => ([-1,1,-2], "100000", "bar"),
        "psi" => ([-1,1,-2], "4.4482216152605/0.00064516", "psi"),
        "atm" => ([-1,1,-2], "101325", "atm"),
        _ => {
            let (kind, value, offset) = crate::conversion::exact_unit(&normalized)?;
            if !offset.is_zero() || kind == 3 { return None; }
            let (dims, label) = match kind {
                0 => ([1,0,0], match normalized.as_str() { "m" | "meter" | "meters" => "m", "km" | "kilometer" | "kilometers" => "km", "cm" | "centimeter" | "centimeters" => "cm", "ft" | "foot" | "feet" => "ft", "mi" | "mile" | "miles" => "mi", _ => return None }),
                1 => ([0,1,0], match normalized.as_str() { "kg" | "kilogram" | "kilograms" => "kg", "g" | "gram" | "grams" => "g", _ => return None }),
                4 => ([0,0,1], match normalized.as_str() { "s" | "sec" | "secs" | "second" | "seconds" => "s", "min" | "mins" | "minute" | "minutes" => "min", "h" | "hr" | "hrs" | "hour" | "hours" => "hour", "d" | "day" | "days" => "day", _ => return None }),
                _ => return None,
            };
            return Some(Unit { dims, factor: value, label: label.into() });
        }
    };
    Some(Unit { dims, factor: factor(ratio)?, label: label.into() })
}

fn compound_duration_quantity(text: &str) -> Option<Quantity> {
    let mut rest = text.trim();
    if rest.is_empty() || rest.starts_with(['+', '-']) {
        return None;
    }
    let mut total_secs = Number::zero();
    let mut terms = 0usize;
    let mut seen_labels: Vec<&'static str> = Vec::new();
    while !rest.is_empty() {
        let mut num_end = 0usize;
        for (i, c) in rest.char_indices() {
            if c.is_ascii_digit() || c == '.' {
                num_end = i + c.len_utf8();
            } else {
                break;
            }
        }
        if num_end == 0 {
            return None;
        }
        let val = factor(&rest[..num_end])?;
        rest = rest[num_end..].trim_start();
        let unit_end = rest
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_alphabetic())
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .unwrap_or(0);
        if unit_end == 0 {
            return None;
        }
        let raw_unit = &rest[..unit_end];
        let (secs_factor, canonical) = match raw_unit.to_ascii_lowercase().as_str() {
            "d" | "day" | "days" => ("86400", "day"),
            "h" | "hr" | "hrs" | "hour" | "hours" => ("3600", "hour"),
            "min" | "mins" | "minute" | "minutes" => ("60", "min"),
            "s" | "sec" | "secs" | "second" | "seconds" => ("1", "s"),
            _ => return None,
        };
        if seen_labels.contains(&canonical) {
            return None;
        }
        seen_labels.push(canonical);
        total_secs += val * factor(secs_factor)?;
        terms += 1;
        if terms > 4 {
            return None;
        }
        rest = rest[unit_end..].trim_start();
    }
    if terms < 2 {
        return None;
    }
    Some(Quantity {
        value: crate::calculator_money::decimal_value(total_secs)?,
        unit: Unit { dims: [0, 0, 1], factor: factor("1")?, label: "s".into() },
    })
}

fn quantity(text: &str) -> Option<Quantity> {
    let s = text.trim();
    if s.starts_with('(') {
        let mut depth = 0usize;
        for (i, c) in s.char_indices() {
            match c {
                '(' => { depth += 1; if depth > 32 { return None; } },
                ')' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        let value = crate::calculator_functions::value(&s[..=i])?;
                        return Some(Quantity { value: crate::calculator_money::decimal_value(value)?, unit: unit(&s[i+1..])? });
                    }
                },
                _ => {}
            }
        }
        return None;
    }
    let mut end = 0;
    for (i, c) in s.char_indices() {
        if c.is_ascii_digit() || c == '.' || (i == 0 && matches!(c, '+' | '-')) || ((c == '+' || c == '-') && s[..i].ends_with(['e', 'E'])) || matches!(c, 'e' | 'E') { end = i + c.len_utf8(); }
        else { break; }
    }
    if end > 0 {
        let raw = &s[..end];
        if let Some(value) = if let Some(n) = raw.strip_prefix('-') { factor(n).map(|v| -v) } else { factor(raw.strip_prefix('+').unwrap_or(raw)) } {
            if let Some(u) = unit(&s[end..]) {
                return Some(Quantity { value: crate::calculator_money::decimal_value(value)?, unit: u });
            }
        }
    }
    compound_duration_quantity(s)
}

fn specialized(u: &Unit) -> bool {
    !matches!(u.dims, [1,0,0] | [0,1,0] | [0,0,1] | [3,0,0]) || u.label == "m³"
}

pub(crate) fn specialized_quantity(input: &str) -> Option<(Number, String)> {
    let q = quantity(input)?;
    matches!(
        q.unit.label.as_str(),
        "m/s" | "km/h" | "ft/s" | "mph" | "m²" | "cm²" | "mm²" | "ft²" | "in²" | "km²"
            | "ac" | "ha" | "N" | "W" | "mW" | "kW" | "MW" | "GW"
            | "L/s" | "L/min" | "L/h" | "mL/s" | "mL/min" | "mL/h"
            | "m³/s" | "m³/min" | "m³/h" | "gal/s" | "gal/min" | "gal/h" | "imp-gal/min"
    )
    .then_some((q.value, q.unit.label))
}

pub(crate) fn specialized_unit(input: &str) -> Option<String> {
    let u = unit(input)?;
    specialized(&u).then_some(u.label)
}

pub(crate) fn convert_specialized(value: &Number, from: &str, to: &str) -> Option<Number> {
    let source = unit(from)?;
    let target = unit(to)?;
    if source.dims != target.dims || !(specialized(&source) || specialized(&target)) { return None; }
    Some(value * source.factor / target.factor)
}

pub(crate) fn unit_slash(input: &str, at: usize) -> bool {
    let boundary = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | '+' | '-' | '*' | '/');
    let left = input[..at].trim_end();
    let start = left.char_indices().rev().find(|(_, c)| boundary(*c)).map_or(0, |(i, c)| i + c.len_utf8());
    let right = input[at + 1..].trim_start();
    let end = right.find(boundary).unwrap_or(right.len());
    let candidate = format!("{}/{}", &left[start..], &right[..end]);
    specialized_unit(&candidate).is_some() || specialized_quantity(&candidate).is_some()
}

// A slash can be part of a unit, and signs can be part of a number. Only
// accept a split when both sides independently parse as quantities.
fn binary(expression: &str) -> Option<(Quantity, Quantity, u8)> {
    for (i, c) in expression.char_indices() {
        if matches!(c, '+' | '-' | '*' | '/') {
            if let (Some(a), Some(b)) = (quantity(&expression[..i]), quantity(&expression[i + 1..])) {
                return Some((a, b, c as u8));
            }
        }
    }
    None
}

// Dimensional products retain ordered factors until cancellation and display.
#[derive(Clone)]
struct ChainFactor { label: String, dims: [i8; 3], factor: Number, power: i8 }
struct Chain { base: Number, factors: Vec<ChainFactor>, operations: usize, leaves: usize }

fn chain_leaf(text: &str) -> Option<Chain> {
    let q = quantity(text).or_else(|| {
        let text = text.trim();
        let (number, suffix) = text.split_once(char::is_whitespace)?;
        let power = match suffix.trim() { "s^2" | "s²" => 2, _ => return None };
        let u = unit("s")?;
        Some(Quantity { value: factor(number)?, unit: Unit { dims: [0,0,power], factor: u.factor, label: "s²".into() } })
    })?;
    let mut factors = Vec::new();
    match q.unit.label.as_str() {
        "m/s" | "km/h" | "km/hour" | "ft/s"
        | "L/s" | "L/min" | "L/h"
        | "mL/s" | "mL/min" | "mL/h"
        | "m³/s" | "m³/min" | "m³/h" => {
            let (a,b) = q.unit.label.split_once('/')?;
            for (name,power) in [(a,1),(if b == "h" { "hour" } else { b },-1)] {
                let u = unit(name)?;
                factors.push(ChainFactor { label: u.label, dims: u.dims, factor: u.factor, power });
            }
        }
        "s²" => { let u = unit("s")?; factors.push(ChainFactor { label:u.label, dims:u.dims, factor:u.factor, power:2 }); }
        _ => factors.push(ChainFactor { label:q.unit.label.clone(), dims:q.unit.dims, factor:q.unit.factor.clone(), power:1 }),
    }
    Some(Chain { base: q.value * q.unit.factor, factors, operations: 0, leaves: 1 })
}

fn chain_parse(text: &str, depth: usize) -> Option<Option<Chain>> {
    if depth > 32 { return None; }
    let text = text.trim();
    if let Some(q) = chain_leaf(text) { return Some(Some(q)); }
    if let Some((value, label, exponent, unit_exp, negative)) = power_parts(text) {
        let u = unit(&label)?;
        let power = i8::try_from(unit_exp).ok()?;
        let mut base = crate::calculator_functions::power(value, Number::from_integer(exponent.into()))?;
        if negative { base = -base; }
        base = crate::calculator_money::decimal_value(base * u.factor.pow(unit_exp))?;
        return Some(Some(Chain { base, factors: vec![ChainFactor { label, dims: u.dims, factor: u.factor, power }], operations: 1, leaves: 1 }));
    }
    if text.contains('^') && text.chars().all(|c| c.is_ascii_digit() || c.is_ascii_whitespace() || matches!(c, '.' | '+' | '-' | '*' | '/' | '^' | '(' | ')')) {
        if let Some(n) = crate::calculator_functions::value(text) { return Some(Some(Chain { base:n, factors:Vec::new(), operations:1, leaves:0 })); }
    }
    if let Some((value, q, false)) = scalar_division(text) {
        if q.value.is_zero() { return Some(None); }
        let value = crate::calculator_money::decimal_value(value / &q.value)?;
        let factor = ChainFactor { label: q.unit.label, dims: q.unit.dims, factor: q.unit.factor.clone(), power: 1 };
        return Some(Some(Chain { base: value * q.unit.factor, factors: vec![factor], operations: 1, leaves: 1 }));
    }
    if let Some(n) = factor(text).or_else(|| (text.starts_with('(') && text.ends_with(')')).then(|| crate::calculator_functions::value(text)).flatten()) { return Some(Some(Chain { base:n, factors:Vec::new(), operations:0, leaves:0 })); }
    let mut level = 0usize;
    let mut additive = None;
    for (i,c) in text.char_indices() {
        match c {
            '(' => level += 1,
            ')' => level = level.checked_sub(1)?,
            '+' | '-' if level == 0 && i > 0 && !text[..i].ends_with(['e', 'E'])
                && text[..i].chars().rev().find(|c| !c.is_whitespace()).is_some_and(|c| !matches!(c, '+' | '-' | '*' | '/' | '^' | '(')) => additive = Some((i, c)),
            _ => {}
        }
    }
    if level != 0 { return None; }
    if let Some((i, op)) = additive {
        let Some(mut left) = chain_parse(&text[..i], depth + 1)? else { return Some(None) };
        let Some(right) = chain_parse(&text[i + 1..], depth + 1)? else { return Some(None) };
        if left.operations == 0 && right.operations == 0 { return None; }
        let dimensions = |chain: &Chain| -> Option<[i8; 3]> {
            let mut dims = [0i8; 3];
            for f in &chain.factors {
                for (dim, component) in dims.iter_mut().zip(f.dims) { *dim = dim.checked_add(component.checked_mul(f.power)?)?; }
            }
            Some(dims)
        };
        if dimensions(&left)? != [2, 0, 0] { return None; }
        let right_base = if dimensions(&left)? == dimensions(&right)? { right.base }
        else if right.leaves == 0 && left.factors.len() == 1 {
            right.base * left.factors[0].factor.pow(i32::from(left.factors[0].power))
        } else { return Some(None); };
        left.base = crate::calculator_money::decimal_value(if op == '+' { left.base + right_base } else { left.base - right_base })?;
        left.operations += right.operations + 1;
        left.leaves += right.leaves;
        return Some(Some(left));
    }
    let mut level = 0usize;
    let mut split = None;
    for (i,c) in text.char_indices() {
        match c {
            '(' => level += 1,
            ')' => level = level.checked_sub(1)?,
            '*' | '/' if level == 0 && i > 0 && !(c == '/' && unit_slash(text,i)) => split = Some((i,c)),
            _ => {}
        }
    }
    if level != 0 { return None; }
    if let Some((i,op)) = split {
        let Some(mut left) = chain_parse(&text[..i],depth+1)? else { return Some(None) };
        let Some(mut right) = chain_parse(&text[i+1..],depth+1)? else { return Some(None) };
        // A grouped length ratio is dimensionless before it divides the left quantity.
        if op == '/' && text[i+1..].trim_start().starts_with('(')
            && left.factors.len() == 1 && left.factors[0].dims == [1,0,0]
            && right.factors.len() == 2 && right.factors.iter().all(|f| f.dims == [1,0,0])
            && Some(right.factors[0].power) == right.factors[1].power.checked_neg() {
            right.factors.clear();
        }
        if op == '/' && right.base.is_zero() { return Some(None); }
        // A completed dimensionless ratio divided by an ungrouped quantity retains that quantity's unit.
        let ratio_left = op == '/' && left.operations > 0 && left.leaves > 1 && {
                let mut dims = [0i8; 3];
                for f in &left.factors {
                    for (dim, component) in dims.iter_mut().zip(f.dims) {
                        *dim = dim.checked_add(component.checked_mul(f.power)?)?;
                    }
                }
                dims == [0,0,0]
            };
        let scalar_by_quantity = ratio_left && !text[i+1..].trim_start().starts_with('(')
            && right.operations == 0 && right.factors.len() == 1 && right.factors[0].power == 1
            && right.factors[0].label != "hour";
        if scalar_by_quantity { left.factors.clear(); }
        left.base = crate::calculator_money::decimal_value(if op == '*' { left.base * right.base } else { left.base / right.base })?;
        if scalar_by_quantity {
            left.base = crate::calculator_money::decimal_value(left.base * &right.factors[0].factor * &right.factors[0].factor)?;
        }
        if op == '/' && left.operations > 0 && left.leaves > 1 && right.leaves > 0 && !text[..i].trim_start().starts_with('(') && text[..i].char_indices().any(|(j,c)| c == '/' && !unit_slash(&text[..i],j))
            && !scalar_by_quantity && !(left.factors.len() == 1 && right.factors.len() == 1 && left.factors[0].dims == [1,0,0] && matches!(right.factors[0].dims, [1,0,0] | [0,0,1]) && left.factors[0].power == 1 && right.factors[0].power == 1) { return Some(None); }
        left.operations += right.operations + 1;
        left.leaves += right.leaves;
        for mut f in right.factors {
            if op == '/' && !scalar_by_quantity { f.power = f.power.checked_neg()?; }
            left.factors.push(f);
        }
        if left.factors.len() == 2 {
            let a = &left.factors[0];
            let b = &left.factors[1];
            let length_product = a.dims == [1,0,0] && b.dims == [1,0,0] && a.power == 1 && b.power == 1;
            let area_by_length = a.dims == [2,0,0] && a.power == 1 && b.dims == [1,0,0] && b.power.unsigned_abs() == 1;
            if length_product || area_by_length {
                let name = if length_product { "m²" } else if b.power == 1 { "m³" } else { "m" };
                let u = unit(name)?;
                left.factors = vec![ChainFactor { label: u.label, dims: u.dims, factor: u.factor, power: 1 }];
            }
        }
        return Some(Some(left));
    }
    if text.starts_with('(') && text.ends_with(')') { return chain_parse(&text[1..text.len()-1],depth+1); }
    None
}

// Expose only completed dimensionless chains to the quantity expression parser.
pub(crate) fn dimensionless(text: &str) -> Option<Number> {
    let q = chain_parse(text, 0)??;
    if q.operations == 0 || (q.leaves < 2 && q.operations < 2) { return None; }
    let mut dims = [0i8; 3];
    for f in &q.factors {
        for (dim, component) in dims.iter_mut().zip(f.dims) {
            *dim = dim.checked_add(component.checked_mul(f.power)?)?;
        }
    }
    (dims == [0,0,0]).then_some(q.base)
}

fn chain_calculate(text: &str) -> Option<Option<String>> {
    let Some(mut q) = chain_parse(text,0)? else { return Some(None) };
    if q.operations == 0 || (q.leaves < 2 && q.operations < 2) { return None; }
    let mut dims = [0i8; 3];
    for f in &q.factors {
        for (dim, component) in dims.iter_mut().zip(f.dims) {
            *dim = dim.checked_add(component.checked_mul(f.power)?)?;
        }
    }
    if dims == [0, 0, 0] { return Some(crate::calculator_money::format_number(&q.base)); }
    // Native area-by-length results use base meters.
    if q.factors.len() == 2 {
        let a = &q.factors[0];
        let b = &q.factors[1];
        let area_length = (a.dims == [2,0,0] && b.dims == [1,0,0] && a.power == 1)
            || (b.dims == [2,0,0] && a.dims == [1,0,0] && b.power == 1 && a.power == 1);
        if area_length && matches!(dims, [1,0,0] | [3,0,0]) {
            let label = if dims == [1,0,0] { "m" } else { "m³" };
            let value = crate::calculator_money::decimal_value(q.base)?;
            return Some(crate::calculator_money::format_specialized_unit(&value).map(|v| format!("{v} {label}")));
        }
    }
    // Derived outputs use native display units, including watt-hours for power × time.
    let has = |name: &str| q.factors.iter().any(|f| f.label == name);
    let derived = match dims {
        [2,1,-2] if has("GW") => Some(("GWh",factor("3600000000000")?)),
        [2,1,-2] if has("MW") => Some(("MWh",factor("3600000000")?)),
        [2,1,-2] if has("kW") => Some(("kWh",factor("3600000")?)),
        [2,1,-2] if has("mW") => Some(("mWh",factor("3.6")?)),
        [2,1,-2] if has("W") => Some(("Wh",factor("3600")?)),
        [2,1,-2] if has("N") => Some(("J",factor("1")?)),
        [1,1,-2] => Some(("N",factor("1")?)),
        [2,1,-3] if has("J") => Some(("W",factor("1")?)),
        [2,0,-2] => Some(("Gy",factor("1")?)),
        _ => None,
    };
    if let Some((label,scale)) = derived {
        return Some(crate::calculator_money::format_specialized_unit(&(q.base / scale)).map(|v| format!("{v} {label}")));
    }
    // Cancel opposing dimensions while retaining the first surviving unit's scale and order.
    for i in 0..q.factors.len() {
        for j in i+1..q.factors.len() {
            if q.factors[i].dims != q.factors[j].dims { continue; }
            while q.factors[i].power.signum() != q.factors[j].power.signum() && q.factors[i].power != 0 && q.factors[j].power != 0 {
                let sign = q.factors[i].power.signum(); q.factors[i].power -= sign; q.factors[j].power += sign;
            }
        }
    }
    q.factors.retain(|f| f.power != 0);
    if q.factors.is_empty() { return Some(crate::calculator_money::format_number(&q.base)); }
    // Repeated length factors use the first length unit for powers, even if the input units differ.
    let first_length = q.factors.iter().find(|f| f.dims == [1,0,0]).cloned();
    if let Some(first) = first_length {
        for f in &mut q.factors { if f.dims == [1,0,0] { f.label = first.label.clone(); f.factor = first.factor.clone(); } }
    }
    let mut combined: Vec<ChainFactor> = Vec::new();
    for f in q.factors {
        if let Some(last) = combined.last_mut().filter(|v| v.label == f.label && v.power.signum() == f.power.signum()) { last.power = last.power.checked_add(f.power)?; }
        else { combined.push(f); }
    }
    let mut scale = factor("1")?;
    let mut label = String::new();
    for f in combined {
        for _ in 0..f.power.unsigned_abs() { if f.power > 0 { scale *= &f.factor; } else { scale /= &f.factor; }
            if scale.numer().bits() > 4096 || scale.denom().bits() > 4096 { return Some(None); } }
        if !label.is_empty() { label.push_str(if f.power < 0 { "/" } else { "·" }); }
        else if f.power < 0 { label.push_str("1/"); }
        let power = f.power.unsigned_abs();
        if f.label == "s" && power > 3 {
            label.push('s');
            for digit in power.to_string().bytes() {
                label.push(['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][(digit - b'0') as usize]);
            }
            continue;
        }
        let length_power = match f.label.as_str() {
            "m²" | "cm²" | "mm²" | "ft²" | "in²" | "km²" => Some(2u8),
            "m³" => Some(3u8),
            _ => None,
        };
        if let Some(base_power) = length_power.filter(|_| power > 1) {
            let exponent = base_power.checked_mul(power)?;
            label.push_str(f.label.strip_suffix(if base_power == 2 { '²' } else { '³' })?);
            for digit in exponent.to_string().bytes() {
                label.push(['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][(digit - b'0') as usize]);
            }
        } else {
            label.push_str(&f.label);
            match power { 1 => {}, 2 => label.push('²'), 3 => label.push('³'), _ => return Some(None) }
        }
    }
    let value = crate::calculator_money::decimal_value(q.base / scale)?;
    if label == "ft" { label = if value.abs() == factor("1")? { "foot" } else { "feet" }.into(); }
    Some(crate::calculator_money::format_specialized_unit(&value).map(|v| format!("{v} {label}")))
}

// shortcut: scalar divided by one quantity only; extend after measuring nested grammar.
fn scalar_division(expression: &str) -> Option<(Number, Quantity, bool)> {
    let (left, right) = expression.split_once('/')?;
    let left = left.trim();
    let left = left.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(left).trim();
    let value = if let Some(n) = left.strip_prefix('-') { -factor(n)? } else { factor(left.strip_prefix('+').unwrap_or(left))? };
    let mut right = right.trim();
    let grouped = right.starts_with('(');
    if grouped {
        while right.starts_with('(') && right.ends_with(')') {
            right = right[1..right.len()-1].trim();
        }
    }
    if right.contains(['(', ')']) { return None; }
    Some((crate::calculator_money::decimal_value(value)?, quantity(right)?, grouped))
}

// Bounded single-unit powers; compound units need a richer dimensional model.
fn power_parts(input: &str) -> Option<(Number, String, i32, i32, bool)> {
    let mut split = input.find('^')?;
    let suffix = &input[split + 1..];
    if !input[..split].ends_with(char::is_whitespace) {
        if let Some(next) = suffix.find('^') {
            if matches!(suffix[..next].trim(), "2" | "3") && quantity(&input[..split + 1 + next]).is_some() {
                split += 1 + next;
            }
        }
    }
    let raw_base = input[..split].trim();
    let grouped = raw_base.starts_with('(') && raw_base.ends_with(')');
    let base = if grouped { &raw_base[1..raw_base.len()-1] } else { raw_base };
    let negative = !grouped && base.starts_with('-');
    let q = quantity(if negative { &base[1..] } else { base })?;
    let (label, unit_power) = match q.unit.label.as_str() {
        "m" | "km" | "cm" | "ft" | "mi" | "kg" | "g" | "s" | "hour" => (q.unit.label, 1i32),
        "m²" => ("m".into(), 2), "m³" => ("m".into(), 3), _ => return None,
    };
    fn exponent(text: &str, depth: usize) -> Option<Number> {
        if depth > 16 { return None; }
        let text = text.trim();
        if let Some(rest) = text.strip_prefix('-') { return Some(-exponent(rest, depth + 1)?); }
        if let Some(rest) = text.strip_prefix('+') { return exponent(rest, depth + 1); }
        let mut level = 0i32;
        for (i, c) in text.char_indices() {
            match c {
                '(' => level += 1,
                ')' => { level -= 1; if level < 0 { return None; } },
                '^' if level == 0 => {
                    let base = exponent(&text[..i], depth + 1)?;
                    let exp = exponent(&text[i + 1..], depth + 1)?;
                    if !exp.is_integer() { return None; }
                    return crate::calculator_functions::power(base, exp);
                },
                _ => (),
            }
        }
        if level != 0 { return None; }
        if text.starts_with('(') && text.ends_with(')') {
            let mut nesting = 0usize;
            for (i, c) in text.char_indices() {
                match c {
                    '(' => { nesting += 1; if depth + nesting > 16 { return None; } },
                    ')' => {
                        nesting = nesting.checked_sub(1)?;
                        if nesting == 0 && i + 1 != text.len() { return None; }
                    },
                    c if c.is_ascii_digit() || c.is_ascii_whitespace() || matches!(c, '.' | '+' | '-' | '*' | '/' | '^') => {},
                    _ => return None,
                }
            }
            if nesting != 0 { return None; }
            return crate::calculator_functions::value(text);
        }
        crate::calculator_money::number(text)

    }
    let exp = exponent(&input[split + 1..], 0)?;
    if !exp.is_integer() { return None; }
    let exp = exp.to_integer().to_i32()?;
    if label != "m" && !(-2..=4).contains(&exp) { return None; }
    let unit_exp = unit_power.checked_mul(exp)?;
    if !(-128..=127).contains(&unit_exp) { return None; }
    Some((q.value, label, exp, unit_exp, negative))
}

fn unit_power(input: &str, target: Option<&str>) -> Option<String> {
    let (value, label, exp, unit_exp, negative) = power_parts(input)?;
    let result = crate::calculator_functions::power(value.clone(), Number::from_integer(exp.into()))?;
    let result = if negative { -result } else { result };
    if let Some(target) = target {
        if label == "hour" && matches!(exp, -1 | 1) {
            let (divisor, display) = match target.trim().to_lowercase().as_str() {
                "s" | "sec" | "second" | "seconds" => ("1", "s"),
                "min" | "mins" | "minute" | "minutes" => ("60", "min"),
                "h" | "hour" | "hours" => ("3600", "hour"),
                _ => return None,
            };
            let value = crate::calculator_money::decimal_value((if negative { -value } else { value }) * factor("3600")? / factor(divisor)?)?;
            let display = if display == "hour" && value.abs() != factor("1")? { "hours" } else { display };
            return Some(format!("{} {display}", crate::calculator_money::format_specialized_unit(&value)?));
        }
        let base = unit(&label)?;
        let target = unit(target)?;
        let dims = base.dims.map(|d| i32::from(d) * unit_exp);
        if dims != target.dims.map(i32::from) { return None; }
        let value = crate::calculator_money::decimal_value(result * base.factor.pow(unit_exp) / target.factor)?;
        let label = if exp == 1 && label != "m" && target.label == "ft" { if value.abs() == factor("1")? { "foot" } else { "feet" } } else { &target.label };
        return Some(format!("{} {label}", crate::calculator_money::format_specialized_unit(&value)?));
    }
    if exp == 1 && label != "m" {
        let source = unit(&label)?;
        let (target, name) = match source.dims { [1,0,0] => ("m", "m"), [0,1,0] => ("kg", "kg"), [0,0,1] => ("s", "s"), _ => return None };
        let value = crate::calculator_money::decimal_value(result * source.factor / unit(target)?.factor)?;
        return Some(format!("{} {name}", crate::calculator_money::format_specialized_unit(&value)?));
    }
    let number = crate::calculator_money::format_specialized_unit(&result)?;
    if unit_exp == 0 { return Some(number); }
    if label == "s" && unit_exp == -1 { return Some(format!("{number} Hz")); }
    if label == "hour" && unit_exp == -1 {
        let value = crate::calculator_money::decimal_value(result / factor("3600")?)?;
        return Some(format!("{} Hz", crate::calculator_money::format_specialized_unit(&value)?));
    }
    let label = if label == "hour" { "hr" } else { &label };
    let superscript = unit_exp.unsigned_abs().to_string().chars().map(|c| match c {
        '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴',
        '5' => '⁵', '6' => '⁶', '7' => '⁷', '8' => '⁸', _ => '⁹',
    }).collect::<String>();
    let suffix = if unit_exp == -128 {
        // Match the engine's signed-byte boundary display for each measured base unit.
        if exp == -64 { "²⁶⁴" } else { "⁻¹²⁸" }
    } else if unit_exp.unsigned_abs() == 1 { "" } else { &superscript };
    Some(format!("{number} {}{label}{suffix}", if unit_exp < 0 { "1/" } else { "" }))
}

// Measured speed-power cases; slash rates bind differently from grouped quantities.
fn speed_power(input: &str, target: Option<&str>) -> Option<String> {
    let (base, exponent) = input.split_once('^')?;
    if exponent.trim() != "2" { return None; }
    let base = base.trim();
    let grouped = base.starts_with('(') && base.ends_with(')');
    let raw = if grouped { &base[1..base.len()-1] } else { base };
    let q = quantity(raw)?;
    let (value, label) = match (grouped, q.unit.label.as_str()) {
        (true, "m/s" | "km/h") => (q.value.clone().pow(2) * q.unit.factor.pow(2), "Gy"),
        (false, "mph") => (q.value.clone().pow(2) * q.unit.factor.pow(2), "Gy"),
        (false, "m/s") => (q.value, "m/s²"),
        (false, "km/h") if input[..input.find('^')?].ends_with(char::is_whitespace) =>
            (q.value * q.unit.factor.pow(2) / factor("1000")?, "m/s²"),
        _ => return None,
    };
    if let Some(target) = target {
        if !matches!((label, target.trim()), ("Gy", "Gy") | ("m/s²", "m/s^2" | "m/s²")) { return None; }
    }
    let value = crate::calculator_money::decimal_value(value)?;
    Some(format!("{} {label}", crate::calculator_money::format_specialized_unit(&value)?))
}

fn trailing_meter_power(input: &str) -> Option<String> {
    let base = input.trim_end().strip_suffix('^')?.trim_end();
    let q = quantity(base)?;
    if q.unit.label != "m" { return None; }
    Some(format!("{} m", crate::calculator_money::format_specialized_unit(&q.value)?))
}

/// Returns a displayed result for the supported dimensional subset.
/// Call before ordinary unit/function fallbacks only when a compound-unit claim is established.
pub(crate) fn calculate(input: &str) -> Option<String> {
    if input.len() > 512 { return None; }
    calculate_complete(input).or_else(|| trailing_meter_power(input)).or_else(|| calculate_complete(input.trim_end().strip_suffix('+')?))
}

fn parse_feet_inches_quote(text: &str) -> Option<Number> {
    let s = text.trim();
    if s.is_empty() || !s.chars().any(|c| matches!(c, '\'' | '"' | '′' | '″' | '’' | '”')) {
        return None;
    }
    let (negative, body) = if let Some(rest) = s.strip_prefix('-') {
        (true, rest.trim_start())
    } else if let Some(rest) = s.strip_prefix('+') {
        (false, rest.trim_start())
    } else {
        (false, s)
    };
    let ft_factor = factor("0.3048")?;
    let in_factor = factor("0.0254")?;

    // Check for feet prime (`'`, `′`, `’`), optionally followed by inches (`10"` or `10`).
    if let Some((ft_raw, rest)) = body.split_once(['\'', '′', '’']) {
        let ft_raw = ft_raw.trim();
        if ft_raw.is_empty() || ft_raw.starts_with(['+', '-']) {
            return None;
        }
        let feet = factor(ft_raw)?;
        let rest = rest.trim();
        let inches = if rest.is_empty() {
            Number::zero()
        } else {
            let in_raw = rest
                .strip_suffix(['"', '″', '”'])
                .unwrap_or(rest)
                .trim();
            if in_raw.is_empty() || in_raw.starts_with(['+', '-']) {
                return None;
            }
            factor(in_raw)?
        };
        let meters = feet * ft_factor + inches * in_factor;
        let signed = if negative { -meters } else { meters };
        return crate::calculator_money::decimal_value(signed);
    }

    // Inches-only quote (`35"`, `12.5″`).
    let in_raw = body.strip_suffix(['"', '″', '”'])?.trim();
    if in_raw.is_empty() || in_raw.starts_with(['+', '-']) {
        return None;
    }
    let inches = factor(in_raw)?;
    let meters = inches * in_factor;
    let signed = if negative { -meters } else { meters };
    crate::calculator_money::decimal_value(signed)
}

fn parse_feet_inches_expr(expression: &str) -> Option<Number> {
    if let Some(m) = parse_feet_inches_quote(expression) {
        return Some(m);
    }
    if !expression.chars().any(|c| matches!(c, '\'' | '"' | '′' | '″' | '’' | '”')) {
        return None;
    }
    for (i, c) in expression.char_indices() {
        if i == 0 {
            continue;
        }
        match c {
            '+' | '-' => {
                // Reject unspaced `5'-2"` (malformed negative inches) while keeping `5' - 2"` and `5'10"-2"`.
                if expression[..i].ends_with(['\'', '′', '’']) {
                    continue;
                }
                let lhs = parse_feet_inches_quote(&expression[..i])
                    .or_else(|| {
                        let q = quantity(&expression[..i])?;
                        (q.unit.dims == [1, 0, 0]).then(|| q.value * q.unit.factor)
                    });
                let rhs = parse_feet_inches_quote(&expression[i + 1..])
                    .or_else(|| {
                        let q = quantity(&expression[i + 1..])?;
                        (q.unit.dims == [1, 0, 0]).then(|| q.value * q.unit.factor)
                    });
                if let (Some(a), Some(b)) = (lhs, rhs) {
                    return crate::calculator_money::decimal_value(if c == '+' { a + b } else { a - b });
                }
            }
            '*' | '/' => {
                if let (Some(a), Some(scalar)) = (
                    parse_feet_inches_quote(&expression[..i]),
                    factor(expression[i + 1..].trim()),
                ) {
                    if c == '/' && scalar.is_zero() {
                        return None;
                    }
                    return crate::calculator_money::decimal_value(if c == '*' { a * scalar } else { a / scalar });
                }
                if c == '*' {
                    if let (Some(scalar), Some(b)) = (
                        factor(expression[..i].trim()),
                        parse_feet_inches_quote(&expression[i + 1..]),
                    ) {
                        return crate::calculator_money::decimal_value(scalar * b);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn evaluate_feet_inches_quote(expression: &str, target: Option<&str>) -> Option<String> {
    let meters = parse_feet_inches_expr(expression)?;
    let target_name = target.map(str::trim).unwrap_or("cm");
    let (kind, target_factor, offset) = crate::conversion::exact_unit(target_name)?;
    if kind != 0 || !offset.is_zero() {
        return None;
    }
    let value = crate::calculator_money::decimal_value(meters / target_factor)?;
    let singular = value.abs() == factor("1")?;
    let label = match target_name.to_ascii_lowercase().as_str() {
        "ft" | "foot" | "feet" => if singular { "foot" } else { "feet" },
        "in" | "inch" | "inches" => if singular { "inch" } else { "inches" },
        "mm" | "millimeter" | "millimeters" => "mm",
        "cm" | "centimeter" | "centimeters" => "cm",
        "m" | "meter" | "meters" => "m",
        "km" | "kilometer" | "kilometers" => "km",
        "yd" | "yard" | "yards" => "yd",
        "mi" | "mile" | "miles" => "mi",
        _ => target_name,
    };
    Some(format!(
        "{} {label}",
        crate::calculator_money::format_specialized_unit(&value)?
    ))
}

fn flow_rate_time_unit(rate_label: &str) -> Option<Unit> {
    match rate_label {
        "L/s" | "mL/s" | "m³/s" | "gal/s" => unit("s"),
        "L/min" | "mL/min" | "m³/min" | "gal/min" | "imp-gal/min" => unit("min"),
        "L/h" | "mL/h" | "m³/h" | "gal/h" => unit("h"),
        _ => None,
    }
}

fn flow_rate_volume_unit(rate_label: &str) -> Option<Unit> {
    match rate_label {
        "L/s" | "L/min" | "L/h" => unit("l"),
        "mL/s" | "mL/min" | "mL/h" => unit("ml"),
        "m³/s" | "m³/min" | "m³/h" => unit("m3"),
        "gal/s" | "gal/min" | "gal/h" => Some(Unit {
            dims: [3, 0, 0],
            factor: factor("0.003785411784")?,
            label: "gal".into(),
        }),
        "imp-gal/min" => unit("imp-gal"),
        _ => None,
    }
}

fn calculate_complete(input: &str) -> Option<String> {
    if input.len() > 512 { return None; }
    let (expression, target) = input.rsplit_once(" to ").or_else(|| input.rsplit_once(" in ")).map_or((input, None), |(a,b)| (a, Some(b)));
    if parse_feet_inches_expr(expression).is_some() {
        return evaluate_feet_inches_quote(expression, target);
    }
    if let Some(result) = speed_power(expression, target) { return Some(result); }
    if let Some((value, q, grouped)) = scalar_division(expression) {
        if q.value.is_zero() { return None; }
        let value = crate::calculator_money::decimal_value(value / q.value)?;
        if grouped {
            let label = match target {
                None => format!("1/{}", q.unit.label),
                Some("s/m") if q.unit.label == "m/s" => "s/m".into(),
                Some(_) => return None,
            };
            return Some(format!("{} {label}", crate::calculator_money::format_specialized_unit(&value)?));
        }
        let result = if let Some(target) = target {
            let target = unit(target)?;
            if target.dims != q.unit.dims { return None; }
            Quantity { value: value * q.unit.factor / &target.factor, unit: target }
        } else { Quantity { value, unit: q.unit } };
        let value = crate::calculator_money::decimal_value(result.value)?;
        let singular = value.abs() == factor("1")?;
        let label = match result.unit.label.as_str() {
            "ft" => if singular { "foot" } else { "feet" },
            "hour" => if singular { "hour" } else { "hours" },
            label => label,
        };
        return Some(format!("{} {label}", crate::calculator_money::format_specialized_unit(&value)?));
    }
    if quantity(expression).is_none() && power_parts(expression).is_some() {
        return unit_power(expression, target);
    }
    if target.is_none() && binary(expression).is_none() {
        if let Some(result) = chain_calculate(expression) { return result; }
    }
    let result = if let Some((a, b, operation)) = binary(expression) {
        match operation {
            b'+' | b'-' if a.unit.dims == b.unit.dims => {
                let right = b.value * b.unit.factor / &a.unit.factor;
                Quantity { value: if operation == b'+' { a.value + right } else { a.value - right }, unit: a.unit }
            }
            b'*' | b'/' => {
                if operation == b'/' && b.value.is_zero() { return None; }
                if operation == b'*' && target.is_none()
                    && ((a.unit.dims == [1,0,-1] && b.unit.dims == [1,0,0])
                        || (b.unit.dims == [1,0,-1] && a.unit.dims == [1,0,0])) {
                    let value = crate::calculator_money::format_specialized_unit(&(a.value * b.value))?;
                    return Some(format!("{value} {}·{}", a.unit.label, b.unit.label));
                }
                let dims = std::array::from_fn(|i| if operation == b'*' { a.unit.dims[i] + b.unit.dims[i] } else { a.unit.dims[i] - b.unit.dims[i] });
                if dims == [0,0,0] {
                    let left = a.value * a.unit.factor;
                    let right = b.value * b.unit.factor;
                    let value = if operation == b'*' { left * right } else { left / right };
                    if target.is_some() { return None; }
                    return crate::calculator_money::format_number(&crate::calculator_money::decimal_value(value)?);
                }
                let result_unit = if let Some(target) = target { unit(target)? } else {
                    match (dims, a.unit.label.as_str(), b.unit.label.as_str()) {
                        ([2,0,0], "m", "m" | "ft") => unit("m2")?,
                        ([1,0,-1], "m", "s") => unit("m/s")?,
                        ([1,0,-1], "km", "hour") => Unit { label: "km/hour".into(), ..unit("km/h")? },
                        ([1,0,-1], "km", "s") if operation == b'/' => Unit { dims, factor: factor("1000")?, label: "km/s".into() },
                        ([1,1,0], "kg", "m") if operation == b'*' => Unit { dims, factor: factor("1")?, label: "kg·m".into() },
                        ([2,1,-2], "GW", _) | ([2,1,-2], _, "GW") if operation == b'*' => unit("GWh")?,
                        ([2,1,-2], "MW", _) | ([2,1,-2], _, "MW") if operation == b'*' => unit("MWh")?,
                        ([2,1,-2], "kW", _) | ([2,1,-2], _, "kW") if operation == b'*' => unit("kWh")?,
                        ([2,1,-2], "mW", _) | ([2,1,-2], _, "mW") if operation == b'*' => unit("mWh")?,
                        ([0,0,1], _, rate) if operation == b'/' && flow_rate_time_unit(rate).is_some() => flow_rate_time_unit(rate)?,
                        ([3,0,0], rate, _) if operation == b'*' && flow_rate_volume_unit(rate).is_some() => flow_rate_volume_unit(rate)?,
                        ([3,0,0], _, rate) if operation == b'*' && flow_rate_volume_unit(rate).is_some() => flow_rate_volume_unit(rate)?,
                        ([3,0,-1], "L", "s") if operation == b'/' => unit("l/s")?,
                        ([3,0,-1], "L", "min") if operation == b'/' => unit("l/min")?,
                        ([3,0,-1], "L", "hour") if operation == b'/' => unit("l/h")?,
                        ([3,0,-1], "mL", "s") if operation == b'/' => unit("ml/s")?,
                        ([3,0,-1], "mL", "min") if operation == b'/' => unit("ml/min")?,
                        ([3,0,-1], "mL", "hour") if operation == b'/' => unit("ml/h")?,
                        ([3,0,-1], "m³", "s") if operation == b'/' => unit("m3/s")?,
                        ([3,0,-1], "m³", "min") if operation == b'/' => unit("m3/min")?,
                        ([3,0,-1], "m³", "hour") if operation == b'/' => unit("m3/h")?,
                        ([3,0,-1], "us-gal", "min") if operation == b'/' => unit("gal/min")?,
                        _ => return chain_calculate(expression).flatten(),
                    }
                };
                if dims != result_unit.dims { return None; }
                let left = a.value * a.unit.factor;
                let right = b.value * b.unit.factor;
                let value = if operation == b'*' { left * right } else { left / right } / &result_unit.factor;
                Quantity { value, unit: result_unit }
            }
            _ => return None,
        }
    } else { quantity(expression)? };
    let result = if let Some(target) = target {
        let unit = unit(target)?;
        if result.unit.dims != unit.dims { return None; }
        Quantity { value: result.value * result.unit.factor / &unit.factor, unit }
    } else { result };
    let value = crate::calculator_money::decimal_value(result.value)?;
    let formatted = if specialized(&result.unit) {
        crate::calculator_money::format_specialized_unit(&value)?
    } else if !value.is_zero() && (value.abs() < factor("0.000001")? || value.abs() >= factor("1000000000000")?) {
        let mut scaled = value.clone();
        let mut exponent = 0;
        while scaled.abs() < factor("1")? { scaled *= factor("10")?; exponent -= 1; }
        while scaled.abs() >= factor("10")? { scaled /= factor("10")?; exponent += 1; }
        format!("{}e{exponent}", crate::calculator_money::format_number(&scaled)?)
    } else { crate::calculator_money::format_number(&value)? };
    let label = if expression.trim_start().starts_with('(') && result.unit.label == "ft" {
        if value.abs() == factor("1")? { "foot" } else { "feet" }
    } else if result.unit.label == "hour" {
        if value.abs() == factor("1")? { "hour" } else { "hours" }
    } else { &result.unit.label };
    Some(format!("{formatted} {label}"))
}

/// Indicates that the dimensional parser owns an expression, including rejected ones.
/// Plain scalar conversions stay with the existing calculator paths.
pub(crate) fn claims(input: &str) -> bool {
    if input.len() > 512 { return false; }
    claims_complete(input) || trailing_meter_power(input).is_some() || input.trim_end().strip_suffix('+').is_some_and(claims_complete)
}

fn claims_complete(input: &str) -> bool {
    if input.len() > 512 { return false; }
    let (expression, target) = input.rsplit_once(" to ").or_else(|| input.rsplit_once(" in ")).map_or((input, None), |(a,b)| (a, Some(b)));
    // Recognize a valid specialized target followed by invalid trailing words,
    // so malformed conversions cannot fall through to a different parser.
    let target_claimed = target.is_some_and(|text| {
        unit(text).is_some_and(|u| specialized(&u)) || text.char_indices()
            .filter(|(_, c)| c.is_whitespace())
            .any(|(i, _)| unit(&text[..i]).is_some_and(|u| specialized(&u)))
    });
    if parse_feet_inches_expr(expression).is_some() { return true; }
    if speed_power(expression, target).is_some() || scalar_division(expression).is_some() { return true; }
    if target_claimed || (expression.trim_start().starts_with('(') && quantity(expression).is_some()) || quantity(expression).is_some_and(|q| specialized(&q.unit)) || (quantity(expression).is_none() && power_parts(expression).is_some()) || chain_calculate(expression).is_some() { return true; }
    binary(expression).is_some_and(|(a, b, operation)| {
        specialized(&a.unit) || specialized(&b.unit) || matches!(operation, b'*' | b'/')
    })
}

#[cfg(test)]
mod tests {
    use super::calculate;
    #[test]
    fn powered_arithmetic_native_shared_routes() {
        let mut checked = 0;
        for corpus in [
            include_str!("../../../docs/evidence/2026-11-15-r4-typed-power-arithmetic/xcast-typed-power-native.jsonl"),
            include_str!("../../../docs/evidence/2026-11-15-r4-typed-power-arithmetic/xcast-typed-power-controls-native.jsonl"),
        ] {
            for line in corpus.lines() {
                let record: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = record["expression"].as_str().unwrap();
                let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
                for query in [input.to_owned(), format!("= {input}")] {
                    assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
                }
                checked += 1;
            }
        }
        assert_eq!(checked, 29);
    }
    #[test]
    fn power_conversion_and_trailing_operator_native_shared_routes() {
        let mut checked = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-power-composition/native.jsonl").lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
            checked += 1;
        }
        assert_eq!(checked, 21);
    }
    #[test]
    fn native_unit_power_dimension_boundaries() {
        let fixture = include_str!("../../../docs/evidence/2026-11-15-r4-unit-power-boundaries/native.jsonl");
        for line in fixture.lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
        }
    }
    #[test]
    fn nonmeter_powers_native_shared_routes() {
        for (corpus, bounded) in [
            (include_str!("../../../docs/evidence/2026-11-15-r4-nonmeter-powers/xcast-nonmeter-power-native.jsonl"), true),
            (include_str!("../../../docs/evidence/2026-11-15-r4-nonmeter-powers/xcast-nonmeter-power-controls-native.jsonl"), false),
        ] {
            for line in corpus.lines() {
                let record: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = record["expression"].as_str().unwrap();
                if bounded && !matches!(input.rsplit_once(" ^ ").unwrap().1, "0" | "1" | "2" | "3" | "4" | "-1" | "-2") { continue; }
                let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
                for query in [input.to_owned(), format!("= {input}")] {
                    assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
                }
            }
        }
    }
    #[test]
    fn native_unit_power_fixture() {
        let mut count = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-unit-power-reference/native.jsonl").lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            count += 1;
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
            }
        }
        assert_eq!(count, 47);
    }
    #[test]
    fn chain_minimum_power_does_not_panic() {
        for input in ["2 m² * 1 m ^ -128", "1 m / (1 m * 1 m ^ -128)"] {
            assert!(std::panic::catch_unwind(|| super::calculate(input)).is_ok(), "{input}");
        }
    }
    #[test]
    fn native_speed_power_controls() {
        let mut checked = 0;
        let supported = ["2 m/s ^ 2", "(2 m/s)^2", "2 km/h ^ 2", "2 m ^", "2 m/s^2", "(2 m/s) ^ 2", "3 m/s ^ 2", "-2 m/s ^ 2", "(-2 m/s)^2", "(2 km/h)^2", "2 mph ^ 2", "2 m/s ^ 2 to m/s^2", "(2 m/s)^2 to Gy"];
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-speed-power-reference/native.jsonl").lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            if !supported.contains(&input) { continue; }
            checked += 1;
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
        }
        assert_eq!(checked, 13);
        let oversized = format!("{}2 m ^", " ".repeat(512));
        assert_eq!(super::calculate(&oversized), None);
        assert!(!super::claims(&oversized));
    }
    #[test]
    fn native_grouped_scalar_exponents() {
        let fixture = include_str!("../../../docs/evidence/2026-11-15-r4-grouped-exponents/native.jsonl");
        let mut count = 0;
        for line in fixture.lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
            count += 1;
        }
        assert_eq!(count, 16);
        for input in ["2 m ^ (1)+(1)", "2 m ^ (sqrt(4))", "2 m ^ (1+1))", "2 m ^ (((((((((((((((((1)))))))))))))))))"] {
            assert!(super::power_parts(input).is_none(), "{input}");
        }
    }
    #[test]
    fn hour_powers_native_shared_routes() {
        for corpus in [
            include_str!("../../../docs/evidence/2026-11-15-r4-hour-powers/xcast-hour-native.jsonl"),
            include_str!("../../../docs/evidence/2026-11-15-r4-hour-powers/xcast-hour-extra-native.jsonl"),
        ] {
            for line in corpus.lines() {
                let record: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = record["expression"].as_str().unwrap();
                let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
                for query in [input.to_owned(), format!("= {input}")] {
                    assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
                }
            }
        }
    }
    #[test]
    fn native_unit_power_precedence_fixture() {
        let excluded: [&str; 0] = [];
        let mut count = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-unit-power-reference/precedence-native.jsonl").lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            count += 1;
            if excluded.contains(&input) { continue; }
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
            }
        }
        assert_eq!(count, 21);
    }
    #[test]
    fn native_single_unit_powers() {
        for (input, expected) in [
            ("2m^2", "2 m²"), ("2 m ^ 2", "4 m²"),
            ("(2 m)^2", "4 m²"), ("2m^3", "2 m³"),
            ("2m^02", "4 m²"), ("2m^4", "16 m⁴"),
            ("2 m ^ 2 ^ 3", "256 m⁸"), ("-2 m ^ 2", "-4 m²"),
            ("(-2 m)^2", "4 m²"), ("2 m^-1", "0.5 1/m"),
            ("2 m ^ -2", "0.25 1/m²"), ("2 m ^ 0", "1"),
            ("0 m ^ 0", "1"), ("2 m² ^ 2", "4 m⁴"),
            ("2m^3 ^ 2", "4 m⁶"), ("2m^4 ^ 2", "65,536 m¹⁶"),
            ("2 kg ^ 2", "4 kg²"), ("2 m ^ -2 ^ 2", "0.0625 1/m⁴"),
            ("2 m ^ (-2) ^ 2", "16 m⁴"), ("2 m ^ -(2 ^ 2)", "0.0625 1/m⁴"),
            ("2 m ^ +2 ^ 2", "16 m⁴"), ("2 m ^ (-2 ^ 2)", "0.0625 1/m⁴"),
        ] {
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), Some(expected), "{query}");
            }
        }
        for input in ["0 m ^ -1", "2 °C ^ 2", "2 m ^ 0.5", "2 m ^ 1025"] {
            assert!(crate::search::calculator_entry(input).is_none(), "{input}");
        }
    }
    #[test]
    fn scalar_compound_native_shared_routes() {
        let unsupported: [&str; 0] = [];
        let mut count = 0;
        let mut matches = 0;
        for data in [include_str!("../../../docs/evidence/2026-11-15-r4-dimensional-grammar/native.jsonl"),
                     include_str!("../../../docs/evidence/2026-11-15-r4-dimensional-grammar/followup-native.jsonl")] {
            for line in data.lines() {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = v["expression"].as_str().unwrap();
                let native = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
                let expected = if unsupported.contains(&input) { assert!(native.is_some()); None } else { matches += 1; native };
                for query in [input.to_owned(), format!("= {input}")] {
                    assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
                }
                count += 1;
            }
        }
        assert_eq!((count, matches, unsupported.len()), (92, 92, 0));
        for input in ["3 kg/m³ * 2", "3 m/s / 0", "3 m/s * 2 to kg", "3 m/s * 2 to unknown", "3 MB/s * 2"] {
            assert!(crate::search::calculator_entry(input).is_none(), "{input}");
        }
    }
    #[test]
    fn length_cancellation_native_controls() {
        let mut count = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-area-alias-reference/cancellation-native.jsonl").lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
            }
            count += 1;
        }
        assert_eq!(count, 20);
    }
    #[test]
    fn area_alias_native_shared_routes() {
        let mut count = 0;
        for data in [include_str!("../../../docs/evidence/2026-11-15-area-alias-reference/area-alias-native.jsonl"),
                     include_str!("../../../docs/evidence/2026-11-15-area-alias-reference/xcast-area-extra-native.jsonl"),
                     include_str!("../../../docs/evidence/2026-11-15-area-alias-reference/xcast-area-extra2-native.jsonl"),
                     include_str!("../../../docs/evidence/2026-11-15-area-alias-reference/feet-native.jsonl")] {
            for line in data.lines() {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = v["expression"].as_str().unwrap();
                let native = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
                let expected = native;
                for query in [input.to_owned(), format!("= {input}")] {
                    assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
                }
                count += 1;
            }
        }
        assert_eq!(count, 62);
    }
    #[test]
    fn composition_followup_native_shared_routes() {
        let mut count = 0;
        for line in [include_str!("../../../docs/evidence/2026-11-15-r4-composition-followup/native.jsonl"),
                     include_str!("../../../docs/evidence/2026-11-15-r4-composition-followup/review72-native.jsonl")].into_iter().flat_map(str::lines) {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
            }
            count += 1;
        }
        assert_eq!(count, 91);
    }
    #[test]
    fn combined_length_power_native_controls() {
        let mut matched = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-combined-length-powers/native.jsonl").lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
            }
            matched += 1;
        }
        assert_eq!(matched, 19);
    }
    #[test]
    fn division_followup_native_controls() {
        let mut count = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-division-followup/xcast-division-review-native.jsonl").lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            if input == "2 m² / 3 m² / (4 m²)" { continue; }
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
            count += 1;
        }
        assert_eq!(count, 19);
    }
    #[test]
    fn division_followup_extra_native_controls() {
        let excluded = ["2 m² / 3 m² * 4 m / 5 m", "2 m² / 3 m² / 4 h", "2 m² / 3 m² / 4 m/s", "2 m² / 3 m² / (4 ft)", "2 m² / 3 m² / (4 m²) * 5 m"];
        let mut counts = (0, 0);
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-division-followup/extra-native.jsonl").lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            let excluded = excluded.contains(&input);
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), if excluded { None } else { expected }, "{query}");
            }
            if excluded { counts.1 += 1; } else { counts.0 += 1; }
        }
        assert_eq!(counts, (5, 5));
    }
    #[test]
    fn chain_resource_boundaries_do_not_panic() {
        let many = std::iter::repeat_n("1 m³", 45).collect::<Vec<_>>().join(" * ");
        assert!(crate::search::calculator_entry(&many).is_none());
        assert!(crate::search::calculator_entry("1 m * 1 s / 0").is_none());
        assert!(crate::search::calculator_entry("1 m * 1 s * 99999999999999999999999999999").is_none());
    }
    #[test]
    fn chain_precision_native_shared_routes() {
        let mut count = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-dimensional-chain-reference/precision-native.jsonl").lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
            }
            count += 1;
        }
        assert_eq!(count, 6);
    }
    #[test]
    fn dimensional_chain_native_shared_routes() {
        let mut count = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-dimensional-chain-reference/native.jsonl").lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
            }
            count += 1;
        }
        assert_eq!(count, 25);
    }
    #[test]
    fn native_compound_addition_shared_routes() {
        let unsupported: [&str; 0] = [];
        let mut count = 0;
        let mut matched = 0;
        for data in [include_str!("../../../docs/evidence/2026-11-15-r4-compound-addition-reference/native.jsonl"),
                     include_str!("../../../docs/evidence/2026-11-15-r4-compound-addition-reference/boundary-native.jsonl")] {
            for line in data.lines() {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = v["expression"].as_str().unwrap();
                let native = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
                let expected = if unsupported.contains(&input) { assert!(native.is_some()); None } else { matched += 1; native };
                for query in [input.to_owned(), format!("= {input}")] {
                    assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
                }
                count += 1;
            }
        }
        assert_eq!((count, matched, unsupported.len()), (64, 64, 0));
    }
    #[test]
    fn specialized_formatting_native_shared_routes() {
        let mut count = 0;
        let mut matched = 0;
        for data in [include_str!("../../../docs/evidence/2026-11-15-r4-compound-format-reference/native.jsonl"),
                     include_str!("../../../docs/evidence/2026-11-15-r4-compound-format-reference/boundary-native.jsonl")] {
            for line in data.lines() {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = v["expression"].as_str().unwrap();
                let native = v.pointer("/response/evaluation/description").and_then(|v| v.as_str()).unwrap();
                let expected = Some(native);
                matched += 1;
                for query in [input.to_owned(), format!("= {input}")] {
                    assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), expected, "{query}");
                }
                count += 1;
            }
        }
        assert_eq!((count, matched), (62, 62));
    }
    #[test]
    fn native_compound_aliases_shared_routes() {
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-compound-aliases/native.jsonl").lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str()).unwrap();
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), Some(expected), "{query}");
            }
        }
    }
    #[test]
    fn specialized_large_format_boundaries_match_native() {
        for data in [include_str!("../../../docs/evidence/2026-11-15-r4-specialized-large-boundaries/native.jsonl"),
                     include_str!("../../../docs/evidence/2026-11-15-r4-specialized-large-boundaries/cutoff-native.jsonl")] {
            for line in data.lines() {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = v["expression"].as_str().unwrap();
                let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str()).unwrap();
                for query in [input.to_owned(), format!("= {input}")] {
                    assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), Some(expected), "{query}");
                }
            }
        }
    }
    #[test]
    fn compact_and_spaced_slash_native_shared_routes() {
        let mut count = 0;
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-dimensional-grammar/slash-native.jsonl").lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str()).unwrap();
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), Some(expected), "{query}");
            }
            count += 1;
        }
        assert_eq!(count, 18);
    }
    #[test]
    fn native_dimensional_fixture() {
        let fixture = include_str!("../../../docs/evidence/2026-11-15-r4-specialized-dimensional-slice/native.jsonl");
        let mut failures = Vec::new();
        for line in fixture.lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            let actual = super::calculate(input);
            // Ordinary scalar addition is deliberately left to the existing evaluator.
            let claimed = input != "1 m + 1 s";
            if actual.as_deref() != expected || super::claims(input) != claimed { failures.push(format!("{input}: {actual:?}, expected {expected:?}, claimed {}", super::claims(input))); }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    #[test]
    fn compound_unit_results_match_native_shared_route() {
        let fixture = include_str!("../../../docs/evidence/2026-11-15-r4-specialized-dimensional-slice/open-boundaries-native.jsonl");
        for line in fixture.lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("={input}")] {
                assert_eq!(crate::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
        }
    }
    #[test]
    fn supplemental_native_fixture_and_claim_boundaries() {
        let fixture = include_str!("../../../docs/evidence/2026-11-15-r4-specialized-dimensional-slice/extra-native.jsonl");
        for line in fixture.lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            let expected = expected.filter(|s| !s.starts_with("Error:"));
            assert_eq!(calculate(input).as_deref(), expected, "{input}");
            assert!(super::claims(input), "{input}");
        }
        for input in ["Calculator", "m/s settings", "1 m to ft", "1 kg to g", "1e-3 m to ft", "1h+1s", "1m+1ft", "1kg-1g", "1m+1s"] {
            assert!(!super::claims(input), "{input}");
        }
        for input in ["1m/0s", "1 kg to m/s garbage", "1 m² to m"] {
            assert!(super::claims(input), "{input}");
            assert_eq!(calculate(input), None, "{input}");
        }
        assert_eq!(calculate("1 m / s to km / h").as_deref(), Some("3.6 km/h"));
    }
    #[test]
    fn square_centimeter_native_shared_routes() {
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-square-centimeter-reference/results.jsonl").lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
        }
    }
    #[test]
    fn reciprocal_native_shared_routes() {
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-reciprocal-reference/native.jsonl").lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
        }
    }
    #[test]
    fn reciprocal_followup_native_shared_routes() {
        for line in include_str!("../../../docs/evidence/2026-11-15-r4-reciprocal-followup/native.jsonl").lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = record["expression"].as_str().unwrap();
            let expected = record.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|e| e.title).as_deref(), expected, "{query}");
            }
        }
    }
    #[test]
    fn reciprocal_followup_resource_boundaries() {
        for input in [format!("{}2 / 3{} m", "(".repeat(40), ")".repeat(40)),
                      format!("2 / (3 m){}", "(1)".repeat(180)),
                      "2 / (3 m)(1".to_owned(), "(2 / 0) m".to_owned()] {
            assert!(crate::search::calculator_entry(&input).is_none(), "{input}");
        }
    }
    #[test]
    fn measured_dimensions() {
        for (input, expected) in [
            ("1 m/s to km/h", "3.6 km/h"), ("60 mph to km/h", "96.56064 km/h"),
            ("100 km/h to m/s", "27.7777777778 m/s"), ("1 m² to ft²", "10.7639104167 ft²"),
            ("1 m^3 to l", "1,000 L"), ("1 kg/m3 to g/cm3", "0.001 g/cm³"),
            ("1 J to kWh", "2.7777777778e-7 kWh"), ("1 psi to bar", "0.0689475729 bar"),
            ("1 m/s + 1 km/h", "1.2777777778 m/s"), ("10 km / 2 h", "5 km/hour"),
            ("10 m * 2 m", "20 m²"), ("1 m / 1 m", "1"),
        ] { assert_eq!(calculate(input).as_deref(), Some(expected), "{input}"); }
        for input in ["1 kg to m/s", "1 m + 1 s", "1 m / 0 s", "1 m² to m", "1 m/s garbage to km/h"] { assert_eq!(calculate(input), None, "{input}"); }
    }

    #[test]
    fn v2_15_power_flow_rate_and_feet_inches_quotes() {
        for (input, expected) in [
            // Power units (`mW`, `W`, `kW`, `MW`, `GW`) and compound RHS durations
            ("500 mW to W", "0.5 W"),
            ("2 kW to W", "2,000 W"),
            ("1.5 MW to kW", "1,500 kW"),
            ("2 GW to MW", "2,000 MW"),
            ("2 kW + 500 W", "2.5 kW"),
            ("2 kW * 3 h 30 min", "7 kWh"),
            ("2 kW * 3h 30min", "7 kWh"),
            ("2 kW * 3 h 30 min to Wh", "7,000 Wh"),
            ("2 kW * 3 h 30 min to J", "25,200,000 J"),
            ("100 W * 2 h 30 min", "250 Wh"),
            ("2 MW * 1 h 30 min", "3 MWh"),
            ("500 mW * 2 h", "1,000 mWh"),
            ("1 GW * 2 h", "2 GWh"),
            // Flow rates (`l/min`, `l/s`, `ml/s`, `gal/min`, etc.) and rate division/multiplication
            ("60 l/min to l/s", "1 L/s"),
            ("1 l/s to ml/s", "1,000 mL/s"),
            ("10 l/min to l/h", "600 L/h"),
            ("150 l / 10 l/min", "15 min"),
            ("150 l / 10 l/min to s", "900 s"),
            ("60 l / 2 l/h", "30 hours"),
            ("10 l/min * 15 min", "150 L"),
            ("15 min * 10 l/min", "150 L"),
            ("10 l/min * 1 h 30 min", "900 L"),
            ("250 ml/s * 4 s", "1,000 mL"),
            ("10 gal/min * 15 min", "150 gal"),
            ("150 l / 15 min", "10 L/min"),
            ("10 l/min + 1 l/s", "70 L/min"),
            // Feet / inches quotes (`5'10"`, `35"`)
            ("5'10\"", "177.8 cm"),
            ("5'10\" to cm", "177.8 cm"),
            ("5'10\" to m", "1.778 m"),
            ("5'10\" to in", "70 inches"),
            ("5'10\" to ft", "5.8333333333 feet"),
            ("5' 10\" in cm", "177.8 cm"),
            ("5′10″ to cm", "177.8 cm"),
            ("35\"", "88.9 cm"),
            ("35\" to cm", "88.9 cm"),
            ("35\" to m", "0.889 m"),
            ("35\" to in", "35 inches"),
            ("12\" to ft", "1 foot"),
            ("1\" to in", "1 inch"),
            ("6' to cm", "182.88 cm"),
            ("5'10\" + 2\" to in", "72 inches"),
            ("35\" * 2 to cm", "177.8 cm"),
        ] {
            for query in [input.to_owned(), format!("= {input}")] {
                let actual = crate::search::calculator_entry(&query).map(|e| e.title);
                assert_eq!(actual.as_deref(), Some(expected), "{query}");
            }
        }
        // Invalid flow rates / feet-inches quotes must return None.
        for bad in [
            "150 l / 0 l/min",
            "5'-2\" to cm",
            "5'10\" to kg",
            "35\" to unknown",
            "1 gal to l",
        ] {
            assert_eq!(crate::search::calculator_entry(bad), None, "{bad}");
        }
    }
}
