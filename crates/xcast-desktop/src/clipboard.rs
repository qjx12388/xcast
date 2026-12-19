use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    ffi::{CStr, CString},
    fs,
    io::{BufRead, BufReader, Read},
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    time::Duration,
};
use xcast_core::{ClipboardItem, Store};

const MAX_CLIPBOARD_IMAGE_BYTES: u64 = 12_582_912; // 12 MiB
const MAX_CLIPBOARD_PAYLOAD_BYTES: usize = 1_048_576; // 1 MiB
const MAX_SDK_INLINE_PNG_BYTES: u64 = 204_800; // 200 KiB raw PNG
const ACCESSIBILITY_PASTE_ERROR: &str = "Accessibility permission required to paste — enable XCast in System Settings > Privacy & Security > Accessibility (or System & App Protection Override on macOS 27.3+; if already listed, remove and re-add XCast, then restart XCast)";
const POST_EVENT_PASTE_ERROR: &str = "Quit (⌘Q) and reopen XCast so macOS applies paste access (and ensure XCast has all-app override)";

#[repr(C)]
struct NativeClipboardResult {
    ok: i32,
    data: *mut libc::c_char,
    data_len: usize,
}

#[repr(C)]
struct NativePasteResult {
    status: i32,
    message: *mut libc::c_char,
}

unsafe extern "C" {
    fn xcast_clipboard_request(
        request_json: *const libc::c_char,
        request_len: usize,
        image_path: *const libc::c_char,
        board_name: *const libc::c_char,
    ) -> NativeClipboardResult;
    fn xcast_clipboard_free(ptr: *mut libc::c_char);
    fn xcast_clipboard_paste(target_pid: i32, keep_open: i32) -> NativePasteResult;
    fn xcast_clipboard_paste_access(target_pid: i32) -> i32;
    fn xcast_request_macos_permission(kind: i32) -> i32;
    #[cfg(test)]
    fn xcast_clipboard_release_board(board_name: *const libc::c_char);
    #[cfg(test)]
    fn xcast_clipboard_test_seed_board(
        board_name: *const libc::c_char,
        text: *const libc::c_char,
        marker: *const libc::c_char,
    ) -> i32;
}

// Captured immediately before the launcher takes focus. A zero value means
// there is no safe cross-application paste target; callers fail closed.
static PASTE_TARGET_PID: AtomicU32 = AtomicU32::new(0);

pub fn set_paste_target_pid(pid: Option<u32>) {
    PASTE_TARGET_PID.store(pid.unwrap_or(0), Ordering::SeqCst);
}

pub fn last_target_pid() -> Option<u32> {
    validate_paste_target(PASTE_TARGET_PID.load(Ordering::SeqCst)).ok()
}

