//! Host messages only. User text, identifiers, wire values and extension content remain intact.
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, HashMap};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    OnceLock, RwLock,
};

static LANGUAGE: AtomicUsize = AtomicUsize::new(0);
static PREFERENCE: RwLock<String> = RwLock::new(String::new());

struct TemplateEntry {
    pattern: String,
    prefix: String,
    suffix: String,
    first_delimiter: String,
    translations: [String; 3],
}

struct Catalog {
    exact: HashMap<String, [String; 3]>,
    prefixed_by_first_byte: HashMap<u8, Vec<TemplateEntry>>,
    wildcard_prefix: Vec<TemplateEntry>,
}

fn build_catalog(raw: BTreeMap<String, [String; 3]>) -> Catalog {
    let mut exact = HashMap::with_capacity(raw.len());
    let mut prefixed_by_first_byte: HashMap<u8, Vec<TemplateEntry>> = HashMap::new();
    let mut wildcard_prefix = Vec::new();
    for (pattern, translations) in raw {
        if let Some(first_open) = pattern.find('{') {
            let prefix = pattern[..first_open].to_owned();
            let suffix = pattern
                .rfind('}')
                .map(|last_close| pattern[last_close + 1..].to_owned())
                .unwrap_or_default();
            let first_delimiter = pattern[first_open..]
                .find('}')
                .map(|rel_close| {
                    let after = &pattern[first_open + rel_close + 1..];
                    after.split('{').next().unwrap_or_default().to_owned()
                })
                .unwrap_or_default();
            let entry = TemplateEntry {
                pattern: pattern.clone(),
                prefix,
                suffix,
                first_delimiter,
                translations: translations.clone(),
            };
            if let Some(&first_byte) = entry.prefix.as_bytes().first() {
                prefixed_by_first_byte
                    .entry(first_byte)
                    .or_default()
                    .push(entry);
            } else {
                wildcard_prefix.push(entry);
            }
        }
        exact.insert(pattern, translations);
    }
    Catalog {
        exact,
        prefixed_by_first_byte,
        wildcard_prefix,
    }
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let raw: BTreeMap<String, [String; 3]> =
            serde_json::from_str(include_str!("../locales/messages.json"))
                .expect("validated message catalog");
        build_catalog(raw)
    })
}

fn resolve(value: &str) -> usize {
    let value = value.to_ascii_lowercase().replace('_', "-");
    if value.starts_with("zh") {
        if value.contains("hant") || value.contains("tw") || value.contains("hk") || value.contains("mo") { 2 } else { 1 }
    } else if value.starts_with("ja") { 3 } else { 0 }
}

#[cfg(target_os = "macos")]
fn macos_preferred_language() -> Option<String> {
    use objc::{class, msg_send, rc::autoreleasepool, runtime::Object, sel, sel_impl};

    autoreleasepool(|| unsafe {
        let langs: *mut Object = msg_send![class!(NSLocale), preferredLanguages];
        if langs.is_null() {
            return None;
        }
        let count: usize = msg_send![langs, count];
        for index in 0..count {
            let item: *mut Object = msg_send![langs, objectAtIndex: index];
            if item.is_null() {
                continue;
            }
            let ptr: *const std::ffi::c_char = msg_send![item, UTF8String];
            if ptr.is_null() {
                continue;
            }
            let lang = std::ffi::CStr::from_ptr(ptr).to_string_lossy();
            let trimmed = lang.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
        None
    })
}

fn system_language() -> String {
    #[cfg(target_os = "macos")]
    if let Some(value) = macos_preferred_language() {
        return value;
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty()
                && !trimmed.eq_ignore_ascii_case("C")
                && !trimmed.eq_ignore_ascii_case("POSIX")
            {
                return trimmed.to_owned();
            }
        }
    }
    sys_locale::get_locale().unwrap_or_else(|| "en".into())
}

pub fn initialize() {
    let saved = std::fs::read(xcast_core::default_db_path().with_file_name("language.json")).ok()
        .and_then(|bytes| serde_json::from_slice::<String>(&bytes).ok()).unwrap_or_else(|| "system".into());
    let value = std::env::var("XCAST_LANGUAGE").unwrap_or(saved);
    apply(&value);
}

