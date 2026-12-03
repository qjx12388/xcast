use crate::{ContentDocument, ContentMetadata, Entry, EntryKind, Store};
use anyhow::{Context, Result};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuicklinkPreset {
    pub id: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub target: &'static str,
    pub tags: &'static [&'static str],
}

pub const QUICKLINK_PRESETS: &[QuicklinkPreset] = &[
    QuicklinkPreset {
        id: "preset:github-search",
        category: "Developer",
        title: "GitHub Search",
        subtitle: "Search repositories and code on GitHub",
        target: "https://github.com/search?q={argument name=\"query\"}",
        tags: &["dev", "code"],
    },
    QuicklinkPreset {
        id: "preset:github-issues",
        category: "Developer",
        title: "GitHub Repo Issues",
        subtitle: "Open issues page for owner/repo",
        target: "https://github.com/{argument name=\"owner/repo\" | raw}/issues",
        tags: &["dev"],
    },
    QuicklinkPreset {
        id: "preset:mdn",
        category: "Developer",
        title: "MDN Web Docs",
        subtitle: "Search web APIs, HTML, CSS, and JavaScript",
        target: "https://developer.mozilla.org/en-US/search?q={argument name=\"query\"}",
        tags: &["dev", "docs"],
    },
    QuicklinkPreset {
        id: "preset:docs-rs",
        category: "Developer",
        title: "Rust docs.rs",
        subtitle: "Search Rust crate documentation",
        target: "https://docs.rs/releases/search?query={argument name=\"crate\"}",
        tags: &["dev", "rust"],
    },
    QuicklinkPreset {
        id: "preset:crates-io",
        category: "Developer",
        title: "Crates.io Search",
        subtitle: "Search Rust packages on crates.io",
        target: "https://crates.io/search?q={argument name=\"crate\"}",
        tags: &["dev", "rust"],
    },
    QuicklinkPreset {
        id: "preset:npm",
        category: "Developer",
        title: "npm Package Search",
        subtitle: "Search JavaScript/TypeScript packages on npm",
        target: "https://www.npmjs.com/search?q={argument name=\"package\"}",
        tags: &["dev", "js"],
    },
    QuicklinkPreset {
        id: "preset:pypi",
        category: "Developer",
        title: "PyPI Package Search",
        subtitle: "Search Python packages on PyPI",
        target: "https://pypi.org/search/?q={argument name=\"package\"}",
        tags: &["dev", "python"],
    },
    QuicklinkPreset {
        id: "preset:stackoverflow",
        category: "Developer",
        title: "Stack Overflow Search",
        subtitle: "Search programming Q&A",
        target: "https://stackoverflow.com/search?q={argument name=\"question\"}",
        tags: &["dev", "docs"],
    },
    QuicklinkPreset {
        id: "preset:wikipedia",
        category: "Reference",
        title: "Wikipedia Search",
        subtitle: "Search encyclopedia articles",
        target: "https://en.wikipedia.org/w/index.php?search={argument name=\"topic\"}",
        tags: &["reference"],
    },
    QuicklinkPreset {
        id: "preset:google",
        category: "Search",
        title: "Google Search",
        subtitle: "Search the web on Google",
        target: "https://www.google.com/search?q={argument name=\"query\"}",
        tags: &["search"],
    },
    QuicklinkPreset {
        id: "preset:duckduckgo",
        category: "Search",
        title: "DuckDuckGo Search",
        subtitle: "Search the web on DuckDuckGo",
        target: "https://duckduckgo.com/?q={argument name=\"query\"}",
        tags: &["search"],
    },
    QuicklinkPreset {
        id: "preset:youtube",
        category: "Media",
        title: "YouTube Search",
        subtitle: "Search videos on YouTube",
        target: "https://www.youtube.com/results?search_query={argument name=\"query\"}",
        tags: &["media"],
    },
    QuicklinkPreset {
        id: "preset:google-maps",
        category: "Maps",
        title: "Google Maps",
        subtitle: "Search a place or address on Google Maps",
        target: "https://www.google.com/maps/search/{argument name=\"place\"}",
        tags: &["maps"],
    },
    QuicklinkPreset {
        id: "preset:google-translate",
        category: "Language",
        title: "Google Translate",
        subtitle: "Translate text in browser via Google Translate",
        target: "https://translate.google.com/?sl=auto&tl={argument name=\"lang\" default=\"en\"}&text={argument name=\"text\"}&op=translate",
        tags: &["language"],
    },
    QuicklinkPreset {
        id: "preset:dictionary",
        category: "Reference",
        title: "Wiktionary Definition",
        subtitle: "Look up word definitions on Wiktionary",
        target: "https://en.wiktionary.org/wiki/Special:Search?search={argument name=\"word\"}",
        tags: &["reference", "language"],
    },
    QuicklinkPreset {
        id: "preset:arxiv",
        category: "Reference",
        title: "arXiv Paper Search",
        subtitle: "Search research papers on arXiv",
        target: "https://arxiv.org/search/?query={argument name=\"query\"}&searchtype=all",
        tags: &["reference", "research"],
    },
];

