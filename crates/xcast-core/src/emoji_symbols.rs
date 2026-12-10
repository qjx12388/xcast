//! Offline Unicode 17 emoji and symbol names. Display depends on installed fonts.
use crate::Store;
use anyhow::{bail, Result};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SkinTone {
    Light,
    MediumLight,
    Medium,
    MediumDark,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum EmojiPrimaryAction {
    #[default]
    Paste,
    Copy,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmojiPreferences {
    pub favorites: Vec<String>,
    pub default_skin_tone: Option<SkinTone>,
    pub primary_action: EmojiPrimaryAction,
    pub grid_columns: u8,
    pub ai_results: bool,
    pub save_ai_keywords: bool,
    /// Keywords belong to exact sequences; base matches follow the configured default tone.
    pub custom_keywords: BTreeMap<String, String>,
}

impl Default for EmojiPreferences {
    fn default() -> Self {
        Self {
            favorites: Vec::new(),
            default_skin_tone: None,
            primary_action: EmojiPrimaryAction::default(),
            grid_columns: 8,
            ai_results: false,
            save_ai_keywords: false,
            custom_keywords: BTreeMap::new(),
        }
    }
}

impl EmojiPreferences {
    fn validate(&self) -> Result<()> {
        if !(6..=10).contains(&self.grid_columns) {
            bail!("emoji grid columns must be between 6 and 10");
        }
        let mut seen = HashSet::new();
        if self.favorites.len() > 1000
            || self.favorites.iter().any(|value| {
                !seen.insert(value.as_str()) || !families().entries.contains_key(value.as_str())
            })
        {
            bail!("favorites must contain at most 1000 distinct catalog values");
        }
        if self.custom_keywords.len() > 1000
            || self.custom_keywords.iter().any(|(value, keywords)| {
                !families().entries.contains_key(value.as_str())
                    || keywords.is_empty()
                    || keywords.trim() != keywords
                    || keywords.chars().count() > 512
                    || keywords.chars().any(char::is_control)
            })
        {
            bail!("custom keywords must contain at most 1000 catalog entries with trimmed, nonempty text of at most 512 characters and no control characters");
        }
        Ok(())
    }
}

impl Store {
    pub(crate) fn init_emoji_preferences(&self) -> Result<()> {
        self.db.execute_batch("CREATE TABLE IF NOT EXISTS emoji_preferences (id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)")?;
        Ok(())
    }
    pub fn emoji_preferences(&self) -> Result<EmojiPreferences> {
        let value: Option<String> = self
            .db
            .query_row(
                "SELECT value FROM emoji_preferences WHERE id=1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let prefs: EmojiPreferences = match value {
            Some(value) => serde_json::from_str(&value)?,
            None => EmojiPreferences::default(),
        };
        prefs.validate()?;
        Ok(prefs)
    }
    pub fn set_emoji_preferences(&self, prefs: &EmojiPreferences) -> Result<()> {
        self.emoji_preferences()?;
        prefs.validate()?;
        self.db.execute("INSERT INTO emoji_preferences VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET value=excluded.value", [serde_json::to_string(prefs)?])?;
        Ok(())
    }

    pub fn save_emoji_ai_keyword(&self, value: &str, query: &str) -> Result<bool> {
        let transaction = rusqlite::Transaction::new_unchecked(&self.db, rusqlite::TransactionBehavior::Immediate)?;
        let mut prefs = self.emoji_preferences()?;
        if !prefs.ai_results || !prefs.save_ai_keywords {
            return Ok(false);
        }
        if query.chars().any(char::is_control) {
            bail!("AI keyword must be nonempty, at most 512 characters and contain no control characters");
        }
        let query = query.trim();
        if query.is_empty() || query.chars().count() > 512 {
            bail!("AI keyword must be nonempty, at most 512 characters and contain no control characters");
        }
        if !families().entries.contains_key(value) {
            bail!("AI keyword requires a catalog value");
        }
        let existing = prefs.custom_keywords.get(value).map(String::as_str).unwrap_or("");
        if normalized(existing).contains(&normalized(query)) {
            return Ok(false);
        }
        let keywords = if existing.is_empty() { query.to_owned() } else { format!("{existing}; {query}") };
        prefs.custom_keywords.insert(value.to_owned(), keywords);
        self.set_emoji_preferences(&prefs)?;
        transaction.commit()?;
        Ok(true)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmojiSymbol {
    pub value: String,
    pub name: String,
    pub keywords: String,
    pub category: String,
}

/// Format every Unicode scalar in the selected sequence as an unpadded code point.
pub fn unicode_codepoints(value: &str) -> String {
    value.chars().map(|ch| format!("U+{:X}", ch as u32)).collect::<Vec<_>>().join(" ")
}

pub fn entries() -> &'static [EmojiSymbol] {
    static ENTRIES: OnceLock<Vec<EmojiSymbol>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        include_str!("../data/emoji-symbols-17.0.tsv")
            .lines()
            .map(|line| {
                let mut fields = line.split('\t');
                EmojiSymbol {
                    value: fields.next().expect("catalog value").to_owned(),
                    name: fields.next().expect("catalog name").to_owned(),
                    keywords: fields.next().expect("catalog keywords").to_owned(),
                    category: fields.next().expect("catalog category").to_owned(),
                }
            })
            .collect()
    })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EmojiLocale {
    #[default]
    English,
    SimplifiedChinese,
    TraditionalChinese,
    Japanese,
}

fn locale_annotations(locale: EmojiLocale) -> Option<&'static HashMap<&'static str, (&'static str, &'static str)>> {
    type Annotations = HashMap<&'static str, (&'static str, &'static str)>;
    static ZH: OnceLock<Annotations> = OnceLock::new();
    static ZH_HANT: OnceLock<Annotations> = OnceLock::new();
    static JA: OnceLock<Annotations> = OnceLock::new();
    let (cell, data) = match locale {
        EmojiLocale::English => return None,
        EmojiLocale::SimplifiedChinese => (&ZH, include_str!("../data/emoji-symbols-17.0-zh.tsv")),
        EmojiLocale::TraditionalChinese => (&ZH_HANT, include_str!("../data/emoji-symbols-17.0-zh_Hant.tsv")),
        EmojiLocale::Japanese => (&JA, include_str!("../data/emoji-symbols-17.0-ja.tsv")),
    };
    Some(cell.get_or_init(|| data.lines().map(|line| {
        let mut fields = line.splitn(3, '\t');
        (fields.next().expect("annotation value"), (fields.next().expect("annotation name"), fields.next().expect("annotation keywords")))
    }).collect()))
}

/// Returns the localized catalog name, with English fallback for known values.
pub fn localized_name(value: &str, locale: EmojiLocale) -> Option<&'static str> {
    locale_annotations(locale)
        .and_then(|annotations| annotations.get(value).map(|(name, _)| *name))
        .or_else(|| families().entries.get(value).map(|entry| entry.name.as_str()))
}

fn normalized(value: &str) -> String {
    if value.is_ascii() {
        value.to_ascii_lowercase()
    } else {
        value.nfc().flat_map(char::to_lowercase).nfc().collect()
    }
}

fn observed_aliases() -> &'static HashMap<String, String> {
    static ALIASES: OnceLock<HashMap<String, String>> = OnceLock::new();
    ALIASES.get_or_init(|| {
        let evidence: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/2026-11-14-r2-symbol-coverage/reference-exact-matches.json"
        )).expect("valid symbol evidence");
        evidence["exact_query_selected"].as_array().expect("symbol selections").iter()
            .filter_map(|item| {
                let query = item["query"].as_str().expect("symbol query");
                let label = item["label"].as_str().expect("symbol label");
                (query != label.to_lowercase()).then(|| (normalized(query), item["character"].as_str().expect("symbol value").to_owned()))
            }).collect()
    })
}

