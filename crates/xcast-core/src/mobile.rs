//! Shared iOS/iPadOS domain contracts, keyboard policy, swipe/suggestion engine,
//! URL handoff parser, Share Extension payload ingestion, Widget snapshots, and
//! App Intent validation (`MOB-01`–`MOB-03`). All local workflows work without an account.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{focus::write_json_atomic, Entry, EntryKind, Store};

pub const MOBILE_MIN_IOS_VERSION: &str = "18.0";
pub const MOBILE_APP_GROUP_ID: &str = "group.com.xcast.shared";
pub const MOBILE_HANDOFF_SCHEME: &str = "xcast";

const MAX_MOBILE_CONFIG_BYTES: usize = 64 * 1024;
const MAX_NOTE_BODY_BYTES: usize = 1024 * 1024;
const MAX_HANDOFF_TEXT_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileCapabilityReport {
    pub min_ios_version: String,
    pub local_account_free: bool,
    pub supports_e2ee_sync: bool,
    pub supports_remote_https_mcp: bool,
    pub supports_stdio_mcp: bool,
    pub supports_desktop_ai_extensions: bool,
}

impl Default for MobileCapabilityReport {
    fn default() -> Self {
        Self {
            min_ios_version: MOBILE_MIN_IOS_VERSION.to_owned(),
            local_account_free: true,
            supports_e2ee_sync: true,
            supports_remote_https_mcp: true,
            supports_stdio_mcp: false,
            supports_desktop_ai_extensions: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileHomeSectionKind {
    Pinned,
    Notes,
    Snippets,
    Quicklinks,
    AiChats,
    AiAgents,
    AiProjects,
    RemoteMcp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileHomeConfig {
    #[serde(default = "default_sections")]
    pub sections: Vec<MobileHomeSectionKind>,
    #[serde(default)]
    pub pinned_ids: Vec<String>,
    #[serde(default = "default_true")]
    pub ipad_split_view: bool,
    #[serde(default = "default_true")]
    pub hardware_keyboard_hints: bool,
}

fn default_true() -> bool {
    true
}

fn default_sections() -> Vec<MobileHomeSectionKind> {
    vec![
        MobileHomeSectionKind::Pinned,
        MobileHomeSectionKind::Notes,
        MobileHomeSectionKind::Snippets,
        MobileHomeSectionKind::Quicklinks,
        MobileHomeSectionKind::AiChats,
        MobileHomeSectionKind::AiAgents,
        MobileHomeSectionKind::AiProjects,
        MobileHomeSectionKind::RemoteMcp,
    ]
}

impl Default for MobileHomeConfig {
    fn default() -> Self {
        Self {
            sections: default_sections(),
            pinned_ids: Vec::new(),
            ipad_split_view: true,
            hardware_keyboard_hints: true,
        }
    }
}

impl MobileHomeConfig {
    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_MOBILE_CONFIG_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= MAX_MOBILE_CONFIG_BYTES,
            "mobile-home.json exceeds 64 KiB limit"
        );
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        write_json_atomic(path, self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileSearchResult {
    pub id: String,
    pub kind: EntryKind,
    pub title: String,
    pub subtitle: String,
    pub target: String,
    pub pinned: bool,
}

pub fn search_mobile_catalog(
    store: &Store,
    home: &MobileHomeConfig,
    query: &str,
    limit: usize,
) -> Result<Vec<MobileSearchResult>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let pinned: HashSet<&str> = home.pinned_ids.iter().map(String::as_str).collect();
    let entries = if query.trim().is_empty() {
        let mut list: Vec<Entry> = store
            .list()?
            .into_iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    EntryKind::Note | EntryKind::Snippet | EntryKind::Quicklink
                )
            })
            .collect();
        list.sort_by(|a, b| {
            let ap = pinned.contains(a.id.as_str());
            let bp = pinned.contains(b.id.as_str());
            bp.cmp(&ap).then_with(|| a.title.cmp(&b.title))
        });
        list.truncate(limit);
        list
    } else {
        store.search(query, limit)?
    };
    Ok(entries
        .into_iter()
        .map(|entry| {
            let is_pinned = pinned.contains(entry.id.as_str());
            MobileSearchResult {
                id: entry.id,
                kind: entry.kind,
                title: entry.title,
                subtitle: entry.subtitle,
                target: entry.target,
                pinned: is_pinned,
            }
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileRemoteMcpConfig {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub description: String,
}

pub fn validate_mobile_remote_mcp(
    transport: &str,
    name: &str,
    url: &str,
) -> Result<MobileRemoteMcpConfig> {
    let transport = transport.trim().to_ascii_lowercase();
    if transport == "stdio" {
        bail!("stdio MCP servers cannot run on iOS/iPadOS; configure an HTTPS remote MCP endpoint");
    }
    ensure!(
        matches!(transport.as_str(), "http" | "streamable_http" | "sse" | "https"),
        "unsupported iOS MCP transport: {transport}"
    );
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.len() <= 64 && !name.chars().any(char::is_control),
        "MCP server name must be 1..=64 non-control characters"
    );
    let url = url.trim();
    ensure!(
        url.starts_with("https://")
            && url.len() > "https://".len()
            && url.len() <= 512
            && !url.chars().any(char::is_control)
            && !url.chars().any(char::is_whitespace),
        "iOS remote MCP URL must use https:// with no whitespace or control characters"
    );
    Ok(MobileRemoteMcpConfig {
        name: name.to_owned(),
        url: url.to_owned(),
        description: String::new(),
    })
}

// ---------------------------------------------------------------------------
// MOB-02: System Keyboard policy, suggestions, swipe decoder & app handoff
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardContext {
    pub is_secure_field: bool,
    pub has_full_access: bool,
    #[serde(default = "default_locale")]
    pub locale: String,
}

fn default_locale() -> String {
    "en-US".to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardSurfacePolicy {
    pub allow_typing: bool,
    pub allow_swipe: bool,
    pub allow_suggestions: bool,
    pub allow_snippets: bool,
    pub allow_quicklinks: bool,
    pub allow_emoji: bool,
    pub allow_ai_handoff: bool,
    pub allow_dictation_handoff: bool,
    pub allow_gif_search: bool,
    pub allow_learning: bool,
}

impl KeyboardSurfacePolicy {
    pub fn for_context(ctx: &KeyboardContext) -> Self {
        if ctx.is_secure_field {
            return Self {
                allow_typing: true,
                allow_swipe: false,
                allow_suggestions: false,
                allow_snippets: false,
                allow_quicklinks: false,
                allow_emoji: false,
                allow_ai_handoff: false,
                allow_dictation_handoff: false,
                allow_gif_search: false,
                allow_learning: false,
            };
        }
        if !ctx.has_full_access {
            return Self {
                allow_typing: true,
                allow_swipe: true,
                allow_suggestions: true,
                allow_snippets: true,
                allow_quicklinks: true,
                allow_emoji: true,
                allow_ai_handoff: false,
                allow_dictation_handoff: false,
                allow_gif_search: false,
                allow_learning: true,
            };
        }
        Self {
            allow_typing: true,
            allow_swipe: true,
            allow_suggestions: true,
            allow_snippets: true,
            allow_quicklinks: true,
            allow_emoji: true,
            allow_ai_handoff: true,
            allow_dictation_handoff: true,
            allow_gif_search: true,
            allow_learning: true,
        }
    }
}

pub fn suggest_completions(prefix: &str, dictionary: &[&str], limit: usize) -> Vec<String> {
    let needle = prefix.trim().to_lowercase();
    if needle.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut matches: Vec<String> = dictionary
        .iter()
        .copied()
        .filter(|w| w.to_lowercase().starts_with(&needle) && seen.insert(w.to_lowercase()))
        .map(str::to_owned)
        .collect();
    matches.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    matches.truncate(limit);
    matches
}

fn collapse_repeats(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if out.chars().last() != Some(ch) {
            out.push(ch);
        }
    }
    out
}

fn is_ordered_subsequence(word: &str, path: &str) -> bool {
    let mut path_chars = path.chars();
    for wc in word.chars() {
        if !path_chars.any(|pc| pc == wc) {
            return false;
        }
    }
    true
}

pub fn decode_swipe_candidates(keys_path: &str, dictionary: &[&str], limit: usize) -> Vec<String> {
    let clean: String = keys_path
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect();
    if clean.is_empty() || limit == 0 {
        return Vec::new();
    }
    let collapsed_path = collapse_repeats(&clean);
    let first = collapsed_path.chars().next();
    let last = collapsed_path.chars().last();

    let mut scored: Vec<(usize, &str)> = Vec::new();
    let mut seen = HashSet::new();
    for &word in dictionary {
        let lower = word.to_ascii_lowercase();
        if !seen.insert(lower.clone()) || lower.is_empty() {
            continue;
        }
        let collapsed_word = collapse_repeats(&lower);
        if collapsed_word.chars().next() != first || collapsed_word.chars().last() != last {
            continue;
        }
        if is_ordered_subsequence(&collapsed_word, &collapsed_path) {
            let len_diff = collapsed_path.len().abs_diff(collapsed_word.len());
            scored.push((len_diff, word));
        }
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, w)| w.to_owned())
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffAction {
    Dictation,
    AiRewrite,
    OpenNote,
    InsertQuicklink,
}

impl HandoffAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Dictation => "dictation",
            Self::AiRewrite => "ai_rewrite",
            Self::OpenNote => "open_note",
            Self::InsertQuicklink => "insert_quicklink",
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "dictation" => Ok(Self::Dictation),
            "ai_rewrite" => Ok(Self::AiRewrite),
            "open_note" => Ok(Self::OpenNote),
            "insert_quicklink" => Ok(Self::InsertQuicklink),
            other => bail!("unsupported handoff action: {other}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardHandoffRequest {
    pub action: HandoffAction,
    pub text: String,
    pub return_scheme: Option<String>,
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> Result<String> {
    let raw = input.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            ensure!(i + 2 < raw.len(), "truncated percent encoding");
            let hi = hex_nibble(raw[i + 1]).context("invalid hex in handoff URL")?;
            let lo = hex_nibble(raw[i + 2]).context("invalid hex in handoff URL")?;
            out.push((hi << 4) | lo);
            i += 3;
        } else if raw[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    Ok(String::from_utf8(out)?)
}

fn validate_return_scheme(scheme: &str) -> Result<String> {
    let trimmed = scheme.trim();
    ensure!(
        !trimmed.is_empty()
            && trimmed.len() <= 64
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'+')),
        "invalid return_scheme"
    );
    let lower = trimmed.to_ascii_lowercase();
    ensure!(
        !matches!(lower.as_str(), "javascript" | "data" | "file" | "vbscript"),
        "forbidden return_scheme: {lower}"
    );
    Ok(trimmed.to_owned())
}

pub fn build_handoff_url(ctx: &KeyboardContext, req: &KeyboardHandoffRequest) -> Result<String> {
    let policy = KeyboardSurfacePolicy::for_context(ctx);
    ensure!(
        !ctx.is_secure_field,
        "keyboard handoff is blocked in secure text fields"
    );
    match req.action {
        HandoffAction::Dictation => {
            ensure!(
                policy.allow_dictation_handoff,
                "dictation handoff requires Full Access"
            );
        }
        HandoffAction::AiRewrite => {
            ensure!(policy.allow_ai_handoff, "AI handoff requires Full Access");
        }
        HandoffAction::OpenNote | HandoffAction::InsertQuicklink => {}
    }
    ensure!(
        req.text.len() <= MAX_HANDOFF_TEXT_BYTES && !req.text.contains('\0'),
        "handoff text exceeds 8 KiB or contains NUL"
    );
    let mut url = format!(
        "{MOBILE_HANDOFF_SCHEME}://handoff?action={}&text={}",
        req.action.as_str(),
        percent_encode(&req.text)
    );
    if let Some(ref scheme) = req.return_scheme {
        let valid = validate_return_scheme(scheme)?;
        url.push_str("&return_scheme=");
        url.push_str(&percent_encode(&valid));
    }
    Ok(url)
}

pub fn parse_handoff_url(raw: &str) -> Result<KeyboardHandoffRequest> {
    let prefix = format!("{MOBILE_HANDOFF_SCHEME}://handoff?");
    let query = raw
        .strip_prefix(&prefix)
        .context("URL must start with xcast://handoff?")?;
    let mut action: Option<HandoffAction> = None;
    let mut text = String::new();
    let mut return_scheme = None;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').context("malformed handoff query pair")?;
        let decoded = percent_decode(v)?;
        match k {
            "action" => action = Some(HandoffAction::parse(&decoded)?),
            "text" => {
                ensure!(
                    decoded.len() <= MAX_HANDOFF_TEXT_BYTES && !decoded.contains('\0'),
                    "handoff text exceeds 8 KiB or contains NUL"
                );
                text = decoded;
            }
            "return_scheme" => {
                return_scheme = Some(validate_return_scheme(&decoded)?);
            }
            _ => bail!("unsupported handoff query parameter: {k}"),
        }
    }
    Ok(KeyboardHandoffRequest {
        action: action.context("handoff action missing")?,
        text,
        return_scheme,
    })
}

// ---------------------------------------------------------------------------
// MOB-03: Share Extension ingestion, Widget snapshots & Shortcut intents
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SharePayload {
    Url { title: String, url: String },
    Text { title: String, body: String },
    MarkdownNote { title: String, markdown: String },
}

pub fn ingest_share_payload(store: &Store, payload: &SharePayload) -> Result<Entry> {
    let entry = match payload {
        SharePayload::Url { title, url } => {
            let trimmed_url = url.trim();
            ensure!(
                (trimmed_url.starts_with("https://") || trimmed_url.starts_with("http://"))
                    && trimmed_url.len() <= 2048
                    && !trimmed_url.chars().any(char::is_control),
                "shared URL must use http:// or https:// without control characters"
            );
            let clean_title = title.trim();
            let title_text = if clean_title.is_empty() {
                trimmed_url.to_owned()
            } else {
                clean_title.chars().take(200).collect()
            };
            Entry {
                id: format!("quicklink:share:{}", uuid::Uuid::new_v4()),
                kind: EntryKind::Quicklink,
                title: title_text,
                subtitle: "Shared from iOS".into(),
                target: trimmed_url.to_owned(),
            }
        }
        SharePayload::Text { title, body } | SharePayload::MarkdownNote { title, markdown: body } => {
            ensure!(
                !body.trim().is_empty()
                    && body.len() <= MAX_NOTE_BODY_BYTES
                    && !body.contains('\0'),
                "shared note body must be 1..=1 MiB without NUL"
            );
            let heading = title.trim();
            let derived_title = if !heading.is_empty() {
                heading.chars().take(200).collect()
            } else {
                body.lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("Shared Note")
                    .chars()
                    .take(100)
                    .collect()
            };
            Entry {
                id: format!("note:share:{}", uuid::Uuid::new_v4()),
                kind: EntryKind::Note,
                title: derived_title,
                subtitle: crate::note_preview(body),
                target: body.clone(),
            }
        }
    };
    store.upsert(&entry)?;
    Ok(entry)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileWidgetItem {
    pub id: String,
    pub kind: EntryKind,
    pub title: String,
    pub subtitle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileWidgetSnapshot {
    pub schema_version: u32,
    pub generated_at_unix: i64,
    pub items: Vec<MobileWidgetItem>,
}

pub fn build_widget_snapshot(
    store: &Store,
    home: &MobileHomeConfig,
    max_items: usize,
) -> Result<MobileWidgetSnapshot> {
    let capped = max_items.clamp(1, 12);
    let results = search_mobile_catalog(store, home, "", capped)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let items = results
        .into_iter()
        .map(|r| MobileWidgetItem {
            id: r.id,
            kind: r.kind,
            title: r.title,
            subtitle: r.subtitle,
        })
        .collect();
    Ok(MobileWidgetSnapshot {
        schema_version: 1,
        generated_at_unix: now,
        items,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "snake_case")]
pub enum MobileShortcutIntent {
    QuickSearch { query: String },
    NewNote { title: String, body: String },
    AskAi { prompt: String },
    StartDictation { style: String },
    RunQuicklink { id: String },
    CopySnippet { id: String },
}

pub fn validate_shortcut_intent(intent: &MobileShortcutIntent) -> Result<()> {
    match intent {
        MobileShortcutIntent::QuickSearch { query } => {
            ensure!(
                query.len() <= 512 && !query.chars().any(char::is_control),
                "QuickSearch query invalid"
            );
        }
        MobileShortcutIntent::NewNote { title, body } => {
            ensure!(
                title.len() <= 200 && !title.chars().any(char::is_control),
                "NewNote title invalid"
            );
            ensure!(
                body.len() <= MAX_NOTE_BODY_BYTES && !body.contains('\0'),
                "NewNote body invalid"
            );
        }
        MobileShortcutIntent::AskAi { prompt } => {
            ensure!(
                !prompt.trim().is_empty() && prompt.len() <= 32_768 && !prompt.contains('\0'),
                "AskAi prompt invalid"
            );
        }
        MobileShortcutIntent::StartDictation { style } => {
            ensure!(
                matches!(
                    style.as_str(),
                    "default" | "clean" | "email" | "note" | "code_comment"
                ),
                "unsupported dictation style"
            );
        }
        MobileShortcutIntent::RunQuicklink { id } | MobileShortcutIntent::CopySnippet { id } => {
            ensure!(
                !id.trim().is_empty() && id.len() <= 200 && !id.chars().any(char::is_control),
                "intent target id invalid"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_capabilities_and_remote_mcp_enforce_ios_boundaries() {
        let caps = MobileCapabilityReport::default();
        assert_eq!(caps.min_ios_version, "18.0");
        assert!(caps.local_account_free);
        assert!(caps.supports_e2ee_sync);
        assert!(caps.supports_remote_https_mcp);
        assert!(!caps.supports_stdio_mcp);
        assert!(!caps.supports_desktop_ai_extensions);

        let valid = validate_mobile_remote_mcp("streamable_http", "Docs", "https://mcp.example.com/v1").unwrap();
        assert_eq!(valid.name, "Docs");
        assert!(validate_mobile_remote_mcp("stdio", "Local", "npx server").is_err());
        assert!(validate_mobile_remote_mcp("http", "Insecure", "http://localhost:8080/mcp").is_err());
        assert!(validate_mobile_remote_mcp("http", "Evil", "javascript:alert(1)").is_err());
    }

    #[test]
    fn keyboard_policy_locks_down_secure_fields_and_respects_full_access() {
        let secure = KeyboardContext {
            is_secure_field: true,
            has_full_access: true,
            locale: "en-US".into(),
        };
        let secure_policy = KeyboardSurfacePolicy::for_context(&secure);
        assert!(secure_policy.allow_typing);
        assert!(!secure_policy.allow_snippets);
        assert!(!secure_policy.allow_ai_handoff);
        assert!(!secure_policy.allow_dictation_handoff);
        assert!(!secure_policy.allow_gif_search);
        assert!(!secure_policy.allow_learning);

        let offline = KeyboardContext {
            is_secure_field: false,
            has_full_access: false,
            locale: "en-US".into(),
        };
        let offline_policy = KeyboardSurfacePolicy::for_context(&offline);
        assert!(offline_policy.allow_typing);
        assert!(offline_policy.allow_swipe);
        assert!(offline_policy.allow_suggestions);
        assert!(offline_policy.allow_snippets);
        assert!(offline_policy.allow_quicklinks);
        assert!(offline_policy.allow_emoji);
        assert!(!offline_policy.allow_ai_handoff);
        assert!(!offline_policy.allow_dictation_handoff);
        assert!(!offline_policy.allow_gif_search);
    }

    #[test]
    fn swipe_decoder_suggestions_and_handoff_url_roundtrip_and_reject_unsafe() {
        let dict = ["hello", "help", "world", "work", "swift"];
        assert_eq!(suggest_completions("he", &dict, 4), vec!["help", "hello"]);
        assert_eq!(decode_swipe_candidates("hhweelllloo", &dict, 3), vec!["hello"]);

        let full = KeyboardContext {
            is_secure_field: false,
            has_full_access: true,
            locale: "en-US".into(),
        };
        let req = KeyboardHandoffRequest {
            action: HandoffAction::Dictation,
            text: "draft notes & todo".into(),
            return_scheme: Some("notesapp".into()),
        };
        let url = build_handoff_url(&full, &req).unwrap();
        assert!(url.starts_with("xcast://handoff?action=dictation&"));
        let decoded = parse_handoff_url(&url).unwrap();
        assert_eq!(decoded, req);

        let no_full = KeyboardContext {
            is_secure_field: false,
            has_full_access: false,
            locale: "en-US".into(),
        };
        assert!(build_handoff_url(&no_full, &req).is_err());

        let secure = KeyboardContext {
            is_secure_field: true,
            has_full_access: true,
            locale: "en-US".into(),
        };
        assert!(build_handoff_url(
            &secure,
            &KeyboardHandoffRequest {
                action: HandoffAction::OpenNote,
                text: "pw".into(),
                return_scheme: None,
            }
        )
        .is_err());
        assert!(parse_handoff_url("https://evil.example/?action=dictation").is_err());
        assert!(parse_handoff_url("xcast://handoff?action=dictation&text=ok&return_scheme=javascript").is_err());
    }

    #[test]
    fn share_extension_ingestion_widget_snapshot_and_shortcut_intents_work_offline() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let saved_url = ingest_share_payload(
            &store,
            &SharePayload::Url {
                title: "XCast Docs".into(),
                url: "https://xcast.example/docs".into(),
            },
        )
        .unwrap();
        assert_eq!(saved_url.kind, EntryKind::Quicklink);
        assert!(ingest_share_payload(
            &store,
            &SharePayload::Url {
                title: "Bad".into(),
                url: "file:///etc/passwd".into(),
            },
        )
        .is_err());

        let saved_note = ingest_share_payload(
            &store,
            &SharePayload::MarkdownNote {
                title: "Checklist".into(),
                markdown: "- [ ] offline Sync".into(),
            },
        )
        .unwrap();
        assert_eq!(saved_note.kind, EntryKind::Note);

        let home = MobileHomeConfig {
            pinned_ids: vec![saved_note.id.clone()],
            ..Default::default()
        };
        let results = search_mobile_catalog(&store, &home, "", 8).unwrap();
        assert_eq!(results[0].id, saved_note.id);
        assert!(results[0].pinned);

        let snap = build_widget_snapshot(&store, &home, 4).unwrap();
        assert_eq!(snap.schema_version, 1);
        assert_eq!(snap.items.len(), 2);
        assert_eq!(snap.items[0].id, saved_note.id);

        assert!(validate_shortcut_intent(&MobileShortcutIntent::StartDictation {
            style: "clean".into(),
        })
        .is_ok());
        assert!(validate_shortcut_intent(&MobileShortcutIntent::StartDictation {
            style: "unknown".into(),
        })
        .is_err());
    }
}
