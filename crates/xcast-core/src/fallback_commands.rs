use crate::{default_db_path, focus::write_json_atomic, Entry, EntryKind};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fmt::Write as _,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_CONFIG_BYTES: u64 = 512 * 1024;
const MAX_COMMANDS: usize = 50;
const MAX_URL_TEMPLATE_BYTES: usize = 2048;
const MAX_TITLE_CHARS: usize = 120;

const BUILTIN_PRESETS: &[(&str, &str, &str)] = &[
    (
        "google",
        "Search Google",
        "https://www.google.com/search?q={query}",
    ),
    (
        "github",
        "Search GitHub",
        "https://github.com/search?q={query}",
    ),
    (
        "wikipedia",
        "Search Wikipedia",
        "https://en.wikipedia.org/wiki/Special:Search?search={query}",
    ),
    (
        "duckduckgo",
        "Search DuckDuckGo",
        "https://duckduckgo.com/?q={query}",
    ),
    (
        "youtube",
        "Search YouTube",
        "https://www.youtube.com/results?search_query={query}",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackCommand {
    pub id: String,
    pub title: String,
    pub url_template: String,
    pub enabled: bool,
}

impl FallbackCommand {
    pub fn render_url(&self, query: &str) -> Result<String> {
        let trimmed = self.url_template.trim();
        validate_url_template(trimmed)?;
        let encoded = percent_encode_query(query.trim());
        Ok(trimmed.replace("{query}", &encoded))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FallbackConfig {
    pub enabled: bool,
    pub commands: Vec<FallbackCommand>,
}

impl Default for FallbackConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            commands: BUILTIN_PRESETS
                .iter()
                .map(|(id, title, url)| FallbackCommand {
                    id: (*id).to_owned(),
                    title: (*title).to_owned(),
                    url_template: (*url).to_owned(),
                    enabled: true,
                })
                .collect(),
        }
    }
}

impl FallbackConfig {
    pub fn default_path() -> PathBuf {
        default_db_path().with_file_name("fallback-commands.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(MAX_CONFIG_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_CONFIG_BYTES,
            "Fallback commands config exceeds 512 KiB limit"
        );
        let mut config: Self = serde_json::from_slice(&bytes)?;
        let mut seen = HashSet::new();
        config.commands.retain(|cmd| {
            let id = cmd.id.trim();
            let title = cmd.title.trim();
            !id.is_empty()
                && !title.is_empty()
                && !id.chars().any(char::is_control)
                && validate_url_template(&cmd.url_template).is_ok()
                && seen.insert(id.to_owned())
        });
        for cmd in &mut config.commands {
            cmd.id = cmd.id.trim().to_owned();
            cmd.title = cmd.title.trim().to_owned();
            cmd.url_template = cmd.url_template.trim().to_owned();
        }
        config.commands.truncate(MAX_COMMANDS);
        Ok(config)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        for cmd in &self.commands {
            ensure!(!cmd.id.trim().is_empty(), "Fallback command id is required");
            ensure!(
                !cmd.title.trim().is_empty(),
                "Fallback command title is required"
            );
            validate_url_template(&cmd.url_template)?;
        }
        write_json_atomic(path, self)
    }

    pub fn render_entries(&self, query: &str) -> Vec<Entry> {
        let trimmed = query.trim();
        if !self.enabled || trimmed.is_empty() || trimmed.starts_with('=') {
            return Vec::new();
        }
        self.commands
            .iter()
            .filter(|cmd| cmd.enabled)
            .filter_map(|cmd| {
                let url = cmd.render_url(trimmed).ok()?;
                Some(Entry {
                    id: format!("xcast:fallback:{}", cmd.id),
                    kind: EntryKind::Command,
                    title: cmd.title.clone(),
                    subtitle: format!("Search for \"{trimmed}\""),
                    target: url,
                })
            })
            .collect()
    }

    pub fn toggle_command(&mut self, id: &str) -> bool {
        let target = id.trim();
        if let Some(cmd) = self.commands.iter_mut().find(|c| c.id == target) {
            cmd.enabled = !cmd.enabled;
            return true;
        }
        false
    }

    pub fn add_custom(&mut self, title: &str, url_template: &str) -> Result<FallbackCommand> {
        let title = title.trim();
        let template = url_template.trim();
        ensure!(!title.is_empty(), "Fallback title is required");
        ensure!(
            title.chars().count() <= MAX_TITLE_CHARS && !title.chars().any(char::is_control),
            "Fallback title must be 1..={MAX_TITLE_CHARS} printable characters"
        );
        validate_url_template(template)?;
        ensure!(
            self.commands.len() < MAX_COMMANDS,
            "At most {MAX_COMMANDS} fallback commands are supported"
        );
        let command = FallbackCommand {
            id: format!("custom-{}", uuid::Uuid::new_v4()),
            title: title.to_owned(),
            url_template: template.to_owned(),
            enabled: true,
        };
        self.commands.push(command.clone());
        Ok(command)
    }

    pub fn remove_command(&mut self, id: &str) -> bool {
        let target = id.trim();
        let before = self.commands.len();
        self.commands.retain(|cmd| cmd.id != target);
        self.commands.len() != before
    }
}

pub fn is_builtin_preset(id: &str) -> bool {
    BUILTIN_PRESETS.iter().any(|(preset_id, _, _)| *preset_id == id)
}

pub fn validate_url_template(template: &str) -> Result<()> {
    ensure!(
        !template.chars().any(|c| c.is_control() || c.is_whitespace()),
        "URL template must not contain whitespace or control characters"
    );
    let trimmed = template.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.len() <= MAX_URL_TEMPLATE_BYTES,
        "URL template must be 1..={MAX_URL_TEMPLATE_BYTES} bytes"
    );
    ensure!(
        trimmed.starts_with("https://") || trimmed.starts_with("http://"),
        "URL template must start with https:// or http://"
    );
    ensure!(
        trimmed.contains("{query}"),
        "URL template must include the {{query}} placeholder"
    );
    Ok(())
}

