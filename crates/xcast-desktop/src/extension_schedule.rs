//! Small, persistent scheduler for Raycast-style background commands.
//!
//! The scheduler deliberately does not execute extension code. The desktop
//! host owns execution and calls `claim_due`; a command remains claimed until
//! `finish` is called, so a slow invocation cannot overlap with itself.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MIN_INTERVAL: u64 = 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommandSpec {
    pub extension: String,
    pub command: String,
    pub interval_seconds: u64,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Only applies when this command is first discovered. A later explicit
    /// user choice is kept in the schedule file.
    #[serde(default)]
    pub disabled_by_default: bool,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
struct Record {
    last_started: Option<u64>,
    last_finished: Option<u64>,
    #[serde(default)]
    disabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Persisted {
    records: HashMap<String, Record>,
}

#[derive(Debug, Clone)]
pub struct DueCommand {
    pub extension: String,
    pub command: String,
    #[allow(dead_code)]
    pub interval_seconds: u64,
    #[allow(dead_code)]
    pub scheduled_at: u64,
}

pub struct ScheduleCatalog {
    path: PathBuf,
    state: Persisted,
    running: HashSet<String>,
}

impl ScheduleCatalog {
    pub fn load(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let state = if path.is_file() {
            serde_json::from_slice(
                &fs::read(&path).with_context(|| format!("read {}", path.display()))?,
            )?
        } else {
            Persisted::default()
        };
        Ok(Self {
            path,
            state,
            running: HashSet::new(),
        })
    }

    /// Merge state written by another local XCast process (for example the
    /// `extension-schedule enable|disable` CLI) without dropping in-flight
    /// claims owned by this scheduler.
    #[cfg(test)]
    pub fn refresh_from_disk(&mut self) -> Result<()> {
        let _lock = FileLock::acquire(&self.path)?;
        self.refresh_unlocked()
    }

    fn refresh_unlocked(&mut self) -> Result<()> {
        if !self.path.is_file() {
            return Ok(());
        }
        let state: Persisted = serde_json::from_slice(
            &fs::read(&self.path).with_context(|| format!("read {}", self.path.display()))?,
        )?;
        for id in self.running.clone() {
            if let Some(record) = self.state.records.get_mut(&id) {
                if let Some(incoming) = state.records.get(&id) {
                    record.disabled = incoming.disabled;
                }
            }
        }
        for (id, record) in state.records {
            if !self.running.contains(&id) {
                self.state.records.insert(id, record);
            }
        }
        Ok(())
    }

    fn build_reconciled_records(
        existing: &HashMap<String, Record>,
        specs: impl IntoIterator<Item = CommandSpec>,
    ) -> Result<HashMap<String, Record>> {
        let mut next = HashMap::new();
        let mut consumed = HashSet::new();
        for spec in specs {
            if spec.interval_seconds < MIN_INTERVAL {
                anyhow::bail!("background interval must be at least 60 seconds");
            }
            let id = key(&spec.extension, &spec.command);
            let record = if consumed.insert(id.clone()) {
                match existing.get(&id) {
                    Some(record) => record.clone(),
                    None => Record {
                        last_started: None,
                        last_finished: None,
                        disabled: !spec.enabled || spec.disabled_by_default,
                    },
                }
            } else {
                Record {
                    last_started: None,
                    last_finished: None,
                    disabled: !spec.enabled || spec.disabled_by_default,
                }
            };
            next.insert(id, record);
        }
        Ok(next)
    }

    /// Rebuild the catalog from installed manifests. Existing timestamps are
    /// retained by stable extension/command identity. Disabled-by-default is
    /// an install-time preference; callers pass the user's current enabled
    /// state and it is not silently made permanent here.
    #[cfg(test)]
    pub fn reconcile(&mut self, specs: impl IntoIterator<Item = CommandSpec>) -> Result<()> {
        let specs: Vec<CommandSpec> = specs.into_iter().collect();
        let next = Self::build_reconciled_records(&self.state.records, specs.iter().cloned())?;
        let file_exists = self.path.is_file();
        if next == self.state.records && (file_exists || next.is_empty()) {
            return Ok(());
        }
        if next.is_empty() && !file_exists {
            self.state.records = next;
            return Ok(());
        }
        let _lock = FileLock::acquire(&self.path)?;
        self.reconcile_unlocked(specs)
    }

