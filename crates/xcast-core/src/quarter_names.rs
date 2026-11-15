use anyhow::{bail, Result};
use icu_locale::{fallback::LocaleFallbacker, Locale, LocaleCanonicalizer};
use std::{collections::HashMap, sync::OnceLock};

type Names = [[[String; 4]; 2]; 2];

fn names() -> &'static HashMap<String, Names> {
    static DATA: OnceLock<HashMap<String, Names>> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../data/quarter-names.json"))
            .expect("bundled CLDR quarter data is valid")
    })
}

// shortcut: quarter-name data approximates supported locales, replace with an ICU locale inventory when available.
pub(crate) fn has_locale(locale: &Locale) -> bool {
    let mut locale = locale.clone();
    LocaleCanonicalizer::new_extended().canonicalize(&mut locale);
    if !locale.id.is_unknown() && names().contains_key(&locale.id.to_string()) {
        return true;
    }
    let fallbacker = LocaleFallbacker::new();
    let config = fallbacker.for_config(Default::default());
    let mut fallback = config.fallback_for(locale.into());
    while !fallback.get().is_unknown() {
        if names().contains_key(&fallback.get().to_string()) {
            return true;
        }
        fallback.step();
    }
    false
}

pub(crate) fn quarter_name(
    locale: &Locale,
    quarter: u32,
    standalone: bool,
    wide: bool,
) -> Result<&'static str> {
    if !(1..=4).contains(&quarter) {
        bail!("Invalid quarter");
    }
    let names = names();
    let mut locale = locale.clone();
    LocaleCanonicalizer::new_extended().canonicalize(&mut locale);
    if let Some(values) = names.get(&locale.id.to_string()) {
        return Ok(&values[usize::from(standalone)][usize::from(wide)][quarter as usize - 1]);
    }
    let fallbacker = LocaleFallbacker::new();
    let config = fallbacker.for_config(Default::default());
    let mut fallback = config.fallback_for(locale.into());
    loop {
        if let Some(values) = names.get(&fallback.get().to_string()) {
            return Ok(&values[usize::from(standalone)][usize::from(wide)][quarter as usize - 1]);
        }
        if fallback.get().is_unknown() {
            bail!("Quarter names unavailable for locale");
        }
        fallback.step();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(locale: &str, quarter: u32, standalone: bool, wide: bool) -> String {
        quarter_name(&locale.parse().unwrap(), quarter, standalone, wide)
            .unwrap()
            .to_owned()
    }

    #[test]
    fn localized_names_and_cldr_fallback() {
        assert_eq!(name("en-US", 2, false, true), "2nd quarter");
        assert_eq!(name("fr-FR", 1, false, true), "1er trimestre");
        assert_eq!(name("es-MX", 1, false, true), "1.º trimestre");
        assert_eq!(name("zh-Hant-TW", 2, false, false), "第2季");
        assert_eq!(name("iw", 2, false, true), name("he", 2, false, true));
        assert_eq!(name("en-US-u-hc-h23", 3, false, true), "3rd quarter");
        assert_eq!(name("quc", 2, true, false), "12");
        assert_eq!(name("quc", 2, false, false), "R2");
        assert!(quarter_name(&"en".parse().unwrap(), 0, false, false).is_err());
    }

    #[test]
    fn every_bundled_locale_resolves_its_source_names() {
        let names: HashMap<String, Names> =
            serde_json::from_str(include_str!("../data/quarter-names.json")).unwrap();
        assert_eq!(names.len(), 657);
        for (locale, contexts) in names {
            for (context, widths) in contexts.iter().enumerate() {
                for (width, quarters) in widths.iter().enumerate() {
                    for (quarter, expected) in quarters.iter().enumerate() {
                        assert!(!expected.is_empty(), "{locale}");
                        assert_eq!(
                            name(&locale, quarter as u32 + 1, context == 1, width == 1),
                            *expected,
                            "{locale}, context={context}, width={width}, quarter={quarter}"
                        );
                    }
                }
            }
        }
    }
}
