//! Opt-in category-selectable E2EE cloud sync configuration, secret redaction,
//! and conflict/version guard helpers shared across clients and server.
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_SETTINGS_BYTES: usize = 64 * 1024;

pub const SYNC_COLLECTIONS: &[&str] = &[
    "settings",
    "quicklinks",
    "snippets",
    "notes",
    "note_assets",
    "ai_commands",
    "ai_agents",
    "ai_projects",
    "ai_chats",
    "mcp_configs",
    "themes",
    "window_layouts",
    "dictation_styles",
];

pub fn is_valid_sync_collection(name: &str) -> bool {
    SYNC_COLLECTIONS.contains(&name)
}

pub fn max_collection_payload_bytes(collection: &str) -> usize {
    match collection {
        "note_assets" => 7 * 1024 * 1024,
        "ai_chats" => 2 * 1024 * 1024,
        "notes" => 1_572_864,
        _ => 262_144,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncCategory {
    Quicklinks,
    Snippets,
    Notes,
    NoteAssets,
    Settings,
    AiCommands,
    AiAgents,
    AiProjects,
    AiChats,
    McpConfigs,
    Themes,
    WindowLayouts,
    DictationStyles,
}

impl SyncCategory {
    pub const ALL: [Self; 13] = [
        Self::Quicklinks,
        Self::Snippets,
        Self::Notes,
        Self::NoteAssets,
        Self::Settings,
        Self::AiCommands,
        Self::AiAgents,
        Self::AiProjects,
        Self::AiChats,
        Self::McpConfigs,
        Self::Themes,
        Self::WindowLayouts,
        Self::DictationStyles,
    ];

    pub fn collection_name(self) -> &'static str {
        match self {
            Self::Quicklinks => "quicklinks",
            Self::Snippets => "snippets",
            Self::Notes => "notes",
            Self::NoteAssets => "note_assets",
            Self::Settings => "settings",
            Self::AiCommands => "ai_commands",
            Self::AiAgents => "ai_agents",
            Self::AiProjects => "ai_projects",
            Self::AiChats => "ai_chats",
            Self::McpConfigs => "mcp_configs",
            Self::Themes => "themes",
            Self::WindowLayouts => "window_layouts",
            Self::DictationStyles => "dictation_styles",
        }
    }

    pub fn from_collection_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.collection_name() == name)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Quicklinks => "Quicklinks",
            Self::Snippets => "Snippets",
            Self::Notes => "Notes",
            Self::NoteAssets => "Note Attachments",
            Self::Settings => "Launcher Settings, Aliases & Favorites",
            Self::AiCommands => "AI Commands",
            Self::AiAgents => "AI Agents",
            Self::AiProjects => "AI Projects",
            Self::AiChats => "AI Chat History",
            Self::McpConfigs => "MCP Server Definitions",
            Self::Themes => "Custom Themes",
            Self::WindowLayouts => "Window Layouts",
            Self::DictationStyles => "Dictation Styles",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Quicklinks => "Sync quicklinks, arguments, and metadata.",
            Self::Snippets => "Sync snippets, dynamic placeholders, and keywords.",
            Self::Notes => "Sync markdown notes and note order.",
            Self::NoteAssets => "Sync safe note image attachments up to 5 MiB each.",
            Self::Settings => "Sync aliases and favorites while keeping hotkeys local.",
            Self::AiCommands => "Sync custom user AI commands across devices.",
            Self::AiAgents => "Sync custom AI agents and tool policies.",
            Self::AiProjects => "Sync AI project contexts and system instructions.",
            Self::AiChats => "Sync non-private AI conversations (up to 1.5 MiB each).",
            Self::McpConfigs => "Sync MCP server configs with env/header secrets stripped.",
            Self::Themes => "Sync active custom color theme definitions.",
            Self::WindowLayouts => "Sync saved multi-window layouts and rules.",
            Self::DictationStyles => "Sync active dictation style preferences.",
        }
    }

    /// Core 4 collections default on when sync is enabled; newer categories are opt-in.
    pub fn default_enabled(self) -> bool {
        matches!(
            self,
            Self::Quicklinks | Self::Snippets | Self::Notes | Self::Settings
        )
    }
}

pub const DEVICE_LOCAL_EXCLUSIONS: &[(&str, &str)] = &[
    (
        "Hotkeys & Window Bounds",
        "Global shortcuts and per-monitor window coordinates stay device-local.",
    ),
    (
        "Usage Counts & Frecency",
        "Search ranking telemetry stays on this device.",
    ),
    (
        "API Keys, Keychain & MCP OAuth Tokens",
        "Credentials, provider keys, and mcp-oauth-tokens.json are never uploaded.",
    ),
    (
        "Clipboard History & Temporary Captures",
        "Clipboard entries and screen captures stay local.",
    ),
    (
        "Local Scripts & Binaries",
        "Script command folders and native binaries are never synced.",
    ),
];

fn default_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCategorySettings {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub enabled: BTreeMap<String, bool>,
}

