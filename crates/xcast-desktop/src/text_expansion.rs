use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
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

#[cfg(target_os = "macos")]
fn passive_accessibility_granted() -> bool {
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightListenEventAccess() -> bool;
    }
    // Strictly passive TCC queries: never prompt or open System Settings dialogs.
    unsafe { AXIsProcessTrusted() != 0 && CGPreflightListenEventAccess() }
}

#[cfg(not(target_os = "macos"))]
fn passive_accessibility_granted() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    ino: u64,
    len: u64,
    mtime_sec: i64,
    mtime_nsec: i64,
    ctime_sec: i64,
    ctime_nsec: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DbStamp {
    main: FileStamp,
    wal: Option<FileStamp>,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some(FileStamp {
        ino: meta.ino(),
        len: meta.len(),
        mtime_sec: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        ctime_sec: meta.ctime(),
        ctime_nsec: meta.ctime_nsec(),
    })
}

fn db_stamp(data: &Path) -> Option<DbStamp> {
    let main = file_stamp(&data.join("xcast.sqlite"))?;
    let wal = file_stamp(&data.join("xcast.sqlite-wal"));
    Some(DbStamp { main, wal })
}

#[derive(Default)]
pub struct Expander {
    child: Option<Child>,
    reader: Option<std::thread::JoinHandle<()>>,
    writer: Option<std::thread::JoinHandle<()>>,
    input: Option<mpsc::SyncSender<Vec<u8>>>,
    events: Option<mpsc::Receiver<Value>>,
    requests: VecDeque<Value>,
    config: Option<Value>,
    retry_at: Option<Instant>,
    permission_blocked: bool,
    dirty: bool,
    db_stamp: Option<DbStamp>,
    last_enabled: Option<bool>,
    last_has_snippets: bool,
    #[cfg(test)]
    serialize_count: usize,
    #[cfg(test)]
    db_query_count: usize,
    pub status: String,
}