struct SearchFields {
    name: String,
    keywords: String,
    category: String,
    local_name: String,
    local_keywords: String,
}

fn search_fields(locale: EmojiLocale) -> &'static [SearchFields] {
    static EN: OnceLock<Vec<SearchFields>> = OnceLock::new();
    static ZH: OnceLock<Vec<SearchFields>> = OnceLock::new();
    static ZH_HANT: OnceLock<Vec<SearchFields>> = OnceLock::new();
    static JA: OnceLock<Vec<SearchFields>> = OnceLock::new();
    let cell = match locale {
        EmojiLocale::English => &EN,
        EmojiLocale::SimplifiedChinese => &ZH,
        EmojiLocale::TraditionalChinese => &ZH_HANT,
        EmojiLocale::Japanese => &JA,
    };
    cell.get_or_init(|| entries().iter().map(|entry| {
        let localized = locale_annotations(locale).and_then(|map| map.get(entry.value.as_str()));
        SearchFields {
            name: normalized(&entry.name),
            keywords: normalized(&entry.keywords),
            category: normalized(&entry.category),
            local_name: localized.map_or_else(String::new, |(name, _)| normalized(name)),
            local_keywords: localized.map_or_else(String::new, |(_, keywords)| normalized(keywords)),
        }
    }).collect())
}

/// Catalog categories in their first-appearance order.
pub fn categories() -> Vec<&'static str> {
    let mut seen = HashSet::new();
    entries()
        .iter()
        .filter_map(|entry| {
            seen.insert(entry.category.as_str())
                .then_some(entry.category.as_str())
        })
        .collect()
}

struct Families {
    by_value: HashMap<&'static str, usize>,
    members: Vec<Vec<&'static EmojiSymbol>>,
    entries: HashMap<&'static str, &'static EmojiSymbol>,
}

fn families() -> &'static Families {
    static FAMILIES: OnceLock<Families> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let entries = entries();
        let mut grouped: HashMap<String, Vec<&EmojiSymbol>> = HashMap::new();
        for entry in entries {
            if !entry.value.chars().any(|c| ('🏻'..='🏿').contains(&c)) {
                continue;
            }
            let Some((base, suffix)) = entry.name.split_once(": ") else {
                continue;
            };
            let parts: Vec<_> = suffix
                .split(", ")
                .filter(|part| {
                    !matches!(
                        *part,
                        "light skin tone"
                            | "medium-light skin tone"
                            | "medium skin tone"
                            | "medium-dark skin tone"
                            | "dark skin tone"
                    )
                })
                .collect();
            let family = if parts.is_empty() {
                base.to_owned()
            } else {
                format!("{base}: {}", parts.join(", "))
            };
            grouped.entry(family).or_default().push(entry);
        }
        for entry in entries {
            if let Some(group) = grouped.get_mut(entry.name.as_str()) {
                group.insert(0, entry);
            }
        }
        let mut members = Vec::with_capacity(grouped.len());
        let mut by_value = HashMap::new();
        for group in grouped.into_values() {
            let idx = members.len();
            for entry in &group {
                by_value.insert(entry.value.as_str(), idx);
            }
            members.push(group);
        }
        Families {
            by_value,
            members,
            entries: entries
                .iter()
                .map(|entry| (entry.value.as_str(), entry))
                .collect(),
        }
    })
}

fn family_members(value: &str) -> Option<&'static [&'static EmojiSymbol]> {
    let families = families();
    families
        .by_value
        .get(value)
        .map(|&idx| families.members[idx].as_slice())
}