impl Default for SyncCategorySettings {
    fn default() -> Self {
        let enabled = SyncCategory::ALL
            .into_iter()
            .map(|cat| (cat.collection_name().to_owned(), cat.default_enabled()))
            .collect();
        Self {
            version: default_version(),
            enabled,
        }
    }
}

impl SyncCategorySettings {
    pub fn path() -> PathBuf {
        crate::default_db_path().with_file_name("sync-categories.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let file = fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= MAX_SETTINGS_BYTES,
            "sync-categories.json exceeds 64 KiB limit"
        );
        let mut parsed: Self = serde_json::from_slice(&bytes)?;
        if parsed.version == 0 {
            parsed.version = default_version();
        }
        ensure!(
            parsed.version == 1,
            "unsupported sync-categories.json version {}",
            parsed.version
        );
        for cat in SyncCategory::ALL {
            parsed
                .enabled
                .entry(cat.collection_name().to_owned())
                .or_insert_with(|| cat.default_enabled());
        }
        Ok(parsed)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        crate::focus::write_json_atomic(path, self)
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path())
    }

    pub fn is_enabled(&self, cat: SyncCategory) -> bool {
        self.enabled
            .get(cat.collection_name())
            .copied()
            .unwrap_or_else(|| cat.default_enabled())
    }

    pub fn set_enabled(&mut self, cat: SyncCategory, enabled: bool) {
        self.enabled
            .insert(cat.collection_name().to_owned(), enabled);
    }

    pub fn enabled_categories(&self) -> Vec<SyncCategory> {
        SyncCategory::ALL
            .into_iter()
            .filter(|cat| self.is_enabled(*cat))
            .collect()
    }
}

const SECRET_KEY_PATTERNS: &[&str] = &[
    "TOKEN",
    "SECRET",
    "KEY",
    "PASS",
    "AUTH",
    "COOKIE",
    "CREDENTIAL",
    "BEARER",
    "PRIVATE",
    "SIGNATURE",
];

pub fn is_secret_key_name(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    SECRET_KEY_PATTERNS
        .iter()
        .any(|pattern| upper.contains(pattern))
}

fn redact_object_secrets(obj: &mut Map<String, Value>, field: &str, redacted: &mut BTreeSet<String>) {
    let Some(Value::Object(entries)) = obj.get_mut(field) else {
        return;
    };
    let secret_keys: Vec<String> = entries
        .keys()
        .filter(|k| is_secret_key_name(k))
        .cloned()
        .collect();
    for key in secret_keys {
        entries.remove(&key);
        redacted.insert(key);
    }
}

pub fn sanitize_mcp_server_for_sync(value: &Value) -> (Value, Vec<String>) {
    let mut sanitized = value.clone();
    let mut redacted = BTreeSet::new();
    if let Value::Object(ref mut map) = sanitized {
        map.remove("source");
        redact_object_secrets(map, "env", &mut redacted);
        redact_object_secrets(map, "headers", &mut redacted);
        if redacted.is_empty() {
            map.remove("redacted_secret_keys");
        } else {
            map.insert(
                "redacted_secret_keys".to_owned(),
                Value::Array(redacted.iter().cloned().map(Value::String).collect()),
            );
        }
    }
    (sanitized, redacted.into_iter().collect())
}