pub fn search_presets(query: &str) -> Vec<&'static QuicklinkPreset> {
    let trimmed = query.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return QUICKLINK_PRESETS.iter().collect();
    }
    QUICKLINK_PRESETS
        .iter()
        .filter(|preset| {
            preset.title.to_ascii_lowercase().contains(&trimmed)
                || preset.subtitle.to_ascii_lowercase().contains(&trimmed)
                || preset.category.to_ascii_lowercase().contains(&trimmed)
                || preset.target.to_ascii_lowercase().contains(&trimmed)
                || preset.tags.iter().any(|t| t.to_ascii_lowercase().contains(&trimmed))
        })
        .collect()
}

pub fn install_preset(store: &Store, preset_id: &str) -> Result<Entry> {
    let preset = QUICKLINK_PRESETS
        .iter()
        .find(|p| p.id == preset_id)
        .with_context(|| format!("Unknown quicklink preset: {preset_id}"))?;
    let existing = store.list()?;
    if let Some(found) = existing.into_iter().find(|entry| {
        entry.kind == EntryKind::Quicklink
            && (entry.target == preset.target || entry.title.eq_ignore_ascii_case(preset.title))
    }) {
        let mut tags = store
            .content_document(&found.id)?
            .map(|doc| doc.metadata.tags)
            .unwrap_or_default();
        let seen: HashSet<String> = tags.iter().cloned().collect();
        let mut updated = false;
        for &tag in preset.tags {
            if !seen.contains(tag) && tags.len() < 32 {
                tags.push(tag.to_owned());
                updated = true;
            }
        }
        if updated {
            store.set_content_tags(&found.id, &tags)?;
        }
        return Ok(found);
    }

    let id = format!("quicklink:{}", uuid::Uuid::new_v4());
    let doc = ContentDocument {
        entry: Entry {
            id: id.clone(),
            kind: EntryKind::Quicklink,
            title: preset.title.to_owned(),
            subtitle: preset.subtitle.to_owned(),
            target: preset.target.to_owned(),
        },
        metadata: ContentMetadata {
            tags: preset.tags.iter().map(|t| (*t).to_owned()).collect(),
            ..Default::default()
        },
    };
    store.upsert_content_document(&doc)?;
    Ok(doc.entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_quicklink_arguments;
    use std::path::Path;

    #[test]
    fn all_presets_parse_and_install_idempotently() -> Result<()> {
        assert!(QUICKLINK_PRESETS.len() >= 15);
        for preset in QUICKLINK_PRESETS {
            let args = parse_quicklink_arguments(preset.target)?;
            assert!(!args.is_empty(), "preset {} should expose arguments", preset.id);
        }
        let store = Store::open(Path::new(":memory:"))?;
        let first = install_preset(&store, "preset:github-search")?;
        let second = install_preset(&store, "preset:github-search")?;
        assert_eq!(first.id, second.id);
        let doc = store.content_document(&first.id)?.unwrap();
        assert_eq!(doc.metadata.tags, vec!["dev".to_owned(), "code".to_owned()]);
        assert_eq!(search_presets("rust").len(), 2);
        Ok(())
    }
}
