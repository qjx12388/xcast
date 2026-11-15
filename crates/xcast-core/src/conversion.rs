use num_rational::BigRational;
use num_traits::{Signed, ToPrimitive};

// Exact factors and offsets convert into metres, kilograms, litres, Kelvin or seconds.
pub(crate) fn exact_unit(name: &str) -> Option<(u8, BigRational, BigRational)> {
    let (kind, factor, offset) = match name.to_lowercase().as_str() {
        "mm" | "millimeter" | "millimeters" => (0, "0.001", "0"),
        "cm" | "centimeter" | "centimeters" => (0, "0.01", "0"),
        "m" | "meter" | "meters" => (0, "1", "0"),
        "km" | "kilometer" | "kilometers" => (0, "1000", "0"),
        "in" | "inch" | "inches" => (0, "0.0254", "0"),
        "ft" | "foot" | "feet" => (0, "0.3048", "0"),
        "yd" | "yard" | "yards" => (0, "0.9144", "0"),
        "mi" | "mile" | "miles" => (0, "1609.344", "0"),
        "mg" | "milligram" | "milligrams" => (1, "0.000001", "0"),
        "g" | "gram" | "grams" => (1, "0.001", "0"),
        "kg" | "kilogram" | "kilograms" => (1, "1", "0"),
        "oz" | "ounce" | "ounces" => (1, "0.028349523125", "0"),
        "lb" | "lbs" | "pound" | "pounds" => (1, "0.45359237", "0"),
        "ml" | "milliliter" | "milliliters" => (2, "0.001", "0"),
        "l" | "liter" | "liters" => (2, "1", "0"),
        "us-gal" | "us-gallon" | "us-gallons" => (2, "3.785411784", "0"),
        "imp-gal" | "imperial-gallon" | "imperial-gallons" => (2, "4.54609", "0"),
        "us-fl-oz" => (2, "0.0295735295625", "0"),
        "c" | "°c" | "celsius" => (3, "1", "273.15"),
        "f" | "°f" | "fahrenheit" => (3, "5/9", "45967/180"),
        "k" | "kelvin" => (3, "1", "0"),
        "s" | "sec" | "secs" | "second" | "seconds" => (4, "1", "0"),
        "min" | "mins" | "minute" | "minutes" => (4, "60", "0"),
        "h" | "hr" | "hrs" | "hour" | "hours" => (4, "3600", "0"),
        "d" | "day" | "days" => (4, "86400", "0"),
        _ => return None,
    };
    fn rational(value: &str) -> Option<BigRational> {
        if let Some((numerator, denominator)) = value.split_once('/') {
            Some(crate::calculator_money::number(numerator)? / crate::calculator_money::number(denominator)?)
        } else { crate::calculator_money::number(value) }
    }
    Some((kind, rational(factor)?, rational(offset)?))
}

pub(crate) fn unit(name: &str) -> Option<(u8, f64, f64)> {
    let (kind, factor, offset) = exact_unit(name)?;
    let factor = factor.to_f64()?;
    let offset = if matches!(name.to_lowercase().as_str(), "f" | "°f" | "fahrenheit") {
        273.15 - 32. * factor
    } else { offset.to_f64()? };
    Some((kind, factor, offset))
}

pub(crate) fn exact_conversion(expression: &str) -> Option<(String, String)> {
    if expression.len() > 512 { return None; }
    let words: Vec<_> = expression.split_whitespace().collect();
    if words.len() != 4 || !matches!(words[2].to_lowercase().as_str(), "to" | "in") { return None; }
    let (negative, number) = if let Some(n) = words[0].strip_prefix('-') { (true, n) }
        else { (false, words[0].strip_prefix('+').unwrap_or(words[0])) };
    if number.contains(',') { return None; }
    let amount = crate::calculator_money::number(number)?;
    let amount = crate::calculator_money::decimal_value(if negative { -amount } else { amount })?;
    let (kind, factor, offset) = exact_unit(words[1])?;
    let (target_kind, target_factor, target_offset) = exact_unit(words[3])?;
    if kind != target_kind { return None; }
    let base = amount * factor + offset;
    let value = crate::calculator_money::decimal_value((base - target_offset) / target_factor)?;
    let singular = value.abs() == BigRational::from_integer(1.into());
    let label = match words[3].to_ascii_lowercase().as_str() {
        "ft" | "foot" | "feet" => if singular { "foot" } else { "feet" },
        "in" | "inch" | "inches" => if singular { "inch" } else { "inches" },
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
        "ml" | "milliliter" | "milliliters" => "mL",
        "l" | "liter" | "liters" => "L",
        "c" | "°c" | "celsius" => "°C",
        "f" | "°f" | "fahrenheit" => "°F",
        "k" | "kelvin" => "K",
        "s" | "sec" | "secs" | "second" | "seconds" => "s",
        "min" | "mins" | "minute" | "minutes" => "min",
        "h" | "hr" | "hrs" | "hour" | "hours" => if singular { "hour" } else { "hours" },
        "d" | "day" | "days" => if singular { "day" } else { "days" },
        _ => words[3],
    };
    Some((crate::calculator_money::format_specialized_unit(&value)?, label.to_owned()))
}