    fn reconcile_unlocked(&mut self, specs: impl IntoIterator<Item = CommandSpec>) -> Result<()> {
        let next = Self::build_reconciled_records(&self.state.records, specs)?;
        let file_exists = self.path.is_file();
        if next == self.state.records {
            if !next.is_empty() && !file_exists {
                return self.persist_unlocked();
            }
            return Ok(());
        }
        self.state.records = next;
        if self.state.records.is_empty() && !file_exists {
            return Ok(());
        }
        self.persist_unlocked()
    }

    /// Persist the user's enable/disable choice. This is intentionally
    /// separate from manifest reconciliation so rescans do not undo it.
    pub fn set_enabled(&mut self, extension: &str, command: &str, enabled: bool) -> Result<()> {
        let _lock = FileLock::acquire(&self.path)?;
        self.refresh_unlocked()?;
        let record = self
            .state
            .records
            .entry(key(extension, command))
            .or_default();
        record.disabled = !enabled;
        self.persist_unlocked()
    }

    #[cfg(test)]
    pub fn claim_due(&mut self, specs: &[CommandSpec], now: SystemTime) -> Result<Vec<DueCommand>> {
        let _lock = FileLock::acquire(&self.path)?;
        self.claim_due_unlocked(specs, now)
    }

    fn has_due_command(&self, specs: &[CommandSpec], now: SystemTime) -> Result<bool> {
        let now = now.duration_since(UNIX_EPOCH)?.as_secs();
        for spec in specs {
            if spec.interval_seconds < MIN_INTERVAL || !spec.enabled {
                continue;
            }
            let id = key(&spec.extension, &spec.command);
            if self.running.contains(&id) {
                continue;
            }
            let Some(record) = self.state.records.get(&id) else {
                return Ok(true);
            };
            if record.disabled {
                continue;
            }
            let next_at = record
                .last_started
                .map(|at| at.saturating_add(spec.interval_seconds))
                .unwrap_or(now);
            if now >= next_at {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Atomically refresh, reconcile and claim a scheduler tick. This keeps a
    /// concurrent CLI enable/disable from being overwritten by stale memory.
    pub fn sync_and_claim(
        &mut self,
        specs: &[CommandSpec],
        now: SystemTime,
    ) -> Result<Vec<DueCommand>> {
        let file_exists = self.path.is_file();
        if specs.is_empty() && self.state.records.is_empty() && !file_exists {
            return Ok(Vec::new());
        }
        // Read-only precheck avoids acquiring `.lock` / writing `.tmp` / renaming
        // on steady-state 15s ticks when nothing changed and no command is due.
        self.refresh_unlocked()?;
        let next = Self::build_reconciled_records(&self.state.records, specs.iter().cloned())?;
        let needs_reconcile_write =
            next != self.state.records || (!next.is_empty() && !self.path.is_file());
        if !needs_reconcile_write && !self.has_due_command(specs, now)? {
            return Ok(Vec::new());
        }
        let _lock = FileLock::acquire(&self.path)?;
        self.refresh_unlocked()?;
        self.reconcile_unlocked(specs.iter().cloned())?;
        self.claim_due_unlocked(specs, now)
    }

    fn claim_due_unlocked(
        &mut self,
        specs: &[CommandSpec],
        now: SystemTime,
    ) -> Result<Vec<DueCommand>> {
        let now = now.duration_since(UNIX_EPOCH)?.as_secs();
        let mut due = Vec::new();
        for spec in specs {
            if spec.interval_seconds < MIN_INTERVAL || !spec.enabled {
                continue;
            }
            let id = key(&spec.extension, &spec.command);
            if self.running.contains(&id) {
                continue;
            }
            let record = self.state.records.entry(id.clone()).or_default();
            if record.disabled {
                continue;
            }
            let next_at = record
                .last_started
                .map(|at| at.saturating_add(spec.interval_seconds))
                .unwrap_or(now);
            if now >= next_at {
                record.last_started = Some(now);
                self.running.insert(id);
                due.push(DueCommand {
                    extension: spec.extension.clone(),
                    command: spec.command.clone(),
                    interval_seconds: spec.interval_seconds,
                    scheduled_at: now,
                });
            }
        }
        if !due.is_empty() {
            self.persist_unlocked()?;
        }
        Ok(due)
    }

    pub fn finish(&mut self, extension: &str, command: &str, finished: SystemTime) -> Result<()> {
        let id = key(extension, command);
        self.running.remove(&id);
        if let Some(record) = self.state.records.get_mut(&id) {
            record.last_finished = Some(finished.duration_since(UNIX_EPOCH)?.as_secs());
        }
        self.persist()
    }

    fn persist(&self) -> Result<()> {
        let _lock = FileLock::acquire(&self.path)?;
        self.persist_unlocked()
    }

    fn persist_unlocked(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = self.path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(&self.state)?)?;
        fs::rename(temporary, &self.path)?;
        Ok(())
    }
}

struct FileLock {
    path: PathBuf,
}

impl FileLock {
    fn acquire(path: &Path) -> Result<Self> {
        let lock_path = path.with_extension("lock");
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent)?;
        }
        for _ in 0..50 {
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(_) => return Ok(Self { path: lock_path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(error) => return Err(error.into()),
            }
        }
        anyhow::bail!("schedule state lock timeout: {}", lock_path.display())
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn key(extension: &str, command: &str) -> String {
    format!("{extension}\0{command}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn spec(enabled: bool) -> CommandSpec {
        CommandSpec {
            extension: "notes".into(),
            command: "sync".into(),
            interval_seconds: 60,
            enabled,
            disabled_by_default: false,
        }
    }

    #[test]
    fn reconstructs_catalog_and_preserves_timestamp() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("schedule.json");
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        let mut catalog = ScheduleCatalog::load(&path)?;
        catalog.reconcile([spec(true)])?;
        assert_eq!(catalog.claim_due(&[spec(true)], now)?.len(), 1);
        catalog.finish("notes", "sync", now + Duration::from_secs(4))?;
        drop(catalog);
        let mut rebuilt = ScheduleCatalog::load(&path)?;
        rebuilt.reconcile([spec(true)])?;
        assert!(rebuilt
            .claim_due(&[spec(true)], now + Duration::from_secs(30))?
            .is_empty());
        assert_eq!(
            rebuilt
                .claim_due(&[spec(true)], now + Duration::from_secs(60))?
                .len(),
            1
        );
        Ok(())
    }

    #[test]
    fn prevents_overlap_and_enforces_minimum() -> Result<()> {
        let dir = tempdir()?;
        let mut catalog = ScheduleCatalog::load(dir.path().join("schedule.json"))?;
        assert!(catalog
            .reconcile([CommandSpec {
                interval_seconds: 1,
                ..spec(true)
            }])
            .is_err());
        catalog.reconcile([spec(true)])?;
        let now = UNIX_EPOCH + Duration::from_secs(5_000);
        assert_eq!(catalog.claim_due(&[spec(true)], now)?.len(), 1);
        assert!(catalog
            .claim_due(&[spec(true)], now + Duration::from_secs(60))?
            .is_empty());
        catalog.finish("notes", "sync", now + Duration::from_secs(61))?;
        assert_eq!(
            catalog
                .claim_due(&[spec(true)], now + Duration::from_secs(61))?
                .len(),
            1
        );
        Ok(())
    }

    #[test]
    fn disabled_state_is_respected_without_account() -> Result<()> {
        let dir = tempdir()?;
        let mut catalog = ScheduleCatalog::load(dir.path().join("schedule.json"))?;
        catalog.reconcile([spec(false)])?;
        assert!(catalog
            .claim_due(&[spec(false)], UNIX_EPOCH + Duration::from_secs(100))?
            .is_empty());
        Ok(())
    }

    #[test]
    fn disabled_by_default_is_install_only_and_user_choice_survives_reconcile() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("schedule.json");
        let mut catalog = ScheduleCatalog::load(&path)?;
        let mut first = spec(true);
        first.disabled_by_default = true;
        catalog.reconcile([first.clone()])?;
        assert!(catalog
            .claim_due(
                std::slice::from_ref(&first),
                UNIX_EPOCH + Duration::from_secs(100)
            )?
            .is_empty());
        catalog.set_enabled("notes", "sync", true)?;
        catalog.reconcile([first.clone()])?;
        assert_eq!(
            catalog
                .claim_due(&[first], UNIX_EPOCH + Duration::from_secs(100))?
                .len(),
            1
        );
        drop(catalog);
        let mut rebuilt = ScheduleCatalog::load(&path)?;
        let mut after_restart = spec(true);
        after_restart.disabled_by_default = true;
        rebuilt.reconcile([after_restart.clone()])?;
        assert!(rebuilt
            .claim_due(&[after_restart], UNIX_EPOCH + Duration::from_secs(100))?
            .is_empty());
        Ok(())
    }

    #[test]
    fn refresh_imports_external_enable_choice_without_dropping_claims() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("schedule.json");
        let mut scheduler = ScheduleCatalog::load(&path)?;
        scheduler.reconcile([spec(true)])?;
        let mut cli = ScheduleCatalog::load(&path)?;
        cli.set_enabled("notes", "sync", false)?;
        scheduler.refresh_from_disk()?;
        assert!(scheduler
            .claim_due(&[spec(true)], UNIX_EPOCH + Duration::from_secs(100))?
            .is_empty());
        Ok(())
    }

