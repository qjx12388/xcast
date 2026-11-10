use crate::{Entry, EntryKind};
use anyhow::{bail, Result};

pub fn validate_shared_entry(entry: &Entry) -> Result<()> {
    if !matches!(entry.kind, EntryKind::Quicklink | EntryKind::Snippet) {
        bail!("only Quicklinks and Snippets can be shared");
    }
    if entry.title.trim().is_empty()
        || entry.title.len() > 512
        || entry.subtitle.len() > 4096
        || entry.target.is_empty()
        || entry.target.len() > 65_536
    {
        bail!("invalid shared item size or title");
    }
    if entry.kind == EntryKind::Quicklink
        && (!(entry.target.starts_with("https://")
            || entry.target.starts_with("http://")
            || entry.target.starts_with("mailto:"))
            || entry.target.chars().any(char::is_control))
    {
        bail!("shared Quicklinks must use HTTP, HTTPS or mailto");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_rejects_executable_kinds_urls_and_oversized_items() {
        let mut entry = Entry {
            id: "local".into(),
            kind: EntryKind::Quicklink,
            title: "Docs".into(),
            subtitle: "".into(),
            target: "https://example.com/{query}".into(),
        };
        assert!(validate_shared_entry(&entry).is_ok());
        for target in [
            "file:///tmp/tool",
            "javascript:alert(1)",
            "xcast://run",
            "https://example.com/\n",
        ] {
            entry.target = target.into();
            assert!(validate_shared_entry(&entry).is_err());
        }
        entry.kind = EntryKind::Snippet;
        assert!(validate_shared_entry(&entry).is_ok());
        entry.target = "x".repeat(65_537);
        assert!(validate_shared_entry(&entry).is_err());
        entry.target = "text".into();
        entry.title = " ".into();
        assert!(validate_shared_entry(&entry).is_err());
        entry.title = "Title".into();
        entry.kind = EntryKind::Extension;
        assert!(validate_shared_entry(&entry).is_err());
    }
}