fn restore_object_secrets(remote: &mut Map<String, Value>, local: &Map<String, Value>, field: &str) {
    let Some(Value::Object(local_entries)) = local.get(field) else {
        return;
    };
    let secrets: Vec<(String, Value)> = local_entries
        .iter()
        .filter(|(k, _)| is_secret_key_name(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if secrets.is_empty() {
        return;
    }
    let remote_entries = remote
        .entry(field.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(ref mut map) = remote_entries {
        for (k, v) in secrets {
            map.entry(k).or_insert(v);
        }
    }
}

pub fn merge_mcp_server_preserving_local_secrets(remote: &Value, local: Option<&Value>) -> Value {
    let mut merged = remote.clone();
    if let Value::Object(ref mut map) = merged {
        map.remove("redacted_secret_keys");
        if let Some(Value::Object(local_map)) = local {
            restore_object_secrets(map, local_map, "env");
            restore_object_secrets(map, local_map, "headers");
            if let Some(source) = local_map.get("source") {
                map.entry("source".to_owned()).or_insert_with(|| source.clone());
            }
        }
    }
    merged
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeDecision {
    KeepLocal,
    TakeRemote,
    DeleteLocal,
}

pub fn merge_versioned_record(
    local_updated: i64,
    remote_updated: i64,
    local_deleted: bool,
    remote_deleted: bool,
) -> MergeDecision {
    if remote_deleted {
        if remote_updated > local_updated {
            MergeDecision::DeleteLocal
        } else if local_deleted {
            MergeDecision::DeleteLocal
        } else {
            MergeDecision::KeepLocal
        }
    } else if remote_updated > local_updated || (local_deleted && remote_updated >= local_updated) {
        MergeDecision::TakeRemote
    } else {
        MergeDecision::KeepLocal
    }
}

pub fn validate_sync_envelope_version(value: &Value, max_supported: u64) -> Result<u64> {
    let Some(raw) = value.get("schema_version") else {
        return Ok(1);
    };
    let Some(version) = raw.as_u64() else {
        bail!("invalid sync schema_version");
    };
    ensure!(
        version >= 1 && version <= max_supported,
        "unsupported sync schema_version {version} (max supported {max_supported})"
    );
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_preserve_core_four_and_keep_extended_categories_opt_in() {
        let defaults = SyncCategorySettings::default();
        for cat in [
            SyncCategory::Quicklinks,
            SyncCategory::Snippets,
            SyncCategory::Notes,
            SyncCategory::Settings,
        ] {
            assert!(defaults.is_enabled(cat), "{} should default on", cat.label());
        }
        for cat in [
            SyncCategory::NoteAssets,
            SyncCategory::AiCommands,
            SyncCategory::AiAgents,
            SyncCategory::AiProjects,
            SyncCategory::AiChats,
            SyncCategory::McpConfigs,
            SyncCategory::Themes,
            SyncCategory::WindowLayouts,
            SyncCategory::DictationStyles,
        ] {
            assert!(!defaults.is_enabled(cat), "{} should default off", cat.label());
        }
        assert_eq!(defaults.enabled_categories().len(), 4);
        assert_eq!(DEVICE_LOCAL_EXCLUSIONS.len(), 5);
        assert!(is_valid_sync_collection("mcp_configs"));
        assert!(!is_valid_sync_collection("clipboard_history"));
    }

    #[test]
    fn settings_persist_and_round_trip_toggle_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync-categories.json");
        let mut settings = SyncCategorySettings::load_from(&path).unwrap();
        assert!(!settings.is_enabled(SyncCategory::AiCommands));
        settings.set_enabled(SyncCategory::AiCommands, true);
        settings.set_enabled(SyncCategory::NoteAssets, true);
        settings.set_enabled(SyncCategory::Notes, false);
        settings.save_to(&path).unwrap();

        let reloaded = SyncCategorySettings::load_from(&path).unwrap();
        assert!(reloaded.is_enabled(SyncCategory::AiCommands));
        assert!(reloaded.is_enabled(SyncCategory::NoteAssets));
        assert!(!reloaded.is_enabled(SyncCategory::Notes));
        assert!(reloaded.is_enabled(SyncCategory::Quicklinks));
    }

    #[test]
    fn mcp_sanitization_strips_secrets_and_preserves_local_credentials_on_merge() {
        let local = json!({
            "name": "github",
            "transport": "http",
            "url": "https://api.githubcopilot.com/mcp/",
            "headers": {
                "Authorization": "Bearer secret-ghp-123",
                "X-Custom-Header": "public-value"
            },
            "env": {
                "OPENAI_API_KEY": "sk-secret",
                "MCP_MODE": "readonly"
            },
            "source": "/Users/me/.config/mcp.json"
        });
        let (sanitized, redacted) = sanitize_mcp_server_for_sync(&local);
        assert_eq!(redacted, vec!["Authorization", "OPENAI_API_KEY"]);
        assert!(sanitized.get("source").is_none());
        assert_eq!(sanitized["headers"]["X-Custom-Header"], "public-value");
        assert!(sanitized["headers"].get("Authorization").is_none());
        assert_eq!(sanitized["env"]["MCP_MODE"], "readonly");
        assert!(sanitized["env"].get("OPENAI_API_KEY").is_none());

        let mut updated_remote = sanitized.clone();
        updated_remote["url"] = json!("https://api.githubcopilot.com/mcp/v2");
        let merged = merge_mcp_server_preserving_local_secrets(&updated_remote, Some(&local));
        assert_eq!(merged["url"], "https://api.githubcopilot.com/mcp/v2");
        assert_eq!(merged["headers"]["Authorization"], "Bearer secret-ghp-123");
        assert_eq!(merged["env"]["OPENAI_API_KEY"], "sk-secret");
        assert!(merged.get("redacted_secret_keys").is_none());
    }

    #[test]
    fn version_guard_rejects_future_schema_and_merge_decision_handles_tombstones() {
        assert_eq!(
            validate_sync_envelope_version(&json!({"name": "legacy"}), 1).unwrap(),
            1
        );
        assert_eq!(
            validate_sync_envelope_version(&json!({"schema_version": 1}), 1).unwrap(),
            1
        );
        assert!(validate_sync_envelope_version(&json!({"schema_version": 99}), 1).is_err());

        assert_eq!(
            merge_versioned_record(10, 20, false, false),
            MergeDecision::TakeRemote
        );
        assert_eq!(
            merge_versioned_record(20, 20, false, false),
            MergeDecision::KeepLocal
        );
        assert_eq!(
            merge_versioned_record(10, 20, false, true),
            MergeDecision::DeleteLocal
        );
        assert_eq!(
            merge_versioned_record(25, 20, false, true),
            MergeDecision::KeepLocal
        );
    }
}
