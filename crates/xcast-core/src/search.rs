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
            let alias = preferences.get(&entry.id).map(|p| normalized(&p.alias)).unwrap_or_default();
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
                else if query.len() <= 256 { (strsim::jaro_winkler(&terms.title, &query) * 250.0) as i64 }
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

pub fn calculator_entry(query: &str) -> Option<Entry> {
    let query = query.trim();
    let explicit = query.starts_with('=');
    let expression = query.strip_prefix('=').unwrap_or(query).trim();
    let (target, title) = if let Some((value, unit)) = crate::convert_units(expression) {
        let target = crate::format_conversion(value);
        (target.clone(), format!("{target} {unit}"))
    } else {
        // Ordinary titles and numeric application names must remain searchable.
        if !explicit && (!expression.starts_with(|ch: char| ch.is_ascii_digit() || "(-+.".contains(ch))
            || !expression.chars().any(|ch| "+-*/%^".contains(ch))) { return None; }
        let value = evalexpr::eval_number(expression).ok()?;
        if !value.is_finite() { return None; }
        (value.to_string(), value.to_string())
    };
    Some(Entry { id: format!("calculator:{expression}"), kind: EntryKind::Calculator,
        title, subtitle: format!("Copy result · {expression}"), target })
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
        let prefs = HashMap::from([("wechat".into(), LauncherPreference { alias: "chat".into(), hotkey: String::new() })]);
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
    fn unit_conversions_do_not_require_an_arithmetic_operator_or_prefix() {
        for (query, target, title) in [
            ("1 mi to km", "1.609344", "1.609344 km"),
            ("= 1 mi to km", "1.609344", "1.609344 km"),
            (" 12 inches in ft ", "1", "1 ft"),
            ("2 lb to kg", "0.90718474", "0.90718474 kg"),
            ("1 us-gal to ml", "3785.411784", "3785.411784 ml"),
            ("32 F to C", "0", "0 C"),
            ("-40 celsius to fahrenheit", "-40", "-40 fahrenheit"),
            (".5 KM TO M", "500", "500 M"),
        ] {
            let result = calculator_entry(query).expect(query);
            assert_eq!(result.kind, EntryKind::Calculator, "{query}");
            assert_eq!(result.target, target, "{query}");
            assert_eq!(result.title, title, "{query}");
        }
        for query in ["1 kg to m", "1 gal to l", "NaN m to km", "inf m to km",
            "1e308 km to mm", "-1 K to C", "1 m to", "1 mi to km extra"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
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
}
