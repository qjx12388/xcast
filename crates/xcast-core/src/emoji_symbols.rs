//! Offline Unicode 17 emoji and symbol names. Display depends on installed fonts.
use std::sync::OnceLock;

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
        include_str!("../data/emoji-symbols-17.0.tsv").lines().map(|line| {
            let mut fields = line.split('\t');
            EmojiSymbol {
                value: fields.next().expect("catalog value").to_owned(),
                name: fields.next().expect("catalog name").to_owned(),
                keywords: fields.next().expect("catalog keywords").to_owned(),
                category: fields.next().expect("catalog category").to_owned(),
            }
        }).collect()
    })
}

/// Search English Unicode names and source categories, or find an exact sequence.
pub fn search(query: &str, limit: usize) -> Vec<&'static EmojiSymbol> {
    if limit == 0 { return Vec::new(); }
    let original = query.trim();
    let query = original.to_lowercase();
    if query.is_empty() { return entries().iter().take(limit).collect(); }
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut matches: Vec<_> = entries().iter().enumerate().filter_map(|(index, entry)| {
        let name = entry.name.to_lowercase();
        let keywords = entry.keywords.to_lowercase();
        if entry.value == original {
            return Some((0u8, index, entry));
        }
        if !terms.iter().all(|term| name.contains(term) || keywords.contains(term)) {
            return None;
        }
        let rank = if name == query { 1 } else if name.starts_with(&query) { 2 }
            else if terms.iter().all(|term| name.contains(term)) { 3 } else { 4 };
        Some((rank, index, entry))
    }).collect();
    matches.sort_unstable_by_key(|(rank, index, _)| (*rank, *index));
    matches.into_iter().take(limit).map(|(_, _, entry)| entry).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_includes_sequences_and_symbols_without_duplicates() {
        let values: std::collections::HashSet<_> = entries().iter().map(|entry| &entry.value).collect();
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
    fn search_supports_names_categories_and_bounds() {
        assert!(search("WOMAN TECHNOLOGIST", 10).iter().any(|entry| entry.value == "👩‍💻"));
        assert!(search("smile", 100).iter().any(|entry| entry.value == "😀"));
        assert!(search("developer", 100).iter().any(|entry| entry.value == "👩‍💻"));
        assert!(search("coder", 100).iter().any(|entry| entry.value == "👩‍💻"));
        assert!(search("coder light skin", 100).iter().any(|entry| entry.value == "👩🏻‍💻"));
        assert!(search("thumbs medium skin tone", 20).iter().any(|entry| entry.value == "👍🏽"));
        assert!(search("united states flag", 10).iter().any(|entry| entry.value == "🇺🇸"));
        assert!(search("n-ary summation", 5).iter().any(|entry| entry.value == "∑"));
        assert!(search("euro sign", 5).iter().any(|entry| entry.value == "€"));
        assert_eq!(search("", 3), entries().iter().take(3).collect::<Vec<_>>());
        assert_eq!(search("face", 2).len(), 2);
        assert!(search("face", 0).is_empty());
        assert!(search("not-a-real-unicode-symbol-query", 10).is_empty());
    }
}