/// Return catalog-defined skin-tone variants, including the unmodified member.
/// Unknown values return no members; other symbols form a family of one.
pub fn variants(value: &str) -> Vec<&'static EmojiSymbol> {
    if let Some(group) = family_members(value) {
        return group.to_vec();
    }
    families().entries.get(value).copied().into_iter().collect()
}

pub fn preferred_variant(
    value: &str,
    default_skin_tone: Option<SkinTone>,
) -> Option<&'static EmojiSymbol> {
    let exact = *families().entries.get(value)?;
    let Some(tone_choice) = default_skin_tone else {
        return Some(exact);
    };
    if value.chars().any(|c| ('🏻'..='🏿').contains(&c)) {
        return Some(exact);
    }
    let Some(family) = family_members(value) else {
        return Some(exact);
    };
    let tone = match tone_choice {
        SkinTone::Light => '🏻',
        SkinTone::MediumLight => '🏼',
        SkinTone::Medium => '🏽',
        SkinTone::MediumDark => '🏾',
        SkinTone::Dark => '🏿',
    };
    family
        .iter()
        .copied()
        .find(|entry| {
            let mut has_modifier = false;
            for c in entry.value.chars() {
                if ('🏻'..='🏿').contains(&c) {
                    if c != tone {
                        return false;
                    }
                    has_modifier = true;
                }
            }
            has_modifier
        })
        .or(Some(exact))
}

/// Favorites pin exact sequences; a favorited base stays visible when a default tone is set.
pub fn search_with_preferences(
    query: &str,
    limit: usize,
    prefs: &EmojiPreferences,
) -> Vec<&'static EmojiSymbol> {
    search_with_preferences_locale(query, limit, prefs, EmojiLocale::English)
}

pub fn search_with_preferences_locale(query: &str, limit: usize, prefs: &EmojiPreferences, locale: EmojiLocale) -> Vec<&'static EmojiSymbol> {
    search_in_category_locale(query, limit, prefs, None, locale)
}

pub fn search_in_category(
    query: &str,
    limit: usize,
    prefs: &EmojiPreferences,
    category: Option<&str>,
) -> Vec<&'static EmojiSymbol> {
    search_in_category_locale(query, limit, prefs, category, EmojiLocale::English)
}

pub fn search_in_category_locale(query: &str, limit: usize, prefs: &EmojiPreferences, category: Option<&str>, locale: EmojiLocale) -> Vec<&'static EmojiSymbol> {
    if limit == 0 {
        return Vec::new();
    }
    if prefs.default_skin_tone.is_none() {
        if category.is_none() && prefs.favorites.is_empty() {
            return search_with_keywords(query, limit, Some(&prefs.custom_keywords), locale);
        }
        let mut matches = search_with_keywords(query, entries().len(), Some(&prefs.custom_keywords), locale);
        if let Some(category) = category {
            matches.retain(|entry| entry.category == category);
        }
        if !prefs.favorites.is_empty() {
            let favorites: HashSet<_> = prefs.favorites.iter().map(String::as_str).collect();
            matches.sort_by_key(|entry| !favorites.contains(entry.value.as_str()));
        }
        matches.truncate(limit);
        return matches;
    }
    let exact_query = families().entries.contains_key(query.trim());
    let favorites: HashSet<_> = prefs.favorites.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let mut matches: Vec<_> =
        search_with_keywords(query, entries().len(), Some(&prefs.custom_keywords), locale)
            .into_iter()
            .filter(|entry| category.is_none_or(|category| entry.category == category))
            .filter_map(|entry| {
                let selected = if exact_query || favorites.contains(entry.value.as_str()) {
                    entry
                } else {
                    preferred_variant(&entry.value, prefs.default_skin_tone).unwrap_or(entry)
                };
                seen.insert(selected.value.as_str()).then_some(selected)
            })
            .collect();
    matches.sort_by_key(|entry| !favorites.contains(entry.value.as_str()));
    matches.truncate(limit);
    matches
}

/// Find a colon token at a UTF-8 cursor. Callers must reject selections and IME composition.
pub fn inline_query(text: &str, cursor: usize) -> Option<(std::ops::Range<usize>, String)> {
    if cursor > text.len() || !text.is_char_boundary(cursor) {
        return None;
    }
    // Do not replace the start of a token or split a combining/emoji sequence.
    if text[cursor..].chars().next().is_some_and(|c| {
        c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '\u{200d}')
            || unicode_normalization::char::is_combining_mark(c)
            || ('\u{fe00}'..='\u{fe0f}').contains(&c)
            || ('\u{1f3fb}'..='\u{1f3ff}').contains(&c)
    }) {
        return None;
    }
    let before = &text[..cursor];
    let start = before.rfind(':')?;
    let token = &before[start + 1..];
    let mut has_base = false;
    for c in token.chars() {
        if c.is_alphanumeric() { has_base = true; }
        else if c == '_' || c == '-' { has_base = false; }
        else if !has_base || !unicode_normalization::char::is_combining_mark(c) { return None; }
    }
    if before[..start].chars().next_back().is_some_and(|c| {
        !(c.is_whitespace() || matches!(c, '(' | '[' | '{' | '“' | '‘' | '"' | '\''))
    }) {
        return None;
    }
    Some((start..cursor, token.replace(['_', '-'], " ")))
}

/// Local deterministic ordering: pinned first, then uses and last use, then search rank.
pub fn inline_suggestions(
    query: &str,
    limit: usize,
    prefs: &EmojiPreferences,
    usage: &HashMap<String, crate::LauncherUsage>,
) -> Vec<&'static EmojiSymbol> {
    inline_suggestions_locale(query, limit, prefs, usage, EmojiLocale::English)
}