/// Convert `10 km to mi` or `32 F in C`. Bare gallon/ounce volume
/// names are deliberately excluded because US and Imperial units differ.
pub fn convert_units(expression: &str) -> Option<(f64, String)> {
    let words: Vec<_> = expression.split_whitespace().collect();
    if words.len() != 4 || !matches!(words[2].to_lowercase().as_str(), "to" | "in") {
        return None;
    }
    let amount: f64 = words[0].parse().ok()?;
    let (kind, factor, offset) = unit(words[1])?;
    let (target_kind, target_factor, target_offset) = unit(words[3])?;
    if kind != target_kind || !amount.is_finite() {
        return None;
    }
    let base = amount * factor + offset;
    if kind == 3 && base < -1e-10 {
        return None; // Below absolute zero.
    }
    let value = (base - target_offset) / target_factor;
    value.is_finite().then(|| (value, words[3].to_owned()))
}

/// Keep calculator output readable without turning small finite values into zero.
pub fn format_conversion(value: f64) -> String {
    if value == 0. {
        return "0".into();
    }
    if value.abs() < 1e-9 || value.abs() >= 1e12 {
        return value.to_string();
    }
    let decimals = (11. - value.abs().log10().floor()).clamp(0., 12.) as usize;
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluated_single_unit_formatting_matches_native() {
        let inputs = ["0.0000001 m * 1", "0.000001 m * 1", "0.00000001 m * 1",
            "0.0000001 m + 0 m", "0.0000001 kg * 1", "0.0000001 s * 1", "0.0000001 °C * 1",
            "1000000000000 m * 1", "100000000000000000 m * 1", "100000000000000001 m * 1",
            "-0.0000001 m * 1", "0.0000001 m to cm", "0.0000001 m to m", "0.000000001 m to m",
            "0.0000001 m * 1 to m", "0.0000001 m + 0", "0.0000001 m / 1",
            "0.0000001 h + 0 h", "0.0000001 m * 1 to cm", "100000000000000001 m to m",
            "0.000000001 m to cm", "-100000000000000001 m * 1", "100000000000000000 m to m",
            "0.0000001 s", "0.0000001 USD * 1"];
        let fixture = include_str!("../../../docs/evidence/2026-11-15-r4-ordinary-format-reference/native.jsonl");
        for input in inputs {
            let row = fixture.lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .find(|v| v["expression"] == input).unwrap();
            let expected = row.pointer("/response/evaluation/description").and_then(|v| v.as_str()).unwrap();
            for query in [input.to_owned(), format!("= {input}")] {
                assert_eq!(crate::search::calculator_entry(&query).map(|entry| entry.title).as_deref(), Some(expected), "{query}");
            }
        }
    }

    #[test]
    fn length_mass_volume_and_affine_temperature() {
        for (input, expected) in [
            ("1 mi to km", 1.609344),
            ("12 inches in ft", 1.),
            ("2 lb to kg", 0.90718474),
            ("1 us-gal to ml", 3785.411784),
            ("1 imp-gal to l", 4.54609),
            ("32 F to C", 0.),
            ("100 °C to °F", 212.),
            ("0 K to C", -273.15),
            ("-40 celsius to fahrenheit", -40.),
        ] {
            assert!(
                (convert_units(input).unwrap().0 - expected).abs() < 1e-9,
                "{input}"
            );
        }
    }

    #[test]
    fn incompatible_ambiguous_and_nonfinite_conversions_are_rejected() {
        for input in [
            "1 kg to m",
            "1 gal to l",
            "NaN m to km",
            "inf m to km",
            "1e308 km to mm",
            "-1 K to C",
            "-274 C to F",
            "1 m to",
            "hello",
        ] {
            assert!(convert_units(input).is_none(), "{input}");
        }
        assert_eq!(
            format_conversion(convert_units("32 F to C").unwrap().0),
            "0"
        );
        assert_eq!(format_conversion(1000.), "1000");
        assert_ne!(format_conversion(1e-15), "0");
    }

    #[test]
    fn calculator_conversion_preserves_large_values_and_affine_precision() {
        for (expression, expected, unit) in [
            ("9007199254740993 m to cm", "9.0071992547e17", "cm"),
            ("212.000000018 F to C", "100.00000001", "°C"),
            ("-459.67 F to K", "0", "K"),
        ] {
            assert_eq!(exact_conversion(expression), Some((expected.into(), unit.into())), "{expression}");
            let result = crate::calculator_entry(expression).unwrap();
            assert_eq!(result.target, expected, "{expression}");
            assert_eq!(result.title, format!("{expected} {unit}"), "{expression}");
        }
        assert_eq!(exact_conversion("-273.1500000001 C to K"), Some(("-1e-10".into(), "K".into())));
        assert!(exact_conversion("1,000 m to km").is_none());
        assert!(exact_conversion("79228162514264337593543950336 m to m").is_none());
        assert!(exact_conversion("79228162514264337593543950335 km to m").is_none());
    }

    #[test]
    fn calculator_conversion_uses_observed_labels_and_grouping() {
        for (query, expected) in [
            ("1 m to ft", "3.280839895 feet"),
            ("1 m to foot", "3.280839895 feet"),
            ("12 inches in ft", "1 foot"),
            ("-1 inch to inch", "-1 inch"),
            ("1 ft to inch", "12 inches"),
            ("1 km to m", "1,000 m"),
            ("10000 m to ft", "32,808.3989501312 feet"),
            ("1 kg to g", "1,000 g"),
            ("1 l to ml", "1,000 mL"),
            ("1 C to F", "33.8 °F"),
            ("-274 C to K", "-0.85 K"),
            ("-1 K to C", "-274.15 °C"),
        ] {
            assert_eq!(crate::calculator_entry(query).unwrap().title, expected, "{query}");
        }
    }
}