impl Expander {
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            let _ = child.kill();
            let _ = child.wait();
        }
        self.input = None;
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        self.events = None;
        self.requests.clear();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }

    pub fn retry(&mut self) {
        self.stop();
        self.config = None;
        self.permission_blocked = false;
        self.retry_at = None;
        self.dirty = true;
        self.db_stamp = None;
        self.last_enabled = None;
        self.last_has_snippets = false;
    }

    /// Marks the cached database state dirty so the next `sync()` unconditionally
    /// reloads text expansion settings and snippets from SQLite.
    #[allow(dead_code)]
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Forces an immediate database reload and helper reconciliation regardless of
    /// file-stamp caching (for explicit local snippet/settings edits).
    #[allow(dead_code)]
    pub fn force_sync(&mut self, store: &Store, data: &Path) -> Result<bool> {
        self.dirty = true;
        self.sync(store, data)
    }

    fn serialize_config(&mut self, value: &Value) -> Result<Vec<u8>> {
        #[cfg(test)]
        {
            self.serialize_count += 1;
        }
        let mut bytes = serde_json::to_vec(value)?;
        if bytes.len() > 8 * 1_048_576 {
            self.stop();
            bail!("text expansion configuration exceeds 8 MiB");
        }
        bytes.push(b'\n');
        Ok(bytes)
    }

    #[allow(dead_code)]
    pub fn is_permission_blocked(&self) -> bool {
        self.permission_blocked
    }

    /// Passively checks whether Accessibility / Input Monitoring access is now granted
    /// via `AXIsProcessTrusted()` (never prompting or opening TCC dialogs). When access
    /// is newly granted while `permission_blocked`, clears the block so the daemon restarts
    /// automatically on the next reconcile cycle.
    #[allow(dead_code)]
    pub fn recheck_permission_passive(&mut self) -> bool {
        self.recheck_permission_passive_with(passive_accessibility_granted)
    }

    fn recheck_permission_passive_with(&mut self, check: impl FnOnce() -> bool) -> bool {
        if !self.permission_blocked {
            return false;
        }
        if check() {
            self.permission_blocked = false;
            self.retry_at = None;
            self.config = None;
            self.dirty = true;
            self.status = "Accessibility granted; restarting Text Expansion…".into();
            true
        } else {
            false
        }
    }

    pub fn take_requests(&mut self) -> Vec<Value> {
        self.collect_events();
        self.requests.drain(..).collect()
    }

    fn collect_events(&mut self) {
        if let Some(events) = &self.events {
            while let Ok(message) = events.try_recv() {
                if let Some(status) = message["status"].as_str() {
                    self.status = status.to_owned();
                }
                if message["request_id"].is_string() { self.requests.push_back(message); }
            }
        }
    }

    pub fn running(&self) -> bool { self.child.is_some() }

    pub fn respond(&mut self, id: &str, expansion: Option<&xcast_core::RenderedExpansion>) -> Result<()> {
        let response = match expansion {
            Some(expansion) => json!({"request_id":id,"text":expansion.text,"cursor_utf16":expansion.cursor_utf16}),
            None => json!({"request_id":id,"cancel":true}),
        };
        let mut bytes = serde_json::to_vec(&response)?;
        bytes.push(b'\n');
        if let Err(error) = self.send_input(bytes) {
            self.stop();
            self.config = None;
            self.status = format!("Text Expansion stopped: {error}");
            return Err(error);
        }
        Ok(())
    }

    fn send_input(&mut self, bytes: Vec<u8>) -> Result<()> {
        if self.input.is_none() {
            let mut stdin = self.child.as_mut().context("text expansion helper stopped")?
                .stdin.take().context("text expander stdin")?;
            let (sender, receiver) = mpsc::sync_channel::<Vec<u8>>(8);
            self.writer = Some(std::thread::spawn(move || {
                while let Ok(bytes) = receiver.recv() {
                    if stdin.write_all(&bytes).is_err() { break; }
                }
            }));
            self.input = Some(sender);
        }
        self.input.as_ref().unwrap().try_send(bytes)
            .map_err(|error| anyhow::anyhow!("text expander input unavailable: {error}"))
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
                self.dirty = true;
                self.db_stamp = None;
                self.last_enabled = None;
                self.last_has_snippets = false;
                self.status = format!("Text Expansion stopped: {error}");
                Err(error)
            }
        }
    }

    fn reconcile(&mut self, store: &Store, data: &Path) -> Result<bool> {
        self.reconcile_with_permission_check(store, data, passive_accessibility_granted)
    }

    fn maintain_helper(
        &mut self,
        data: &Path,
        passive_permission_check: impl FnOnce() -> bool,
    ) -> Result<bool> {
        self.collect_events();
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
        if self.writer.as_ref().is_some_and(|writer| writer.is_finished()) {
            bail!("text expander input writer stopped");
        }
        if self.permission_blocked
            && self.retry_at.is_none_or(|t| Instant::now() >= t)
            && !self.recheck_permission_passive_with(passive_permission_check)
        {
            self.retry_at = Some(Instant::now() + Duration::from_secs(2));
        }
        let mut started = false;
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
            let (sender, events) = mpsc::channel();
            self.reader = Some(std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if let Ok(value) = serde_json::from_str::<Value>(&line) {
                        // Interactive requests must not be dropped like status updates.
                        if sender.send(value).is_err() { break; }
                    }
                }
            }));
            self.events = Some(events);
            self.child = Some(child);
            started = true;
            self.status = "Starting Text Expansion…".into();
        }
        Ok(started)
    }

    fn reconcile_with_permission_check(
        &mut self,
        store: &Store,
        data: &Path,
        passive_permission_check: impl FnOnce() -> bool,
    ) -> Result<bool> {
        let before = self.status.clone();
        let current_stamp = db_stamp(data);
        let can_skip_db_reload = !self.dirty
            && current_stamp.is_some()
            && current_stamp == self.db_stamp
            && self.last_enabled.is_some()
            && (!self.last_has_snippets || self.config.is_some());
        if can_skip_db_reload {
            if self.last_enabled == Some(false) || !self.last_has_snippets {
                return Ok(before != self.status);
            }
            let cached_config = self.config.clone();
            let started = self.maintain_helper(data, passive_permission_check)?;
            if started && self.child.is_some() {
                if let Some(config) = self.config.clone().or(cached_config) {
                    let bytes = self.serialize_config(&config)?;
                    self.send_input(bytes)?;
                    self.config = Some(config);
                    self.dirty = false;
                }
            }
            return Ok(before != self.status);
        }

        #[cfg(test)]
        {
            self.db_query_count += 1;
        }
        let settings = store.text_expansion_settings()?;
        // Pausing must not depend on whether the keyword map can be loaded.
        if !settings.enabled {
            self.stop();
            self.config = None;
            self.permission_blocked = false;
            self.retry_at = None;
            self.dirty = false;
            self.db_stamp = current_stamp;
            self.last_enabled = Some(false);
            self.last_has_snippets = false;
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
            self.dirty = false;
            self.db_stamp = current_stamp;
            self.last_enabled = Some(true);
            self.last_has_snippets = false;
            self.status = "Assign a snippet keyword (⌘⇧K) before enabling expansion".into();
            return Ok(before != self.status);
        }
        // Only serialize & check the 8 MiB limit when the configuration actually changed
        // or hasn't been validated yet; unchanged steady-state ticks skip serialization.
        let mut pending_bytes = if changed || self.config.is_none() {
            Some(self.serialize_config(&next)?)
        } else {
            None
        };
        let started = self.maintain_helper(data, passive_permission_check)?;
        if (changed || self.config.is_none() || started) && self.child.is_some() {
            let bytes = match pending_bytes.take() {
                Some(bytes) => bytes,
                None => self.serialize_config(&next)?,
            };
            self.send_input(bytes)?;
        }
        self.config = Some(next);
        self.dirty = false;
        self.db_stamp = current_stamp;
        self.last_enabled = Some(true);
        self.last_has_snippets = true;
        Ok(before != self.status)
    }
}

