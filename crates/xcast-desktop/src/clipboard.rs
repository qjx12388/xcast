use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};
use xcast_core::{ClipboardItem, Store};

// Captured immediately before the launcher takes focus. A zero value means
// there is no safe cross-application paste target; callers fail closed.
static PASTE_TARGET_PID: AtomicU32 = AtomicU32::new(0);

pub fn set_paste_target_pid(pid: Option<u32>) {
    PASTE_TARGET_PID.store(pid.unwrap_or(0), Ordering::SeqCst);
}

pub fn last_target_pid() -> Option<u32> {
    validate_paste_target(PASTE_TARGET_PID.load(Ordering::SeqCst)).ok()
}

pub fn request(request: &Value) -> Result<Value> {
    let encoded = serde_json::to_string(request)?;
    if encoded.len() > 1_048_576 {
        bail!("clipboard content exceeds 1 MiB");
    }
    // Clipboard contents must not appear in process arguments; stdin also avoids
    // the much smaller macOS per-argument limit for otherwise valid content.
    let mut child = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", include_str!("clipboard.jxa")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let written = child
        .stdin
        .take()
        .context("clipboard stdin")?
        .write_all(encoded.as_bytes());
    let output = child.wait_with_output()?;
    written?;
    if !output.status.success() {
        bail!(
            "clipboard operation failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    if output.stdout.len() > 1_048_576 {
        bail!("clipboard read exceeds 1 MiB");
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

pub fn require_paste_target() -> Result<u32> {
    validate_paste_target(PASTE_TARGET_PID.load(Ordering::SeqCst))
}

fn validate_paste_target(pid: u32) -> Result<u32> {
    if pid == 0 || pid == std::process::id() {
        bail!("clipboard paste target is unavailable; activate the target application first");
    }
    Ok(pid)
}

pub fn paste_to_captured_target(target_pid: u32) -> Result<()> {
    paste_to_target(target_pid)
}

/// Shared by the SDK and history UI. macOS restores the previous application on hide.
pub fn paste() -> Result<()> {
    let target_pid = PASTE_TARGET_PID.load(Ordering::SeqCst);
    if target_pid != 0 && target_pid != std::process::id() {
        return paste_to_target(target_pid);
    }
    // Clipboard history can be invoked without a launcher activation snapshot.
    // Preserve its legacy macOS focus handoff in that case.
    let script = "on run argv\ntell application \"System Events\"\nset visible of first application process whose unix id is (item 1 of argv as integer) to false\ndelay 0.2\nkeystroke \"v\" using command down\nend tell\nend run";
    let output = Command::new("/usr/bin/osascript").arg("-e").arg(script).arg(std::process::id().to_string()).output()?;
    if !output.status.success() { bail!("clipboard paste failed: {}", String::from_utf8_lossy(&output.stderr).trim()); }
    Ok(())
}

fn paste_to_target(target_pid: u32) -> Result<()> {
        let script = "on run argv\nset xcastPid to item 1 of argv as integer\nset targetPid to item 2 of argv as integer\nset failure to \"\"\ntell application \"System Events\"\nset xcastProcess to first application process whose unix id is xcastPid\ntry\nset targetProcess to first application process whose unix id is targetPid\nset visible of xcastProcess to false\ndelay 0.2\nset frontmost of targetProcess to true\ndelay 0.1\nif (frontmost of targetProcess) is false then error \"paste target could not be activated\"\nkeystroke \"v\" using command down\non error errMsg\nset failure to errMsg\nend try\nif failure is not \"\" then\nset visible of xcastProcess to true\nset frontmost of xcastProcess to true\nerror failure\nend if\nend tell\nend run";
        let output = Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(script)
            .arg(std::process::id().to_string())
            .arg(target_pid.to_string())
            .output()?;
        if !output.status.success() {
            bail!(
                "clipboard paste failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
}

/// Paste into the application that was active immediately before XCast.
///
/// The launcher must temporarily relinquish keyboard focus for macOS to route
/// Command-V to that application. Unlike `paste`, this restores and activates
/// XCast's launcher immediately afterwards, so `closeMainWindow: false` keeps
/// the command window available to the user. The clipboard payload itself is
/// never passed through process arguments.
pub fn paste_keep_open() -> Result<()> {
    let target_pid = PASTE_TARGET_PID.load(Ordering::SeqCst);
    if target_pid == 0 || target_pid == std::process::id() {
        bail!("clipboard paste target is unavailable; activate the target application first");
    }
    match paste_keep_open_to_captured_target(target_pid)? {
        None => Ok(()),
        Some(error) => bail!("Paste keystroke was sent, but the launcher could not be restored: {error}"),
    }
}

// Ok(Some(error)) means the keystroke was sent, but restoring the launcher failed.
pub fn paste_keep_open_to_captured_target(target_pid: u32) -> Result<Option<String>> {
    validate_paste_target(target_pid)?;
    let script = "on run argv\nset xcastPid to item 1 of argv as integer\nset targetPid to item 2 of argv as integer\nset failure to \"\"\nset restoreFailure to \"\"\ntell application \"System Events\"\nset xcastProcess to first application process whose unix id is xcastPid\ntry\nset targetProcess to first application process whose unix id is targetPid\nif (unix id of targetProcess) is xcastPid then error \"invalid paste target\"\nset visible of xcastProcess to false\ndelay 0.2\nset frontmost of targetProcess to true\ndelay 0.1\nif (frontmost of targetProcess) is false then error \"paste target could not be activated\"\nkeystroke \"v\" using command down\ndelay 0.1\non error errMsg\nset failure to errMsg\nend try\ntry\nset visible of xcastProcess to true\nset frontmost of xcastProcess to true\non error restoreError\nset restoreFailure to restoreError\nend try\nif failure is not \"\" then\nif restoreFailure is not \"\" then error failure & \"; launcher restore failed: \" & restoreFailure\nerror failure\nend if\nend tell\nif restoreFailure is not \"\" then return \"restore-error:\" & restoreFailure\nreturn \"ok\"\nend run";
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .arg(std::process::id().to_string())
        .arg(target_pid.to_string())
        .output()?;
    keep_open_result(output.status.success(), &output.stdout, &output.stderr)
}

fn keep_open_result(success: bool, stdout: &[u8], stderr: &[u8]) -> Result<Option<String>> {
    if !success { bail!("clipboard paste failed: {}", String::from_utf8_lossy(stderr).trim()); }
    let output = String::from_utf8_lossy(stdout);
    let output = output.trim();
    if output == "ok" { Ok(None) }
    else if let Some(error) = output.strip_prefix("restore-error:") { Ok(Some(error.to_owned())) }
    else { bail!("clipboard paste returned an unexpected result: {output}") }
}

fn history_path(value: &str) -> Result<PathBuf> {
    if value.starts_with("file://") {
        crate::extension::path_from_file_url(value)
    } else {
        Ok(PathBuf::from(value))
    }
}

fn history_path_string(path: &Path) -> String {
    path.to_str()
        .map(str::to_owned)
        .unwrap_or_else(|| crate::extension::path_file_url(path))
}

fn history_content(item: &ClipboardItem) -> Value {
    let mut content = item.content();
    if let Some(file) = &item.file_path {
        if let Ok(path) = history_path(file) {
            content["file"] = crate::extension::encode_path(&path);
        }
    }
    content
}

fn write_item_content(item: &ClipboardItem) -> Result<Value> {
    let mut content = item.content();
    if !item.file_paths.is_empty() {
        let urls = item
            .file_paths
            .iter()
            .map(|file| {
                let path = history_path(file)?;
                if !path.is_absolute() || !path.exists() {
                    bail!("clipboard file no longer exists");
                }
                Ok(crate::extension::path_file_url(&path))
            })
            .collect::<Result<Vec<_>>>()?;
        content.as_object_mut().unwrap().remove("files");
        content["fileUrls"] = urls.into();
    }
    if let Some(file) = &item.file_path {
        let path = history_path(file)?;
        if !path.is_absolute() || !path.exists() {
            bail!("clipboard file no longer exists");
        }
        content.as_object_mut().unwrap().remove("file");
        content["fileUrl"] = crate::extension::path_file_url(&path).into();
    }
    content["method"] = "write".into();
    Ok(content)
}

pub fn write_item(item: &ClipboardItem) -> Result<()> {
    request(&write_item_content(item)?)?;
    Ok(())
}

pub fn plain_text_for_item(item: &ClipboardItem) -> Result<String> {
    if let Some(text) = item.text.as_deref() {
        return Ok(text.to_owned());
    }
    if !item.file_paths.is_empty() {
        return Ok(item.file_paths.join("\n"));
    }
    if let Some(path) = item.file_path.as_deref() {
        return Ok(path.to_owned());
    }
    bail!("clipboard item has no plain text to copy");
}

pub fn write_item_plain(item: &ClipboardItem) -> Result<()> {
    request(&json!({"method":"write","text":plain_text_for_item(item)?}))?;
    Ok(())
}

pub fn read(store: &Store, payload: &Value) -> Result<Value> {
    let offset = match payload.get("offset") {
        None => 0,
        Some(value) => value
            .as_u64()
            .filter(|n| *n <= 5)
            .context("clipboard offset must be an integer from 0 to 5")?,
    };
    let mut current = request(&json!({"method":"read"}))?;
    if let Some(file_url) = current["fileUrl"].as_str() {
        let path = crate::extension::path_from_file_url(file_url)?;
        current["file"] = crate::extension::encode_path(&path);
        current.as_object_mut().unwrap().remove("fileUrl");
    }
    if offset == 0 {
        return Ok(current);
    }
    let item = ClipboardItem {
        text: current["text"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        html: current["html"].as_str().map(str::to_owned),
        file_path: if current.get("fileUrls").is_none() {
            current
                .get("file")
                .map(crate::extension::decode_path)
                .transpose()?
                .map(|path| history_path_string(&path))
        } else {
            None
        },
        file_paths: current["fileUrls"]
            .as_array()
            .map(|urls| {
                urls.iter()
                    .map(|url| {
                        let url = url.as_str().context("invalid clipboard URL")?;
                        Ok(history_path_string(&crate::extension::path_from_file_url(
                            url,
                        )?))
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default(),
        png_base64: current["pngBase64"].as_str().map(str::to_owned),
        ..Default::default()
    };
    Ok(store
        .clipboard_previous(offset as usize, &item)?
        .map_or_else(|| json!({}), |item| history_content(&item)))
}

pub fn helper_path(data: &Path) -> Result<PathBuf> {
    if let Some(path) = crate::extension::bundled_helper("xcast-clipboard-watcher") {
        return Ok(path);
    }
    use sha2::{Digest, Sha256};
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/xcast-clipboard-watcher"));
    let directory = data.join("helpers");
    std::fs::create_dir_all(&directory)?;
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
    let path = directory.join(format!("clipboard-{:x}", Sha256::digest(bytes)));
    if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
        let temporary = directory.join(format!(".clipboard-{}", uuid::Uuid::new_v4()));
        std::fs::write(&temporary, bytes)?;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o700))?;
        std::fs::rename(temporary, &path)?;
    }
    Ok(path)
}

pub enum WatchEvent {
    Changed,
    Status(String),
}

pub struct Watcher {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub events: mpsc::Receiver<WatchEvent>,
}

impl Watcher {
    pub fn start(db: PathBuf) -> Result<Self> {
        let helper = helper_path(db.parent().context("clipboard data directory")?)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (send, events) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let store = match Store::open(&db) {
                Ok(store) => store,
                Err(error) => {
                    let _ = send.send(WatchEvent::Status(error.to_string()));
                    return;
                }
            };
            while !stopped.load(Ordering::Relaxed) {
                let result = watch_child(&helper, &store, &stopped, &send);
                if stopped.load(Ordering::Relaxed) {
                    break;
                }
                let message = result
                    .err()
                    .map_or_else(|| "clipboard helper stopped".into(), |e| e.to_string());
                let _ = send.send(WatchEvent::Status(format!("{message}; restarting")));
                for _ in 0..20 {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Ok(Self {
            stop,
            thread: Some(thread),
            events,
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn store_captured_value(store: &Store, value: Value, one_shot: bool) -> Result<bool> {
    if value.as_object().is_none_or(|map| map.is_empty()) {
        return Ok(false);
    }
    let mut item: ClipboardItem = serde_json::from_value(value)?;
    if let Some(file) = &item.file_path {
        item.file_path = Some(history_path_string(&history_path(file)?));
    }
    item.file_paths = item
        .file_paths
        .iter()
        .map(|file| history_path(file).map(|p| history_path_string(&p)))
        .collect::<Result<_>>()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    if one_shot {
        store.capture_clipboard_once(&item, now)
    } else {
        store.capture_clipboard(&item, now)
    }
}

pub fn capture_once(db: &Path) -> Result<bool> {
    let helper = helper_path(db.parent().context("clipboard data directory")?)?;
    capture_once_with_helper(&helper, db)
}

fn capture_once_with_helper(helper: &Path, db: &Path) -> Result<bool> {
    let mut child = Command::new(helper)
        .arg("--once")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take().context("clipboard helper stdout")?;
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let res = stdout
            .take(8 * 1_048_576 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = tx.send(res);
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait()? {
            let _ = reader.join();
            let bytes = rx
                .recv_timeout(Duration::from_millis(200))
                .context("clipboard helper output missing")??;
            if !status.success() {
                bail!("clipboard helper exited with {status}");
            }
            if bytes.len() > 8 * 1_048_576 {
                bail!("clipboard item exceeds 8 MiB limit");
            }
            let value: Value = serde_json::from_slice(&bytes)?;
            return store_captured_value(&Store::open(db)?, value, true);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            bail!("clipboard helper --once timed out");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn watch_child(
    helper: &Path,
    store: &Store,
    stop: &AtomicBool,
    send: &mpsc::Sender<WatchEvent>,
) -> Result<()> {
    let mut child = Command::new(helper)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take().context("clipboard helper stdout")?;
    // Bound both the line size and the queue; never accumulate clipboard changes in memory.
    let (lines, incoming) = mpsc::sync_channel(2);
    let reader = std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = Vec::new();
            let count = reader
                .by_ref()
                .take(8 * 1_048_576 + 1)
                .read_until(b'\n', &mut line);
            match count {
                Ok(0) | Err(_) => break,
                Ok(_) if line.len() > 8 * 1_048_576 => break,
                Ok(_) => {
                    if lines.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let result = (|| -> Result<()> {
        while !stop.load(Ordering::Relaxed) {
            match incoming.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => {
                    let value: Value = serde_json::from_slice(&line)?;
                    if value["ready"] == true {
                        let _ = send.send(WatchEvent::Status(
                            "Clipboard capture active · local only".into(),
                        ));
                    } else if store_captured_value(store, value, false)? {
                        let _ = send.send(WatchEvent::Changed);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if child.try_wait()?.is_some() {
                        break;
                    }
                }
            }
        }
        Ok(())
    })();
    let _ = child.kill();
    let _ = child.wait();
    drop(incoming);
    let _ = reader.join();
    result
}

#[cfg(test)]
mod binary_path_tests {
    use super::*;

    #[test]
    fn keep_open_distinguishes_dispatch_failure_from_restore_failure() {
        assert!(keep_open_result(false, b"", b"target unavailable").is_err());
        let combined = keep_open_result(false, b"", b"target unavailable; launcher restore failed: access denied").unwrap_err().to_string();
        assert!(combined.contains("target unavailable") && combined.contains("launcher restore failed: access denied"));
        assert_eq!(keep_open_result(true, b"ok\n", b"").unwrap(), None);
        assert_eq!(keep_open_result(true, b"restore-error:access denied\n", b"").unwrap(), Some("access denied".into()));
    }

    #[test]
    fn emoji_paste_requires_an_external_captured_target() {
        assert!(validate_paste_target(0).is_err());
        assert!(validate_paste_target(std::process::id()).is_err());
        assert_eq!(validate_paste_target(u32::MAX).unwrap(), u32::MAX);
    }
    use std::os::unix::ffi::OsStringExt;

    #[test]
    fn read_text_is_bounded_and_ignores_other_pasteboard_types() -> Result<()> {
        // Only the unique test board is written; the general pasteboard is never opened.
        let source = include_str!("clipboard.jxa");
        let marker = "const board = $.NSPasteboard.generalPasteboard;";
        assert_eq!(source.matches(marker).count(), 1);
        let script = source.replace(marker, r#"
          const board = $.NSPasteboard.pasteboardWithUniqueName;
          const item = $.NSPasteboardItem.alloc.init;
          if (request.fixtureText !== undefined) item.setStringForType($(request.fixtureText), $.NSPasteboardTypeString);
          if (request.fixtureMarker) item.setStringForType($(''), $(request.fixtureMarker));
          item.setStringForType($('<b>private html</b>'), $('public.html'));
          item.setStringForType($('file:///private/file'), $('public.file-url'));
          item.setDataForType($.NSData.dataWithBytesLength(Ref(), 0), $('public.png'));
          board.clearContents;
          board.writeObjects($([item]));
        "#);
        let read_fixture = |text: Option<&str>,
                            marker: Option<&str>,
                            respect_privacy: bool|
         -> Result<std::process::Output> {
            let mut child = Command::new("/usr/bin/osascript")
                .args(["-l", "JavaScript", "-e", &script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            let mut input = json!({"method": "read_text", "respect_privacy": respect_privacy});
            if let Some(text) = text {
                input["fixtureText"] = json!(text);
            }
            if let Some(marker) = marker {
                input["fixtureMarker"] = json!(marker);
            }
            child
                .stdin
                .take()
                .context("test stdin")?
                .write_all(serde_json::to_string(&input)?.as_bytes())?;
            Ok(child.wait_with_output()?)
        };
        let missing = read_fixture(None, None, true)?;
        assert!(!missing.status.success());
        assert!(String::from_utf8_lossy(&missing.stderr).contains("does not contain text"));
        let default_missing = read_fixture(None, None, false)?;
        assert!(default_missing.status.success());
        assert_eq!(serde_json::from_slice::<Value>(&default_missing.stdout)?, json!({"text": ""}));
        for text in [Some("hello 🌍"), Some("")] {
            let output = read_fixture(text, None, true)?;
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let value: Value = serde_json::from_slice(&output.stdout)?;
            assert_eq!(value, json!({"text": text.unwrap_or("")}));
        }
        let boundary = "é".repeat(64 * 1024);
        let output = read_fixture(Some(&boundary), None, true)?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout)?["text"],
            boundary
        );
        let output = read_fixture(Some(&(boundary + "a")), None, true)?;
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("128 KiB"));
        for marker in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
            "org.nspasteboard.RestoredType",
            "de.petermaurer.TransientPasteboardType",
            "com.typeit4me.clipping",
            "com.agilebits.onepassword",
        ] {
            let blocked = read_fixture(Some("private text"), Some(marker), true)?;
            assert!(!blocked.status.success(), "marker {marker}");
            assert!(String::from_utf8_lossy(&blocked.stderr).contains("privacy marker"));
            let allowed = read_fixture(Some("private text"), Some(marker), false)?;
            assert!(
                allowed.status.success(),
                "marker {marker}: {}",
                String::from_utf8_lossy(&allowed.stderr)
            );
            assert_eq!(
                serde_json::from_slice::<Value>(&allowed.stdout)?,
                json!({"text": "private text"})
            );
        }
        // Modern AppKit rejects the legacy identifier containing spaces on write.
        assert!(source.contains("'Pasteboard generator type'"));
        Ok(())
    }

    #[test]
    fn history_restore_writes_file_url() -> Result<()> {
        let path = std::env::temp_dir();
        let item = ClipboardItem {
            file_path: Some(path.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let content = write_item_content(&item)?;
        assert_eq!(content["fileUrl"], crate::extension::path_file_url(&path));
        assert!(content.get("file").is_none());
        assert_eq!(content["method"], "write");
        Ok(())
    }

    #[test]
    fn binary_file_history_round_trips_without_schema_change() -> Result<()> {
        let path = PathBuf::from(std::ffi::OsString::from_vec(b"/tmp/\xff".to_vec()));
        let stored = history_path_string(&path);
        assert_eq!(stored, "file:///tmp/%FF");
        assert_eq!(history_path(&stored)?, path);
        let item = ClipboardItem {
            file_path: Some(stored),
            ..Default::default()
        };
        assert_eq!(history_content(&item)["file"], json!({"base64":"L3RtcC//"}));
        assert_eq!(history_path_string(Path::new("/tmp/normal")), "/tmp/normal");
        Ok(())
    }

    #[test]
    fn restore_multiple_files_and_png() -> Result<()> {
        let first = std::env::temp_dir();
        let second = std::env::current_dir()?;
        let item = ClipboardItem {
            file_paths: vec![history_path_string(&first), history_path_string(&second)],
            png_base64: Some("iVBORw0KGgo=".into()),
            ..Default::default()
        };
        let content = write_item_content(&item)?;
        assert_eq!(
            content["fileUrls"],
            json!([
                crate::extension::path_file_url(&first),
                crate::extension::path_file_url(&second)
            ])
        );
        assert_eq!(content["pngBase64"], "iVBORw0KGgo=");
        Ok(())
    }

    #[test]
    fn plain_text_extraction_prefers_text_falls_back_to_paths_and_rejects_image_only() -> Result<()> {
        let rich = ClipboardItem {
            text: Some("plain body".into()),
            html: Some("<b>plain body</b>".into()),
            ..Default::default()
        };
        assert_eq!(plain_text_for_item(&rich)?, "plain body");

        let files = ClipboardItem {
            file_paths: vec!["/tmp/a.txt".into(), "/tmp/b.txt".into()],
            ..Default::default()
        };
        assert_eq!(plain_text_for_item(&files)?, "/tmp/a.txt\n/tmp/b.txt");

        let img = ClipboardItem {
            png_base64: Some("iVBORw0KGgo=".into()),
            ..Default::default()
        };
        assert!(plain_text_for_item(&img).is_err());
        Ok(())
    }

    #[test]
    fn store_captured_value_skips_empty_and_saves_valid_item() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("xcast.sqlite");
        let store = Store::open(&db)?;
        assert!(!store_captured_value(&store, json!({}), true)?);
        assert!(!store_captured_value(
            &store,
            json!({"text": "ignored while off", "source_app": "com.apple.Terminal"}),
            false
        )?);
        assert!(store_captured_value(
            &store,
            json!({"text": "one-shot copy", "source_app": "com.apple.Terminal"}),
            true
        )?);
        let history = store.clipboard_history("", 10)?;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].text.as_deref(), Some("one-shot copy"));
        Ok(())
    }
}
