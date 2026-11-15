//! Bounded, evidence-backed pace and data conversions.
// shortcut: scalar conversions accept only measured aliases; extend with native grammar evidence.
use num_rational::BigRational;
use num_traits::Zero;

type Number = BigRational;
struct Unit { kind: u8, factor: Number, label: &'static str }
fn unit(text: &str) -> Option<Unit> {
    let (kind, factor, label) = match text.trim() {
        "min/km" => (0, "60/1000", "min/km"),
        "min/mile" | "min/mi" => (0, "60/1609.344", "min/mi"),
        "s/m" => (0, "1", "s/m"), "s/km" => (0, "1/1000", "s/km"),
        "km/h" => (1, "5/18", "km/h"), "m/s" => (1, "1", "m/s"),
        "bit" | "bits" => (2, "1", "bit"), "byte" | "bytes" => (2, "8", "B"),
        "kb" | "KB" | "kilobyte" | "kilobytes" => (2, "8000", "kB"),
        "mb" | "MB" => (2, "8000000", "MB"),
        "GB" | "gb" => (2, "8000000000", "GB"), "Gb" => (2, "1000000000", "Gb"),
        "TB" | "tb" => (2, "8000000000000", "TB"),
        "MiB" => (2, "8388608", "MiB"), "GiB" => (2, "8589934592", "GiB"),
        "kibibyte" | "kibibytes" => (2, "8192", "KiB"),
        "Mbps" | "mbps" => (3, "1000000", "Mbps"), "Gbps" => (3, "1000000000", "Gbps"),
        "kbps" => (3, "1000", "kbps"), "MBps" | "MB/s" | "megabyte per second" => (3, "8000000", "MB/s"),
        "kB/s" => (3, "8000", "kB/s"), "MiB/s" => (3, "8388608", "MiB/s"),
        "KiB/s" => (3, "8192", "KiB/s"), "kibibit/s" => (3, "1024", "Kib/s"),
        "Mbit/s" | "megabits per second" => (3, "1000000", "Mbit/s"), "Gb/s" => (3, "1000000000", "Gb/s"),
        _ => return None,
    };
    let factor = if kind <= 1 {
        // Derive pace and speed from the existing length and duration units.
        let (numerator, denominator) = match text.trim() {
            "min/km" => ("min", "km"), "min/mile" | "min/mi" => ("min", "mi"),
            "s/m" => ("s", "m"), "s/km" => ("s", "km"),
            "km/h" => ("km", "h"), "m/s" => ("m", "s"), _ => return None,
        };
        crate::conversion::exact_unit(numerator)?.1 / crate::conversion::exact_unit(denominator)?.1
    } else { crate::calculator_money::number(factor)? };
    Some(Unit { kind, factor, label })
}
fn parse(input: &str) -> Option<(Number, Unit, Unit)> {
    let (from, to) = input.split_once(" to ").or_else(|| input.split_once(" in "))?;
    let split = from.find(char::is_whitespace)?;
    let raw = &from[..split];
    let number = if let Some(rest) = raw.strip_prefix('-') { -crate::calculator_money::number(rest)? } else { crate::calculator_money::number(raw.strip_prefix('+').unwrap_or(raw))? };
    Some((number, unit(&from[split..])?, unit(to)?))
}
/// Claims only known data or pace conversions; conventional speeds stay with dimensions.
pub(crate) fn claims(input: &str) -> bool {
    if input.len() > 512 { return false; }
    parse(input).is_some_and(|(_, a, b)| a.kind != 1 || b.kind != 1)
}
pub(crate) fn calculate(input: &str) -> Option<String> {
    if !claims(input) { return None; }
    let (value, from, to) = parse(input)?;
    let result = if from.kind == 0 && to.kind == 1 {
        if value.is_zero() { return None; }
        Number::from_integer(1.into()) / (value * from.factor * to.factor)
    } else if from.kind == to.kind {
        value * from.factor / to.factor
    } else { return None; };
    Some(format!("{} {}", crate::calculator_money::format_number(&result)?, to.label))
}
#[cfg(test)]
mod tests {
    #[test]
    fn native_fixture() {
        let data = include_str!("../../../docs/evidence/2026-11-15-r4-rates-slice/native.jsonl");
        let mut failures = Vec::new();
        for line in data.lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let input = v["expression"].as_str().unwrap();
            let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
            let actual = super::calculate(input);
            if expected != actual.as_deref() { failures.push(format!("{input}: {actual:?} expected {expected:?}")); }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    #[test]
    fn boundaries() {
        for input in ["1 byte to Mbps", "1 MB/s to MB", "0 min/km to km/h", "1 km/h to min/km"] {
            assert!(super::claims(input), "{input}");
            assert_eq!(super::calculate(input), None, "{input}");
        }
        for input in ["1 m/s to km/h", "1 kg to g", "Open Mbps settings", "1 b to B"] {
            assert!(!super::claims(input), "{input}");
        }
    }

}