pub fn render_prepared(template: &xcast_core::PreparedSnippet, values: &[String], copy: bool) -> Result<String> {
    render_prepared_with_context(template, values, copy, xcast_core::SnippetClock::capture, read_clipboard)
}

pub fn render_positioned(template: &xcast_core::PreparedSnippet, values: &[String]) -> Result<xcast_core::RenderedExpansion> {
    render_positioned_with_context(template, values, xcast_core::SnippetClock::capture, read_clipboard)
}

fn render_positioned_with_context(
    template: &xcast_core::PreparedSnippet, values: &[String],
    clock: impl FnOnce() -> Result<xcast_core::SnippetClock>, clipboard: impl FnOnce() -> Result<String>,
) -> Result<xcast_core::RenderedExpansion> {
    template.preflight_snippet(values)?;
    let clock = if template.uses_clock()? { Some(clock()?) } else { None };
    let clipboard = if template.uses_clipboard()? { Some(clipboard()?) } else { None };
    match clock.as_ref() {
        Some(clock) => template.render_expansion_positioned_with_clock(values, clock, clipboard.as_deref()),
        None => template.render_expansion_positioned(values, "", "", clipboard.as_deref()),
    }
}

pub fn render_quicklink(template: &xcast_core::PreparedSnippet, values: &[String], selection: Option<&str>) -> Result<String> {
    render_quicklink_with_context(template, values, selection, xcast_core::SnippetClock::capture, read_clipboard)
}

fn read_clipboard() -> Result<String> {
    Ok(crate::clipboard::request(&json!({"method":"read_text","respect_privacy":true}))?
        ["text"].as_str().context("clipboard text unavailable")?.to_owned())
}

fn render_quicklink_with_context(
    template: &xcast_core::PreparedSnippet, values: &[String], selection: Option<&str>,
    clock: impl FnOnce() -> Result<xcast_core::SnippetClock>, clipboard: impl FnOnce() -> Result<String>,
) -> Result<String> {
    template.preflight_quicklink(values)?;
    if template.uses_selection()? {
        let selection = selection.filter(|value| !value.is_empty()).context("selected text is unavailable")?;
        if selection.len() > 1024 * 1024 { bail!("selected text exceeds 1 MiB"); }
    }
    let clock = if template.uses_clock()? { Some(clock()?) } else { None };
    let clipboard = if template.uses_clipboard()? { Some(clipboard()?) } else { None };
    match clock.as_ref() {
        Some(clock) => template.render_quicklink_with_clock_and_selection(values, clock, clipboard.as_deref(), selection),
        None => template.render_quicklink_with_selection(values, "", "", clipboard.as_deref(), selection),
    }
}

