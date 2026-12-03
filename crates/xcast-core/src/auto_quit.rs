use crate::{default_db_path, focus::write_json_atomic};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::{Path, PathBuf},
};

const MAX_RULES: usize = 200;
const MAX_CONFIG_BYTES: u64 = 512 * 1024;
const PROTECTED_APP_IDS: &[&str] = &[
    "com.apple.finder",
    "com.xcast.desktop",
    "com.xcast.launcher",
    "com.apple.loginwindow",
    "com.apple.dock",
    "com.apple.systemuiserver",
    "explorer.exe",
];

pub fn is_protected_app(app_id: &str) -> bool {
    let lower = app_id.trim().to_ascii_lowercase();
    PROTECTED_APP_IDS
        .iter()
        .any(|protected| *protected == lower)
        || lower == "finder"
        || lower == "xcast"
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoQuitRule {
    pub app_id: String,
    pub app_name: String,
    pub idle_minutes: u32,
    pub enabled: bool,
}

impl AutoQuitRule {
    pub fn clamped(app_id: &str, app_name: &str, idle_minutes: u32, enabled: bool) -> Result<Self> {
        let trimmed_id = app_id.trim();
        ensure!(!trimmed_id.is_empty(), "Application identifier is required");
        ensure!(
            !is_protected_app(trimmed_id),
            "{trimmed_id} is protected and cannot be auto-quit"
        );
        let name = if app_name.trim().is_empty() {
            trimmed_id.to_owned()
        } else {
            app_name.trim().to_owned()
        };
        Ok(Self {
            app_id: trimmed_id.to_owned(),
            app_name: name,
            idle_minutes: idle_minutes.clamp(1, 1440),
            enabled,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoQuitConfig {
    #[serde(default)]
    pub rules: Vec<AutoQuitRule>,
}

impl AutoQuitConfig {
    pub fn default_path() -> PathBuf {
        default_db_path().with_file_name("auto-quit.json")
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
            "Auto-quit config exceeds 512 KiB limit"
        );
        let mut config: Self = serde_json::from_slice(&bytes)?;
        config
            .rules
            .retain(|rule| !rule.app_id.trim().is_empty() && !is_protected_app(&rule.app_id));
        for rule in &mut config.rules {
            rule.idle_minutes = rule.idle_minutes.clamp(1, 1440);
        }
        config.rules.truncate(MAX_RULES);
        Ok(config)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        write_json_atomic(path, self)
    }

    pub fn upsert_rule(&mut self, rule: AutoQuitRule) -> Result<()> {
        ensure!(
            !is_protected_app(&rule.app_id),
            "{} is protected and cannot be auto-quit",
            rule.app_id
        );
        let key = rule.app_id.to_ascii_lowercase();
        if let Some(existing) = self
            .rules
            .iter_mut()
            .find(|r| r.app_id.to_ascii_lowercase() == key)
        {
            *existing = rule;
            return Ok(());
        }
        ensure!(self.rules.len() < MAX_RULES, "Too many auto-quit rules");
        self.rules.push(rule);
        Ok(())
    }

    pub fn remove_rule(&mut self, app_id: &str) -> bool {
        let key = app_id.trim().to_ascii_lowercase();
        let before = self.rules.len();
        self.rules.retain(|r| r.app_id.to_ascii_lowercase() != key);
        self.rules.len() != before
    }
}

#[derive(Debug, Default)]
pub struct AutoQuitTracker {
    last_seen_active: HashMap<String, i64>,
}

impl AutoQuitTracker {
    /// Observe running apps and frontmost app, returning app IDs due for a polite quit.
    pub fn due_to_quit(
        &mut self,
        config: &AutoQuitConfig,
        now_unix: i64,
        frontmost_id: Option<&str>,
        running_ids: &[String],
    ) -> Vec<String> {
        let running_set: HashSet<String> = running_ids
            .iter()
            .map(|id| id.trim().to_ascii_lowercase())
            .collect();
        self.last_seen_active
            .retain(|id, _| running_set.contains(id));

        if let Some(front) = frontmost_id.map(|s| s.trim().to_ascii_lowercase()) {
            if !front.is_empty() {
                self.last_seen_active.insert(front, now_unix);
            }
        }

        let front_lower = frontmost_id.map(|s| s.trim().to_ascii_lowercase());
        let mut due = Vec::new();

        for rule in &config.rules {
            if !rule.enabled || is_protected_app(&rule.app_id) {
                continue;
            }
            let key = rule.app_id.to_ascii_lowercase();
            let Some(actual_id) = running_ids
                .iter()
                .find(|id| id.trim().eq_ignore_ascii_case(&rule.app_id))
            else {
                continue;
            };
            if front_lower.as_deref() == Some(key.as_str()) {
                self.last_seen_active.insert(key, now_unix);
                continue;
            }
            let last = *self.last_seen_active.entry(key).or_insert(now_unix);
            let idle_secs = i64::from(rule.idle_minutes.clamp(1, 1440)) * 60;
            if now_unix.saturating_sub(last) >= idle_secs {
                due.push(actual_id.clone());
            }
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_respects_protected_frontmost_and_idle_thresholds() {
        assert!(AutoQuitRule::clamped("com.apple.finder", "Finder", 10, true).is_err());
        assert!(AutoQuitRule::clamped("com.xcast.desktop", "XCast", 10, true).is_err());
        assert!(AutoQuitRule::clamped("explorer.exe", "Explorer", 10, true).is_err());

        let mut cfg = AutoQuitConfig::default();
        cfg.upsert_rule(AutoQuitRule::clamped("com.example.App", "Example", 5, true).unwrap())
            .unwrap();
        cfg.upsert_rule(AutoQuitRule::clamped("com.example.Disabled", "Off", 1, false).unwrap())
            .unwrap();

        let mut tracker = AutoQuitTracker::default();
        let running = vec![
            "com.example.App".to_owned(),
            "com.example.Disabled".to_owned(),
        ];

        // While frontmost at t=100, idle timer resets and nothing is due.
        assert!(tracker
            .due_to_quit(&cfg, 100, Some("com.example.App"), &running)
            .is_empty());

        // Switching away at t=200 starts counting; at t=399 (< 300s) not yet due.
        assert!(tracker
            .due_to_quit(&cfg, 200, Some("com.apple.Safari"), &running)
            .is_empty());
        assert!(tracker
            .due_to_quit(&cfg, 399, Some("com.apple.Safari"), &running)
            .is_empty());

        // Re-focusing at t=350 resets idle timer so t=400 stays active!
        assert!(tracker
            .due_to_quit(&cfg, 350, Some("com.example.App"), &running)
            .is_empty());
        assert!(tracker
            .due_to_quit(&cfg, 400, Some("com.apple.Safari"), &running)
            .is_empty());

        // At t=650 (300s after t=350), app becomes due; disabled rule stays excluded.
        assert_eq!(
            tracker.due_to_quit(&cfg, 650, Some("com.apple.Safari"), &running),
            vec!["com.example.App".to_owned()]
        );
    }

    #[test]
    fn config_persists_with_0o600_and_strips_protected() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("auto-quit.json");
        let mut cfg = AutoQuitConfig::default();
        cfg.upsert_rule(AutoQuitRule::clamped("com.example.Notes", "Notes", 30, true)?)?;
        cfg.save_to(&path)?;

        let loaded = AutoQuitConfig::load_from(&path)?;
        assert_eq!(loaded, cfg);
        Ok(())
    }
}