pub fn inline_suggestions_locale(
    query: &str,
    limit: usize,
    prefs: &EmojiPreferences,
    usage: &HashMap<String, crate::LauncherUsage>,
    locale: EmojiLocale,
) -> Vec<&'static EmojiSymbol> {
    if limit == 0 {
        return Vec::new();
    }
    let emoji_usage: HashMap<&str, crate::LauncherUsage> = usage
        .iter()
        .filter_map(|(key, value)| {
            key.strip_prefix("emoji:")
                .filter(|_| value.launches != 0 || value.last_used != 0)
                .map(|emoji| (emoji, *value))
        })
        .collect();
    if emoji_usage.is_empty() {
        return search_with_preferences_locale(query, limit, prefs, locale);
    }
    let mut matches = search_with_preferences_locale(query, entries().len(), prefs, locale);
    let favorites: HashSet<_> = prefs.favorites.iter().map(String::as_str).collect();
    matches.sort_by_key(|entry| {
        let used = emoji_usage
            .get(entry.value.as_str())
            .copied()
            .unwrap_or_default();
        (
            !favorites.contains(entry.value.as_str()),
            std::cmp::Reverse(used.launches),
            std::cmp::Reverse(used.last_used),
        )
    });
    matches.truncate(limit);
    matches
}

/// Search English Unicode names and source categories, or find an exact sequence.
pub fn search(query: &str, limit: usize) -> Vec<&'static EmojiSymbol> {
    search_locale(query, limit, EmojiLocale::English)
}

pub fn search_locale(query: &str, limit: usize, locale: EmojiLocale) -> Vec<&'static EmojiSymbol> {
    search_with_keywords(query, limit, None, locale)
}

