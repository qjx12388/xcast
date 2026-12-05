use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactRecord {
    pub id: String,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub organization: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateContactInput {
    pub given_name: String,
    pub family_name: String,
    pub email: String,
    pub phone: String,
    pub organization: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEventRecord {
    pub id: String,
    pub title: String,
    pub start: String,
    pub end: String,
    pub calendar: String,
    pub location: String,
    pub notes: String,
    pub meeting_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateEventInput {
    pub title: String,
    pub start_iso: String,
    pub end_iso: String,
    pub location: String,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrResult {
    pub text: String,
    #[serde(default)]
    pub barcodes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraDevice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraPreferences {
    pub preferred_id: Option<String>,
    pub preferred_name: Option<String>,
}

impl CameraPreferences {
    pub fn default_path() -> PathBuf {
        xcast_core::default_db_path().with_file_name("camera-prefs.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read(path)?;
        Ok(serde_json::from_slice(&raw)?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        xcast_core::focus::write_json_atomic(path, self)
    }
}

pub fn extract_meeting_url(text: &str) -> Option<String> {
    let hosts = [
        "zoom.us/",
        "us02web.zoom.us/",
        "us04web.zoom.us/",
        "us05web.zoom.us/",
        "us06web.zoom.us/",
        "meet.google.com/",
        "teams.microsoft.com/",
        "teams.live.com/",
        "webex.com/",
    ];
    let lower = text.to_ascii_lowercase();
    let mut best_start: Option<usize> = None;
    for needle in hosts {
        let pattern = format!("https://{needle}");
        if let Some(idx) = lower.find(&pattern) {
            best_start = Some(best_start.map_or(idx, |b| b.min(idx)));
        }
    }
    // Check subdomain forms like org.zoom.us/j/... or company.webex.com/meet/...
    if best_start.is_none() {
        let mut cursor = 0usize;
        while let Some(offset) = lower[cursor..].find("https://") {
            let start = cursor + offset;
            let rest = &lower[start + 8..];
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
                .unwrap_or(rest.len());
            let candidate = &rest[..end];
            if candidate.contains(".zoom.us/")
                || candidate.contains(".webex.com/")
                || candidate.contains(".teams.microsoft.com/")
            {
                best_start = Some(start);
                break;
            }
            cursor = start + 8;
        }
    }
    let start = best_start?;
    let slice = &text[start..];
    let end = slice
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | ','))
        .unwrap_or(slice.len());
    let candidate = slice[..end].trim_end_matches('.');
    (candidate.starts_with("https://") && candidate.len() > 10).then(|| candidate.to_owned())
}

fn helper_binary() -> Result<&'static Path> {
    static HELPER: OnceLock<std::result::Result<PathBuf, String>> = OnceLock::new();
    HELPER
        .get_or_init(|| {
            let res = (|| -> Result<PathBuf> {
                if let Some(path) = crate::extension::bundled_helper("xcast-native-apple") {
                    return Ok(path);
                }
                let dir = env::temp_dir().join(format!("xcast-apple-{}", uuid::Uuid::new_v4()));
                fs::create_dir_all(&dir)?;
                let bin = dir.join("xcast-native-apple");
                fs::write(
                    &bin,
                    include_bytes!(concat!(env!("OUT_DIR"), "/xcast-native-apple")),
                )?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
                    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700))?;
                }
                Ok(bin)
            })();
            res.map_err(|e| e.to_string())
        })
        .as_deref()
        .map_err(|err| anyhow::anyhow!("Native macOS helper unavailable: {err}"))
}

fn invoke(subcommand: &str, args: &[&str], stdin_json: Option<&Value>) -> Result<Value> {
    let bin = helper_binary()?;
    let mut cmd = Command::new(bin);
    cmd.arg(subcommand).args(args);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin_json.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().context("Failed to launch Apple native helper")?;
    if let Some(payload) = stdin_json {
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&serde_json::to_vec(payload)?)?;
        }
    }
    let out = child.wait_with_output()?;
    if out.stdout.is_empty() {
        bail!(
            "Apple helper failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let parsed: Value = serde_json::from_slice(&out.stdout)
        .context("Invalid JSON response from native Apple helper")?;
    if parsed["ok"] == true {
        Ok(parsed["value"].clone())
    } else {
        let msg = parsed["error"]
            .as_str()
            .unwrap_or("Native Apple operation failed");
        bail!("{msg}");
    }
}

pub fn contacts_search(query: &str) -> Result<Vec<ContactRecord>> {
    let val = invoke("contacts-search", &[query], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn contacts_create(input: &CreateContactInput) -> Result<ContactRecord> {
    let payload = serde_json::to_value(input)?;
    let val = invoke("contacts-create", &[], Some(&payload))?;
    Ok(ContactRecord {
        id: val["id"].as_str().unwrap_or("").to_owned(),
        name: val["name"].as_str().unwrap_or("").to_owned(),
        email: input.email.clone(),
        phone: input.phone.clone(),
        organization: input.organization.clone(),
    })
}

pub fn calendar_upcoming(days: u32) -> Result<Vec<CalendarEventRecord>> {
    let days_s = days.clamp(1, 30).to_string();
    let val = invoke("calendar-upcoming", &[&days_s], None)?;
    let mut events: Vec<CalendarEventRecord> = serde_json::from_value(val)?;
    for ev in &mut events {
        if ev.meeting_url.is_empty() {
            if let Some(found) = extract_meeting_url(&ev.location)
                .or_else(|| extract_meeting_url(&ev.notes))
            {
                ev.meeting_url = found;
            }
        }
    }
    Ok(events)
}

pub fn calendar_create(input: &CreateEventInput) -> Result<Value> {
    let payload = serde_json::to_value(input)?;
    invoke("calendar-create", &[], Some(&payload))
}

pub fn ocr_image(path: &Path) -> Result<OcrResult> {
    let path_s = path.to_string_lossy();
    let val = invoke("ocr-image", &[&path_s], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn cameras_list() -> Result<Vec<CameraDevice>> {
    let val = invoke("cameras-list", &[], None)?;
    Ok(serde_json::from_value(val)?)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioInputDevice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationCaptureResult {
    pub text: String,
    #[serde(default)]
    pub on_device: bool,
}

pub fn extract_pdf_text(path: &Path) -> Result<String> {
    let path_s = path.to_string_lossy();
    let val = invoke("pdf-text", &[&path_s], None)?;
    let text = val["text"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("PDF contains no selectable text")?
        .to_owned();
    Ok(text)
}

pub fn screen_capture() -> Result<xcast_core::ai::ImageAttachment> {
    let dir = env::temp_dir().join(format!("xcast-cap-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    let out_path = dir.join("screen-capture.png");
    let out_str = out_path.to_string_lossy().into_owned();
    let res = (|| -> Result<xcast_core::ai::ImageAttachment> {
        invoke("screen-capture", &[&out_str], None)?;
        xcast_core::ai_attach::read_image_attachment(&out_path)
    })();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_dir(&dir);
    res
}

pub fn audio_inputs() -> Result<Vec<AudioInputDevice>> {
    let val = invoke("audio-inputs", &[], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn dictate_once(seconds: u8) -> Result<DictationCaptureResult> {
    let sec_s = seconds.clamp(2, 30).to_string();
    let val = invoke("dictate-once", &[&sec_s], None)?;
    Ok(serde_json::from_value(val)?)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuItemRecord {
    pub id: String,
    pub title: String,
    pub path: String,
    #[serde(default)]
    pub shortcut: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryDefinition {
    pub word: String,
    pub definition: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub id: u32,
    pub uid: String,
    pub name: String,
    pub kind: String,
    pub is_default: bool,
}

fn validate_target_pid(pid: u32) -> Result<String> {
    anyhow::ensure!(
        pid > 0 && pid != std::process::id(),
        "Valid external application PID is required"
    );
    Ok(pid.to_string())
}

fn validate_menu_path(dot_path: &str) -> Result<String> {
    let trimmed = dot_path.trim();
    anyhow::ensure!(!trimmed.is_empty(), "Menu item path is required");
    for seg in trimmed.split('.') {
        anyhow::ensure!(
            !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()),
            "Invalid menu item path"
        );
        let _: usize = seg.parse().context("Invalid menu index")?;
    }
    Ok(trimmed.to_owned())
}

fn validate_define_word(word: &str) -> Result<String> {
    let trimmed = word.trim();
    anyhow::ensure!(!trimmed.is_empty(), "Word is required");
    anyhow::ensure!(
        trimmed.chars().count() <= 128 && !trimmed.chars().any(char::is_control),
        "Word must be 1..=128 printable characters"
    );
    Ok(trimmed.to_owned())
}

fn validate_audio_kind(kind: &str) -> Result<&'static str> {
    match kind.trim() {
        "output" => Ok("output"),
        "input" => Ok("input"),
        _ => bail!("Audio device kind must be output or input"),
    }
}

fn validate_share_service(service: &str) -> Result<&'static str> {
    match service.trim() {
        "airdrop" => Ok("airdrop"),
        "mail" => Ok("mail"),
        "messages" => Ok("messages"),
        _ => bail!("Share service must be airdrop, mail, or messages"),
    }
}

pub fn menu_list(pid: u32) -> Result<Vec<MenuItemRecord>> {
    let pid_s = validate_target_pid(pid)?;
    let val = invoke("menu-list", &[&pid_s], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn menu_press(pid: u32, dot_path: &str, expected_title: &str) -> Result<()> {
    let pid_s = validate_target_pid(pid)?;
    let path_s = validate_menu_path(dot_path)?;
    let expected = expected_title.trim();
    if expected.is_empty() {
        let _ = invoke("menu-press", &[&pid_s, &path_s], None)?;
    } else {
        let _ = invoke("menu-press", &[&pid_s, &path_s, expected], None)?;
    }
    Ok(())
}

pub fn define_word(word: &str) -> Result<DictionaryDefinition> {
    let clean = validate_define_word(word)?;
    let val = invoke("define-word", &[&clean], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn audio_devices_list() -> Result<Vec<AudioDevice>> {
    let val = invoke("audio-devices-list", &[], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn audio_device_set(device_id: u32, kind: &str) -> Result<()> {
    let kind_s = validate_audio_kind(kind)?;
    let id_s = device_id.to_string();
    let _ = invoke("audio-device-set", &[&id_s, kind_s], None)?;
    Ok(())
}

pub fn share_file(path: &Path, service: &str) -> Result<()> {
    anyhow::ensure!(path.exists(), "File does not exist: {}", path.display());
    let svc = validate_share_service(service)?;
    let path_s = path.to_string_lossy();
    let _ = invoke("share-file", &[&path_s, svc], None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_supported_https_meeting_links_only() {
        assert_eq!(
            extract_meeting_url("Join at https://zoom.us/j/123456789?pwd=abc today"),
            Some("https://zoom.us/j/123456789?pwd=abc".to_owned())
        );
        assert_eq!(
            extract_meeting_url("Google Meet: https://meet.google.com/abc-defg-hij."),
            Some("https://meet.google.com/abc-defg-hij".to_owned())
        );
        assert_eq!(
            extract_meeting_url("Teams (https://teams.microsoft.com/l/meetup-join/xyz)"),
            Some("https://teams.microsoft.com/l/meetup-join/xyz".to_owned())
        );
        assert_eq!(extract_meeting_url("http://zoom.us/j/123"), None);
        assert_eq!(extract_meeting_url("javascript:alert(1)"), None);
    }

    #[test]
    fn camera_preferences_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("camera-prefs.json");
        let prefs = CameraPreferences {
            preferred_id: Some("cam-1".into()),
            preferred_name: Some("Studio Display Camera".into()),
        };
        prefs.save_to(&path)?;
        assert_eq!(CameraPreferences::load_from(&path)?, prefs);
        Ok(())
    }

    #[test]
    fn validators_reject_invalid_menu_dictionary_audio_and_share_inputs() {
        assert!(validate_target_pid(0).is_err());
        assert!(validate_target_pid(std::process::id()).is_err());
        assert_eq!(validate_target_pid(u32::MAX).unwrap(), u32::MAX.to_string());

        assert!(validate_menu_path("").is_err());
        assert!(validate_menu_path("1..2").is_err());
        assert!(validate_menu_path("1.a").is_err());
        assert_eq!(validate_menu_path("1.0.3").unwrap(), "1.0.3");

        assert!(validate_define_word("").is_err());
        assert!(validate_define_word("bad\nword").is_err());
        assert!(validate_define_word(&"a".repeat(129)).is_err());
        assert_eq!(validate_define_word("  ephemeral ").unwrap(), "ephemeral");

        assert!(validate_audio_kind("midi").is_err());
        assert_eq!(validate_audio_kind("output").unwrap(), "output");
        assert_eq!(validate_audio_kind("input").unwrap(), "input");

        assert!(validate_share_service("twitter").is_err());
        assert_eq!(validate_share_service("airdrop").unwrap(), "airdrop");
        assert_eq!(validate_share_service("mail").unwrap(), "mail");
        assert_eq!(validate_share_service("messages").unwrap(), "messages");

        let dir = tempfile::tempdir().unwrap();
        assert!(share_file(&dir.path().join("missing.txt"), "airdrop").is_err());
    }
}
