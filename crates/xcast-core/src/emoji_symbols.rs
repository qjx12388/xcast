//! Offline Unicode 17 emoji and symbol names. Display depends on installed fonts.
use crate::Store;
use anyhow::{bail, Result};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;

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

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmojiPreferences {
    pub favorites: Vec<String>,
    pub default_skin_tone: Option<SkinTone>,
    pub primary_action: EmojiPrimaryAction,
}

impl EmojiPreferences {
    fn validate(&self) -> Result<()> {
        let mut seen = HashSet::new();
        if self.favorites.len() > 1000
            || self.favorites.iter().any(|value| {
                !seen.insert(value.as_str()) || !entries().iter().any(|entry| entry.value == *value)
            })
        {
            bail!("favorites must contain at most 1000 distinct catalog values");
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
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmojiSymbol {
    pub value: String,
    pub name: String,
    pub keywords: String,
    pub category: String,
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

/// Return catalog-defined skin-tone variants, including the unmodified member.
/// Unknown values return no members; other symbols form a family of one.
pub fn variants(value: &str) -> Vec<&'static EmojiSymbol> {
    use std::collections::HashMap;
    struct Families {
        by_value: HashMap<&'static str, String>,
        members: HashMap<String, Vec<&'static EmojiSymbol>>,
        entries: HashMap<&'static str, &'static EmojiSymbol>,
    }
    static FAMILIES: OnceLock<Families> = OnceLock::new();
    let families = FAMILIES.get_or_init(|| {
        let entries = entries();
        let mut members: HashMap<String, Vec<&EmojiSymbol>> = HashMap::new();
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
            members.entry(family).or_default().push(entry);
        }
        for entry in entries {
            if let Some(group) = members.get_mut(entry.name.as_str()) {
                group.insert(0, entry);
            }
        }
        let mut by_value = HashMap::new();
        for (family, group) in &members {
            for entry in group {
                by_value.insert(entry.value.as_str(), family.clone());
            }
        }
        Families {
            by_value,
            members,
            entries: entries
                .iter()
                .map(|entry| (entry.value.as_str(), entry))
                .collect(),
        }
    });
    if let Some(family) = families.by_value.get(value) {
        return families.members[family].clone();
    }
    families.entries.get(value).copied().into_iter().collect()
}

pub fn preferred_variant(
    value: &str,
    default_skin_tone: Option<SkinTone>,
) -> Option<&'static EmojiSymbol> {
    let family = variants(value);
    let exact = family.iter().copied().find(|entry| entry.value == value)?;
    if value.chars().any(|c| ('🏻'..='🏿').contains(&c)) {
        return Some(exact);
    }
    let tone = match default_skin_tone {
        Some(SkinTone::Light) => '🏻',
        Some(SkinTone::MediumLight) => '🏼',
        Some(SkinTone::Medium) => '🏽',
        Some(SkinTone::MediumDark) => '🏾',
        Some(SkinTone::Dark) => '🏿',
        None => return Some(exact),
    };
    family
        .into_iter()
        .find(|entry| {
            let modifiers: Vec<_> = entry
                .value
                .chars()
                .filter(|c| ('🏻'..='🏿').contains(c))
                .collect();
            !modifiers.is_empty() && modifiers.iter().all(|c| *c == tone)
        })
        .or(Some(exact))
}

/// Favorites pin exact sequences; a favorited base stays visible when a default tone is set.
pub fn search_with_preferences(
    query: &str,
    limit: usize,
    prefs: &EmojiPreferences,
) -> Vec<&'static EmojiSymbol> {
    if limit == 0 {
        return Vec::new();
    }
    let exact_query = entries().iter().any(|entry| entry.value == query.trim());
    let favorites: HashSet<_> = prefs.favorites.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let mut matches: Vec<_> = search(query, entries().len())
        .into_iter()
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

/// Search English Unicode names and source categories, or find an exact sequence.
pub fn search(query: &str, limit: usize) -> Vec<&'static EmojiSymbol> {
    if limit == 0 {
        return Vec::new();
    }
    let original = query.trim();
    let query = original.to_lowercase();
    if query.is_empty() {
        return entries().iter().take(limit).collect();
    }
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut matches: Vec<_> = entries()
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let name = entry.name.to_lowercase();
            let keywords = entry.keywords.to_lowercase();
            if entry.value == original {
                return Some((0u8, index, entry));
            }
            if !terms
                .iter()
                .all(|term| name.contains(term) || keywords.contains(term))
            {
                return None;
            }
            let rank = if name == query {
                1
            } else if name.starts_with(&query) {
                2
            } else if terms.iter().all(|term| name.contains(term)) {
                3
            } else {
                4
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
}
