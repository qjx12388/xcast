//! Bounded note and formula conversions observed in the native calculator.
use num_rational::BigRational;
use num_traits::{ToPrimitive, Zero};
type Number = BigRational;

fn number(s: &str) -> Option<Number> {
    if let Some(s) = s.strip_prefix('-') { Some(-crate::calculator_money::number(s)?) }
    else { crate::calculator_money::number(s.strip_prefix('+').unwrap_or(s)) }
}
fn pitch(s: &str) -> Option<i32> {
    let mut chars = s.chars();
    let semitone = match chars.next()? { 'C'=>0, 'D'=>2, 'E'=>4, 'F'=>5, 'G'=>7, 'A'=>9, 'B'=>11, _=>return None };
    let tail = chars.as_str();
    let (flat, octave) = if let Some(rest) = tail.strip_prefix('b') { (-1, rest) } else { (0, tail) };
    let octave: i32 = octave.parse().ok()?;
    if !(-4..=12).contains(&octave) { return None; }
    Some((octave + 1) * 12 + semitone + flat)
}
fn note_claim(input: &str) -> bool {
    let Some((left, right)) = input.split_once(" to ") else { return false; };
    let mut chars = left.chars();
    let note_shape = chars.next().is_some_and(|c| ('A'..='G').contains(&c))
        && chars.next().is_some_and(|c| c.is_ascii_digit() || matches!(c, 'b' | '#' | '-'))
        && !left.contains(' ');
    (right == "Hz" && note_shape) || (right == "note" && left.ends_with(" Hz"))
}
fn note(input: &str) -> Option<String> {
    let (left, right) = input.split_once(" to ")?;
    if right == "Hz" {
        let midi = pitch(left)?;
        let hz = 440.0 * 2_f64.powf((midi as f64 - 69.0) / 12.0);
        return Some(format!("{} Hz", crate::calculator_money::format_number(&Number::from_float(hz)?)?));
    }
    if right == "note" {
        let hz = number(left.strip_suffix(" Hz")?)?.to_f64()?;
        if !hz.is_finite() || hz <= 0.0 { return None; }
        let midi = (69.0 + 12.0 * (hz / 440.0).log2()).round();
        if !(-36.0..=167.0).contains(&midi) { return None; }
        let midi = midi as i32;
        let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        return Some(format!("{}{}", names[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1));
    }
    None
}
fn atomic_weight(symbol: &str) -> Option<Number> {
    let value = match symbol {
        "H" => "1.008",
        "He" => "4.0026",
        "Li" => "6.94",
        "Be" => "9.0122",
        "B" => "10.81",
        "C" => "12.011",
        "N" => "14.007",
        "O" => "15.999",
        "F" => "18.998",
        "Ne" => "20.18",
        "Na" => "22.99",
        "Mg" => "24.305",
        "Al" => "26.982",
        "Si" => "28.085",
        "P" => "30.974",
        "S" => "32.06",
        "Cl" => "35.45",
        "Ar" => "39.948",
        "K" => "39.098",
        "Ca" => "40.078",
        "Sc" => "44.956",
        "Ti" => "47.867",
        "V" => "50.942",
        "Cr" => "51.996",
        "Mn" => "54.938",
        "Fe" => "55.845",
        "Co" => "58.933",
        "Ni" => "58.693",
        "Cu" => "63.546",
        "Zn" => "65.38",
        "Ga" => "69.723",
        "Ge" => "72.63",
        "As" => "74.922",
        "Se" => "78.971",
        "Br" => "79.904",
        "Kr" => "83.798",
        "Rb" => "85.468",
        "Sr" => "87.62",
        "Y" => "88.906",
        "Zr" => "91.224",
        "Nb" => "92.906",
        "Mo" => "95.95",
        "Tc" => "98",
        "Ru" => "101.07",
        "Rh" => "102.91",
        "Pd" => "106.42",
        "Ag" => "107.87",
        "Cd" => "112.41",
        "In" => "114.82",
        "Sn" => "118.71",
        "Sb" => "121.76",
        "Te" => "127.6",
        "I" => "126.9",
        "Xe" => "131.29",
        "Cs" => "132.91",
        "Ba" => "137.33",
        "La" => "138.91",
        "Ce" => "140.12",
        "Pr" => "140.91",
        "Nd" => "144.24",
        "Pm" => "145",
        "Sm" => "150.36",
        "Eu" => "151.96",
        "Gd" => "157.25",
        "Tb" => "158.93",
        "Dy" => "162.5",
        "Ho" => "164.93",
        "Er" => "167.26",
        "Tm" => "168.93",
        "Yb" => "173.05",
        "Lu" => "174.97",
        "Hf" => "178.49",
        "Ta" => "180.95",
        "W" => "183.84",
        "Re" => "186.21",
        "Os" => "190.23",
        "Ir" => "192.22",
        "Pt" => "195.08",
        "Au" => "196.97",
        "Hg" => "200.59",
        "Tl" => "204.38",
        "Pb" => "207.2",
        "Bi" => "208.98",
        "Po" => "209",
        "At" => "210",
        "Rn" => "222",
        "Fr" => "223",
        "Ra" => "226",
        "Ac" => "227",
        "Th" => "232.04",
        "Pa" => "231.04",
        "U" => "238.03",
        "Np" => "237",
        "Pu" => "244",
        "Am" => "243",
        "Cm" => "247",
        "Bk" => "247",
        "Cf" => "251",
        "Es" => "252",
        "Fm" => "257",
        "Md" => "258",
        "No" => "259",
        "Lr" => "266",
        "Rf" => "267",
        "Db" => "268",
        "Sg" => "269",
        "Bh" => "270",
        "Hs" => "269",
        "Mt" => "278",
        "Ds" => "281",
        "Rg" => "282",
        "Cn" => "285",
        "Nh" => "286",
        "Fl" => "289",
        "Mc" => "290",
        "Lv" => "293",
        "Ts" => "294",
        "Og" => "294",
        _ => return None,
    };
    number(value)
}
fn formula(text: &str) -> Option<Number> {
    fn group(bytes: &[u8], pos: &mut usize, depth: usize) -> Option<Number> {
        if depth > 8 { return None; }
        let mut total = Number::zero();
        let mut seen = false;
        while *pos < bytes.len() && bytes[*pos] != b')' {
            let mass = if bytes[*pos] == b'(' {
                *pos += 1;
                let mass = group(bytes, pos, depth + 1)?;
                if bytes.get(*pos) != Some(&b')') { return None; }
                *pos += 1;
                mass
            } else {
                if !bytes[*pos].is_ascii_uppercase() { return None; }
                let start = *pos; *pos += 1;
                if *pos < bytes.len() && bytes[*pos].is_ascii_lowercase() { *pos += 1; }
                atomic_weight(std::str::from_utf8(&bytes[start..*pos]).ok()?)?
            };
            let start = *pos;
            while *pos < bytes.len() && bytes[*pos].is_ascii_digit() { *pos += 1; }
            let count: u32 = if start == *pos { 1 } else { std::str::from_utf8(&bytes[start..*pos]).ok()?.parse().ok()? };
            if count > 100_000 { return None; }
            total += mass * Number::from_integer(count.into());
            seen = true;
        }
        seen.then_some(total)
    }
    if text.is_empty() || text.len() > 128 { return None; }
    let mut pos = 0;
    let total = group(text.as_bytes(), &mut pos, 0)?;
    (pos == text.len()).then_some(total)
}

fn chem_claim(input: &str) -> bool {
    if input.starts_with("molar mass ") { return true; }
    let Some((from, _)) = input.split_once(" to ") else { return false; };
    let mut words = from.split_whitespace();
    if words.next().and_then(number).is_none() { return false; }
    matches!(words.next(), Some("mol" | "mmol" | "g" | "grams" | "kg")) && words.next().is_some_and(|f| f.starts_with(|c: char| c.is_ascii_uppercase()))
}
fn chemistry(input: &str) -> Option<String> {
    if let Some(f) = input.strip_prefix("molar mass ") {
        let f = f.strip_prefix("of ").unwrap_or(f);
        // Native terminates this command at these measured delimiters; amount
        // conversions retain strict full-formula parsing.
        let f = f.split(|c: char| c.is_whitespace() || matches!(c, '+' | '-' | '.' | '·' | '/')).next()?;
        return Some(format!("{} g/mol", crate::calculator_money::format_number(&formula(f)?)?));
    }
    let (from, to) = input.split_once(" to ")?;
    let mut parts = from.split_whitespace();
    let value = number(parts.next()?)?;
    let source = parts.next()?;
    let mass = formula(parts.next()?)?;
    if parts.next().is_some() || (mass.is_zero() && matches!(to, "mol")) { return None; }
    let (value, label) = match (source, to) {
        ("mol", "g" | "grams") => (value * mass, "g"),
        ("mmol", "g" | "grams") => (value * mass / number("1000")?, "g"),
        ("g" | "grams", "mol") => (value / mass, "mol"),
        ("kg", "mol") => (value * number("1000")? / mass, "mol"),
        _ => return None,
    };
    Some(format!("{} {label}", crate::calculator_money::format_number(&value)?))
}
// Slash-form mol/L is a named native unit with a different factor from
// "mol per L". Preserve this observed engine behavior rather than treating
// it as a scientific molarity conversion.
fn concentration_unit(s: &str) -> Option<(Number, &'static str)> {
    let s = s.trim();
    if s == "ᴍ" { return Some((number("0.001")?, "ᴍ")); }
    let (numerator, denominator, slash) = if let Some((a, b)) = s.split_once('/') {
        (a.trim(), b.trim(), true)
    } else if let Some((a, b)) = s.split_once(" per ") {
        (a.trim(), b.trim(), false)
    } else { return None; };
    let (amount, label) = match numerator {
        "mol" => ("1", "mol"), "mmol" => ("0.001", "mmol"),
        "µmol" | "μmol" | "umol" => ("0.000001", "μmol"),
        "nmol" => ("0.000000001", "nmol"), "kmol" => ("1000", "kmol"),
        _ => return None,
    };
    let (volume, suffix) = match denominator { "L" | "l" => ("1", "L"), "mL" => ("0.001", "mL"), _ => return None };
    if slash && numerator == "mol" && suffix == "L" { return Some((number("0.001")?, "ᴍ")); }
    let label = match (label, suffix) {
        ("mol", "L") => "mol/L", ("mol", "mL") => "mol/mL", ("mmol", "L") => "mmol/L", ("mmol", "mL") => "mmol/mL",
        ("μmol", "L") => "μmol/L", ("nmol", "L") => "nmol/L", ("kmol", "L") => "kmol/L", _ => return None,
    };
    Some((number(amount)? / number(volume)?, label))
}
fn concentration(input: &str) -> Option<(Number, Number, &'static str)> {
    let (from, to) = input.split_once(" to ").map_or((input, None), |(a,b)| (a, Some(b)));
    let split = from.find(char::is_whitespace)?;
    let value = number(&from[..split])?;
    let (source, source_label) = concentration_unit(&from[split..])?;
    let (target, label) = match to { Some(text) => concentration_unit(text)?, None => (source.clone(), source_label) };
    Some((value, source / target, label))
}
// Claim measured invalid targets only when the source is a known concentration.
fn concentration_rejection(input: &str) -> bool {
    let Some((from, to)) = input.split_once(" to ") else { return false; };
    let Some(split) = from.find(char::is_whitespace) else { return false; };
    number(&from[..split]).is_some() && concentration_unit(&from[split..]).is_some()
        && matches!(to, "g/L" | "mol" | "mM" | "M")
}
// shortcut: Only the captured frequency and substance units are supported here;
// expand aliases and dimensional combinations only with native evidence.
fn simple_units(input: &str) -> Option<(Number, Number, &'static str, bool)> {
    let (from, to) = input.split_once(" to ")?;
    let mut parts = from.split_whitespace();
    let value = number(parts.next()?)?;
    let source = parts.next()?;
    if parts.next().is_some() { return None; }
    fn unit(s: &str) -> Option<(u8, &'static str, Number)> {
        let (kind, label, factor) = match s {
            "Hz" => (0, "Hz", "1"), "kHz" => (0, "kHz", "1000"),
            "mol" => (1, "mol", "1"), "mmol" => (1, "mmol", "0.001"),
            _ => return None,
        };
        Some((kind, label, number(factor)?))
    }
    let (source_kind, _, source_factor) = unit(source)?;
    let (target_kind, target_label, target_factor) = unit(to)?;
    Some((value, source_factor / target_factor, target_label, source_kind == target_kind))
}
fn rejects_simple(input: &str) -> bool {
    let Some((from, to)) = input.split_once(" to ") else { return false; };
    let mut parts = from.split_whitespace();
    parts.next().and_then(number).is_some() && matches!(parts.next(), Some("mol" | "mole"))
        && parts.next().is_none() && matches!(to, "kg" | "molecules" | "atoms")
}
pub(crate) fn claims(input: &str) -> bool { input.len() <= 512 && (note_claim(input) || chem_claim(input) || simple_units(input).is_some() || rejects_simple(input) || concentration(input).is_some() || concentration_rejection(input)) }
pub(crate) fn calculate(input: &str) -> Option<String> {
    if note_claim(input) { note(input) } else if chem_claim(input) { chemistry(input) }
    else if let Some((value, factor, label)) = concentration(input) {
        Some(format!("{} {label}", crate::calculator_money::format_number(&(value * factor))?))
    } else if let Some((value, factor, label, compatible)) = simple_units(input) {
        if !compatible { return None; }
        Some(format!("{} {label}", crate::calculator_money::format_number(&(value * factor))?))
    } else { None }
}
#[cfg(test)]
mod tests {
    #[test]
    fn native_shared_route() {
        let mut count = 0;
        let mut errors = Vec::new();
        let mut unclaimed = 0;
        for data in [include_str!("../../../docs/evidence/2026-11-15-r4-music-chemistry-slice/native.jsonl"), include_str!("../../../docs/evidence/2026-11-15-r4-music-chemistry-slice/extra-native.jsonl"), include_str!("../../../docs/evidence/2026-11-15-r4-music-chemistry-slice/additional-native.jsonl"), include_str!("../../../docs/evidence/2026-11-15-r4-music-chemistry-slice/zero-native.jsonl"), include_str!("../../../docs/evidence/2026-11-15-r4-music-chemistry-slice/elements-native.jsonl"), include_str!("../../../docs/evidence/2026-11-15-r4-music-chemistry-slice/groups-native.jsonl")] {
            for line in data.lines() {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = v["expression"].as_str().unwrap();
                if !super::claims(input) { unclaimed += 1; }
                count += 1;
                let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
                for query in [input.to_string(), format!("= {input}")] {
                    let actual = crate::search::calculator_entry(&query).map(|entry| entry.title);
                    if actual.as_deref() != expected { errors.push(format!("{query}: {actual:?} expected {expected:?}")); }
                }
            }
        }
        assert_eq!((count, unclaimed), (194, 14), "unexpected fixture status counts");
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }
    #[test]
    fn semantics_native_routes() {
        let mut failures = Vec::new();
        let mut count = 0;
        let mut ordinary_length_mismatch = 0;
        for data in [include_str!("../../../docs/evidence/2026-11-15-r4-science-semantics/native.jsonl"), include_str!("../../../docs/evidence/2026-11-15-r4-science-semantics/followup-native.jsonl")] {
            for line in data.lines() {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                let input = v["expression"].as_str().unwrap();
                let expected = v.pointer("/response/evaluation/description").and_then(|v| v.as_str());
                count += 1;
                for query in [input.to_string(), format!("= {input}")] {
                    let actual = crate::search::calculator_entry(&query).map(|entry| entry.title);
                    if input == "1 M" {
                        // Existing length formatting remains owned by the ordinary route.
                        assert_eq!(actual.as_deref(), Some("1 m"));
                        assert_eq!(expected, Some("3 feet 3.3700787402 inches"));
                        ordinary_length_mismatch += 1;
                    } else if actual.as_deref() != expected { failures.push(format!("{query}: {actual:?}, expected {expected:?}")); }
                }
            }
        }
        assert_eq!(count, 90);
        assert_eq!(ordinary_length_mismatch, 2);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    #[test]
    fn formula_rejection_boundaries() {
        for query in ["molar mass Xx2", "molar mass Ca(OH", "molar mass ()", "molar mass H100001", "C#4 to Hz", "1 g H0 to mol", "1 mol to kg", "1 mol to molecules", "1 mole to atoms", "1 Hz to mol"] {
            assert!(super::claims(query), "{query}");
            assert!(crate::search::calculator_entry(query).is_none(), "{query}");
        }
    }
    #[test]
    fn ordinary_queries_not_claimed() {
        for query in ["Calculator", "A4 paper", "1 kg to g", "C# settings", "Apple to Hz", "1 M", "1 M to mmol/L", "1 mol/L to unknown"] {
            assert!(!super::claims(query), "{query}");
        }
    }
}
