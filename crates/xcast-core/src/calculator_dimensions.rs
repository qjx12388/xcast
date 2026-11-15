//! Bounded compound-unit calculations with exact rational factors.
// shortcut: parse at most two quantities and measured unit aliases; extend from native grammar observations.
use num_rational::BigRational;
use num_traits::{Signed, Zero};

type Number = BigRational;
#[derive(Clone)]
struct Unit { dims: [i8; 3], factor: Number, label: String }
#[derive(Clone)]
struct Quantity { value: Number, unit: Unit }

fn factor(s: &str) -> Option<Number> {
    if let Some((a, b)) = s.split_once('/') { Some(crate::calculator_money::number(a)? / crate::calculator_money::number(b)?) }
    else { crate::calculator_money::number(s) }
}
fn unit(text: &str) -> Option<Unit> {
    let normalized = text.trim().to_lowercase().replace('²', "2").replace('³', "3")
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
        "ft2" | "square foot" | "square feet" | "sq ft" => ([2,0,0], "0.09290304", "ft²"),
        "km2" | "square kilometer" | "square kilometers" => ([2,0,0], "1000000", "km²"),
        "acre" | "acres" => ([2,0,0], "4046.8564224", "ac"),
        "hectare" | "hectares" => ([2,0,0], "10000", "ha"),
        "m3" | "cubic meter" | "cubic meters" => ([3,0,0], "1", "m³"),
        "l" | "liter" | "liters" => ([3,0,0], "0.001", "L"),
        "ml" | "milliliter" | "milliliters" => ([3,0,0], "0.000001", "mL"),
        "kg/m3" => ([-3,1,0], "1", "kg/m³"),
        "g/cm3" => ([-3,1,0], "1000", "g/cm³"),
        "lb/ft3" => ([-3,1,0], "0.45359237/0.028316846592", "lb/ft³"),
        "m/s2" => ([1,0,-2], "1", "m/s²"),
        "ft/s2" => ([1,0,-2], "0.3048", "ft/s²"),
        "n" | "newton" | "newtons" => ([1,1,-2], "1", "N"),
        "j" | "joule" | "joules" => ([2,1,-2], "1", "J"),
        "kwh" => ([2,1,-2], "3600000", "kWh"),
        "cal" | "calorie" | "calories" => ([2,1,-2], "4.184", "cal"),
        "w" | "watt" | "watts" | "j/s" => ([2,1,-3], "1", if normalized == "j/s" { "J/s" } else { "W" }),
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
                4 => ([0,0,1], match normalized.as_str() { "s" | "sec" | "second" | "seconds" => "s", "h" | "hour" | "hours" => "hour", _ => return None }),
                _ => return None,
            };
            return Some(Unit { dims, factor: value, label: label.into() });
        }
    };
    Some(Unit { dims, factor: factor(ratio)?, label: label.into() })
}

fn quantity(text: &str) -> Option<Quantity> {
    let s = text.trim();
    let mut end = 0;
    for (i, c) in s.char_indices() {
        if c.is_ascii_digit() || c == '.' || (i == 0 && matches!(c, '+' | '-')) || ((c == '+' || c == '-') && s[..i].ends_with(['e', 'E'])) || matches!(c, 'e' | 'E') { end = i + c.len_utf8(); }
        else { break; }
    }
    let raw = &s[..end];
    let value = if let Some(n) = raw.strip_prefix('-') { -factor(n)? } else { factor(raw.strip_prefix('+').unwrap_or(raw))? };
    Some(Quantity { value: crate::calculator_money::decimal_value(value)?, unit: unit(&s[end..])? })
}

fn specialized(u: &Unit) -> bool {
    !matches!(u.dims, [1,0,0] | [0,1,0] | [0,0,1] | [3,0,0]) || u.label == "m³"
}

pub(crate) fn specialized_quantity(input: &str) -> Option<(Number, String)> {
    let q = quantity(input)?;
    matches!(q.unit.label.as_str(), "m/s" | "km/h" | "ft/s" | "mph" | "m²" | "ft²" | "N" | "W")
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

/// Returns a displayed result for the supported dimensional subset.
/// Call before ordinary unit/function fallbacks only when a compound-unit claim is established.
pub(crate) fn calculate(input: &str) -> Option<String> {
    if input.len() > 512 { return None; }
    let (expression, target) = input.rsplit_once(" to ").or_else(|| input.rsplit_once(" in ")).map_or((input, None), |(a,b)| (a, Some(b)));
    let result = if let Some((a, b, operation)) = binary(expression) {
        match operation {
            b'+' | b'-' if a.unit.dims == b.unit.dims => {
                let right = b.value * b.unit.factor / &a.unit.factor;
                Quantity { value: if operation == b'+' { a.value + right } else { a.value - right }, unit: a.unit }
            }
            b'*' | b'/' => {
                if operation == b'/' && b.value.is_zero() { return None; }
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
                        _ => return None,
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
    let value = formatted;
    Some(format!("{value} {}", result.unit.label))
}

#[cfg(test)]
mod tests {
    use super::calculate;
    #[test]
    fn scalar_compound_native_shared_routes() {
        let unsupported = [
            "2 / 3 m", "2 / (3 m)", "2 m * 3 m * 4 m", "2 m * 3 m / 2 m",
            "2 m / (3 s * 2 s)", "(2 m / 3 s) * 2 s", "2 m * 3 s / 2 s",
            "2 m ^ 2", "(2 m) ^ 2", "2 m^4", "2 m^-1", "2 m^0",
            "2 m/s * 3 s",
            "2 m/s * 3 s * 4", "2 kg * 3 m / 2 s",
            "2 kg * 3 m / 2 s^2", "1 N * 2 m", "1 W * 2 s",
            "2 / 3 m/s", "2 / (3 m/s)", "3 m/s * 2 m", "3 m/s * 2 s", "3 m/s / 2 s",
        ];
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
        assert_eq!((count, matches, unsupported.len()), (92, 69, 23));
        for input in ["3 kg/m³ * 2", "3 m/s / 0", "3 m/s * 2 to kg", "3 m/s * 2 to unknown", "3 m/s * 2 s", "3 MB/s * 2"] {
            assert!(crate::search::calculator_entry(input).is_none(), "{input}");
        }
    }
    #[test]
    fn native_compound_addition_shared_routes() {
        let unsupported = ["1 m/s + 2 m/s +"];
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
        assert_eq!((count, matched, unsupported.len()), (64, 63, 1));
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
}

/// Indicates that the dimensional parser owns an expression, including rejected ones.
/// Plain scalar conversions stay with the existing calculator paths.
pub(crate) fn claims(input: &str) -> bool {
    if input.len() > 512 { return false; }
    let (expression, target) = input.rsplit_once(" to ").or_else(|| input.rsplit_once(" in ")).map_or((input, None), |(a,b)| (a, Some(b)));
    // Recognize a valid specialized target followed by invalid trailing words,
    // so malformed conversions cannot fall through to a different parser.
    let target_claimed = target.is_some_and(|text| {
        unit(text).is_some_and(|u| specialized(&u)) || text.char_indices()
            .filter(|(_, c)| c.is_whitespace())
            .any(|(i, _)| unit(&text[..i]).is_some_and(|u| specialized(&u)))
    });
    if target_claimed || quantity(expression).is_some_and(|q| specialized(&q.unit)) { return true; }
    binary(expression).is_some_and(|(a, b, operation)| {
        specialized(&a.unit) || specialized(&b.unit) || matches!(operation, b'*' | b'/')
    })
}