fn native_request(
    request: &Value,
    validated_image_path: Option<&Path>,
    board_name: Option<&str>,
) -> Result<Value> {
    let encoded = serde_json::to_string(request)?;
    if encoded.len() > MAX_CLIPBOARD_PAYLOAD_BYTES {
        bail!("clipboard content exceeds 1 MiB");
    }
    let image_c = match validated_image_path {
        Some(path) => Some(
            CString::new(path.as_os_str().as_bytes())
                .context("clipboard image path contains NUL byte")?,
        ),
        None => None,
    };
    let board_c = match board_name {
        Some(name) => Some(CString::new(name).context("pasteboard name contains NUL byte")?),
        None => None,
    };
    let result = unsafe {
        xcast_clipboard_request(
            encoded.as_ptr().cast(),
            encoded.len(),
            image_c.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            board_c.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
        )
    };
    let bytes = if !result.data.is_null() {
        let slice =
            unsafe { std::slice::from_raw_parts(result.data.cast::<u8>(), result.data_len) };
        let owned = slice.to_vec();
        unsafe { xcast_clipboard_free(result.data) };
        owned
    } else {
        Vec::new()
    };
    if result.ok == 0 {
        let err = String::from_utf8_lossy(&bytes).trim().to_owned();
        if err == "clipboard read exceeds 1 MiB" {
            bail!("{err}");
        }
        bail!("clipboard operation failed: {err}");
    }
    if bytes.len() > MAX_CLIPBOARD_PAYLOAD_BYTES {
        bail!("clipboard read exceeds 1 MiB");
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn native_permission_prompt_kind(
    permission: crate::system_settings::PrivacyPermission,
) -> Option<i32> {
    use crate::system_settings::PrivacyPermission as P;
    match permission {
        P::Accessibility => Some(0),
        P::InputMonitoring => Some(1),
        P::ScreenRecording => Some(2),
        P::FullDiskAccess
        | P::Contacts
        | P::Calendars
        | P::Reminders
        | P::Microphone
        | P::SpeechRecognition => None,
    }
}

pub fn preflight_paste_access() -> Result<()> {
    let raw_pid = PASTE_TARGET_PID.load(Ordering::SeqCst);
    let pid_i32 = if raw_pid == std::process::id() {
        0
    } else {
        i32::try_from(raw_pid).unwrap_or(0)
    };
    let status = unsafe { xcast_clipboard_paste_access(pid_i32) };
    paste_native_result(status, "post event access not active")
}

pub fn request_macos_permission_prompt(
    permission: crate::system_settings::PrivacyPermission,
) -> bool {
    let Some(kind) = native_permission_prompt_kind(permission) else {
        return false;
    };
    unsafe { xcast_request_macos_permission(kind) != 0 }
}

pub fn request(request: &Value) -> Result<Value> {
    native_request(request, None, None)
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

fn format_paste_error(stderr: &str) -> String {
    let trimmed = stderr.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("not allowed to send keystrokes")
        || lower.contains("not allowed assistive access")
        || ((lower.contains("system events") || lower.contains("keystroke"))
            && (lower.contains("(1002)")
                || lower.contains("(-1719)")
                || lower.contains("(-25211)")))
    {
        return "Accessibility permission required to paste — enable XCast in System Settings > Privacy & Security > Accessibility (if already listed, remove and re-add XCast)".to_owned();
    }
    if lower.contains("not authorized to send apple events") || lower.contains("(-1743)") {
        return "Automation permission denied for System Events — enable XCast in System Settings > Privacy & Security > Automation".to_owned();
    }
    format!("clipboard paste failed: {trimmed}")
}

fn decode_paste_result(raw: NativePasteResult) -> (i32, String) {
    let msg = if !raw.message.is_null() {
        let text = unsafe { CStr::from_ptr(raw.message).to_string_lossy().into_owned() };
        unsafe { xcast_clipboard_free(raw.message) };
        text
    } else {
        String::new()
    };
    (raw.status, msg)
}

fn paste_native_result(status: i32, message: &str) -> Result<()> {
    match status {
        0 => Ok(()),
        3 => bail!("{ACCESSIBILITY_PASTE_ERROR}"),
        4 => bail!("{POST_EVENT_PASTE_ERROR}"),
        _ => bail!("{}", format_paste_error(message)),
    }
}

fn keep_open_native_result(status: i32, message: &str) -> Result<Option<String>> {
    match status {
        0 => Ok(None),
        2 => Ok(Some(message.trim().to_owned())),
        3 => bail!("{ACCESSIBILITY_PASTE_ERROR}"),
        4 => bail!("{POST_EVENT_PASTE_ERROR}"),
        _ => bail!("{}", format_paste_error(message)),
    }
}

/// Shared by the SDK and history UI. macOS restores the previous application on hide.
pub fn paste() -> Result<()> {
    let target_pid = PASTE_TARGET_PID.load(Ordering::SeqCst);
    if target_pid != 0 && target_pid != std::process::id() {
        return paste_to_target(target_pid);
    }
    // Clipboard history can be invoked without a launcher activation snapshot.
    // Hide XCast and fail closed unless an external application becomes frontmost.
    let (status, message) = decode_paste_result(unsafe { xcast_clipboard_paste(0, 0) });
    paste_native_result(status, &message)
}

fn paste_to_target(target_pid: u32) -> Result<()> {
    let target_pid = validate_paste_target(target_pid)?;
    let pid_i32 =
        i32::try_from(target_pid).context("clipboard paste target PID out of range")?;
    let (status, message) = decode_paste_result(unsafe { xcast_clipboard_paste(pid_i32, 0) });
    paste_native_result(status, &message)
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
        Some(error) => {
            bail!("Paste keystroke was sent, but the launcher could not be restored: {error}")
        }
    }
}

// Ok(Some(error)) means the keystroke was sent, but restoring the launcher failed.
pub fn paste_keep_open_to_captured_target(target_pid: u32) -> Result<Option<String>> {
    let target_pid = validate_paste_target(target_pid)?;
    let pid_i32 =
        i32::try_from(target_pid).context("clipboard paste target PID out of range")?;
    let _guard = crate::window_lifecycle::suppress_inactive_hide();
    let (status, message) = decode_paste_result(unsafe { xcast_clipboard_paste(pid_i32, 1) });
    keep_open_native_result(status, &message)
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

fn read_validated_inline_png_base64(raw_image_path: &str, data_dir: &Path) -> Option<String> {
    use base64::Engine as _;

    let canonical = validate_clipboard_image_path(Path::new(raw_image_path), data_dir).ok()?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&canonical)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.len() == 0 || meta.len() > MAX_SDK_INLINE_PNG_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_SDK_INLINE_PNG_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_SDK_INLINE_PNG_BYTES {
        return None;
    }
    Some(base64::engine::general_purpose::STANDARD.encode(&bytes))
}

fn history_content_in_dir(item: &ClipboardItem, data_dir: Option<&Path>) -> Value {
    let mut content = item.content();
    if let Some(file) = &item.file_path {
        if let Ok(path) = history_path(file) {
            content["file"] = crate::extension::encode_path(&path);
        }
    }
    if item.png_base64.is_none() {
        if let (Some(raw_image_path), Some(dir)) = (item.image_path.as_deref(), data_dir) {
            if let Some(encoded) = read_validated_inline_png_base64(raw_image_path, dir) {
                content["pngBase64"] = encoded.into();
            }
        }
    }
    content
}

fn history_content(item: &ClipboardItem) -> Value {
    let data_dir = default_data_dir().ok();
    history_content_in_dir(item, data_dir.as_deref())
}

fn write_item_content(item: &ClipboardItem) -> Result<Value> {
    let mut content = item.content();
    if item.text.is_none() && item.png_base64.is_none() && item.image_path.is_some() {
        content.as_object_mut().unwrap().remove("text");
    }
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

pub fn clipboard_images_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("clipboard-images")
}

fn default_data_dir() -> Result<PathBuf> {
    xcast_core::default_db_path()
        .parent()
        .map(Path::to_path_buf)
        .context("clipboard data directory unavailable")
}

pub fn validate_clipboard_image_path(path: &Path, data_dir: &Path) -> Result<PathBuf> {
    if !path.is_absolute() || path.to_string_lossy().contains('\0') {
        bail!("clipboard image path must be an absolute path");
    }
    let images_dir = clipboard_images_dir(data_dir);
    let dir_meta = fs::symlink_metadata(&images_dir)
        .with_context(|| format!("clipboard images directory missing: {}", images_dir.display()))?;
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        bail!("clipboard images directory must be a real directory");
    }
    let canonical_dir = fs::canonicalize(&images_dir)
        .context("failed to resolve clipboard images directory")?;

    let meta = fs::symlink_metadata(path)
        .with_context(|| format!("clipboard image missing: {}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!("clipboard image must be a regular file");
    }
    if path.extension().and_then(|ext| ext.to_str()) != Some("png") {
        bail!("clipboard image must have a .png extension");
    }
    if meta.len() == 0 || meta.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        bail!("clipboard image size must be between 1 byte and 12 MiB");
    }
    let canonical_path = fs::canonicalize(path).context("failed to resolve clipboard image path")?;
    if canonical_path.parent() != Some(canonical_dir.as_path()) {
        bail!("clipboard image path escapes clipboard-images directory");
    }
    Ok(canonical_path)
}

fn write_item_in_dir(
    item: &ClipboardItem,
    data_dir: Option<&Path>,
    board_name: Option<&str>,
) -> Result<()> {
    let validated_image = if item.png_base64.is_none() {
        match item.image_path.as_deref() {
            Some(raw_image_path) => {
                let dir = match data_dir {
                    Some(dir) => dir.to_path_buf(),
                    None => default_data_dir()?,
                };
                Some(validate_clipboard_image_path(
                    Path::new(raw_image_path),
                    &dir,
                )?)
            }
            None => None,
        }
    } else {
        None
    };
    let content = write_item_content(item)?;
    native_request(&content, validated_image.as_deref(), board_name)?;
    Ok(())
}

pub fn write_item(item: &ClipboardItem) -> Result<()> {
    write_item_in_dir(item, None, None)
}

#[allow(dead_code)] // Used by desktop action panel optimization.
pub fn has_plain_text(item: &ClipboardItem) -> bool {
    item.text.is_some() || !item.file_paths.is_empty() || item.file_path.is_some()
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

pub fn write_plain_text(text: &str) -> Result<()> {
    request(&json!({"method": "write", "text": text}))?;
    Ok(())
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn paste_plain_text(text: &str) -> Result<()> {
    write_plain_text(text)?;
    paste()
}

pub fn write_item_plain(item: &ClipboardItem) -> Result<()> {
    write_plain_text(&plain_text_for_item(item)?)
}

pub fn prune_orphan_clipboard_images_in(store: &Store, data_dir: &Path) -> Result<usize> {
    let images_dir = clipboard_images_dir(data_dir);
    let dir_meta = match fs::symlink_metadata(&images_dir) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        bail!("refusing to prune non-directory or symlink clipboard-images path");
    }
    let canonical_dir = fs::canonicalize(&images_dir)?;
    let mut referenced = HashSet::new();
    for raw in store.referenced_clipboard_image_paths()? {
        let p = PathBuf::from(&raw);
        if let Ok(canon) = fs::canonicalize(&p) {
            referenced.insert(canon);
        }
        referenced.insert(p);
    }

    let mut removed = 0usize;
    for entry in fs::read_dir(&canonical_dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => continue,
        };
        // Never follow symlinks or touch non-regular files.
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("png") {
            continue;
        }
        if path.parent() != Some(canonical_dir.as_path()) {
            continue;
        }
        if referenced.contains(&path) {
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => removed += 1,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(removed)
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn prune_orphan_clipboard_images(store: &Store) {
    if let Ok(data_dir) = default_data_dir() {
        let _ = prune_orphan_clipboard_images_in(store, &data_dir);
    }
}

#[allow(dead_code)] // Wired by Phase 3 desktop integration.
pub fn run_ocr_for_clipboard_image(image_path: &Path) -> Result<String> {
    let meta = fs::symlink_metadata(image_path)
        .with_context(|| format!("clipboard image unavailable: {}", image_path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!("clipboard image must be a regular file");
    }
    if meta.len() == 0 || meta.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        bail!("clipboard image size must be between 1 byte and 12 MiB");
    }
    let result = crate::native_apple::ocr_image(image_path)?;
    let mut parts = Vec::new();
    let trimmed = result.text.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_owned());
    }
    for barcode in result.barcodes {
        let code = barcode.trim();
        if !code.is_empty() && !parts.iter().any(|existing| existing.contains(code)) {
            parts.push(code.to_owned());
        }
    }
    Ok(parts.join("\n"))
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
    let (png_base64, image_path) = match current["pngBase64"].as_str() {
        Some(encoded) => {
            let disk_match = default_data_dir().ok().and_then(|data_dir| {
                use base64::Engine as _;
                use sha2::{Digest, Sha256};

                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .ok()?;
                let hash = format!("{:x}.png", Sha256::digest(&bytes));
                let candidate = clipboard_images_dir(&data_dir).join(hash);
                let validated = validate_clipboard_image_path(&candidate, &data_dir).ok()?;
                Some(validated.to_string_lossy().into_owned())
            });
            match disk_match {
                Some(path) => (None, Some(path)),
                None => (Some(encoded.to_owned()), None),
            }
        }
        None => (None, None),
    };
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
        png_base64,
        image_path,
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
    child_pid: Arc<AtomicU32>,
    kill_lock: Arc<Mutex<()>>,
    wakeup: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub events: mpsc::Receiver<WatchEvent>,
}

impl Watcher {
    pub fn start(db: PathBuf) -> Result<Self> {
        let data_dir = db
            .parent()
            .context("clipboard data directory")?
            .to_path_buf();
        let helper = helper_path(&data_dir)?;
        Self::start_with_helper(db, helper)
    }

    fn start_with_helper(db: PathBuf, helper: PathBuf) -> Result<Self> {
        let data_dir = db
            .parent()
            .context("clipboard data directory")?
            .to_path_buf();
        let stop = Arc::new(AtomicBool::new(false));
        let child_pid = Arc::new(AtomicU32::new(0));
        let kill_lock = Arc::new(Mutex::new(()));
        let wakeup = Arc::new((Mutex::new(false), Condvar::new()));
        let stopped = stop.clone();
        let child_pid_bg = child_pid.clone();
        let kill_lock_bg = kill_lock.clone();
        let wakeup_bg = wakeup.clone();
        let (send, events) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let store = match Store::open(&db) {
                Ok(store) => store,
                Err(error) => {
                    let _ = send.send(WatchEvent::Status(error.to_string()));
                    return;
                }
            };
            while !stopped.load(Ordering::Acquire) {
                let result = watch_child(
                    &helper,
                    &data_dir,
                    &store,
                    &stopped,
                    &child_pid_bg,
                    &kill_lock_bg,
                    &send,
                );
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                let message = result
                    .err()
                    .map_or_else(|| "clipboard helper stopped".into(), |e| e.to_string());
                let _ = send.send(WatchEvent::Status(format!("{message}; restarting")));
                let (lock, cvar) = &*wakeup_bg;
                let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                if !*guard && !stopped.load(Ordering::Acquire) {
                    let _ = cvar.wait_timeout(guard, Duration::from_secs(2));
                }
            }
        });
        Ok(Self {
            stop,
            child_pid,
            kill_lock,
            wakeup,
            thread: Some(thread),
            events,
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        {
            let (lock, cvar) = &*self.wakeup;
            let mut stopped = lock.lock().unwrap_or_else(|e| e.into_inner());
            *stopped = true;
            cvar.notify_all();
        }
        {
            let _guard = self.kill_lock.lock().unwrap_or_else(|e| e.into_inner());
            let pid = self.child_pid.swap(0, Ordering::SeqCst);
            if pid != 0 {
                unsafe {
                    libc::kill(pid as libc::pid_t, libc::SIGKILL);
                }
            }
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
fn store_captured_value(store: &Store, value: Value, one_shot: bool) -> Result<bool> {
    let data_dir = default_data_dir()?;
    store_captured_value_in_dir(store, &data_dir, value, one_shot)
}

fn store_captured_value_in_dir(
    store: &Store,
    data_dir: &Path,
    value: Value,
    one_shot: bool,
) -> Result<bool> {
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
    if let Some(raw_image_path) = item.image_path.take() {
        let validated = validate_clipboard_image_path(Path::new(&raw_image_path), data_dir)?;
        item.image_path = Some(validated.to_string_lossy().into_owned());
    }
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
    let data_dir = db.parent().context("clipboard data directory")?;
    let helper = helper_path(data_dir)?;
    capture_once_with_helper(&helper, data_dir, db)
}

fn capture_once_with_helper(helper: &Path, data_dir: &Path, db: &Path) -> Result<bool> {
    let mut child = Command::new(helper)
        .arg("--once")
        .env("XCAST_DATA_DIR", data_dir)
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
    let bytes = match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(res) => {
            let _ = reader.join();
            res?
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            bail!("clipboard helper --once timed out");
        }
    };
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("clipboard helper --once timed out");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    if !status.success() {
        bail!("clipboard helper exited with {status}");
    }
    if bytes.len() > 8 * 1_048_576 {
        bail!("clipboard item exceeds 8 MiB limit");
    }
    let value: Value = serde_json::from_slice(&bytes)?;
    store_captured_value_in_dir(&Store::open(db)?, data_dir, value, true)
}

fn watch_child(
    helper: &Path,
    data_dir: &Path,
    store: &Store,
    stop: &AtomicBool,
    child_pid: &AtomicU32,
    kill_lock: &Mutex<()>,
    send: &mpsc::Sender<WatchEvent>,
) -> Result<()> {
    let mut child = Command::new(helper)
        .env("XCAST_DATA_DIR", data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    child_pid.store(child.id(), Ordering::SeqCst);
    if stop.load(Ordering::SeqCst) {
        {
            let _guard = kill_lock.lock().unwrap_or_else(|e| e.into_inner());
            child_pid.store(0, Ordering::Release);
        }
        let _ = child.kill();
        let _ = child.wait();
        return Ok(());
    }
    let stdout = child.stdout.take().context("clipboard helper stdout")?;
    // Blocking read on stdout wakes immediately on helper output or process exit (no 10 Hz poll).
    let result = (|| -> Result<()> {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        while !stop.load(Ordering::Acquire) {
            line.clear();
            let count = match reader
                .by_ref()
                .take(8 * 1_048_576 + 1)
                .read_until(b'\n', &mut line)
            {
                Ok(count) => count,
                Err(_) if stop.load(Ordering::Acquire) => break,
                Err(error) => return Err(error.into()),
            };
            if count == 0 || line.len() > 8 * 1_048_576 || stop.load(Ordering::Acquire) {
                break;
            }
            let value: Value = serde_json::from_slice(&line)?;
            if value["ready"] == true {
                let _ = send.send(WatchEvent::Status(
                    "Clipboard capture active · local only".into(),
                ));
            } else if store_captured_value_in_dir(store, data_dir, value, false)? {
                let _ = send.send(WatchEvent::Changed);
            }
            if line.capacity() > 64 * 1024 {
                line = Vec::new();
            }
        }
        Ok(())
    })();
    {
        let _guard = kill_lock.lock().unwrap_or_else(|e| e.into_inner());
        child_pid.store(0, Ordering::Release);
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
mod binary_path_tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    struct UniqueTestBoard {
        name: String,
    }

    impl UniqueTestBoard {
        fn new() -> Self {
            Self {
                name: format!("dev.xcast.test.{}", uuid::Uuid::new_v4()),
            }
        }

        fn name(&self) -> &str {
            &self.name
        }

        fn seed(&self, text: Option<&str>, marker: Option<&str>) -> Result<()> {
            let board_c = CString::new(self.name.as_str())?;
            let text_c = text.map(CString::new).transpose()?;
            let marker_c = marker.map(CString::new).transpose()?;
            let ok = unsafe {
                xcast_clipboard_test_seed_board(
                    board_c.as_ptr(),
                    text_c.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                    marker_c.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                )
            };
            if ok == 0 {
                bail!("failed to seed unique test pasteboard");
            }
            Ok(())
        }
    }

    impl Drop for UniqueTestBoard {
        fn drop(&mut self) {
            if let Ok(board_c) = CString::new(self.name.as_str()) {
                unsafe {
                    xcast_clipboard_release_board(board_c.as_ptr());
                }
            }
        }
    }

    #[test]
    fn keep_open_distinguishes_dispatch_failure_from_restore_failure() {
        assert!(keep_open_native_result(1, "target unavailable").is_err());
        let combined = keep_open_native_result(
            1,
            "target unavailable; launcher restore failed: access denied",
        )
        .unwrap_err()
        .to_string();
        assert!(
            combined.contains("target unavailable")
                && combined.contains("launcher restore failed: access denied")
        );
        assert_eq!(keep_open_native_result(0, "").unwrap(), None);
        assert_eq!(
            keep_open_native_result(2, "access denied\n").unwrap(),
            Some("access denied".into())
        );
        let a11y = keep_open_native_result(3, "").unwrap_err().to_string();
        assert!(a11y.contains("Accessibility permission required to paste"));
    }

    #[test]
    fn format_paste_error_identifies_accessibility_and_automation_denials() {
        let a11y_keystrokes = format_paste_error(
            "244:281: execution error: System Events got an error: osascript is not allowed to send keystrokes. (1002)",
        );
        assert!(a11y_keystrokes.contains("Accessibility permission required to paste"));

        let a11y_assistive = format_paste_error(
            "System Events got an error: XCast is not allowed assistive access. (-1719)",
        );
        assert!(a11y_assistive.contains("Accessibility permission required to paste"));

        let automation = format_paste_error(
            "Not authorized to send Apple events to System Events. (-1743)",
        );
        assert!(automation.contains("Automation permission denied"));

        assert_eq!(
            format_paste_error("paste target could not be activated"),
            "clipboard paste failed: paste target could not be activated"
        );
    }

    #[test]
    fn emoji_paste_requires_an_external_captured_target() {
        assert!(validate_paste_target(0).is_err());
        assert!(validate_paste_target(std::process::id()).is_err());
        assert_eq!(validate_paste_target(u32::MAX).unwrap(), u32::MAX);
    }

    #[test]
    fn paste_rejects_invalid_and_missing_targets_fail_closed() {
        assert!(paste_to_captured_target(0).is_err());
        assert!(paste_to_captured_target(std::process::id()).is_err());
        assert!(paste_keep_open_to_captured_target(0).is_err());
        assert!(paste_keep_open_to_captured_target(std::process::id()).is_err());
        // Nonexistent PID must fail closed immediately without sending Cmd+V or disturbing focus.
        let err = paste_to_captured_target(999_999).unwrap_err().to_string();
        assert!(
            err.contains("paste target could not be activated")
                || err.contains("Accessibility permission required to paste")
                || err.contains(POST_EVENT_PASTE_ERROR),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn post_event_denied_status_surfaces_restart_guidance_without_settings_loop() {
        let paste_err = paste_native_result(4, "post event access not active").unwrap_err();
        assert_eq!(paste_err.to_string(), POST_EVENT_PASTE_ERROR);
        assert!(crate::system_settings::detect_permission_from_error(&paste_err.to_string()).is_none());

        let keep_open_err = keep_open_native_result(4, "post event access not active").unwrap_err();
        assert_eq!(keep_open_err.to_string(), POST_EVENT_PASTE_ERROR);
        assert!(crate::system_settings::detect_permission_from_error(&keep_open_err.to_string()).is_none());
    }

    #[test]
    fn native_permission_prompt_maps_supported_categories_and_skips_headless_tests() {
        use crate::system_settings::PrivacyPermission as P;

        assert_eq!(native_permission_prompt_kind(P::Accessibility), Some(0));
        assert_eq!(native_permission_prompt_kind(P::InputMonitoring), Some(1));
        assert_eq!(native_permission_prompt_kind(P::ScreenRecording), Some(2));
        for perm in [
            P::FullDiskAccess,
            P::Contacts,
            P::Calendars,
            P::Reminders,
            P::Microphone,
            P::SpeechRecognition,
        ] {
            assert_eq!(native_permission_prompt_kind(perm), None);
        }
        assert!(!request_macos_permission_prompt(P::Accessibility));
        assert!(!request_macos_permission_prompt(P::InputMonitoring));
        assert!(!request_macos_permission_prompt(P::ScreenRecording));
        assert!(!request_macos_permission_prompt(P::FullDiskAccess));
    }

    #[test]
    fn preflight_paste_access_returns_valid_status_without_prompting() {
        let status = unsafe { xcast_clipboard_paste_access(0) };
        assert!(matches!(status, 0 | 3 | 4), "unexpected status: {status}");
        let res = preflight_paste_access();
        if status == 0 {
            assert!(res.is_ok());
        } else {
            assert!(res.is_err());
        }
    }

    #[test]
    fn read_text_is_bounded_and_ignores_other_pasteboard_types() -> Result<()> {
        // Only the unique test board is written; the general pasteboard is never opened.
        let board = UniqueTestBoard::new();
        let read_fixture =
            |text: Option<&str>, marker: Option<&str>, respect_privacy: bool| -> Result<Value> {
                board.seed(text, marker)?;
                native_request(
                    &json!({"method": "read_text", "respect_privacy": respect_privacy}),
                    None,
                    Some(board.name()),
                )
            };

        let missing = read_fixture(None, None, true).unwrap_err();
        assert!(missing.to_string().contains("does not contain text"));
        assert_eq!(read_fixture(None, None, false)?, json!({"text": ""}));

        for text in [Some("hello 🌍"), Some("")] {
            let value = read_fixture(text, None, true)?;
            assert_eq!(value, json!({"text": text.unwrap_or("")}));
        }

        let boundary = "é".repeat(64 * 1024);
        let value = read_fixture(Some(&boundary), None, true)?;
        assert_eq!(value["text"], boundary);

        let oversized = read_fixture(Some(&(boundary + "a")), None, true).unwrap_err();
        assert!(oversized.to_string().contains("128 KiB"));

        for marker in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
            "org.nspasteboard.RestoredType",
            "de.petermaurer.TransientPasteboardType",
            "com.typeit4me.clipping",
            "com.agilebits.onepassword",
        ] {
            let blocked = read_fixture(Some("private text"), Some(marker), true).unwrap_err();
            assert!(
                blocked.to_string().contains("privacy marker"),
                "marker {marker}: {blocked}"
            );
            let allowed = read_fixture(Some("private text"), Some(marker), false)?;
            assert_eq!(allowed, json!({"text": "private text"}));
        }

        // Modern AppKit rejects the legacy identifier containing spaces on write.
        assert!(include_str!("clipboard_native.m").contains("\"Pasteboard generator type\""));
        Ok(())
    }

    #[test]
    fn native_pasteboard_round_trips_formats_privacy_markers_and_clear() -> Result<()> {
        let board = UniqueTestBoard::new();
        let req = |payload: Value| native_request(&payload, None, Some(board.name()));

        // Plain text round-trip.
        req(json!({"method": "write", "text": "hello native 🌍"}))?;
        assert_eq!(req(json!({"method": "read"}))?, json!({"text": "hello native 🌍"}));

        // HTML + text round-trip.
        req(json!({"method": "write", "text": "bold", "html": "<b>bold</b>"}))?;
        let rich = req(json!({"method": "read"}))?;
        assert_eq!(rich["text"], "bold");
        assert_eq!(rich["html"], "<b>bold</b>");

        // Multi-file URLs + concealed/transient markers.
        let dir = tempfile::tempdir()?;
        let f1 = dir.path().join("first file.txt");
        let f2 = dir.path().join("second 中文.txt");
        fs::write(&f1, b"1")?;
        fs::write(&f2, b"2")?;
        let u1 = crate::extension::path_file_url(&f1);
        let u2 = crate::extension::path_file_url(&f2);
        req(json!({
            "method": "write",
            "fileUrls": [u1, u2],
            "concealed": true,
            "transient": true,
        }))?;
        let multi = req(json!({"method": "read"}))?;
        assert_eq!(multi["fileUrls"], json!([u1, u2]));
        let blocked = req(json!({"method": "read_text", "respect_privacy": true})).unwrap_err();
        assert!(blocked.to_string().contains("privacy marker"));

        // When both file_path (fileUrl) and file_paths (fileUrls) are populated, do not duplicate the first file.
        let both_files = ClipboardItem {
            file_path: Some(history_path_string(&f1)),
            file_paths: vec![history_path_string(&f1), history_path_string(&f2)],
            ..Default::default()
        };
        write_item_in_dir(&both_files, None, Some(board.name()))?;
        let dedup_read = req(json!({"method": "read"}))?;
        assert_eq!(dedup_read["fileUrls"], json!([u1, u2]));

        // Clear empties board.
        req(json!({"method": "clear"}))?;
        assert_eq!(req(json!({"method": "read"}))?, json!({"text": ""}));
        let empty = req(json!({"method": "read_text", "respect_privacy": true})).unwrap_err();
        assert!(empty.to_string().contains("does not contain text"));

        // > 1 MiB write request rejected before calling native.
        let huge = "x".repeat(MAX_CLIPBOARD_PAYLOAD_BYTES + 16);
        let write_err = req(json!({"method": "write", "text": huge})).unwrap_err();
        assert!(write_err.to_string().contains("1 MiB"));
        Ok(())
    }

    #[test]
    fn native_write_item_supports_disk_image_only_and_multiformat() -> Result<()> {
        use base64::Engine as _;

        let board = UniqueTestBoard::new();
        let dir = tempfile::tempdir()?;
        let data_dir = dir.path().join("data");
        let images_dir = clipboard_images_dir(&data_dir);
        fs::create_dir_all(&images_dir)?;
        let png_bytes = b"\x89PNG\r\n\x1a\nfake-png-body";
        let png_path = images_dir.join("sample.png");
        fs::write(&png_path, png_bytes)?;
        let expected_b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);

        // 1. Image-only item via image_path (no inline png_base64, no empty text written).
        let image_only = ClipboardItem {
            image_path: Some(png_path.to_string_lossy().into_owned()),
            ..Default::default()
        };
        write_item_in_dir(&image_only, Some(&data_dir), Some(board.name()))?;
        let read_back = native_request(&json!({"method": "read"}), None, Some(board.name()))?;
        assert_eq!(read_back["pngBase64"], expected_b64);
        assert_eq!(read_back["text"], "");
        let no_text = native_request(
            &json!({"method": "read_text", "respect_privacy": true}),
            None,
            Some(board.name()),
        )
        .unwrap_err();
        assert!(no_text.to_string().contains("does not contain text"));

        // 2. Multi-format item: image_path + html + text.
        let rich_image = ClipboardItem {
            text: Some("figure 1".into()),
            html: Some("<img src=\"fig1.png\"/>".into()),
            image_path: Some(png_path.to_string_lossy().into_owned()),
            ..Default::default()
        };
        write_item_in_dir(&rich_image, Some(&data_dir), Some(board.name()))?;
        let rich_read = native_request(&json!({"method": "read"}), None, Some(board.name()))?;
        assert_eq!(rich_read["pngBase64"], expected_b64);
        assert_eq!(rich_read["text"], "figure 1");
        assert_eq!(rich_read["html"], "<img src=\"fig1.png\"/>");

        // 3. Multi-format item: image_path + multiple file_paths.
        let f1 = dir.path().join("a.txt");
        let f2 = dir.path().join("b.txt");
        fs::write(&f1, b"a")?;
        fs::write(&f2, b"b")?;
        let image_and_files = ClipboardItem {
            file_paths: vec![history_path_string(&f1), history_path_string(&f2)],
            image_path: Some(png_path.to_string_lossy().into_owned()),
            ..Default::default()
        };
        write_item_in_dir(&image_and_files, Some(&data_dir), Some(board.name()))?;
        let mf_read = native_request(&json!({"method": "read"}), None, Some(board.name()))?;
        assert_eq!(mf_read["pngBase64"], expected_b64);
        assert_eq!(
            mf_read["fileUrls"],
            json!([
                crate::extension::path_file_url(&f1),
                crate::extension::path_file_url(&f2),
            ])
        );

        // 4. Escaped image_path is rejected before touching pasteboard.
        let outside = dir.path().join("outside.png");
        fs::write(&outside, png_bytes)?;
        let escaped = ClipboardItem {
            text: Some("caption".into()),
            image_path: Some(outside.to_string_lossy().into_owned()),
            ..Default::default()
        };
        assert!(write_item_in_dir(&escaped, Some(&data_dir), Some(board.name())).is_err());
        Ok(())
    }

    #[test]
    fn has_plain_text_matches_plain_text_for_item_without_allocating() {
        let cases = [
            ClipboardItem::default(),
            ClipboardItem {
                text: Some("hello".into()),
                ..Default::default()
            },
            ClipboardItem {
                text: Some(String::new()),
                ..Default::default()
            },
            ClipboardItem {
                html: Some("<b>only html</b>".into()),
                ..Default::default()
            },
            ClipboardItem {
                file_path: Some("/tmp/one.txt".into()),
                ..Default::default()
            },
            ClipboardItem {
                file_paths: vec!["/tmp/a.txt".into(), "/tmp/b.txt".into()],
                ..Default::default()
            },
            ClipboardItem {
                png_base64: Some("iVBORw0KGgo=".into()),
                ..Default::default()
            },
            ClipboardItem {
                image_path: Some("/tmp/img.png".into()),
                ..Default::default()
            },
        ];
        for item in &cases {
            assert_eq!(
                has_plain_text(item),
                plain_text_for_item(item).is_ok(),
                "mismatch for item: {item:?}"
            );
        }
    }

    #[test]
    fn history_content_lazily_encodes_valid_image_path_for_sdk() -> Result<()> {
        use base64::Engine as _;

        let dir = tempfile::tempdir()?;
        let data_dir = dir.path().join("data");
        let images_dir = clipboard_images_dir(&data_dir);
        fs::create_dir_all(&images_dir)?;

        let png_bytes = b"\x89PNG\r\n\x1a\nlazy-sdk-png";
        let valid_png = images_dir.join("lazy.png");
        fs::write(&valid_png, png_bytes)?;

        // Valid image_path without png_base64 lazily populates pngBase64.
        let disk_only = ClipboardItem {
            image_path: Some(valid_png.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let content = history_content_in_dir(&disk_only, Some(&data_dir));
        assert_eq!(
            content["pngBase64"],
            base64::engine::general_purpose::STANDARD.encode(png_bytes)
        );

        // Existing inline png_base64 is preserved as-is.
        let inline = ClipboardItem {
            png_base64: Some("inline-b64".into()),
            image_path: Some(valid_png.to_string_lossy().into_owned()),
            ..Default::default()
        };
        assert_eq!(
            history_content_in_dir(&inline, Some(&data_dir))["pngBase64"],
            "inline-b64"
        );

        // Escaped image_path is ignored (fail closed).
        let outside = dir.path().join("outside.png");
        fs::write(&outside, png_bytes)?;
        let escaped = ClipboardItem {
            image_path: Some(outside.to_string_lossy().into_owned()),
            ..Default::default()
        };
        assert!(history_content_in_dir(&escaped, Some(&data_dir))
            .get("pngBase64")
            .is_none());

        // Oversized (> 200 KiB) image_path omits pngBase64 to keep SDK payload bounded.
        let big_png = images_dir.join("big.png");
        fs::write(&big_png, vec![0x42u8; (MAX_SDK_INLINE_PNG_BYTES as usize) + 1])?;
        let oversized = ClipboardItem {
            image_path: Some(big_png.to_string_lossy().into_owned()),
            ..Default::default()
        };
        assert!(history_content_in_dir(&oversized, Some(&data_dir))
            .get("pngBase64")
            .is_none());
        Ok(())
    }

    #[test]
    fn watcher_drop_kills_child_immediately_without_100ms_stall() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("xcast.sqlite");
        let _ = Store::open(&db)?;
        let script = dir.path().join("fake-watcher.sh");
        fs::write(
            &script,
            "#!/bin/sh\necho '{\"ready\":true}'\nexec /bin/sleep 30\n",
        )?;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;

        let watcher = Watcher::start_with_helper(db, script)?;
        // First exec of a freshly created script can incur macOS Gatekeeper latency under parallel test load.
        let event = watcher
            .events
            .recv_timeout(Duration::from_secs(10))
            .context("watcher ready event")?;
        assert!(matches!(event, WatchEvent::Status(msg) if msg.contains("Clipboard capture active")));

        let start = std::time::Instant::now();
        drop(watcher);
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(1),
            "Watcher::drop stalled for {elapsed:?}"
        );
        Ok(())
    }

    #[test]
    fn watcher_wakes_immediately_on_helper_exit_and_drop_during_backoff() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("xcast.sqlite");
        let _ = Store::open(&db)?;
        // `/bin/cat` with Stdio::null() exits immediately at EOF, entering the 2s restart backoff.
        let watcher = Watcher::start_with_helper(db, PathBuf::from("/bin/cat"))?;
        let event = watcher
            .events
            .recv_timeout(Duration::from_secs(5))
            .context("watcher restarting status")?;
        assert!(matches!(event, WatchEvent::Status(msg) if msg.contains("restarting")));

        let start = std::time::Instant::now();
        drop(watcher);
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(500),
            "Watcher::drop during restart backoff stalled for {elapsed:?}"
        );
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

    #[test]
    fn image_path_containment_validation_accepts_valid_png_and_rejects_escapes_and_symlinks() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let data_dir = dir.path().join("data");
        let images_dir = clipboard_images_dir(&data_dir);
        fs::create_dir_all(&images_dir)?;

        let valid_png = images_dir.join("abc123.png");
        fs::write(&valid_png, b"\x89PNG\r\n\x1a\nfake")?;
        let canonical = validate_clipboard_image_path(&valid_png, &data_dir)?;
        assert_eq!(canonical, fs::canonicalize(&valid_png)?);

        // Relative path rejected.
        assert!(validate_clipboard_image_path(Path::new("abc123.png"), &data_dir).is_err());

        // Outside file rejected (both directly and via .. traversal).
        let outside_png = dir.path().join("outside.png");
        fs::write(&outside_png, b"\x89PNG\r\n\x1a\noutside")?;
        assert!(validate_clipboard_image_path(&outside_png, &data_dir).is_err());
        assert!(validate_clipboard_image_path(
            &images_dir.join("..").join("..").join("outside.png"),
            &data_dir
        )
        .is_err());

        // Symlink inside clipboard-images pointing outside rejected.
        let link_png = images_dir.join("escape.png");
        std::os::unix::fs::symlink(&outside_png, &link_png)?;
        assert!(validate_clipboard_image_path(&link_png, &data_dir).is_err());

        // Non-PNG and empty files rejected.
        let txt = images_dir.join("note.txt");
        fs::write(&txt, b"hello")?;
        assert!(validate_clipboard_image_path(&txt, &data_dir).is_err());

        let empty_png = images_dir.join("empty.png");
        fs::write(&empty_png, b"")?;
        assert!(validate_clipboard_image_path(&empty_png, &data_dir).is_err());

        // Symlinked clipboard-images directory rejected.
        let data_dir_symlink = dir.path().join("data-symlink");
        fs::create_dir_all(&data_dir_symlink)?;
        std::os::unix::fs::symlink(&images_dir, clipboard_images_dir(&data_dir_symlink))?;
        assert!(validate_clipboard_image_path(
            &clipboard_images_dir(&data_dir_symlink).join("abc123.png"),
            &data_dir_symlink
        )
        .is_err());

        Ok(())
    }

    #[test]
    fn store_captured_value_validates_image_path_and_prunes_orphans_without_following_symlinks() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let data_dir = dir.path().join("data");
        let images_dir = clipboard_images_dir(&data_dir);
        fs::create_dir_all(&images_dir)?;
        let db = data_dir.join("xcast.sqlite");
        let store = Store::open(&db)?;

        let kept_png = images_dir.join("kept.png");
        fs::write(&kept_png, b"\x89PNG\r\n\x1a\nkept")?;
        let orphan_png = images_dir.join("orphan.png");
        fs::write(&orphan_png, b"\x89PNG\r\n\x1a\norphan")?;
        let tmp_file = images_dir.join(".inflight.tmp");
        fs::write(&tmp_file, b"partial")?;

        let outside_target = dir.path().join("sensitive.png");
        fs::write(&outside_target, b"do-not-delete")?;
        let symlink_png = images_dir.join("symlink.png");
        std::os::unix::fs::symlink(&outside_target, &symlink_png)?;

        // Escaped image_path from watcher is rejected.
        assert!(store_captured_value_in_dir(
            &store,
            &data_dir,
            json!({"image_path": outside_target.to_string_lossy()}),
            true
        )
        .is_err());

        // Valid image_path is stored with canonical path.
        assert!(store_captured_value_in_dir(
            &store,
            &data_dir,
            json!({"image_path": kept_png.to_string_lossy()}),
            true
        )?);
        let history = store.clipboard_history("", 10)?;
        assert_eq!(history.len(), 1);
        assert_eq!(
            history[0].image_path.as_deref(),
            Some(fs::canonicalize(&kept_png)?.to_string_lossy().as_ref())
        );

        // First prune removes only orphan.png; keeps kept.png, .inflight.tmp, symlink, and outside_target.
        let removed = prune_orphan_clipboard_images_in(&store, &data_dir)?;
        assert_eq!(removed, 1);
        assert!(kept_png.exists());
        assert!(!orphan_png.exists());
        assert!(tmp_file.exists());
        assert!(fs::symlink_metadata(&symlink_png)?.file_type().is_symlink());
        assert!(outside_target.exists());
        assert_eq!(fs::read(&outside_target)?, b"do-not-delete");

        // Deleting the DB item allows kept.png to be pruned on the next pass.
        store.delete_clipboard(&history[0].id)?;
        let removed_second = prune_orphan_clipboard_images_in(&store, &data_dir)?;
        assert_eq!(removed_second, 1);
        assert!(!kept_png.exists());
        assert!(outside_target.exists());
        Ok(())
    }
}