fn apply(value: &str) {
    let resolved = if value == "system" { system_language() } else { value.to_owned() };
    LANGUAGE.store(resolve(&resolved), Ordering::Relaxed);
    *PREFERENCE.write().unwrap() = value.to_owned();
}
pub fn preference() -> String {
    let value = PREFERENCE.read().unwrap();
    if value.is_empty() { "system".into() } else { value.clone() }
}
pub fn save(value: &str) -> Result<()> {
    ensure!(["system", "en", "zh-CN", "zh-TW", "ja"].contains(&value), "Invalid language");
    let path = xcast_core::default_db_path().with_file_name("language.json");
    std::fs::create_dir_all(path.parent().context("language settings directory")?)?;
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&temp, serde_json::to_vec(value)?)?;
    std::fs::rename(temp, path)?;
    apply(value);
    Ok(())
}

pub fn text(value: &str) -> String {
    text_in(LANGUAGE.load(Ordering::Relaxed), value)
}
pub fn emoji_locale() -> xcast_core::emoji_symbols::EmojiLocale {
    emoji_locale_in(LANGUAGE.load(Ordering::Relaxed))
}
fn emoji_locale_in(language: usize) -> xcast_core::emoji_symbols::EmojiLocale {
    use xcast_core::emoji_symbols::EmojiLocale;
    match language {
        1 => EmojiLocale::SimplifiedChinese,
        2 => EmojiLocale::TraditionalChinese,
        3 => EmojiLocale::Japanese,
        _ => EmojiLocale::English,
    }
}
pub fn emoji_name(symbol: &'static xcast_core::emoji_symbols::EmojiSymbol) -> &'static str {
    let locale = emoji_locale();
    if locale == xcast_core::emoji_symbols::EmojiLocale::English { return &symbol.name; }
    xcast_core::emoji_symbols::localized_name(&symbol.value, locale).unwrap_or(&symbol.name)
}
fn apply_template(entry: &TemplateEntry, language: usize, value: &str) -> Option<String> {
    if !value.starts_with(&entry.prefix) || !value.ends_with(&entry.suffix) {
        return None;
    }
    if !entry.first_delimiter.is_empty() && !value[entry.prefix.len()..].contains(&entry.first_delimiter) {
        return None;
    }
    let captures = captures(&entry.pattern, value)?;
    let mut translated = String::with_capacity(value.len() + 16);
    let mut template = entry.translations[language - 1].as_str();
    let mut used = vec![false; captures.len()];
    while let Some(start) = template.find('{') {
        translated.push_str(&template[..start]);
        let Some(end) = template[start..].find('}').map(|n| start + n + 1) else {
            break;
        };
        let token = &template[start..end];
        if let Some((index, (_, captured))) = captures
            .iter()
            .enumerate()
            .find(|(index, (key, _))| !used[*index] && *key == token)
        {
            translated.push_str(captured);
            used[index] = true;
        } else {
            translated.push_str(token);
        }
        template = &template[end..];
    }
    translated.push_str(template);
    Some(translated)
}

fn text_in(language: usize, value: &str) -> String {
    if language == 0 {
        return value.into();
    }
    let catalog = catalog();
    if let Some(translations) = catalog.exact.get(value) {
        return translations[language - 1].clone();
    }
    if let Some(&first_byte) = value.as_bytes().first() {
        if let Some(candidates) = catalog.prefixed_by_first_byte.get(&first_byte) {
            for entry in candidates {
                if let Some(translated) = apply_template(entry, language, value) {
                    return translated;
                }
            }
        }
    }
    for entry in &catalog.wildcard_prefix {
        if let Some(translated) = apply_template(entry, language, value) {
            return translated;
        }
    }
    value.into()
}

fn captures<'a>(pattern: &'a str, mut value: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    let mut remaining = pattern;
    let mut output = Vec::new();
    while let Some(start) = remaining.find('{') {
        value = value.strip_prefix(&remaining[..start])?;
        remaining = &remaining[start..];
        let end = remaining.find('}')? + 1;
        let placeholder = &remaining[..end];
        remaining = &remaining[end..];
        let delimiter = remaining.split('{').next()?;
        let length = if delimiter.is_empty() {
            if remaining.is_empty() { value.len() } else { return None; }
        } else { value.find(delimiter)? };
        output.push((placeholder, &value[..length]));
        value = &value[length..];
    }
    (remaining == value).then_some(output)
}

pub fn entry_title(entry: &xcast_core::Entry) -> String {
    if entry.id.starts_with("xcast:") { text(&entry.title) } else { entry.title.clone() }
}
pub fn entry_subtitle(entry: &xcast_core::Entry) -> String {
    if entry.id.starts_with("xcast:") { text(&entry.subtitle) } else { entry.subtitle.clone() }
}