pub fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*byte as char);
            }
            _ => {
                let _ = write!(&mut out, "%{byte:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_provide_five_enabled_presets_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fallback-commands.json");
        let loaded = FallbackConfig::load_from(&path).unwrap();
        assert!(loaded.enabled);
        assert_eq!(loaded.commands.len(), 5);
        assert!(loaded.commands.iter().all(|c| c.enabled));
        assert!(is_builtin_preset("google"));
        assert!(!is_builtin_preset("custom-1"));

        let mut modified = loaded.clone();
        assert!(modified.toggle_command("github"));
        modified.save_to(&path).unwrap();
        let reloaded = FallbackConfig::load_from(&path).unwrap();
        assert!(!reloaded
            .commands
            .iter()
            .find(|c| c.id == "github")
            .unwrap()
            .enabled);
    }

    #[test]
    fn render_entries_percent_encodes_unicode_and_reserved_chars() {
        let cfg = FallbackConfig::default();
        let entries = cfg.render_entries("tea & 🍵?q=1#top");
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0].id, "xcast:fallback:google");
        assert_eq!(entries[0].title, "Search Google");
        assert_eq!(entries[0].subtitle, "Search for \"tea & 🍵?q=1#top\"");
        assert_eq!(
            entries[0].target,
            "https://www.google.com/search?q=tea%20%26%20%F0%9F%8D%B5%3Fq%3D1%23top"
        );
    }

    #[test]
    fn render_entries_respects_empty_equals_and_disabled_guards() {
        let mut cfg = FallbackConfig::default();
        assert!(cfg.render_entries("").is_empty());
        assert!(cfg.render_entries("   ").is_empty());
        assert!(cfg.render_entries("=2+2").is_empty());
        assert!(cfg.render_entries("  =invalid calc").is_empty());

        cfg.enabled = false;
        assert!(cfg.render_entries("rust").is_empty());
    }

    #[test]
    fn validate_url_template_and_custom_crud_enforce_boundaries() {
        for bad in [
            "",
            "file:///tmp/{query}",
            "javascript:alert('{query}')",
            "https://example.com/search",
            "https://example.com/search?q={query}\n",
            "https://example.com/search with space?q={query}",
            "ftp://example.com/?q={query}",
        ] {
            assert!(validate_url_template(bad).is_err(), "expected err for {bad:?}");
        }
        assert!(validate_url_template("http://127.0.0.1:8080/q?s={query}").is_ok());

        let mut cfg = FallbackConfig::default();
        assert!(cfg.add_custom("  ", "https://example.com/?q={query}").is_err());
        let added = cfg
            .add_custom("Docs", "https://docs.rs/releases/search?query={query}")
            .unwrap();
        assert!(added.id.starts_with("custom-"));
        assert_eq!(cfg.commands.len(), 6);
        assert!(cfg.toggle_command(&added.id));
        assert!(cfg.render_entries("gpui").iter().all(|e| e.id != format!("xcast:fallback:{}", added.id)));
        assert!(cfg.remove_command(&added.id));
        assert!(!cfg.remove_command("nonexistent"));
        assert_eq!(cfg.commands.len(), 5);
    }
}