fn search_with_keywords(
    query: &str,
    limit: usize,
    custom_keywords: Option<&BTreeMap<String, String>>,
    locale: EmojiLocale,
) -> Vec<&'static EmojiSymbol> {
    if limit == 0 {
        return Vec::new();
    }
    let original = query.trim();
    let query = normalized(original);
    if query.is_empty() {
        return entries().iter().take(limit).collect();
    }
    let terms: Vec<_> = query.split_whitespace().collect();
    let observed_alias = observed_aliases().get(&query);
    let fields = search_fields(locale);
    let custom_keywords: HashMap<_, _> = custom_keywords
        .into_iter()
        .flat_map(|keywords| keywords.iter())
        .map(|(value, keywords)| (value.as_str(), normalized(keywords)))
        .collect();
    let has_custom = !custom_keywords.is_empty();
    let has_locale = locale != EmojiLocale::English;
    let mut matches: Vec<_> = entries()
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let fields = &fields[index];
            let name = &fields.name;
            let keywords = &fields.keywords;
            let category = &fields.category;
            let local_name = &fields.local_name;
            let local_keywords = &fields.local_keywords;
            let custom = has_custom
                .then(|| custom_keywords.get(entry.value.as_str()))
                .flatten();
            if entry.value == original {
                return Some((0u8, index, entry));
            }
            if !terms.iter().all(|term| {
                name.contains(term)
                    || keywords.contains(term)
                    || category.contains(term)
                    || custom.is_some_and(|custom| custom.contains(term))
                    || (has_locale && (local_name.contains(term) || local_keywords.contains(term)))
            }) {
                return None;
            }
            let rank = if observed_alias.is_some_and(|value| *value == entry.value) {
                1
            } else if *name == query || (has_locale && *local_name == query) {
                2
            } else if name.starts_with(&query) || (has_locale && local_name.starts_with(&query)) {
                3
            } else if terms
                .iter()
                .all(|term| name.contains(term) || (has_locale && local_name.contains(term)))
            {
                4
            } else {
                5
            };
            Some((rank, index, entry))
        })
        .collect();
    matches.sort_unstable_by_key(|(rank, index, _)| (*rank, *index));
    matches
        .into_iter()
        .take(limit)
        .map(|(_, _, entry)| entry)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn localized_catalog_search_keeps_english_fallback_and_normalizes_text() {
        for (locale, query, name) in [
            (EmojiLocale::SimplifiedChinese, "嘿嘿", "嘿嘿"),
            (EmojiLocale::TraditionalChinese, "笑臉", "笑臉"),
            (EmojiLocale::Japanese, "にっこり笑う", "にっこり笑う"),
        ] {
            assert_eq!(localized_name("😀", locale), Some(name));
            assert!(search_locale(query, 50, locale).iter().any(|entry| entry.value == "😀"));
            assert!(search_locale("grinning face", 50, locale).iter().any(|entry| entry.value == "😀"));
        }
        assert_eq!(localized_name("¦", EmojiLocale::Japanese), Some("broken bar"));
        assert_eq!(localized_name("not a symbol", EmojiLocale::Japanese), None);
        assert!(search_locale("カタツムリ", 20, EmojiLocale::Japanese).iter().any(|entry| entry.value == "🐌"));
        assert_eq!(search_locale("エスカルゴ", 20, EmojiLocale::Japanese), search_locale("エスカルコ\u{3099}", 20, EmojiLocale::Japanese));
        assert_eq!(inline_query(":エスカルコ\u{3099}", ":エスカルコ\u{3099}".len()).unwrap().1, "エスカルコ\u{3099}");
        assert!(inline_query(":\u{3099}", ":\u{3099}".len()).is_none());
    }

    #[test]
    fn localized_search_retains_exact_preference_category_and_frecency() {
        let prefs = EmojiPreferences {
            favorites: vec!["👍".into()], default_skin_tone: Some(SkinTone::Dark),
            custom_keywords: BTreeMap::from([("👍".into(), "エスカルゴ特別".into())]), ..Default::default()
        };
        assert_eq!(search_with_preferences_locale("👍", 1, &prefs, EmojiLocale::Japanese)[0].value, "👍");
        assert_eq!(search_with_preferences_locale("エスカルコ\u{3099}特別", 1, &prefs, EmojiLocale::Japanese)[0].value, "👍");
        let category = entries().iter().find(|entry| entry.value == "👍").unwrap().category.as_str();
        assert_eq!(search_in_category_locale("サムズアップ", 1, &prefs, Some(category), EmojiLocale::Japanese)[0].value, "👍");
        assert!(search_in_category_locale("サムズアップ", 1, &prefs, Some("not a category"), EmojiLocale::Japanese).is_empty());
        let usage = HashMap::from([("emoji:🐌".to_string(), crate::LauncherUsage { launches: 20, ..Default::default() })]);
        assert_eq!(inline_suggestions_locale("エスカルゴ", 1, &EmojiPreferences::default(), &usage, EmojiLocale::Japanese)[0].value, "🐌");
    }

    #[test]
    fn additional_letters_and_punctuation_are_distinct_searchable_sequences() {
        let values = ["α", "Α", "Ω", "π", "!", "?", ";", ".", ","];
        for value in values {
            assert_eq!(entries().iter().filter(|entry| entry.value == value).count(), 1);
            assert_eq!(search(value, 1)[0].value, value);
            for locale in [EmojiLocale::English, EmojiLocale::SimplifiedChinese, EmojiLocale::TraditionalChinese, EmojiLocale::Japanese] {
                assert!(localized_name(value, locale).is_some());
                assert_eq!(search_locale(value, 1, locale)[0].value, value);
            }
        }
        assert_eq!(search("period", 1)[0].value, ".");
        assert_eq!(search("full stop", 1)[0].value, ".");
        assert_eq!(localized_name(".", EmojiLocale::English), Some("period"));
        assert!(search("greek small letter alpha", 10).iter().any(|entry| entry.value == "α"));
        assert!(search("greek capital letter alpha", 10).iter().any(|entry| entry.value == "Α"));
    }

    #[test]
    fn observed_symbols_are_searchable_by_exact_value_and_name() {
        let evidence: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/2026-11-14-r2-symbol-coverage/reference-exact-matches.json"
        )).unwrap();
        let observed = evidence["exact_query_selected"].as_array().unwrap();
        assert_eq!(observed.len(), 100);
        for item in observed {
            let value = item["character"].as_str().unwrap();
            let query = item["query"].as_str().unwrap();
            assert_eq!(entries().iter().filter(|entry| entry.value == value).count(), 1, "{value}");
            assert_eq!(search(value, 1)[0].value, value);
            assert_eq!(search(query, 1)[0].value, value, "{query}");
            for locale in [EmojiLocale::English, EmojiLocale::SimplifiedChinese, EmojiLocale::TraditionalChinese, EmojiLocale::Japanese] {
                assert!(localized_name(value, locale).is_some());
                assert_eq!(search_locale(value, 1, locale)[0].value, value);
            }
        }
        let prefs = EmojiPreferences {
            favorites: vec!["⧶".into()],
            custom_keywords: BTreeMap::from([("⧶".into(), "solidus".into())]),
            ..Default::default()
        };
        assert_eq!(search_with_preferences("solidus", 1, &prefs)[0].value, "⧶");
        assert_eq!(search_with_preferences("solidus", 1, &EmojiPreferences::default())[0].value, "/");
    }

    #[test]
    fn unicode_codepoints_preserve_every_scalar_without_padding() {
        assert_eq!(unicode_codepoints("!"), "U+21");
        assert_eq!(unicode_codepoints("❤️"), "U+2764 U+FE0F");
        assert_eq!(unicode_codepoints("👩‍💻"), "U+1F469 U+200D U+1F4BB");
        assert_eq!(unicode_codepoints("👍🏽"), "U+1F44D U+1F3FD");
        assert_eq!(unicode_codepoints(""), "");
    }

    #[test]
    fn preferences_choose_real_variants_and_pin_before_limit() {
        assert_eq!(
            preferred_variant("👍", Some(SkinTone::Dark)).unwrap().value,
            "👍🏿"
        );
        assert_eq!(
            preferred_variant("👍🏽", Some(SkinTone::Dark)).unwrap().value,
            "👍🏽"
        );
        assert_eq!(
            preferred_variant("🤝", Some(SkinTone::Light))
                .unwrap()
                .value,
            "🤝🏻"
        );
        assert_eq!(
            preferred_variant("❤️", Some(SkinTone::Dark)).unwrap().value,
            "❤️"
        );
        assert!(preferred_variant("invalid", Some(SkinTone::Dark)).is_none());
        let prefs = EmojiPreferences {
            favorites: vec!["👍".into(), "∑".into()],
            default_skin_tone: Some(SkinTone::Dark),
            ..Default::default()
        };
        let found = search_with_preferences("", 2, &prefs);
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|entry| entry.value == "👍"));
        assert!(found.iter().any(|entry| entry.value == "∑"));
        assert_eq!(search_with_preferences("👍🏽", 1, &prefs)[0].value, "👍🏽");
        assert_eq!(search_with_preferences("👍", 1, &prefs)[0].value, "👍");
        assert_eq!(search_with_preferences("", 0, &prefs).len(), 0);
    }

    #[test]
    fn preferences_round_trip_and_reject_corrupt_data_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite");
        let store = Store::open(&path).unwrap();
        let prefs = EmojiPreferences {
            favorites: vec!["👍".into()],
            default_skin_tone: Some(SkinTone::Medium),
            primary_action: EmojiPrimaryAction::Copy,
            grid_columns: 9,
            ..Default::default()
        };
        store.set_emoji_preferences(&prefs).unwrap();
        assert!(store.pending_launcher_settings().unwrap().is_empty());
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.emoji_preferences().unwrap(), prefs);
        let mut invalid = prefs.clone();
        invalid.favorites.push("👍".into());
        assert!(store.set_emoji_preferences(&invalid).is_err());
        invalid.favorites = vec!["bogus".into()];
        assert!(store.set_emoji_preferences(&invalid).is_err());
        assert_eq!(store.emoji_preferences().unwrap(), prefs);
        let corrupt = r#"{"favorites":["bad"]}"#;
        store
            .db
            .execute("UPDATE emoji_preferences SET value=?1", [corrupt])
            .unwrap();
        assert!(store.emoji_preferences().is_err());
        assert!(store.set_emoji_preferences(&prefs).is_err());
        let saved: String = store
            .db
            .query_row("SELECT value FROM emoji_preferences", [], |row| row.get(0))
            .unwrap();
        assert_eq!(saved, corrupt);
    }
    #[test]
    fn categories_filter_before_pin_mapping_and_limit() {
        let groups = categories();
        assert_eq!(groups.len(), groups.iter().collect::<HashSet<_>>().len());
        assert_eq!(groups[0], entries()[0].category);
        assert!(entries()
            .iter()
            .all(|entry| groups.contains(&entry.category.as_str())));
        let prefs = EmojiPreferences {
            favorites: vec!["∑".into(), "👍".into()],
            default_skin_tone: Some(SkinTone::Dark),
            ..Default::default()
        };
        let results = search_in_category("", 1, &prefs, Some("People & Body"));
        assert_eq!(results[0].value, "👍");
        assert!(search_in_category("∑", 10, &prefs, Some("People & Body")).is_empty());
        assert_eq!(
            search_in_category("👍", 1, &prefs, Some("People & Body"))[0].value,
            "👍"
        );
        assert_eq!(
            search_in_category("👍🏽", 1, &prefs, Some("People & Body"))[0].value,
            "👍🏽"
        );
        assert!(search_in_category("", 5, &prefs, Some("invalid category")).is_empty());
        assert_eq!(
            search_with_preferences("smile", 10, &prefs),
            search_in_category("smile", 10, &prefs, None)
        );
        assert!(search("currency symbols", 100)
            .iter()
            .any(|entry| entry.value == "€"));
        assert!(search("currency euro", 100)
            .iter()
            .any(|entry| entry.value == "€"));
        assert_eq!(
            search_in_category(
                "thumbs up",
                1,
                &EmojiPreferences {
                    default_skin_tone: Some(SkinTone::Dark),
                    ..Default::default()
                },
                Some("People & Body")
            )[0]
            .value,
            "👍🏿"
        );
    }

    #[test]
    fn inline_tokens_respect_cursor_and_boundaries() {
        assert_eq!(inline_query(":", 1), Some((0..1, "".into())));
        assert_eq!(inline_query("Hi (:thumbs_up!", 14), Some((4..14, "thumbs up".into())));
        assert_eq!(inline_query("a :heart ", 8), Some((2..8, "heart".into())));
        for text in ["http://", "12:30", "::", ":smile:", "abc:smile"] {
            assert_eq!(inline_query(text, text.len()), None, "{text}");
        }
        let text = "你好 :heart🙂";
        let cursor = text.find('🙂').unwrap();
        assert_eq!(inline_query(text, cursor), Some((7..cursor, "heart".into())));
        let text = ":heart。";
        assert_eq!(inline_query(text, 6), Some((0..6, "heart".into())));
        assert!(inline_query(":smile:", 6).is_none());
        assert!(inline_query(":smile", 3).is_none());
        assert!(inline_query(":a\u{301}", 2).is_none());
        assert!(inline_query(":é", 2).is_none());
    }

    #[test]
    fn inline_suggestions_rank_before_limit_and_apply_preferences() {
        let mut prefs = EmojiPreferences::default();
        prefs.custom_keywords.insert("👍".into(), "specialneedle".into());
        prefs.custom_keywords.insert("∑".into(), "specialneedle".into());
        prefs.favorites.push("∑".into());
        prefs.default_skin_tone = Some(SkinTone::Dark);
        let mut usage = HashMap::new();
        usage.insert("emoji:👍🏿".into(), crate::LauncherUsage { launches: 9, last_used: 30, ..Default::default() });
        assert_eq!(inline_suggestions("specialneedle", 1, &prefs, &usage)[0].value, "∑");
        prefs.favorites.clear();
        assert_eq!(inline_suggestions("SPECIALNEEDLE", 1, &prefs, &usage)[0].value, "👍🏿");
        assert!(inline_suggestions("specialneedle", 0, &prefs, &usage).is_empty());
        usage.insert("emoji:∑".into(), crate::LauncherUsage { launches: 9, last_used: 31, ..Default::default() });
        assert_eq!(inline_suggestions("specialneedle", 1, &prefs, &usage)[0].value, "∑");
        usage.clear();
        assert_eq!(inline_suggestions("heart", 10, &prefs, &usage), search_with_preferences("heart", 10, &prefs));
        prefs.favorites.push("∑".into());
        assert_eq!(inline_suggestions("", 1, &prefs, &usage)[0].value, "∑");
    }

    #[test]
    fn inline_usage_persists_locally_without_sync() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite");
        let store = Store::open(&path).unwrap();
        store.record_launcher_use("emoji:👍").unwrap();
        assert!(store.pending_launcher_settings().unwrap().is_empty());
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.launcher_usage().unwrap()["emoji:👍"].launches, 1);
        assert!(store.pending_launcher_settings().unwrap().is_empty());
    }

    #[test]
    fn custom_keywords_persist_search_and_validate() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let old = r#"{"favorites":["👍"]}"#;
        store
            .db
            .execute("INSERT INTO emoji_preferences VALUES(1,?1)", [old])
            .unwrap();
        let mut prefs = store.emoji_preferences().unwrap();
        assert!(prefs.custom_keywords.is_empty());
        prefs
            .custom_keywords
            .insert("👍".into(), "Workparty".into());
        prefs.custom_keywords.insert("∑".into(), "Workparty".into());
        prefs.default_skin_tone = Some(SkinTone::Dark);
        store.set_emoji_preferences(&prefs).unwrap();
        let mut prefs = store.emoji_preferences().unwrap();
        assert_eq!(prefs.custom_keywords["👍"], "Workparty");
        assert!(search("workparty", 10).is_empty());
        assert_eq!(
            search_with_preferences("WORKPARTY", 1, &prefs)[0].value,
            "👍"
        );
        let category_results = search_in_category("workparty", 10, &prefs, Some("People & Body"));
        assert_eq!(category_results.len(), 1);
        assert_eq!(category_results[0].value, "👍");
        assert!(search_in_category("workparty", 10, &prefs, Some("invalid")).is_empty());
        assert_eq!(
            search_with_preferences("workparty thumbs", 1, &prefs)[0].value,
            "👍"
        );
        prefs.favorites.clear();
        assert_eq!(
            search_with_preferences("workparty thumbs", 1, &prefs)[0].value,
            "👍🏿"
        );
        prefs
            .custom_keywords
            .insert("👍🏽".into(), "uniquetone".into());
        let tone_matches = search_with_preferences("uniquetone", 10, &prefs);
        assert_eq!(tone_matches.len(), 1);
        assert_eq!(tone_matches[0].value, "👍🏽");
        prefs.custom_keywords.insert("👍".into(), "Edited".into());
        prefs.custom_keywords.remove("∑");
        store.set_emoji_preferences(&prefs).unwrap();
        assert_eq!(store.emoji_preferences().unwrap(), prefs);
        assert!(search_with_preferences("workparty", 10, &prefs).is_empty());
        assert!(!search_with_preferences("edited", 10, &prefs).is_empty());
        let valid = prefs.clone();
        let mut boundary = valid.clone();
        boundary.custom_keywords.insert("👍".into(), "字".repeat(512));
        store.set_emoji_preferences(&boundary).unwrap();
        assert_eq!(store.emoji_preferences().unwrap(), boundary);
        store.set_emoji_preferences(&valid).unwrap();
        let mut too_many = valid.clone();
        too_many.custom_keywords = entries().iter().take(1001)
            .map(|entry| (entry.value.clone(), "x".into())).collect();
        assert_eq!(too_many.custom_keywords.len(), 1001);
        assert!(store.set_emoji_preferences(&too_many).is_err());
        assert_eq!(store.emoji_preferences().unwrap(), valid);
        for (key, value) in [
            ("bad", "ok".to_owned()),
            ("👍", "".to_owned()),
            ("👍", " spaces ".to_owned()),
            ("👍", "line\nbreak".to_owned()),
            ("👍", "x".repeat(513)),
        ] {
            let mut invalid = valid.clone();
            invalid.custom_keywords.insert(key.into(), value);
            assert!(store.set_emoji_preferences(&invalid).is_err());
            assert_eq!(store.emoji_preferences().unwrap(), valid);
        }
        let corrupt = r#"{"custom_keywords":{"bad":"text"}}"#;
        store
            .db
            .execute("UPDATE emoji_preferences SET value=?1", [corrupt])
            .unwrap();
        assert!(store.emoji_preferences().is_err());
        assert!(store.set_emoji_preferences(&valid).is_err());
        let saved: String = store
            .db
            .query_row("SELECT value FROM emoji_preferences", [], |row| row.get(0))
            .unwrap();
        assert_eq!(saved, corrupt);
    }

    #[test]
    fn ai_keywords_are_opt_in_append_only_and_bounded() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.db.execute("INSERT INTO emoji_preferences VALUES(1,?1)", [r#"{"favorites":["👍"]}"#]).unwrap();
        let mut prefs = store.emoji_preferences().unwrap();
        assert!(!prefs.ai_results && !prefs.save_ai_keywords);
        assert!(!store.save_emoji_ai_keyword("👍", "very happy").unwrap());
        prefs.ai_results = true;
        prefs.custom_keywords.insert("👍".into(), "original".into());
        store.set_emoji_preferences(&prefs).unwrap();
        assert!(!store.save_emoji_ai_keyword("👍", "very happy").unwrap());
        prefs.save_ai_keywords = true;
        store.set_emoji_preferences(&prefs).unwrap();
        assert!(store.save_emoji_ai_keyword("👍", " very happy ").unwrap());
        assert!(!store.save_emoji_ai_keyword("👍", "VERY HAPPY").unwrap());
        let saved = store.emoji_preferences().unwrap();
        assert_eq!(saved.custom_keywords["👍"], "original; very happy");
        assert!(search_with_preferences("very happy", 5, &saved).iter().any(|entry| entry.value == "👍"));
        for (value, query) in [("unknown", "ok"), ("👍", ""), ("👍", "line\nbreak"), ("👍", "\nline")] {
            assert!(store.save_emoji_ai_keyword(value, query).is_err());
        }
        assert!(store.save_emoji_ai_keyword("👍", &"x".repeat(512)).is_err());
        assert_eq!(store.emoji_preferences().unwrap(), saved);
    }

    #[test]
    fn grid_preferences_migrate_and_reject_invalid_values_without_overwriting() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let old = r#"{"favorites":["👍"],"default_skin_tone":null,"primary_action":"Copy"}"#;
        store
            .db
            .execute("INSERT INTO emoji_preferences VALUES(1,?1)", [old])
            .unwrap();
        let mut prefs = store.emoji_preferences().unwrap();
        assert_eq!(prefs.grid_columns, 8);
        prefs.grid_columns = 6;
        store.set_emoji_preferences(&prefs).unwrap();
        prefs.grid_columns = 10;
        store.set_emoji_preferences(&prefs).unwrap();
        for invalid in [5, 11] {
            prefs.grid_columns = invalid;
            assert!(store.set_emoji_preferences(&prefs).is_err());
            assert_eq!(store.emoji_preferences().unwrap().grid_columns, 10);
        }
        let corrupt = r#"{"grid_columns":11}"#;
        store
            .db
            .execute("UPDATE emoji_preferences SET value=?1", [corrupt])
            .unwrap();
        assert!(store.emoji_preferences().is_err());
        assert!(store
            .set_emoji_preferences(&EmojiPreferences::default())
            .is_err());
        let saved: String = store
            .db
            .query_row("SELECT value FROM emoji_preferences", [], |row| row.get(0))
            .unwrap();
        assert_eq!(saved, corrupt);
    }
    #[test]
    fn catalog_includes_sequences_and_symbols_without_duplicates() {
        let values: std::collections::HashSet<_> =
            entries().iter().map(|entry| &entry.value).collect();
        assert_eq!(values.len(), entries().len());
        for value in ["👩‍💻", "🇺🇸", "👍🏽", "∑", "€"] {
            assert_eq!(search(value, 1)[0].value, value);
        }
    }
    #[test]
    fn exact_sequences_keep_unicode_case() {
        for value in ["Ⓐ", "Ⓜ"] {
            assert_eq!(search(value, 5).first().unwrap().value, value);
        }
    }
    #[test]
    fn variants_cover_known_families_without_fabricating_sequences() {
        let all: std::collections::HashSet<_> =
            entries().iter().map(|entry| entry.value.as_str()).collect();
        for (value, base, count) in [
            ("👩‍💻", "👩‍💻", 6),
            ("👍🏽", "👍", 6),
            ("🤝", "🤝", 26),
            ("🫱🏻‍🫲🏼", "🤝", 26),
            ("❤️", "❤️", 1),
        ] {
            let family = variants(value);
            assert_eq!(family.len(), count, "{value}");
            assert_eq!(family[0].value, base);
            assert!(family
                .iter()
                .all(|entry| all.contains(entry.value.as_str())));
            assert!(family.iter().any(|entry| entry.value == value));
        }
        assert!(variants("not an emoji").is_empty());
        for entry in entries().iter().filter(|entry| {
            entry.name.contains("skin tone")
                && entry.value.chars().any(|c| ('🏻'..='🏿').contains(&c))
        }) {
            let group = variants(&entry.value);
            assert!(group.iter().any(|candidate| candidate.value == entry.value));
            assert!(group.len() > 1, "{}", entry.name);
            assert!(group
                .iter()
                .all(|candidate| variants(&candidate.value) == group));
        }
    }
    #[test]
    fn search_supports_names_categories_and_bounds() {
        assert!(search("WOMAN TECHNOLOGIST", 10)
            .iter()
            .any(|entry| entry.value == "👩‍💻"));
        assert!(search("smile", 100).iter().any(|entry| entry.value == "😀"));
        assert!(search("developer", 100)
            .iter()
            .any(|entry| entry.value == "👩‍💻"));
        assert!(search("coder", 100).iter().any(|entry| entry.value == "👩‍💻"));
        assert!(search("coder light skin", 100)
            .iter()
            .any(|entry| entry.value == "👩🏻‍💻"));
        assert!(search("thumbs medium skin tone", 20)
            .iter()
            .any(|entry| entry.value == "👍🏽"));
        assert!(search("united states flag", 10)
            .iter()
            .any(|entry| entry.value == "🇺🇸"));
        assert!(search("n-ary summation", 5)
            .iter()
            .any(|entry| entry.value == "∑"));
        assert!(search("euro sign", 5)
            .iter()
            .any(|entry| entry.value == "€"));
        assert_eq!(search("", 3), entries().iter().take(3).collect::<Vec<_>>());
        assert_eq!(search("face", 2).len(), 2);
        assert!(search("face", 0).is_empty());
        assert!(search("not-a-real-unicode-symbol-query", 10).is_empty());
    }

    #[test]
    fn preferred_variant_short_circuit_and_inline_suggestions_preserve_ordering() {
        assert_eq!(preferred_variant("👍", None).unwrap().value, "👍");
        assert_eq!(preferred_variant("👍🏽", None).unwrap().value, "👍🏽");
        assert!(preferred_variant("not-an-emoji", None).is_none());

        let prefs = EmojiPreferences {
            favorites: vec!["🚀".into()],
            default_skin_tone: None,
            ..Default::default()
        };
        let mut usage = HashMap::from([
            (
                "app:com.apple.Safari".to_owned(),
                crate::LauncherUsage {
                    launches: 99,
                    last_used: 999,
                    ..Default::default()
                },
            ),
            (
                "emoji:🔥".to_owned(),
                crate::LauncherUsage {
                    launches: 12,
                    last_used: 500,
                    ..Default::default()
                },
            ),
        ]);
        let suggested = inline_suggestions("", 5, &prefs, &usage);
        assert_eq!(suggested[0].value, "🚀");
        assert_eq!(suggested[1].value, "🔥");

        // When no emoji usage entries exist, inline_suggestions matches search_with_preferences.
        usage.remove("emoji:🔥");
        assert_eq!(
            inline_suggestions("smile", 10, &prefs, &usage),
            search_with_preferences("smile", 10, &prefs)
        );
    }
}
