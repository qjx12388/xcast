use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_DURATION_SECS: u64 = 7 * 24 * 3600;
const MAX_HISTORY_ENTRIES: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FocusMode {
    #[default]
    Block,
    Allow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusCategory {
    pub id: &'static str,
    pub name: &'static str,
    pub domains: &'static [&'static str],
    pub bundle_ids: &'static [&'static str],
}

pub fn builtin_categories() -> &'static [FocusCategory] {
    &[
        FocusCategory {
            id: "social",
            name: "Social Media",
            domains: &[
                "x.com",
                "twitter.com",
                "instagram.com",
                "facebook.com",
                "threads.net",
                "reddit.com",
                "tiktok.com",
                "bsky.app",
                "linkedin.com",
            ],
            bundle_ids: &["com.atebits.Tweetie2"],
        },
        FocusCategory {
            id: "news",
            name: "News",
            domains: &[
                "news.ycombinator.com",
                "cnn.com",
                "bbc.com",
                "nytimes.com",
                "theverge.com",
                "techcrunch.com",
            ],
            bundle_ids: &["com.apple.news"],
        },
        FocusCategory {
            id: "video",
            name: "Video & Streaming",
            domains: &[
                "youtube.com",
                "youtu.be",
                "twitch.tv",
                "netflix.com",
                "bilibili.com",
                "vimeo.com",
            ],
            bundle_ids: &["com.apple.TV", "tv.twitch.Twitch"],
        },
        FocusCategory {
            id: "messaging",
            name: "Messaging",
            domains: &[
                "discord.com",
                "slack.com",
                "web.whatsapp.com",
                "web.telegram.org",
                "messages.google.com",
            ],
            bundle_ids: &[
                "com.hnc.Discord",
                "com.tinyspeck.slackmacgap",
                "ru.keepcoder.Telegram",
                "net.whatsapp.WhatsApp",
                "com.apple.MobileSMS",
            ],
        },
        FocusCategory {
            id: "shopping",
            name: "Shopping",
            domains: &[
                "amazon.com",
                "ebay.com",
                "taobao.com",
                "jd.com",
                "aliexpress.com",
                "etsy.com",
            ],
            bundle_ids: &[],
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FocusRuleSet {
    #[serde(default)]
    pub mode: FocusMode,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub apps: Vec<String>,
    #[serde(default)]
    pub domains: Vec<String>,
}

impl FocusRuleSet {
    pub fn effective_domains(&self) -> Vec<String> {
        let mut out = Vec::new();
        for cat_id in &self.categories {
            if let Some(cat) = builtin_categories().iter().find(|c| c.id == cat_id) {
                for &domain in cat.domains {
                    push_unique_ci(&mut out, domain.to_owned());
                }
            }
        }
        for raw in &self.domains {
            if let Some(normalized) = normalize_domain(raw) {
                push_unique_ci(&mut out, normalized);
            }
        }
        out
    }

    pub fn effective_apps(&self) -> Vec<String> {
        let mut out = Vec::new();
        for cat_id in &self.categories {
            if let Some(cat) = builtin_categories().iter().find(|c| c.id == cat_id) {
                for &bundle in cat.bundle_ids {
                    push_unique_ci(&mut out, bundle.to_owned());
                }
            }
        }
        for app in &self.apps {
            let trimmed = app.trim();
            if !trimmed.is_empty() {
                push_unique_ci(&mut out, trimmed.to_owned());
            }
        }
        out
    }

    pub fn is_effective(&self) -> bool {
        !self.effective_domains().is_empty() || !self.effective_apps().is_empty()
    }
}

fn push_unique_ci(items: &mut Vec<String>, candidate: String) {
    let lower = candidate.to_ascii_lowercase();
    if !items.iter().any(|existing| existing.to_ascii_lowercase() == lower) {
        items.push(candidate);
    }
}

pub fn parse_csv_list(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    for item in input.split([',', '\n']) {
        let trimmed = item.trim();
        if !trimmed.is_empty() {
            push_unique_ci(&mut out, trimmed.to_owned());
        }
    }
    out
}

pub fn normalize_domain(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Some((_, after)) = s.split_once("://") {
        s = after.to_owned();
    }
    let host_part = s.split(['/', '?', '#']).next().unwrap_or("");
    let host_no_auth = host_part.rsplit('@').next().unwrap_or(host_part);
    let host_no_brackets = host_no_auth
        .strip_prefix('[')
        .and_then(|v| v.split(']').next())
        .unwrap_or_else(|| host_no_auth.split(':').next().unwrap_or(""));
    let clean = host_no_brackets
        .trim_start_matches("*.")
        .trim_start_matches("www.")
        .trim_matches('.');
    if clean.is_empty()
        || !clean.contains('.')
        || clean.len() > 253
        || clean.bytes().any(|b| !(b.is_ascii_alphanumeric() || b == b'-' || b == b'.'))
    {
        return None;
    }
    if clean
        .split('.')
        .any(|label| label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-'))
    {
        return None;
    }
    Some(clean.to_owned())
}

pub fn domain_matches(host: &str, rule: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    let rule = rule.trim().to_ascii_lowercase();
    if host == rule {
        return true;
    }
    host.strip_suffix(&rule)
        .is_some_and(|prefix| prefix.ends_with('.'))
}

fn extract_http_host(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port.starts_with('[') {
        let host = host_port.strip_prefix('[')?.split(']').next()?;
        return Some(host.to_ascii_lowercase());
    }
    let host = host_port.split(':').next().unwrap_or("");
    Some(host.trim_start_matches("www.").to_ascii_lowercase())
}

pub fn evaluate_url(rules: &FocusRuleSet, raw_url: &str) -> bool {
    let Some(host) = extract_http_host(raw_url) else {
        return false;
    };
    if host.is_empty() || matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1") {
        return false;
    }
    let domains = rules.effective_domains();
    if domains.is_empty() {
        return false;
    }
    let matched = domains.iter().any(|rule| domain_matches(&host, rule));
    match rules.mode {
        FocusMode::Block => matched,
        FocusMode::Allow => !matched,
    }
}

pub fn evaluate_app(rules: &FocusRuleSet, bundle_id: &str, app_name: &str) -> bool {
    let bid_lower = bundle_id.trim().to_ascii_lowercase();
    let name_lower = app_name.trim().to_ascii_lowercase();
    if bid_lower.starts_with("com.xcast")
        || bid_lower.starts_with("cc.corrin.xcast")
        || name_lower == "xcast"
    {
        return false;
    }
    if rules.mode == FocusMode::Allow
        && matches!(
            bid_lower.as_str(),
            "com.apple.finder"
                | "com.apple.systempreferences"
                | "com.apple.activitymonitor"
                | "com.apple.terminal"
                | "com.apple.loginwindow"
                | "com.apple.spotlight"
                | "com.apple.screencaptureui"
        )
    {
        return false;
    }
    let apps = rules.effective_apps();
    if apps.is_empty() {
        return false;
    }
    let matched = apps.iter().any(|pattern| {
        let p = pattern.trim().to_ascii_lowercase();
        !p.is_empty() && (p == bid_lower || p == name_lower)
    });
    match rules.mode {
        FocusMode::Block => matched,
        FocusMode::Allow => !matched,
    }
}

pub fn rule_summary(rules: &FocusRuleSet) -> String {
    let mut parts = Vec::new();
    for id in &rules.categories {
        if let Some(cat) = builtin_categories().iter().find(|c| c.id == id) {
            parts.push(cat.name.to_owned());
        }
    }
    if !rules.domains.is_empty() {
        parts.push(format!("{} site rules", rules.domains.len()));
    }
    if !rules.apps.is_empty() {
        parts.push(format!("{} app rules", rules.apps.len()));
    }
    let mode_label = match rules.mode {
        FocusMode::Block => "Block",
        FocusMode::Allow => "Allow",
    };
    if parts.is_empty() {
        format!("{mode_label}: none")
    } else {
        format!("{mode_label}: {}", parts.join(", "))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusSession {
    pub goal: String,
    pub started_at_unix: i64,
    pub ends_at_unix: i64,
    pub planned_secs: u64,
    pub paused_remaining_secs: Option<u64>,
    pub keep_awake: bool,
    pub rules: FocusRuleSet,
    pub blocked_app_events: u64,
    pub blocked_site_events: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusHistoryEntry {
    pub goal: String,
    pub started_at_unix: i64,
    pub ended_at_unix: i64,
    pub planned_secs: u64,
    pub actual_secs: u64,
    pub blocked_app_events: u64,
    pub blocked_site_events: u64,
    pub completed: bool,
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn session_path() -> PathBuf {
    crate::default_db_path().with_file_name("focus-session.json")
}

pub fn history_path() -> PathBuf {
    crate::default_db_path().with_file_name("focus-history.json")
}

impl FocusSession {
    pub fn start(
        goal: &str,
        duration_secs: u64,
        rules: FocusRuleSet,
        keep_awake: bool,
        now_unix: i64,
    ) -> Result<Self> {
        if duration_secs == 0 || duration_secs > MAX_DURATION_SECS {
            bail!("Focus duration must be between 1 second and 7 days");
        }
        if !rules.is_effective() {
            bail!("Select at least one category, app, or website to focus");
        }
        let goal = goal.trim();
        let goal = if goal.is_empty() {
            "Focus Session".to_owned()
        } else {
            goal.to_owned()
        };
        Ok(Self {
            goal,
            started_at_unix: now_unix,
            ends_at_unix: now_unix.saturating_add(duration_secs as i64),
            planned_secs: duration_secs,
            paused_remaining_secs: None,
            keep_awake,
            rules,
            blocked_app_events: 0,
            blocked_site_events: 0,
        })
    }

    pub fn is_paused(&self) -> bool {
        self.paused_remaining_secs.is_some()
    }

    pub fn remaining_secs(&self, now_unix: i64) -> u64 {
        match self.paused_remaining_secs {
            Some(rem) => rem,
            None => (self.ends_at_unix - now_unix).max(0) as u64,
        }
    }

    pub fn is_expired(&self, now_unix: i64) -> bool {
        !self.is_paused() && now_unix >= self.ends_at_unix
    }

    pub fn pause(&mut self, now_unix: i64) -> Result<()> {
        if self.is_paused() {
            bail!("Focus session is already paused");
        }
        if self.is_expired(now_unix) {
            bail!("Focus session has already ended");
        }
        self.paused_remaining_secs = Some(self.remaining_secs(now_unix));
        Ok(())
    }

    pub fn resume(&mut self, now_unix: i64) -> Result<()> {
        let Some(rem) = self.paused_remaining_secs.take() else {
            bail!("Focus session is not paused");
        };
        self.ends_at_unix = now_unix.saturating_add(rem as i64);
        Ok(())
    }

    pub fn extend(&mut self, extra_secs: u64, now_unix: i64) {
        let remaining = self.remaining_secs(now_unix);
        let added = extra_secs.min(MAX_DURATION_SECS.saturating_sub(remaining));
        self.planned_secs = self.planned_secs.saturating_add(added);
        if let Some(rem) = &mut self.paused_remaining_secs {
            *rem = rem.saturating_add(added);
        } else {
            self.ends_at_unix = self.ends_at_unix.max(now_unix).saturating_add(added as i64);
        }
    }

    pub fn into_history_entry(&self, ended_at_unix: i64, completed: bool) -> FocusHistoryEntry {
        let effective_end = if completed {
            self.ends_at_unix.min(ended_at_unix)
        } else {
            ended_at_unix
        };
        let remaining = self.remaining_secs(effective_end);
        let actual_secs = self.planned_secs.saturating_sub(remaining);
        FocusHistoryEntry {
            goal: self.goal.clone(),
            started_at_unix: self.started_at_unix,
            ended_at_unix: effective_end,
            planned_secs: self.planned_secs,
            actual_secs,
            blocked_app_events: self.blocked_app_events,
            blocked_site_events: self.blocked_site_events,
            completed,
        }
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        write_json_atomic(path, self)
    }

    pub fn clear_file(path: &Path) -> Result<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn load_active(
        path: &Path,
        now_unix: i64,
    ) -> Result<(Option<Self>, Option<FocusHistoryEntry>)> {
        if !path.exists() {
            return Ok((None, None));
        }
        let raw = std::fs::read(path)
            .with_context(|| format!("Failed to read focus session from {}", path.display()))?;
        let session: Self = serde_json::from_slice(&raw)
            .with_context(|| format!("Invalid focus session JSON in {}", path.display()))?;
        if session.is_expired(now_unix) {
            Self::clear_file(path)?;
            let history = session.into_history_entry(now_unix, true);
            return Ok((None, Some(history)));
        }
        Ok((Some(session), None))
    }
}

pub fn load_history(path: &Path) -> Result<Vec<FocusHistoryEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read(path)
        .with_context(|| format!("Failed to read focus history from {}", path.display()))?;
    let mut entries: Vec<FocusHistoryEntry> = serde_json::from_slice(&raw)
        .with_context(|| format!("Invalid focus history JSON in {}", path.display()))?;
    entries.truncate(MAX_HISTORY_ENTRIES);
    Ok(entries)
}

pub fn record_history(path: &Path, entry: FocusHistoryEntry) -> Result<()> {
    let mut entries = load_history(path).unwrap_or_default();
    entries.insert(0, entry);
    entries.truncate(MAX_HISTORY_ENTRIES);
    write_json_atomic(path, &entries)
}

pub fn write_json_atomic<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(value)?;
    let write_res = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    write_res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_normalization_and_url_rules_respect_boundaries_and_exemptions() {
        assert_eq!(normalize_domain("https://www.Reddit.com/r/rust"), Some("reddit.com".into()));
        assert_eq!(normalize_domain("*.news.ycombinator.com:443"), Some("news.ycombinator.com".into()));
        assert_eq!(normalize_domain("invalid domain with spaces"), None);

        let block_rules = FocusRuleSet {
            mode: FocusMode::Block,
            categories: vec!["social".into()],
            apps: vec!["com.apple.Music".into()],
            domains: vec!["example.org".into()],
        };
        assert!(evaluate_url(&block_rules, "https://reddit.com/r/programming"));
        assert!(evaluate_url(&block_rules, "https://old.reddit.com/"));
        assert!(!evaluate_url(&block_rules, "https://notreddit.com/"));
        assert!(evaluate_url(&block_rules, "http://www.example.org/page"));
        assert!(!evaluate_url(&block_rules, "https://docs.rs/"));
        assert!(!evaluate_url(&block_rules, "chrome://settings"));
        assert!(!evaluate_url(&block_rules, "http://localhost:3000/"));

        assert!(evaluate_app(&block_rules, "com.apple.Music", "Music"));
        assert!(!evaluate_app(&block_rules, "com.xcast.desktop", "XCast"));
        assert!(!evaluate_app(&block_rules, "com.apple.Safari", "Safari"));

        let allow_rules = FocusRuleSet {
            mode: FocusMode::Allow,
            categories: vec![],
            apps: vec!["com.apple.dt.Xcode".into()],
            domains: vec!["docs.rs".into()],
        };
        assert!(!evaluate_url(&allow_rules, "https://docs.rs/tokio"));
        assert!(evaluate_url(&allow_rules, "https://reddit.com"));
        assert!(!evaluate_app(&allow_rules, "com.apple.dt.Xcode", "Xcode"));
        assert!(!evaluate_app(&allow_rules, "com.apple.finder", "Finder"));
        assert!(evaluate_app(&allow_rules, "com.apple.Safari", "Safari"));
    }

    #[test]
    fn session_handles_pause_resume_extend_sleep_expiry_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let sess_path = dir.path().join("focus-session.json");
        let hist_path = dir.path().join("focus-history.json");

        let rules = FocusRuleSet {
            mode: FocusMode::Block,
            categories: vec!["video".into()],
            apps: vec![],
            domains: vec![],
        };
        let mut session = FocusSession::start("Deep Work", 1500, rules, true, 1000).unwrap();
        assert_eq!(session.remaining_secs(1300), 1200);
        session.pause(1300).unwrap();
        assert!(session.is_paused());
        assert!(!session.is_expired(10_000));
        session.extend(300, 1500);
        assert_eq!(session.remaining_secs(1500), 1500);
        session.resume(2000).unwrap();
        assert!(!session.is_paused());
        assert_eq!(session.ends_at_unix, 3500);

        session.save_to(&sess_path).unwrap();
        let (loaded, expired) = FocusSession::load_active(&sess_path, 3000).unwrap();
        assert!(loaded.is_some());
        assert!(expired.is_none());

        // Simulates laptop sleeping past ends_at_unix and reopening after wake.
        let (loaded_after_sleep, completed_entry) = FocusSession::load_active(&sess_path, 5000).unwrap();
        assert!(loaded_after_sleep.is_none());
        let entry = completed_entry.unwrap();
        assert!(entry.completed);
        assert!(!sess_path.exists());

        record_history(&hist_path, entry).unwrap();
        let history = load_history(&hist_path).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].goal, "Deep Work");
    }
}
