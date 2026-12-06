use crate::{Entry, EntryKind, LauncherPreference, LauncherUsage};
use pinyin::ToPinyin;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

fn normalized(value: &str) -> String { value.nfkc().flat_map(char::to_lowercase).collect() }

#[derive(Default)]
pub struct SearchIndex {
    entries: Vec<Entry>,
    terms: Vec<Terms>,
}

struct Terms {
    title: String,
    subtitle: String,
    body: String,
    pinyin: String,
    initials: String,
    words: String,
    tokens: Vec<String>,
}

impl SearchIndex {
    pub fn entries(&self) -> &[Entry] { &self.entries }

    pub fn update(&mut self, entries: Vec<Entry>) {
        if self.entries == entries { return; }
        self.terms = entries.iter().map(|entry| {
            let title = normalized(&entry.title);
            let mut pinyin = String::new();
            let mut initials = String::new();
            for ch in title.chars() {
                if let Some(syllable) = ch.to_pinyin() {
                    pinyin.push_str(syllable.plain());
                    initials.push(syllable.plain().chars().next().unwrap());
                } else if ch.is_alphanumeric() {
                    pinyin.push(ch);
                    initials.push(ch);
                }
            }
            let words = title.split(|ch: char| !ch.is_alphanumeric())
                .filter_map(|word| word.chars().next()).collect();
            let tokens = title.split(|ch: char| !ch.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect();
            Terms { title, subtitle: normalized(&entry.subtitle),
                body: if entry.kind == EntryKind::Note { normalized(&entry.target) } else { String::new() },
                pinyin, initials, words, tokens }
        }).collect();
        self.entries = entries;
    }

    pub fn search(&self, query: &str, limit: usize, usage: &HashMap<String, LauncherUsage>,
        preferences: &HashMap<String, LauncherPreference>) -> Vec<Entry> {
        let query = normalized(query.trim());
        let tokens: Vec<_> = query.split_whitespace().collect();
        let compact: String = query.chars().filter(|ch| !ch.is_whitespace()).collect();
        let mut matches = self.entries.iter().zip(&self.terms).filter_map(|(entry, terms)| {
            let pref = preferences.get(&entry.id);
            if pref.is_some_and(|p| p.disabled) {
                return None;
            }
            let alias = pref.map(|p| normalized(&p.alias)).unwrap_or_default();
            let score = if query.is_empty() { 0 }
                else if alias == query { 1100 }
                else if terms.title == query { 1000 }
                else if terms.title.starts_with(&query) { 800 }
                else if !alias.is_empty() && alias.starts_with(&query) { 780 }
                else if terms.tokens.iter().any(|word| word == &query) { 720 }
                else if !tokens.is_empty() && tokens.iter().all(|part| terms.tokens.iter().any(|word| word.starts_with(part))) { 680 }
                else if terms.title.contains(&query) { 600 }
                else if !compact.is_empty() && (terms.pinyin.starts_with(&compact) || terms.initials.starts_with(&compact) || terms.words == compact) { 550 }
                else if tokens.len() > 1 && tokens.iter().all(|part| terms.title.contains(part)) { 500 }
                else if query.len() <= 256 && !tokens.is_empty() && tokens.iter().all(|part| terms.tokens.iter().any(|word| {
                    let length = part.chars().count();
                    word.starts_with(part) || (length >= 4 && word.len() <= 128 && part.len().abs_diff(word.len()) <= 2
                        && strsim::damerau_levenshtein(word, part) <= if length >= 8 { 2 } else { 1 })
                })) { 440 }
                else if terms.subtitle.contains(&query) { 300 }
                else if terms.body.contains(&query) { 260 }
                else if query.len() <= 256 && tokens.len() == 1 { (strsim::jaro_winkler(&terms.title, &query) * 250.0) as i64 }
                else { 0 };
            (query.is_empty() || score >= 180).then_some((score, entry))
        }).collect::<Vec<_>>();
        matches.sort_by(|(a_score, a), (b_score, b)| {
            let au = usage.get(&a.id).copied().unwrap_or_default();
            let bu = usage.get(&b.id).copied().unwrap_or_default();
            b_score.cmp(a_score)
                .then_with(|| bu.favorite.cmp(&au.favorite))
                .then_with(|| bu.launches.cmp(&au.launches))
                .then_with(|| bu.last_used.cmp(&au.last_used))
                .then_with(|| a.title.cmp(&b.title)).then_with(|| a.id.cmp(&b.id))
        });
        let mut seen = std::collections::HashSet::new();
        matches.into_iter().filter(|(_, entry)| {
            !matches!(entry.kind, EntryKind::Application | EntryKind::File | EntryKind::Extension)
                || entry.target.is_empty() || seen.insert((entry.kind.as_str(), entry.target.as_str()))
        }).take(limit).map(|(_, entry)| entry.clone()).collect()
    }
}

fn arithmetic_operand(expression: &str, functions: bool) -> Option<f64> {
    if expression.len() > 512 { return None; }
    fn power(left: &evalexpr::Node, exponent: f64, depth: usize, functions: bool) -> Option<f64> {
        if depth > 32 || !exponent.is_finite() { return None; }
        // Raycast associates exponent chains rightward; parenthesized roots stay intact.
        if let (evalexpr::Operator::Exp, [base, next]) = (left.operator(), left.children()) {
            power(base, evaluate(next, depth + 1, functions)?.powf(exponent), depth + 1, functions)
        } else {
            Some(evaluate(left, depth + 1, functions)?.powf(exponent))
        }
    }
    fn argument(node: &evalexpr::Node, depth: usize) -> Option<evalexpr::Value> {
        use evalexpr::{Operator, Value};
        if depth > 32 { return None; }
        match (node.operator(), node.children()) {
            (Operator::Const { value: Value::Float(value) }, []) if !value.is_finite() => None,
            (Operator::Const { value }, []) => Some(value.clone()),
            (Operator::RootNode, [child]) => argument(child, depth + 1),
            (Operator::Tuple, children) => Some(Value::Tuple(children.iter()
                .map(|child| argument(child, depth + 1)).collect::<Option<Vec<_>>>()?)),
            _ => {
                if !matches!(node.operator(), Operator::FunctionIdentifier { .. }) {
                    if let Some(value) = evaluate(node, depth + 1, true) {
                        return Some(if value.fract() == 0. && value >= i64::MIN as f64 && value < -(i64::MIN as f64) {
                            Value::Int(value as i64)
                        } else { Value::Float(value) });
                    }
                }
                let mut call = node.clone();
                for child in call.children_mut() {
                    let value = argument(child, depth + 1)?;
                    child.children_mut().clear();
                    *child.operator_mut() = Operator::Const { value };
                }
                let value = call.eval().ok()?;
                if matches!(&value, Value::Float(number) if !number.is_finite()) { return None; }
                Some(value)
            }
        }
    }
    fn evaluate(node: &evalexpr::Node, depth: usize, functions: bool) -> Option<f64> {
        use evalexpr::{Operator, Value};
        if depth > 32 { return None; }
        let children = node.children();
        let value = match (node.operator(), children) {
            (Operator::Const { value: Value::Int(value) }, []) => *value as f64,
            (Operator::Const { value: Value::Float(value) }, []) => *value,
            (Operator::RootNode, [child]) => evaluate(child, depth + 1, functions)?,
            (Operator::Neg, [child]) => -evaluate(child, depth + 1, functions)?,
            (Operator::Exp, [left, right]) => power(left, evaluate(right, depth + 1, functions)?, depth + 1, functions)?,
            (Operator::FunctionIdentifier { .. }, _) if functions => argument(node, depth + 1)?.as_number().ok()?,
            (operator, [left, right]) => {
                let left = evaluate(left, depth + 1, functions)?;
                let right = evaluate(right, depth + 1, functions)?;
                match operator {
                    Operator::Add => left + right,
                    Operator::Sub => left - right,
                    Operator::Mul => left * right,
                    Operator::Div if right != 0. => left / right,
                    Operator::Mod if right != 0. => left % right,
                    _ => return None,
                }
            }
            _ => return None,
        };
        value.is_finite().then_some(value)
    }
    // Real division also applies when both literals are integers.
    let mut nesting = 0_usize;
    let (mut quoted, mut escaped) = (false, false);
    for byte in expression.bytes() {
        if quoted {
            if escaped { escaped = false; }
            else if byte == b'\\' { escaped = true; }
            else if byte == b'"' { quoted = false; }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'(' => { nesting += 1; if nesting > 32 { return None; } }
            b')' => nesting = nesting.checked_sub(1)?,
            _ => {}
        }
    }
    if nesting != 0 { return None; }
    evaluate(&evalexpr::build_operator_tree(expression).ok()?, 0, functions)
}

fn ratio_percentage(expression: &str) -> Option<String> {
    use num_traits::Zero;
    if expression.len() > 512 { return None; }
    let expression = expression.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    let value = if let Some(operand) = expression.strip_suffix(" is what %")
        .or_else(|| expression.strip_suffix(" is what percent"))
        .or_else(|| expression.strip_suffix(" as %"))
        .or_else(|| expression.strip_suffix(" as percent")) {
        crate::calculator_functions::value(operand)?
    } else {
        let (left, right) = expression.split_once(" is what % of ")
            .or_else(|| expression.split_once(" as % of "))?;
        let (left, right) = if let Some(symbol) = ["$", "€"].into_iter().find(|symbol| left.starts_with(symbol) && right.starts_with(symbol)) {
            (crate::calculator_functions::value(left.strip_prefix(symbol)?)?, crate::calculator_functions::value(right.strip_prefix(symbol)?)?)
        } else if let (Some(left), Some(right)) = (crate::calculator_functions::value(left), crate::calculator_functions::value(right)) {
            (left, right)
        } else {
            let left: Vec<_> = left.split_whitespace().collect();
            let right: Vec<_> = right.split_whitespace().collect();
            let ([amount, unit], [denominator, target_unit]) = (left.as_slice(), right.as_slice()) else { return None; };
            let amount = crate::calculator_functions::value(amount)?;
            let denominator = crate::calculator_functions::value(denominator)?;
            let (kind, factor, offset) = crate::conversion::exact_unit(unit)?;
            let (target_kind, target_factor, target_offset) = crate::conversion::exact_unit(target_unit)?;
            if kind != target_kind { return None; }
            let base = denominator * target_factor + target_offset;
            let right = crate::calculator_money::decimal_value((base - offset) / factor)?;
            (amount, right)
        };
        if right.is_zero() { return None; }
        crate::calculator_money::decimal_value(left / right)?
    };
    let value = value * num_bigint::BigInt::from(100);
    Some(format!("{}%", crate::calculator_money::format_percentage(&value)?))
}

pub fn calculator_entry(query: &str) -> Option<Entry> {
    let query = query.trim();
    let explicit = query.starts_with('=');
    let expression = query.strip_prefix('=').unwrap_or(query).trim();
    let original = expression;
    if let Some(result) = crate::calculator_colors::calculate(original) {
        return Some(Entry {
            id: format!("calculator:{original}"),
            kind: EntryKind::Calculator,
            title: result.clone(),
            subtitle: format!("Copy result · {original}"),
            target: result,
        });
    }
    let normalized = crate::calculator_grammar::normalize_commas(expression)?;
    let expression = normalized.as_str();
    if let Some(result) = crate::calculator_dates::calculate(expression) {
        return Some(Entry {
            id: format!("calculator:{original}"),
            kind: EntryKind::Calculator,
            title: result.clone(),
            subtitle: format!("Copy result · {original}"),
            target: result,
        });
    }
    let decimal_comma = original.contains(',') && !original.contains('.')
        && original.trim_start_matches(['+', '-']).chars().all(|ch| ch.is_ascii_digit() || ch == ',')
        && expression.contains('.');
    if crate::calculator_implicit::rejects_radix_percent(expression) { return None; }
    let science = crate::calculator_science::claims(expression)
        .then(|| crate::calculator_science::calculate(expression));
    let implicit = crate::calculator_implicit::normalize(expression)
        .filter(|(_, changed)| *changed);
    let factorial = crate::calculator_factorial::claims(expression)
        .then(|| crate::calculator_factorial::calculate(expression));
    let expression = implicit.as_ref().map_or(expression, |(text, _)| text.as_str());
    let (target, title) = if let Some(result) = science {
        let result = result?;
        (result.clone(), result)
    } else if let Some(result) = factorial {
        let result = result?;
        (result.clone(), result)
    } else if implicit.is_some() {
        let result = (crate::calculator_dimensions::claims(expression).then(|| crate::calculator_dimensions::calculate(expression)).flatten())
            .or_else(|| crate::calculator_functions::calculate(expression))
            .or_else(|| crate::calculator_bases::calculate(expression))
            .or_else(|| crate::calculator_money::calculate(expression))
            .or_else(|| crate::calculator_functions::arithmetic(expression))?;
        (result.clone(), result)
    } else if crate::calculator_rates::claims(expression) {
        let result = crate::calculator_rates::calculate(expression)?;
        (result.clone(), result)
    } else if let Some(result) = crate::calculator_functions::standalone_meters(expression) {
        (result.clone(), result)
    } else if crate::calculator_dimensions::claims(expression) {
        let result = crate::calculator_dimensions::calculate(expression)
            .or_else(|| crate::calculator_functions::quantity_calculate(expression))?;
        (result.clone(), result)
    } else if let Some(result) = ratio_percentage(expression) {
        (result.clone(), result)
    } else if let Some(result) = crate::calculator_money::calculate(expression) {
        (result.clone(), result)
    } else if let Some((target, unit)) = crate::conversion::exact_conversion(expression) {
        (target.replace(',', ""), format!("{target} {unit}"))
    } else if crate::calculator_bases::claims(expression) {
        let result = crate::calculator_bases::calculate(expression)?;
        (result.clone(), result)
    } else if let Some(result) = crate::calculator_bases::calculate(expression) {
        (result.clone(), result)
    } else if let Some(result) = crate::calculator_functions::quantity_calculate(expression) {
        (result.clone(), result)
    } else if crate::calculator_functions::claims(expression) {
        let result = crate::calculator_functions::calculate(expression).or_else(|| {
            if !(explicit || expression.starts_with(|ch: char| ch.is_ascii_digit() || "(-+.".contains(ch)))
                || !crate::calculator_functions::allows_legacy(expression) { return None; }
            let value = num_rational::BigRational::from_float(arithmetic_operand(expression, true)?)?;
            crate::calculator_money::format_number(&value)
        })?;
        (result.clone(), result)
    } else {
        // Ordinary titles and numeric application names must remain searchable.
        if !explicit && !decimal_comma && (!expression.starts_with(|ch: char| ch.is_ascii_digit() || "(-+.".contains(ch))
            || !expression.chars().any(|ch| "+-*/%^".contains(ch))) { return None; }
        let target = crate::calculator_money::arithmetic(expression).or_else(|| {
            crate::calculator_functions::arithmetic(expression)
        }).or_else(|| {
            if !crate::calculator_functions::allows_legacy(expression) { return None; }
            let value = num_rational::BigRational::from_float(arithmetic_operand(expression, true)?)?;
            crate::calculator_money::format_number(&value)
        })?;
        (target.clone(), target)
    };
    Some(Entry { id: format!("calculator:{original}"), kind: EntryKind::Calculator,
        title, subtitle: format!("Copy result · {original}"), target })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(id: &str, title: &str) -> Entry {
        Entry { id: id.into(), title: title.into(), kind: EntryKind::Application, subtitle: String::new(), target: String::new() }
    }
    #[test]
    fn chinese_initials_aliases_and_usage_share_one_ranking_without_hiding_exact_matches() {
        let mut index = SearchIndex::default();
        index.update(vec![entry("wechat", "微信"), entry("code", "Visual Studio Code"),
            entry("b", "Tool Beta"), entry("a", "Tool Alpha"), entry("exact", "Tool")]);
        let usage = HashMap::from([("b".into(), LauncherUsage { launches: 30, ..Default::default() })]);
        let prefs = HashMap::from([("wechat".into(), LauncherPreference { alias: "chat".into(), hotkey: String::new(), ..Default::default() })]);
        for query in ["weixin", "wei xin", "wx", "chat"] {
            assert_eq!(index.search(query, 1, &usage, &prefs)[0].id, "wechat", "{query}");
        }
        assert_eq!(index.search("vsc", 1, &usage, &prefs)[0].id, "code");
        assert_eq!(index.search("tool", 3, &usage, &prefs).iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["exact", "b", "a"]);
        index.update(vec![entry("wechat", "Mail")]);
        assert!(index.search("weixin", 1, &usage, &HashMap::new()).is_empty());
    }
    #[test]
    fn arithmetic_without_prefix_preserves_application_names_and_invalid_inputs() {
        assert_eq!(calculator_entry("2 + 3 * 4").unwrap().target, "14");
        assert_eq!(calculator_entry("=2+3").unwrap().target, "5");
        for query in ["1Password", "Visual Studio Code", "2+", "=1/0", "2026"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
    }

    #[test]
    fn native_functions_and_bases_share_search_routing() {
        for (query, expected) in [("sqrt(1/4)", "0.5"), ("round(1.005,2)", "1.01"),
            ("sum(1,2,3)*2", "12"), ("255 to hex", "0xFF"), ("0xff to decimal", "255"),
            ("255 to base 7", "513")] {
            for input in [query.to_owned(), format!("= {query}")] {
                let entry = calculator_entry(&input).expect(&input);
                assert_eq!(entry.kind, EntryKind::Calculator);
                assert_eq!(entry.title, expected, "{input}");
                assert_eq!(entry.target, expected, "{input}");
            }
        }
        for query in ["sum(1)", "=sum(1)", "average(1)", "sqrt(-1)", "log(0)",
            "sum(1,2) extra", "255 to hex extra", "0xff to km", "sqrt", "Sum App"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert_eq!(calculator_entry("=len(\"sqrt(4)\")").unwrap().target, "7");
        assert_eq!(calculator_entry("=max(len(\"abc\"),2)").unwrap().target, "3");
        assert_eq!(calculator_entry("=max(math::sqrt(4),2)").unwrap().target, "2");
        assert_eq!(calculator_entry("2+max(len(\"abc\"),2)").unwrap().target, "5");
    }

    #[test]
    fn commas_preserve_source_and_do_not_claim_application_names_or_legacy_arities() {
        let row = calculator_entry("= SIN (1,2)").unwrap();
        assert_eq!(row.title, "0.932039086");
        assert_eq!(row.id, "calculator:SIN (1,2)");
        assert_eq!(row.subtitle, "Copy result · SIN (1,2)");
        for query in ["1,234", "123,456", "1,234.5", "1Password", "Sum App", "s in(1,2)",
            "=math::sqrt(1,2)", "=max(math::sqrt(1,2),3)"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        for (query, expected) in [("1,2", "1.2"), ("1,2345", "1.2345"), ("0,5", "0.5"),
            ("-1,2", "-1.2"), ("1234,567", "1,234.567")] {
            assert_eq!(calculator_entry(query).unwrap().title, expected, "{query}");
        }
        assert_eq!(calculator_entry("=len(\"1,234\")").unwrap().target, "5");
        assert_eq!(calculator_entry("=max(math::sqrt(4),2)").unwrap().target, "2");
    }

    #[test]
    fn prefixed_arithmetic_and_unit_lists_share_search_copy_targets() {
        for (query, expected) in [
            ("0xFF+1", "0x100"), ("0b10+0x10", "0b10010"),
            ("0x10/3", "5.3333333333"), ("0xF xor 0x3", "0xC"),
            ("(0xF+1) to decimal", "16"),
            ("max(2hours 30min,200min)", "3 hours 20 min"),
            ("sum(1h,30min)", "1.5 hours"),
            ("sum(30min,1h)", "90 min"),
            ("sum(1h,sum(30min,15min))", "1.75 hours"),
            ("max(1h,30min) to min", "60 min"),
            ("round(1.25h,1)", "1.3 hours"),
            ("sum(1kg,500g)", "1.5 kg"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let entry = calculator_entry(&input).expect(&input);
                assert_eq!(entry.kind, EntryKind::Calculator);
                assert_eq!(entry.title, expected, "{input}");
                assert_eq!(entry.target, expected, "{input}");
            }
        }
        for query in ["0xG+1", "0b2+1", "0xF/0", "0xF+1 trailing",
            "max(1h,2kg)", "sum(1m,2s)", "sum(1h,30min) trailing",
            "1Password", "0xTools", "Max Hours", "Sum App"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert_eq!(calculator_entry("=len(\"0xFF\")").unwrap().target, "4");
    }

    #[test]
    fn ordinary_arithmetic_uses_real_division_and_right_associated_powers() {
        for (query, expected) in [
            ("1/8", "0.125"), ("5/2", "2.5"), ("1+1/8", "1.125"),
            ("2^3^2", "512"), ("(2^3)^2", "64"), ("2^(3^2)", "512"),
            ("-2^2", "-4"), ("(-2)^2", "4"), ("2^-2", "0.25"),
            ("2^(-2)", "0.25"), ("2^3^2/8", "64"),
            ("9^0.5", "3"), ("2^0.5", "1.4142135624"),
            ("0.1+0.2", "0.3"), ("1/3", "0.3333333333"),
            ("1e3/8", "125"), ("9007199254740993+1", "9.0071992547P"),
            ("5%2", "1"), ("2^0.5^2", "1.189207115"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let result = calculator_entry(&input).expect(&input);
                assert_eq!(result.title, expected, "{input}");
                assert_eq!(result.target, expected, "{input}");
            }
        }
        for query in ["1/0", "0/0", "0^-1", "(-2)^0.5", "2^1024",
            "1e308*1e308", "2+", "1Password", "2026", "1+true", "=NaN"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert!(calculator_entry(&format!("1+{}2", " ".repeat(512))).is_none());
        assert!(calculator_entry(&format!("{}1+2{}", "(".repeat(40), ")".repeat(40))).is_none());
        assert_eq!(calculator_entry("=math::sqrt(4)").unwrap().target, "2");
        assert_eq!(calculator_entry("=math::sqrt(1/4)").unwrap().target, "0.5");
        assert_eq!(calculator_entry("=math::sqrt(2^3^2)").unwrap().target, "22.627416998");
        assert_eq!(calculator_entry("=math::sqrt(math::sqrt(4)^3^2)").unwrap().target, "22.627416998");
        assert_eq!(calculator_entry("=math::pow(2, 1/2)").unwrap().target, "1.4142135624");
        assert_eq!(calculator_entry("=bitand(1+1, 3)").unwrap().target, "2");
        assert_eq!(calculator_entry("=if(1<2, 1, 2)").unwrap().target, "1");
        assert_eq!(calculator_entry("=if(1!=2,1,0)").unwrap().target, "1");
        assert_eq!(calculator_entry("=if(1!=1,1,0)").unwrap().target, "0");
        assert_eq!(calculator_entry("=len(\"a\"+\"b\")").unwrap().target, "2");
        assert_eq!(calculator_entry("=len(\"(\")").unwrap().target, "1");
        assert_eq!(calculator_entry("=len(\")\")").unwrap().target, "1");
        assert_eq!(calculator_entry("=len(\"\\\"(\")").unwrap().target, "2");
        assert!(calculator_entry("=if(1e308*1e308>1,1,0)").is_none());
        assert_eq!(calculator_entry("2+math::sqrt(4)/8").unwrap().target, "2.25");
    }

    #[test]
    fn unit_conversions_do_not_require_an_arithmetic_operator_or_prefix() {
        for (query, target, title) in [
            ("1 mi to km", "1.609344", "1.609344 km"),
            ("= 1 mi to km", "1.609344", "1.609344 km"),
            (" 12 inches in ft ", "1", "1 foot"),
            ("2 lb to kg", "0.90718474", "0.90718474 kg"),
            ("1 us-gal to ml", "3785.411784", "3,785.411784 mL"),
            ("32 F to C", "0", "0 °C"),
            ("-40 celsius to fahrenheit", "-40", "-40 °F"),
            ("-273.1500000001 C to K", "-1e-10", "-1e-10 K"),
            (".5 KM TO M", "500", "500 m"),
        ] {
            let result = calculator_entry(query).expect(query);
            assert_eq!(result.kind, EntryKind::Calculator, "{query}");
            assert_eq!(result.target, target, "{query}");
            assert_eq!(result.title, title, "{query}");
        }
        for query in ["1 kg to m", "1 gal to l", "NaN m to km", "inf m to km",
            "1e308 km to mm", "1 m to", "1 mi to km extra"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
    }

    #[test]
    fn numeric_percentage_phrases_and_postfix_match_the_reference() {
        for (query, expected) in [
            ("52% of 900", "468"), ("20% off 80", "64"),
            ("15% tip on 80", "92"), ("20% vat in 120", "20"),
            ("15% decrease from 813", "691.05"), ("0% tip on 80", "80"),
            ("-20% vat in 120", "-30"), ("0% vat in 120", "0"),
            ("-20% of 80", "-16"), ("20% off -80", "-64"),
            ("52% OF 900", "468"), ("52 % of 900", "468"),
            ("1e2% of 80", "80"), (".5% of 200", "1"),
            ("20% of 3", "0.6"), ("10% of 3", "0.3"),
            ("10% of 2+3", "0.5"), ("10% of 2*3", "0.6"),
            ("10+5% tip on 80", "94"), ("(10+5)% tip on 80", "92"),
            ("10%2", "0"), ("10 % 3", "1"), ("10 % -3", "-2.9"),
            ("100+10%-2", "108"), ("2+10%3*4", "6"),
            ("200+10%", "220"), ("200-10%", "180"),
            ("200*10%", "20"), ("200/10%", "2,000"),
            ("200+10%*2", "200.2"), ("(200+10%)*2", "440"),
            ("200+10%+10%", "242"), ("200*10%+2", "22"),
            ("10%+2", "2.1"), ("10%-2", "-1.9"),
            ("10%*2", "0.2"), ("10%^2", "0.01"),
            ("-10%*2", "-0.2"), ("(10%)", "10%"),
            ("200+(10%)", "220"), ("$200+10%", "$220.00"),
            ("200+10% of 80", "17,600"), ("2*10% of 60", "12"),
            ("200+10% of 2+3", "1,100"), ("(200+10)% of 80", "168"),
            ("200+10% off 80", "272"), ("200+10% tip on 80", "288"),
            ("200+10% decrease from 80", "272"),
            ("10%+2%", "12%"), ("(10%)*1", "0.1"), ("(10%)+2", "2.1"),
            ("200+10%/2", "210"), ("200+10%*2%", "200.4"),
            ("10%%", "10%"), ("10%", "10%"), ("-10%", "-10%"), ("200+(10%*2)", "200.2"),
            ("200+10% vat in 80", "207.2727272727"),
            ("10%/2", "5%"), ("10%*2%", "0.2%"), ("10%/2%", "5"),
            ("10%-2%", "8%"), ("10%+10%", "20%"),
            ("200-10%/2", "190"), ("200+10%%", "220"),
            ("2*20% off 80", "0.5%"), ("3*10% off 60", "0.5%"),
            ("2*10% off $80", "0.25%"),
            ("2*10% off (30+30)", "0.3333333333%"),
            ("(2*10%) off 60", "0.3333333333%"),
            ("10% off 60*2", "108"), ("2/10% off 60", "33.3333333333%"),
            ("2*10% of 60+2", "12.4"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let result = calculator_entry(&input).expect(&input);
                assert_eq!(result.kind, EntryKind::Calculator, "{input}");
                assert_eq!(result.title, expected, "{input}");
                assert_eq!(result.target, expected, "{input}");
            }
        }
        let small: f64 = calculator_entry("10% of 1e-10").unwrap().target.parse().unwrap();
        assert!((small - 1e-11).abs() < 1e-25);
        for query in ["10% of", "10% of 200 extra",
            "NaN% of 80", "20% of inf", "1e309% of 80", "200% of 1e308",
            "-100% vat in 120", "15% Discount", "1Password", "2026",
            "2*10% tip on 60", "2*10% vat in 60", "2*10% decrease from 60"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert!(calculator_entry(&format!("10% of {}1", " ".repeat(512))).is_none());
    }

    #[test]
    fn monetary_results_reach_search_without_losing_precision_or_rounding_early() {
        for (query, expected) in [
            ("25% off $60", "$45.00"), ("20% vat in €120", "€20.00"),
            ("15% tip on $80 split 3", "$30.67"), ("25% off $60 split 3", "$15.00"),
            ("$0.10 split 3", "$0.03"), ("$1 split 8", "$0.13"),
            ("$-1 split 8", "-$0.13"), ("-$1 split 8", "-$0.13"),
            ("$1.005 split 1", "$1.01"), ("$2.675 split 1", "$2.68"),
            ("0% of $-0.01", "$0.00"), ("20% off -$80", "-$64.00"),
            ("5% tip on $0.10 split 2", "$0.05"), ("25% OFF $1,200", "$900.00"),
            ("25% off 60 USD", "$45.00"), ("25% off (£40 + £20)", "£45.00"),
            ("100 JPY split 3", "¥33"), ("$60 split 2.5", "$24.00"),
            ("$60 split -3", "-$20.00"), ("60 split 3", "20"),
            ("0% off $9007199254740993", "$9,007,199,254,740,993.00"),
            ("10+5% tip on $80", "$94.00"), ("(10+5)% tip on $80", "$92.00"),
            ("$60 split 1+2", "$62.00"), ("$60 split (1+2)", "$20.00"),
            ("25% off $60 split 3+2", "$16.50"), ("$60 split 2*3", "$10.00"),
            ("2+3 split 5", "1"), ("($60 split 2)*3", "$90.00"),
            ("20% off $40*2", "$64.00"), ("15% tip on $80 split 2+1", "$47.15"),
            ("10% of $2 + 3", "$0.50"), ("2 * 10% off $60", "0.3333333333%"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let entry = calculator_entry(&input).expect(&input);
                assert_eq!(entry.kind, EntryKind::Calculator);
                assert_eq!(entry.title, expected, "{input}");
                assert_eq!(entry.target, expected, "{input}");
            }
        }
        for query in ["$60 split 0", "$60 split", "$60 split 3 extra",
            "$40+€20", "$2*$3", "$2/$3", "$2 split $3", "$20% of 80",
            "$1e9999 split 1", "1Password", "2026"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
    }

    #[test]
    fn ratio_percentages_keep_real_division_and_percent_results() {
        for (query, expected) in [
            ("1/8 is what %", "12.5%"), ("1/3 is what %", "33.3333333333%"),
            ("2 is what % of 8", "25%"), ("2/8 as %", "25%"),
            ("-1/8 is what %", "-12.5%"), ("1/-8 is what %", "-12.5%"),
            ("0/8 is what %", "0%"), ("(1+1)/8 is what %", "25%"),
            ("1/(4+4) is what %", "12.5%"), ("1+1/8 is what %", "112.5%"),
            ("1/8 IS WHAT %", "12.5%"), (" 1/8  is  what  % ", "12.5%"),
            ("1/8 is what percent", "12.5%"),
            ("2 as % of 8", "25%"), ("2 / 8 as percent", "25%"),
            ("2^3^2 is what %", "51,200%"), ("-2^2 is what %", "-400%"),
            ("(2^3)^2 is what %", "6,400%"), ("2^(3^2) is what %", "51,200%"),
            ("(9007199254740993-9007199254740992)/8 is what %", "12.5%"),
            ("(10%3)/8 is what %", "12.5%"), ("1e2/8 is what %", "1,250%"),
            ("750 m as % of 3 km", "25%"), ("2 kg as % of 8 kg", "25%"),
            ("-1 K as % of 1 K", "-100%"), ("-274 C as % of 1 C", "-27,400%"),
            ("1 C as % of 1 F", "-5.8064516129%"),
            ("1 F as % of 1 C", "2.9585798817%"),
            ("32 F as % of 100 C", "15.0943396226%"),
            ("1e12 is what %", "100,000,000,000,000%"),
            ("1e-13 is what %", "0%"), ("5e-13 is what %", "0.0000000001%"),
            ("1e28 is what %", "1e30%"),
            ("$2 is what % of $8", "25%"), ("€2 is what % of €8", "25%"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let result = calculator_entry(&input).expect(&input);
                assert_eq!(result.title, expected, "{input}");
                assert_eq!(result.target, expected, "{input}");
            }
        }
        for query in ["1/0 is what %", "0/0 is what %", "2 is what % of 0",
            "1/(1/0) is what %", "1e309/8 is what %", "1e308*1e308 is what %",
            "1/(10%0) is what %", "(-1)^0.5 is what %", "2^(1/0) is what %",
            "1/8 is what % please", "1/8 is what", "1/8 as", "is what %",
            "(79228162514264337593543950335+1-1)/8 is what %",
            "a=2; a/8 is what %", "1;2 is what %", "true is what %",
            "\"1\" is what %", "math::sqrt(4)/8 is what %",
            "1 kg as % of 8 m", "750 m as % of 0 km", "2 kg as % of inf kg",
            "$2/$8 is what %", "$2 is what % of €8"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert!(ratio_percentage(&format!("{}1{} is what %", "(".repeat(40), ")".repeat(40))).is_none());
        assert!(ratio_percentage(&format!("1/8{} is what %", " ".repeat(512))).is_none());
    }

    #[test]
    fn large_catalog_ranks_words_typos_unicode_and_deduplicates_targets() {
        let mut entries = (0..10_000).map(|n| entry(&format!("noise-{n}"), &format!("Project Archive {n}"))).collect::<Vec<_>>();
        let mut code = entry("code", "Visual Studio Code"); code.target = "/Applications/Code.app".into();
        let mut duplicate = code.clone(); duplicate.id = "duplicate".into();
        entries.extend([code, duplicate, entry("decode", "Decode"), entry("fullwidth", "Ｎｏｔｅｓ"), entry("accent", "Café")]);
        let mut index = SearchIndex::default(); index.update(entries);
        for (query, expected) in [("code", "code"), ("studio visual", "code"), ("visaul code", "code"), ("notes", "fullwidth"), ("Cafe\u{301}", "accent")] {
            let result = index.search(query, 64, &HashMap::new(), &HashMap::new());
            assert_eq!(result[0].id, expected, "{query}");
            assert!(!result.iter().any(|e| e.id == "duplicate"));
        }
        assert!(index.search("zzzzzzzz", 10, &HashMap::new(), &HashMap::new()).is_empty());
    }

    #[test]
    fn multi_token_queries_do_not_false_match_shared_prefix_siblings_while_single_token_fuzzy_works() {
        let mut index = SearchIndex::default();
        index.update(vec![
            Entry { id: "xcast:saas-account".into(), title: "SaaS Account".into(), kind: EntryKind::Command, subtitle: "Account, session and sign out".into(), target: String::new() },
            Entry { id: "xcast:saas-teams".into(), title: "SaaS Teams".into(), kind: EntryKind::Command, subtitle: "Teams and members".into(), target: String::new() },
            Entry { id: "xcast:saas-billing".into(), title: "SaaS Billing".into(), kind: EntryKind::Command, subtitle: "Plan, usage and entitlements".into(), target: String::new() },
            Entry { id: "xcast:saas-ai".into(), title: "SaaS AI".into(), kind: EntryKind::Command, subtitle: "Ask team AI".into(), target: String::new() },
            entry("calendar", "Calendar"),
            entry("safari", "Safari"),
        ]);
        let usage = HashMap::new();
        let prefs = HashMap::new();
        for (query, expected) in [
            ("SaaS Account", "xcast:saas-account"),
            ("SaaS Teams", "xcast:saas-teams"),
            ("SaaS Billing", "xcast:saas-billing"),
            ("SaaS AI", "xcast:saas-ai"),
            ("SaaS Accont", "xcast:saas-account"),
        ] {
            let ids: Vec<_> = index.search(query, 10, &usage, &prefs).into_iter().map(|e| e.id).collect();
            assert_eq!(ids, vec![expected], "{query}");
        }
        assert_eq!(index.search("calndr", 10, &usage, &prefs)[0].id, "calendar");
        assert_eq!(index.search("safr", 10, &usage, &prefs)[0].id, "safari");
    }

    #[test]
    fn disabled_entries_are_hidden_from_root_search_and_restored_when_enabled() {
        let mut index = SearchIndex::default();
        index.update(vec![entry("safari", "Safari"), entry("notes", "Notes")]);
        let usage = HashMap::new();
        let disabled_prefs = HashMap::from([(
            "safari".into(),
            LauncherPreference {
                alias: "web".into(),
                hotkey: String::new(),
                disabled: true,
            },
        )]);

        let empty_results: Vec<_> = index
            .search("", 10, &usage, &disabled_prefs)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(empty_results, vec!["notes"]);
        assert!(index.search("safari", 10, &usage, &disabled_prefs).is_empty());
        assert!(index.search("web", 10, &usage, &disabled_prefs).is_empty());

        let enabled_prefs = HashMap::from([(
            "safari".into(),
            LauncherPreference {
                alias: "web".into(),
                hotkey: String::new(),
                disabled: false,
            },
        )]);
        assert_eq!(index.search("web", 10, &usage, &enabled_prefs)[0].id, "safari");
    }
}