    #[test]
    fn empty_sync_and_reconcile_skip_lock_and_file_creation_when_missing() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("schedule.json");
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        let mut catalog = ScheduleCatalog::load(&path)?;
        assert!(catalog.sync_and_claim(&[], now)?.is_empty());
        catalog.reconcile([])?;
        assert!(!path.exists(), "empty schedule must not create state file");
        assert!(
            !path.with_extension("lock").exists(),
            "empty schedule must not create lock file"
        );
        assert!(
            !path.with_extension("tmp").exists(),
            "empty schedule must not create temp file"
        );
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn unchanged_reconcile_and_sync_avoid_rewriting_schedule_file() -> Result<()> {
        use std::os::unix::fs::MetadataExt;

        let dir = tempdir()?;
        let path = dir.path().join("schedule.json");
        let now = UNIX_EPOCH + Duration::from_secs(2_000);
        let specs = [spec(true)];
        let mut catalog = ScheduleCatalog::load(&path)?;
        assert_eq!(catalog.sync_and_claim(&specs, now)?.len(), 1);
        catalog.finish("notes", "sync", now + Duration::from_secs(2))?;
        let inode_before = fs::metadata(&path)?.ino();

        // Repeated reconcile and non-due sync ticks must not rewrite/rename the file.
        catalog.reconcile(specs.clone())?;
        assert!(catalog
            .sync_and_claim(&specs, now + Duration::from_secs(30))?
            .is_empty());
        assert_eq!(
            fs::metadata(&path)?.ino(),
            inode_before,
            "unchanged schedule tick should not rewrite/rename schedule file"
        );

        // Once the interval elapses, claiming due work does persist (new atomic rename inode).
        assert_eq!(
            catalog
                .sync_and_claim(&specs, now + Duration::from_secs(60))?
                .len(),
            1
        );
        assert_ne!(fs::metadata(&path)?.ino(), inode_before);
        Ok(())
    }
}