/// Supplement source-name search with localized built-ins, preserving app and extension data.
pub fn search_entries(entries: &[xcast_core::Entry], query: &str) -> Vec<xcast_core::Entry> {
    if query.trim().is_empty() || LANGUAGE.load(Ordering::Relaxed) == 0 { return Vec::new(); }
    let tokens: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    entries.iter().filter(|entry| entry.id.starts_with("xcast:")).filter(|entry| {
        let label = format!("{} {}", entry_title(entry), entry_subtitle(entry)).to_lowercase();
        tokens.iter().all(|token| label.contains(token))
    }).take(64).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locale_resolution_and_interpolation() {
        for (locale, expected) in [("zh-Hans-CN",1),("zh_HK",2),("zh-Hant",2),("ja-JP",3),("fr-FR",0)] {
            assert_eq!(resolve(locale), expected);
        }
        use xcast_core::emoji_symbols::EmojiLocale;
        for (locale, expected) in [("zh-Hans-CN",EmojiLocale::SimplifiedChinese),("zh_HK",EmojiLocale::TraditionalChinese),("zh-Hant",EmojiLocale::TraditionalChinese),("ja-JP",EmojiLocale::Japanese),("fr-FR",EmojiLocale::English)] {
            assert_eq!(emoji_locale_in(resolve(locale)), expected);
        }
        assert_eq!(text_in(1,"Paste failed: denied. The selected item remains on the clipboard."),"粘贴失败：denied。所选项目仍在剪贴板中。");
        assert_eq!(text_in(1,"Paste failed:"),"粘贴失败：");
        assert_eq!(text_in(1,"Search"),"搜索");
        assert_eq!(text_in(2,"Search"),"搜尋");
        assert_eq!(text_in(3,"Search"),"検索");
        assert_eq!(text_in(3,"Alias: {} · Shortcut: ⌘K"),"エイリアス：{} · ショートカット：⌘K");
        assert_eq!(text_in(3,"user content / 日本語"),"user content / 日本語");
        assert_eq!(captures("Delete {title}?", "Delete 日本語 {data}?"), Some(vec![("{title}","日本語 {data}")]));
        assert!(captures("Delete {title}?","Delete x? extra").is_none());
    }
    #[test]
    fn catalog_complete_and_placeholders_preserved() {
        for (source, translations) in &catalog().exact {
            assert!(translations.iter().all(|v| !v.trim().is_empty()), "empty translation: {source}");
            let placeholders = |s: &str| {
                let mut result = Vec::new(); let mut rest = s;
                while let Some(start) = rest.find('{') { rest = &rest[start..];
                    let Some(end) = rest.find('}') else { break };
                    result.push(rest[..=end].to_owned()); rest = &rest[end+1..];
                }
                result.sort(); result
            };
            for translation in translations { assert_eq!(placeholders(source),placeholders(translation),"{source}"); }
        }
    }

    #[test]
    fn indexed_template_lookup_matches_prefixed_wildcard_and_unmatched_strings() {
        let samples = [
            "Search",
            "Paste failed: denied. The selected item remains on the clipboard.",
            "Sort: Recently Updated",
            "42 items",
            "12w · 3/5 tasks",
            "12w · 64c",
            "3 local extension(s)",
            "Retention: 30 days / 500 items",
            "Dynamic unmatched user text 12345 / 中文 / 日本語",
        ];
        let raw: BTreeMap<String, [String; 3]> =
            serde_json::from_str(include_str!("../locales/messages.json")).unwrap();
        let naive = |language: usize, value: &str| -> String {
            if language == 0 {
                return value.into();
            }
            if let Some(translations) = raw.get(value) {
                return translations[language - 1].clone();
            }
            for (pattern, translations) in raw.iter().filter(|(p, _)| p.contains('{')) {
                if let Some(caps) = captures(pattern, value) {
                    let mut translated = String::new();
                    let mut template = translations[language - 1].as_str();
                    let mut used = vec![false; caps.len()];
                    while let Some(start) = template.find('{') {
                        translated.push_str(&template[..start]);
                        let Some(end) = template[start..].find('}').map(|n| start + n + 1) else {
                            break;
                        };
                        let token = &template[start..end];
                        if let Some((idx, (_, val))) = caps
                            .iter()
                            .enumerate()
                            .find(|(idx, (k, _))| !used[*idx] && *k == token)
                        {
                            translated.push_str(val);
                            used[idx] = true;
                        } else {
                            translated.push_str(token);
                        }
                        template = &template[end..];
                    }
                    translated.push_str(template);
                    return translated;
                }
            }
            value.into()
        };
        for language in 0..=3 {
            for sample in samples {
                assert_eq!(
                    text_in(language, sample),
                    naive(language, sample),
                    "mismatch for lang={language}, sample={sample:?}"
                );
            }
        }
        assert!(!system_language().trim().is_empty());
    }
}
