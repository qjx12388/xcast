use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use xcast_core::Store;

fn helper_path(data: &Path) -> Result<PathBuf> {
    if let Some(path) = crate::extension::bundled_helper("xcast-text-expander") {
        return Ok(path);
    }
    use sha2::{Digest, Sha256};
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/xcast-text-expander"));
    let directory = data.join("helpers");
    std::fs::create_dir_all(&directory)?;
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
    let path = directory.join(format!("text-expander-{:x}", Sha256::digest(bytes)));
    if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
        let temporary = directory.join(format!(".expander-{}", uuid::Uuid::new_v4()));
        std::fs::write(&temporary, bytes)?;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o700))?;
        std::fs::rename(temporary, &path)?;
    }
    Ok(path)
}

pub fn permissions(data: &Path) -> Result<Value> {
    let result = Command::new(helper_path(data)?)
        .arg("--permissions")
        .output()?;
    if !result.status.success() {
        bail!("text expansion permission check failed");
    }
    Ok(serde_json::from_slice(&result.stdout)?)
}

pub fn request_permissions(data: &Path) -> Result<()> {
    // Explicit in-app action, only after the user has configured a keyword.
    // Do not block GPUI while macOS presents its permission dialog.
    let mut child = Command::new(helper_path(data)?)
        .arg("--request-permissions")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[derive(Default)]
pub struct Expander {
    child: Option<Child>,
    reader: Option<std::thread::JoinHandle<()>>,
    events: Option<mpsc::Receiver<String>>,
    config: Option<Value>,
    retry_at: Option<Instant>,
    permission_blocked: bool,
    pub status: String,
}

impl Expander {
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            let _ = child.kill();
            let _ = child.wait();
        }
        self.events = None;
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }

    pub fn retry(&mut self) {
        self.stop();
        self.config = None;
        self.permission_blocked = false;
        self.retry_at = None;
    }

    /// Reconcile local database changes, including edits made by CLI or sync.
    pub fn sync(&mut self, store: &Store, data: &Path) -> Result<bool> {
        match self.reconcile(store, data) {
            Ok(changed) => Ok(changed),
            Err(error) => {
                // Never leave the previous keyword map observing input after a
                // failed reload, including unreadable or oversized settings.
                self.stop();
                self.config = None;
                self.status = format!("Text Expansion stopped: {error}");
                Err(error)
            }
        }
    }

    fn reconcile(&mut self, store: &Store, data: &Path) -> Result<bool> {
        let before = self.status.clone();
        let settings = store.text_expansion_settings()?;
        // Pausing must not depend on whether the keyword map can be loaded.
        if !settings.enabled {
            self.stop();
            self.config = None;
            self.status = "Text Expansion paused".into();
            return Ok(before != self.status);
        }
        let snippets = store.snippet_expansions()?;
        let next = json!({"enabled":settings.enabled,"excluded_apps":settings.excluded_apps,"snippets":snippets});
        let changed = self.config.as_ref() != Some(&next);
        if changed {
            self.permission_blocked = false;
            self.retry_at = None;
        }
        if snippets.is_empty() {
            self.stop();
            self.config = Some(next);
            self.status = "Assign a snippet keyword (⌘K) before enabling expansion".into();
            return Ok(before != self.status);
        }
        let mut bytes = serde_json::to_vec(&next)?;
        if bytes.len() > 8 * 1_048_576 {
            self.stop();
            bail!("text expansion configuration exceeds 8 MiB");
        }
        bytes.push(b'\n');
        if let Some(events) = &self.events {
            while let Ok(message) = events.try_recv() {
                self.status = message;
            }
        }
        if let Some(child) = &mut self.child {
            if let Some(exit) = child.try_wait()? {
                self.permission_blocked = exit.code() == Some(2);
                self.stop();
                self.retry_at = Some(Instant::now() + Duration::from_secs(2));
                if self.permission_blocked {
                    self.status = "Text Expansion needs Accessibility and Input Monitoring. Grant access, then click Enable / retry.".into();
                } else {
                    self.status = "Text Expansion helper stopped; restarting…".into();
                }
            }
        }
        if self.child.is_none()
            && !self.permission_blocked
            && self.retry_at.is_none_or(|t| Instant::now() >= t)
        {
            let mut child = Command::new(helper_path(data)?)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let stdout = child.stdout.take().context("text expander stdout")?;
            let (sender, events) = mpsc::sync_channel(8);
            self.reader = Some(std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if let Ok(value) = serde_json::from_str::<Value>(&line) {
                        if let Some(status) = value["status"].as_str() {
                            // stop() joins this reader; a full status queue must
                            // never hold the reader alive during Pause/shutdown.
                            if matches!(
                                sender.try_send(status.to_owned()),
                                Err(mpsc::TrySendError::Disconnected(_))
                            ) {
                                break;
                            }
                        }
                    }
                }
            }));
            self.events = Some(events);
            self.child = Some(child);
            self.status = "Starting Text Expansion…".into();
        }
        if changed || self.config.is_none() || self.status == "Starting Text Expansion…" {
            if let Some(child) = &mut self.child {
                child
                    .stdin
                    .as_mut()
                    .context("text expander stdin")?
                    .write_all(&bytes)?;
            }
        }
        self.config = Some(next);
        Ok(before != self.status)
    }
}
impl Drop for Expander {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_keyword_matcher_handles_boundaries_and_unicode() {
        let dir =
            std::env::temp_dir().join(format!("xcast-expander-test-{}", uuid::Uuid::new_v4()));
        let output = Command::new(helper_path(&dir).unwrap())
            .arg("--self-test")
            .output()
            .unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("PASS:"));
    }
    #[test]
    fn no_helper_without_opt_in_and_keyword() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut expander = Expander::default();
        expander
            .sync(&store, Path::new("/nonexistent-unused"))
            .unwrap();
        assert!(expander.child.is_none());
        let settings = xcast_core::TextExpansionSettings {
            enabled: true,
            ..Default::default()
        };
        store.set_text_expansion_settings(&settings).unwrap();
        expander
            .sync(&store, Path::new("/nonexistent-unused"))
            .unwrap();
        assert!(expander.child.is_none());
        assert!(expander.status.contains("keyword"));
    }

    #[test]
    fn invalid_reload_stops_old_helper_and_pause_does_not_load_invalid_keywords() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        for i in 0..1001 {
            let id = format!("snippet:s{i}");
            store
                .upsert(&xcast_core::Entry {
                    id: id.clone(),
                    kind: xcast_core::EntryKind::Snippet,
                    title: id.clone(),
                    subtitle: String::new(),
                    target: "hello".into(),
                })
                .unwrap();
            store.set_snippet_keyword(&id, &format!(";{i}")).unwrap();
        }
        let mut settings = xcast_core::TextExpansionSettings {
            enabled: true,
            ..Default::default()
        };
        store.set_text_expansion_settings(&settings).unwrap();
        // A pipe-fed stand-in exercises lifecycle cleanup without TCC grants or
        // starting a global input observer in a unit test.
        let child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut expander = Expander::default();
        expander.child = Some(child);
        assert!(expander
            .sync(&store, Path::new("/nonexistent-unused"))
            .is_err());
        assert!(expander.child.is_none());
        assert!(expander.status.starts_with("Text Expansion stopped:"));
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1);

        let child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        expander.child = Some(child);
        settings.enabled = false;
        store.set_text_expansion_settings(&settings).unwrap();
        expander
            .sync(&store, Path::new("/nonexistent-unused"))
            .unwrap();
        assert!(expander.child.is_none());
        assert_eq!(expander.status, "Text Expansion paused");
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1);
    }
}