fn render_prepared_with_context(
    template: &xcast_core::PreparedSnippet, values: &[String], copy: bool,
    clock: impl FnOnce() -> Result<xcast_core::SnippetClock>, clipboard: impl FnOnce() -> Result<String>,
) -> Result<String> {
    template.preflight_snippet(values)?;
    let clock = if template.uses_clock()? { Some(clock()?) } else { None };
    let clipboard = if template.uses_clipboard()? {
        Some(clipboard()?)
    } else { None };
    match (copy, clock.as_ref()) {
        (true, Some(clock)) => template.render_copy_with_clock(values, clock, clipboard.as_deref()),
        (false, Some(clock)) => template.render_expansion_with_clock(values, clock, clipboard.as_deref()),
        (true, None) => template.render_copy(values, "", "", clipboard.as_deref()),
        (false, None) => template.render_expansion(values, "", "", clipboard.as_deref()),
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
    fn rendered(text: &str, cursor_utf16: Option<usize>) -> xcast_core::RenderedExpansion {
        xcast_core::RenderedExpansion { text: text.to_owned(), cursor_utf16 }
    }
    #[test]
    fn positioned_expansion_preserves_utf16_cursor_and_lazy_context() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let prepared = store.prepare_snippet("A🌍{cursor}B").unwrap();
        let result = render_positioned_with_context(&prepared, &[], || panic!("clock is lazy"), || panic!("clipboard is lazy")).unwrap();
        assert_eq!(result.text, "A🌍B");
        assert_eq!(result.cursor_utf16, Some(3));
    }

    #[test]
    fn snippet_preflight_rejects_invalid_values_before_context_reads() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let prepared = store.prepare_snippet(r#"{date} {clipboard} {argument options="tea,coffee"}"#).unwrap();
        for values in [vec![], vec![String::new()], vec!["invalid".into()], vec!["x".repeat(1_048_577)]] {
            assert!(render_positioned_with_context(&prepared, &values, || panic!("invalid value must not read clock"), || panic!("invalid value must not read clipboard")).is_err());
            assert!(render_prepared_with_context(&prepared, &values, true, || panic!("invalid value must not read clock"), || panic!("invalid value must not read clipboard")).is_err());
        }
    }
    #[test]
    fn quicklink_snapshot_uses_shared_context_and_encodes_reference_once() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "child".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Child".into(), subtitle: String::new(), target: r#"{date format="yyyy"}/{clipboard}/{argument name="query"}"#.into() };
        store.upsert(&child).unwrap();
        let prepared = store.prepare_snippet(r#"https://example.com/?root={date format="yyyy"}&child={snippet name="Child"}"#).unwrap();
        assert_eq!(prepared.quicklink_arguments().unwrap().len(), 1);
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        let clock_reads = std::cell::Cell::new(0);
        let clipboard_reads = std::cell::Cell::new(0);
        let result = render_quicklink_with_context(&prepared, &["tea & 🍵".into()], None, || {
            clock_reads.set(clock_reads.get() + 1);
            xcast_core::SnippetClock::from_rfc3339("2022-06-14T13:44:00Z", "UTC", "en-US")
        }, || {
            clipboard_reads.set(clipboard_reads.get() + 1);
            Ok("a/b".into())
        }).unwrap();
        assert_eq!(result, "https://example.com/?root=2022&child=2022%2Fa%2Fb%2Ftea%20%26%20%F0%9F%8D%B5");
        assert_eq!((clock_reads.get(), clipboard_reads.get()), (1, 1));
    }

    #[test]
    fn quicklink_context_is_lazy_and_errors_before_clipboard_access() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let literal = store.prepare_snippet("https://example.com/").unwrap();
        assert_eq!(render_quicklink_with_context(&literal, &[], None, || panic!("clock"), || panic!("clipboard")).unwrap(), "https://example.com/");
        let prepared = store.prepare_snippet("https://example.com/{argument}/{date}/{clipboard}").unwrap();
        assert!(render_quicklink_with_context(&prepared, &[], None, || panic!("clock"), || panic!("clipboard")).is_err());
        let oversized = store.prepare_snippet("https://example.com/{argument | uppercase}/{clipboard}").unwrap();
        assert!(render_quicklink_with_context(&oversized, &["x".repeat(1024 * 1024 + 1)], None, || panic!("clock"), || panic!("clipboard")).is_err());
        let options = store.prepare_snippet(r#"https://example.com/{argument options="one,two"}/{date}/{clipboard}"#).unwrap();
        assert!(render_quicklink_with_context(&options, &["invalid".into()], None, || panic!("clock"), || panic!("clipboard")).is_err());
        assert!(render_quicklink_with_context(&prepared, &["ok".into()], None, || bail!("clock unavailable"), || panic!("clipboard"))
            .unwrap_err().to_string().contains("clock unavailable"));
        assert!(render_quicklink_with_context(&prepared, &["ok".into()], None, ||
            xcast_core::SnippetClock::from_rfc3339("2022-06-14T13:44:00Z", "UTC", "en-US"), || bail!("clipboard unavailable"))
            .unwrap_err().to_string().contains("clipboard unavailable"));
    }

    #[test]
    fn quicklink_selection_is_literal_encoded_and_validated_before_context_reads() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let prepared = store.prepare_snippet("https://example.com/{selection}/{date}/{clipboard}").unwrap();
        for selection in [None, Some(""), Some("x".repeat(1024 * 1024 + 1).as_str())] {
            assert!(render_quicklink_with_context(&prepared, &[], selection, || panic!("clock"), || panic!("clipboard")).is_err());
        }
        let result = render_quicklink_with_context(&prepared, &[], Some("a & {clipboard} 🍵"), ||
            xcast_core::SnippetClock::from_rfc3339("2022-06-14T13:44:00Z", "UTC", "en-US"), || Ok("clip".into())).unwrap();
        assert!(result.starts_with("https://example.com/a%20%26%20%7Bclipboard%7D%20%F0%9F%8D%B5/"));
        assert!(result.ends_with("/clip"));
        let literal = store.prepare_snippet("https://example.com/{selection}").unwrap();
        assert_eq!(render_quicklink_with_context(&literal, &[], Some("a/b"), || panic!("clock"), || panic!("clipboard")).unwrap(), "https://example.com/a%2Fb");
    }

    #[test]
    fn render_copy_keeps_modified_argument_defaults_literal() {
        let template = r#"{argument name="a" default="{clipboard | trim}" | uppercase}"#;
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        assert_eq!(render_prepared(&store.prepare_snippet(template).unwrap(), &[String::new()], true).unwrap(), "{CLIPBOARD | TRIM}");
        assert_eq!(render_prepared(&store.prepare_snippet("{argument | trim | uppercase}").unwrap(), &[" {clipboard} ".into()], true).unwrap(), "{CLIPBOARD}");
    }
    #[test]
    fn prepared_copy_retains_reference_plan_without_context_access() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "child".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Child".into(), subtitle: String::new(), target: "{argument default=\"{clipboard}\"}".into() };
        store.upsert(&child).unwrap();
        let prepared = store.prepare_snippet("{snippet name=\"Child\" | uppercase}").unwrap();
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        assert_eq!(render_prepared(&prepared, &[String::new()], true).unwrap(), "{CLIPBOARD}");
    }
    #[test]
    fn prepared_format_clock_is_lazy_and_shared_by_copy_and_keyword() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "clock".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Clock".into(), subtitle: String::new(),
            target: r#"{date format="yyyy-MM-dd HH:mm:ss.SSS XXX"} {time format="qqqq" offset="+3M"} {argument default="{clipboard}"}"#.into() };
        store.upsert(&child).unwrap();
        let parent = xcast_core::Entry { id: "parent".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Parent".into(), subtitle: String::new(), target: r#"{snippet name="Clock" | json-stringify}"#.into() };
        store.upsert(&parent).unwrap();
        store.set_snippet_keyword("parent", ";clock").unwrap();
        let records = store.snippet_expansions().unwrap();
        let record = records.iter().find(|record| record.keyword == ";clock").unwrap();
        let prepared = record.prepared.as_ref().unwrap();
        assert!(record.requires_render);
        let fixed = || xcast_core::SnippetClock::from_rfc3339("2024-01-31T23:45:12.345Z", "America/Los_Angeles", "en-US");
        for copy in [true, false] {
            assert_eq!(render_prepared_with_context(prepared, &[String::new()], copy, fixed, || panic!("literal clipboard must not be read")).unwrap(),
                "\"2024-01-31 15:45:12.345 -08:00 2nd quarter {clipboard}\"");
        }
        assert!(render_prepared_with_context(prepared, &[String::new()], true, || bail!("clock unavailable"), || panic!("clipboard"))
            .unwrap_err().to_string().contains("clock unavailable"));
        let literal = store.prepare_snippet(r#"{argument default="{date format='yyyy'} {clipboard}"}"#).unwrap();
        assert_eq!(render_prepared_with_context(&literal, &[String::new()], true, || panic!("literal clock"), || panic!("literal clipboard")).unwrap(), "{date format='yyyy'} {clipboard}");
        child.target = r#"{date format="yyyy"}"#.into();
        store.upsert(&child).unwrap();
        assert_ne!(record.revision, store.snippet_expansions().unwrap()[0].revision);
        assert_eq!(render_prepared_with_context(prepared, &[String::new()], true, fixed, || panic!("clipboard")).unwrap(),
            "\"2024-01-31 15:45:12.345 -08:00 2nd quarter {clipboard}\"");
    }
    #[test]
    fn keyword_snapshot_preserves_date_offsets_and_reference_modifiers() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "clock".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Clock".into(), subtitle: String::new(),
            target: r#"{date offset="+1M"} {time offset="+30m"}"#.into() };
        store.upsert(&child).unwrap();
        let parent = xcast_core::Entry { id: "parent".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Parent".into(), subtitle: String::new(),
            target: r#"{snippet name="Clock" | json-stringify}"#.into() };
        store.upsert(&parent).unwrap();
        store.set_snippet_keyword("parent", ";clock").unwrap();
        let records = store.snippet_expansions().unwrap();
        let record = records.iter().find(|record| record.keyword == ";clock").unwrap();
        assert!(record.requires_render);
        let prepared = record.prepared.as_ref().unwrap();
        assert!(prepared.uses_clock().unwrap());
        assert!(!prepared.uses_clipboard().unwrap());
        assert_eq!(prepared.render_expansion(&[], "2024-01-31", "23:45:00", None).unwrap(), "\"2024-02-29 00:15:00\"");
        child.target = r#"{date offset="+2M"} {time offset="+30m"}"#.into();
        store.upsert(&child).unwrap();
        let updated = store.snippet_expansions().unwrap();
        assert_ne!(record.revision, updated[0].revision);
        assert_eq!(prepared.render_expansion(&[], "2024-01-31", "23:45:00", None).unwrap(), "\"2024-02-29 00:15:00\"");
    }
    #[test]
    fn interactive_requests_are_not_lost_and_replies_are_framed() {
        let (sender, events) = mpsc::channel();
        let mut expander = Expander::default();
        expander.events = Some(events);
        sender.send(json!({"status":"active"})).unwrap();
        for n in 0..12 {
            sender.send(json!({"request_id":n.to_string(),"template":"{clipboard}"})).unwrap();
        }
        let requests = expander.take_requests();
        assert_eq!(requests.len(), 12);
        assert_eq!(requests[11]["request_id"], "11");
        assert_eq!(expander.status, "active");
        assert!(expander.take_requests().is_empty());
        let mut child = Command::new("/bin/cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        expander.child = Some(child);
        expander.respond("first", Some(&rendered("hello\n🌍世界", Some(8)))).unwrap();
        expander.respond("second", None).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), json!({"request_id":"first","text":"hello\n🌍世界","cursor_utf16":8}));
        line.clear();
        output.read_line(&mut line).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), json!({"request_id":"second","cancel":true}));
    }

    #[test]
    fn response_does_not_block_when_helper_does_not_read() {
        let child = Command::new("/bin/sleep").arg("30").stdin(Stdio::piped()).spawn().unwrap();
        let pid = child.id();
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut expander = Expander::default();
            expander.child = Some(child);
            let result = expander.respond("blocked", Some(&rendered(&"x".repeat(1_048_576), None)));
            sender.send(result.is_ok()).unwrap();
        });
        let result = receiver.recv_timeout(Duration::from_secs(5));
        let _ = Command::new("/bin/kill").args(["-KILL", &pid.to_string()]).stderr(Stdio::null()).status();
        thread.join().unwrap();
        assert!(matches!(result, Ok(true)), "respond failed or blocked on a full helper pipe");
    }

    #[test]
    fn full_input_queue_stops_the_unresponsive_helper() {
        let mut expander = Expander::default();
        expander.child = Some(Command::new("/bin/sleep").arg("30").stdin(Stdio::piped()).spawn().unwrap());
        expander.config = Some(json!({"enabled": true}));
        let start = Instant::now();
        let payload = "x".repeat(1_048_576);
        assert!((0..12).any(|_| expander.respond("queued", Some(&rendered(&payload, None))).is_err()));
        assert!(!expander.running() && expander.config.is_none());
        assert!(start.elapsed() < Duration::from_secs(10), "elapsed: {:?}", start.elapsed());
    }

    #[test]
    fn writer_preserves_large_frames_and_reports_closed_pipe() {
        let mut child = Command::new("/bin/cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut expander = Expander::default();
        expander.child = Some(child);
        let payload = "x".repeat(1_048_576);
        expander.respond("large", Some(&rendered(&payload, None))).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["text"], payload);
        drop(output);
        expander.child.as_mut().unwrap().kill().unwrap();
        expander.child.as_mut().unwrap().wait().unwrap();
        expander.respond("closed", Some(&rendered("write", None))).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !expander.writer.as_ref().unwrap().is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(expander.writer.as_ref().unwrap().is_finished());
        assert!(expander.respond("after-error", None).is_err());
        assert!(!expander.running());
    }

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
    fn starting_reconcile_sends_only_changed_configuration() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store.upsert(&xcast_core::Entry {
            id: "snippet:fixture".into(), kind: xcast_core::EntryKind::Snippet,
            title: "fixture".into(), subtitle: String::new(), target: "fixture".into(),
        }).unwrap();
        store.set_snippet_keyword("snippet:fixture", ";fixture").unwrap();
        store.set_text_expansion_settings(&xcast_core::TextExpansionSettings {
            enabled: true, ..Default::default()
        }).unwrap();
        let mut child = Command::new("/bin/cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut expander = Expander::default();
        expander.child = Some(child);
        expander.status = "Starting Text Expansion…".into();
        expander.sync(&store, Path::new("/nonexistent-unused")).unwrap();
        expander.sync(&store, Path::new("/nonexistent-unused")).unwrap();
        store.set_snippet_keyword("snippet:fixture", ";changed").unwrap();
        expander.sync(&store, Path::new("/nonexistent-unused")).unwrap();
        drop(expander.input.take());
        expander.writer.take().unwrap().join().unwrap();
        let mut child = expander.child.take().unwrap();
        assert!(child.wait().unwrap().success());
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            if output.read_line(&mut line).unwrap() == 0 { break; }
            lines.push(line);
        }
        assert_eq!(lines.len(), 2, "one initial and one changed configuration");
        assert_ne!(lines[0], lines[1]);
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
    #[test]
    fn localized_dates_share_context_in_copy_and_keyword_snapshots() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "localized-clock".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Localized clock".into(), subtitle: String::new(),
            target: r#"{date locale="fr-FR" offset="+1d"}|{time locale="en-US-u-hc-h23"}|{day locale="en-US" offset="+1d"}|{datetime format="yyyy-MM-dd HH:mm" offset="+1d"}|{argument default="{clipboard}"}"#.into() };
        store.upsert(&child).unwrap();
        let parent = xcast_core::Entry {
            id: "localized-parent".into(),
            kind: xcast_core::EntryKind::Snippet,
            title: "Localized parent".into(),
            subtitle: String::new(),
            target: r#"{snippet name="Localized clock" | uppercase}"#.into(),
        };
        store.upsert(&parent).unwrap();
        store
            .set_snippet_keyword("localized-parent", ";localized")
            .unwrap();
        let records = store.snippet_expansions().unwrap();
        let prepared = records
            .iter()
            .find(|record| record.keyword == ";localized")
            .unwrap()
            .prepared
            .as_ref()
            .unwrap();
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        for copy in [true, false] {
            let mut calls = 0;
            let result = render_prepared_with_context(
                prepared,
                &[String::new()],
                copy,
                || {
                    calls += 1;
                    xcast_core::SnippetClock::from_rfc3339("2022-06-14T13:44:00Z", "UTC", "en-US")
                },
                || panic!("literal clipboard must not be read"),
            )
            .unwrap();
            assert_eq!(
                result,
                "15 JUIN 2022|13:44|WEDNESDAY|2022-06-15 13:44|{CLIPBOARD}"
            );
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn localized_dates_validate_before_clock_or_clipboard_access() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        for name in ["date", "time", "day", "datetime"] {
            let template = format!("{{{name}}}");
            let prepared = store.prepare_snippet(&template).unwrap();
            assert!(prepared.uses_clock().unwrap(), "{template}");
            let result = render_prepared_with_context(
                &prepared,
                &[],
                false,
                || bail!("clock requested"),
                || panic!("no clipboard token"),
            );
            assert!(
                result.unwrap_err().to_string().contains("clock requested"),
                "{template}"
            );
        }
        for template in [
            r#"{date locale="en_US"} {clipboard}"#,
            r#"{day locale="not_a_locale"} {clipboard}"#,
            r#"{datetime locale="fr-FR" format="yyyy"} {clipboard}"#,
            r#"{date} {day locale="not_a_locale"} {clipboard}"#,
        ] {
            let result = store.prepare_snippet(template).and_then(|prepared| {
                render_prepared_with_context(
                    &prepared,
                    &[],
                    false,
                    || panic!("invalid locale must fail before clock"),
                    || panic!("invalid locale must fail before clipboard"),
                )
            });
            assert!(result.is_err(), "{template}");
        }
        let literal = r#"{datetime locale="fr-FR"} {clipboard}"#;
        let prepared = store
            .prepare_snippet(r#"{argument default="{datetime locale=\"fr-FR\"} {clipboard}"}"#)
            .unwrap();
        assert_eq!(
            render_prepared_with_context(
                &prepared,
                &[String::new()],
                false,
                || panic!("literal clock"),
                || panic!("literal clipboard")
            )
            .unwrap(),
            literal
        );
        let prepared = store.prepare_snippet("{argument}").unwrap();
        assert_eq!(
            render_prepared_with_context(
                &prepared,
                &[literal.into()],
                true,
                || panic!("literal clock"),
                || panic!("literal clipboard")
            )
            .unwrap(),
            literal
        );
    }

    #[test]
    fn passive_permission_recheck_is_noop_when_not_blocked_and_clears_when_granted() {
        let mut expander = Expander::default();
        assert!(!expander.is_permission_blocked());
        assert!(!expander.recheck_permission_passive_with(|| {
            panic!("passive check must not run when permission is not blocked")
        }));

        expander.permission_blocked = true;
        expander.retry_at = Some(Instant::now() + Duration::from_secs(30));
        expander.config = Some(json!({"enabled": true}));
        expander.status = "Blocked".into();

        // Still denied: stays blocked without resetting retry_at/config.
        assert!(!expander.recheck_permission_passive_with(|| false));
        assert!(expander.is_permission_blocked());
        assert!(expander.retry_at.is_some());
        assert!(expander.config.is_some());
        assert_eq!(expander.status, "Blocked");

        // Granted: clears permission_blocked, retry_at, and config so next reconcile restarts helper.
        assert!(expander.recheck_permission_passive_with(|| true));
        assert!(!expander.is_permission_blocked());
        assert!(expander.retry_at.is_none());
        assert!(expander.config.is_none());
        assert!(expander.status.contains("restarting"));

        // Subsequent call after clearing is a no-op again.
        assert!(!expander.recheck_permission_passive_with(|| {
            panic!("must not recheck after block is cleared")
        }));
    }

    #[test]
    fn reconcile_keeps_blocked_on_exit_code_2_and_recovers_passively_without_prompting() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store
            .upsert(&xcast_core::Entry {
                id: "snippet:recheck".into(),
                kind: xcast_core::EntryKind::Snippet,
                title: "recheck".into(),
                subtitle: String::new(),
                target: "expanded".into(),
            })
            .unwrap();
        store
            .set_snippet_keyword("snippet:recheck", ";recheck")
            .unwrap();
        store
            .set_text_expansion_settings(&xcast_core::TextExpansionSettings {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let snippets = store.snippet_expansions().unwrap();
        let expected_cfg = json!({"enabled": true, "excluded_apps": Vec::<String>::new(), "snippets": snippets});

        // Simulate helper exiting with code 2 (missing Accessibility/Input Monitoring).
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 2"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }

        let mut expander = Expander::default();
        expander.config = Some(expected_cfg);
        expander.child = Some(child);

        // First reconcile observes exit code 2 -> sets permission_blocked + 2s backoff.
        let changed = expander
            .reconcile_with_permission_check(&store, Path::new("/nonexistent-unused"), || {
                panic!("must not recheck before backoff elapses")
            })
            .unwrap();
        assert!(changed);
        assert!(expander.is_permission_blocked());
        assert!(!expander.running());

        // Simulate backoff elapsed while still denied -> passive check returns false, stays blocked, never spawns.
        expander.retry_at = Some(Instant::now() - Duration::from_millis(10));
        let mut checks = 0;
        let _ = expander
            .reconcile_with_permission_check(&store, Path::new("/nonexistent-unused"), || {
                checks += 1;
                false
            })
            .unwrap();
        assert_eq!(checks, 1);
        assert!(expander.is_permission_blocked());
        assert!(!expander.running());
        assert!(expander.retry_at.is_some_and(|t| t > Instant::now()));

        // Simulate backoff elapsed after user grants access -> passive check clears block and attempts daemon restart.
        expander.retry_at = Some(Instant::now() - Duration::from_millis(10));
        let dir = std::env::temp_dir().join(format!("xcast-recheck-{}", uuid::Uuid::new_v4()));
        let res = expander.reconcile_with_permission_check(&store, &dir, || true);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(res.is_ok(), "expected clean daemon restart attempt: {res:?}");
        assert!(!expander.is_permission_blocked());
        // Helper was launched (either running or immediately exited with code 2 on hosts without TCC).
        assert!(expander.running() || expander.status.contains("Starting Text Expansion"));
        expander.stop();
    }

    #[test]
    fn unchanged_reconcile_skips_json_serialization_and_disk_db_recompiles() {
        // Part A: in-memory DB skips serde_json::to_vec when config is unchanged.
        let mem_store = Store::open(Path::new(":memory:")).unwrap();
        mem_store
            .upsert(&xcast_core::Entry {
                id: "snippet:mem".into(),
                kind: xcast_core::EntryKind::Snippet,
                title: "mem".into(),
                subtitle: String::new(),
                target: "expanded".into(),
            })
            .unwrap();
        mem_store.set_snippet_keyword("snippet:mem", ";mem").unwrap();
        mem_store
            .set_text_expansion_settings(&xcast_core::TextExpansionSettings {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let mut mem_expander = Expander::default();
        mem_expander.child = Some(
            Command::new("/bin/cat")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        mem_expander
            .sync(&mem_store, Path::new("/nonexistent-unused"))
            .unwrap();
        assert_eq!(mem_expander.serialize_count, 1);
        mem_expander
            .sync(&mem_store, Path::new("/nonexistent-unused"))
            .unwrap();
        assert_eq!(
            mem_expander.serialize_count, 1,
            "unchanged sync must not re-serialize config JSON"
        );
        mem_store
            .set_snippet_keyword("snippet:mem", ";mem2")
            .unwrap();
        mem_expander
            .sync(&mem_store, Path::new("/nonexistent-unused"))
            .unwrap();
        assert_eq!(mem_expander.serialize_count, 2);
        mem_expander.stop();

        // Part B: on-disk DB skips both SQLite snippet recompiles and JSON serialization when DB stamp is unchanged.
        let dir = tempfile::tempdir().unwrap();
        let disk_store = Store::open(&dir.path().join("xcast.sqlite")).unwrap();
        disk_store
            .upsert(&xcast_core::Entry {
                id: "snippet:disk".into(),
                kind: xcast_core::EntryKind::Snippet,
                title: "disk".into(),
                subtitle: String::new(),
                target: "hello world".into(),
            })
            .unwrap();
        disk_store
            .set_snippet_keyword("snippet:disk", ";disk")
            .unwrap();
        disk_store
            .set_text_expansion_settings(&xcast_core::TextExpansionSettings {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let mut disk_expander = Expander::default();
        disk_expander.child = Some(
            Command::new("/bin/cat")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        disk_expander.sync(&disk_store, dir.path()).unwrap();
        assert_eq!(disk_expander.db_query_count, 1);
        assert_eq!(disk_expander.serialize_count, 1);

        // Steady-state tick: DB files untouched -> skips both SQLite query and JSON serialization.
        disk_expander.sync(&disk_store, dir.path()).unwrap();
        assert_eq!(
            disk_expander.db_query_count, 1,
            "unchanged DB stamp must skip full snippet recompile"
        );
        assert_eq!(disk_expander.serialize_count, 1);

        // Explicit dirty trigger forces DB re-check, but still skips serialization if snippets unchanged.
        disk_expander.mark_dirty();
        disk_expander.sync(&disk_store, dir.path()).unwrap();
        assert_eq!(disk_expander.db_query_count, 2);
        assert_eq!(disk_expander.serialize_count, 1);

        // Unrelated non-snippet DB write updates DB stamp -> rechecks DB, skips serialization.
        disk_store
            .upsert(&xcast_core::Entry {
                id: "note:unrelated".into(),
                kind: xcast_core::EntryKind::Note,
                title: "unrelated".into(),
                subtitle: String::new(),
                target: "body".into(),
            })
            .unwrap();
        disk_expander.sync(&disk_store, dir.path()).unwrap();
        assert_eq!(disk_expander.db_query_count, 3);
        assert_eq!(disk_expander.serialize_count, 1);

        // Snippet keyword edit updates DB stamp -> rechecks DB and re-serializes changed config.
        disk_store
            .set_snippet_keyword("snippet:disk", ";disk2")
            .unwrap();
        disk_expander.sync(&disk_store, dir.path()).unwrap();
        assert_eq!(disk_expander.db_query_count, 4);
        assert_eq!(disk_expander.serialize_count, 2);
        disk_expander.stop();
    }
}
