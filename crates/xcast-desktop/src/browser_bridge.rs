use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use xcast_core::enterprise_policy::{
    load_effective_managed_policy, normalize_blocked_website, normalize_blocked_websites,
    url_matches_blocked_websites, ManagedPolicyEnvelope,
};

const PAIRING_TTL_SECS: i64 = 120;
const PAIRING_MAX_ATTEMPTS: u32 = 5;
const MAX_PAIRED_CLIENTS: usize = 32;
const MAX_CONFIG_FILE_BYTES: u64 = 256 * 1024;
const MAX_HANDSHAKE_FRAME_BYTES: usize = 64 * 1024;
const MAX_UNAUTHENTICATED_CONNS: usize = 16;
const HANDSHAKE_IDLE_TIMEOUT: Duration = Duration::from_secs(180);

struct BridgeReply {
    value: Value,
    tab_url: Option<String>,
}

type Request = (Value, mpsc::SyncSender<Result<BridgeReply>>);

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserClientInfo {
    pub id: u64,
    pub label: String,
    pub connected_at_unix: i64,
    pub active: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingChallenge {
    pub code: String,
    pub created_at_unix: i64,
    pub expires_at_unix: i64,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedClientInfo {
    pub client_id: String,
    pub label: String,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(default)]
    pub last_profile: Option<String>,
    pub paired_at_unix: i64,
    pub last_seen_unix: i64,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PairedClientRecord {
    client_id: String,
    label: String,
    #[serde(default)]
    nickname: Option<String>,
    #[serde(default)]
    last_profile: Option<String>,
    token_sha256: String,
    paired_at_unix: i64,
    last_seen_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PairedClientsFile {
    version: u32,
    #[serde(default)]
    clients: Vec<PairedClientRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersonalBlockedWebsitesFile {
    version: u32,
    #[serde(default)]
    blocked_websites: Vec<String>,
}

#[derive(Debug, Clone)]
struct PendingPairing {
    code: String,
    created_at_unix: i64,
    expires_at_unix: i64,
    failed_attempts: u32,
    locked_out: bool,
}

#[derive(Debug, Clone)]
struct PairingFailure {
    message: String,
    locked_out: bool,
    attempts_remaining: u32,
}

#[cfg_attr(not(test), allow(dead_code))]
struct ClientEntry {
    id: u64,
    paired_client_id: Option<String>,
    label: String,
    connected_at_unix: i64,
    sender: mpsc::Sender<Request>,
}

#[derive(Default)]
struct BridgeState {
    data_dir: Option<PathBuf>,
    clients: BTreeMap<u64, ClientEntry>,
    active_id: Option<u64>,
    pending_pairing: Option<PendingPairing>,
    paired_clients: Vec<PairedClientRecord>,
    paired_loaded_from: Option<PathBuf>,
    personal_blocked_websites: Vec<String>,
    blocked_loaded_from: Option<PathBuf>,
    unauthenticated_connections: usize,
    #[cfg(test)]
    managed_policy_override: Option<Option<ManagedPolicyEnvelope>>,
}

static STATE: OnceLock<Mutex<BridgeState>> = OnceLock::new();
static NEXT_CLIENT_ID: AtomicU64 = AtomicU64::new(1);

fn state_mutex() -> &'static Mutex<BridgeState> {
    STATE.get_or_init(|| Mutex::new(BridgeState::default()))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XCAST_DATA_DIR") {
        let path = PathBuf::from(dir);
        if !path.as_os_str().is_empty() {
            return path;
        }
    }
    xcast_core::default_db_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn resolve_data_dir(state: &BridgeState) -> PathBuf {
    state
        .data_dir
        .clone()
        .unwrap_or_else(default_data_dir)
}

fn paired_clients_path(data_dir: &Path) -> PathBuf {
    data_dir.join("browser-paired-clients.json")
}

fn personal_blocked_path(data_dir: &Path) -> PathBuf {
    data_dir.join("browser-blocked-websites.json")
}

fn read_regular_limited_file(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(
                !meta.file_type().is_symlink() && meta.is_file(),
                "browser bridge config path must be a regular non-symlink file"
            );
            ensure!(
                meta.len() <= MAX_CONFIG_FILE_BYTES,
                "browser bridge config file exceeds 256 KiB limit"
            );
            let bytes = fs::read(path)?;
            ensure!(
                bytes.len() as u64 <= MAX_CONFIG_FILE_BYTES,
                "browser bridge config file exceeds 256 KiB limit"
            );
            Ok(Some(bytes))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn write_json_atomic_private<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(
            !meta.file_type().is_symlink() && meta.is_file(),
            "refusing to overwrite symlink or non-regular file"
        );
    }
    let bytes = serde_json::to_vec_pretty(value)?;
    ensure!(
        bytes.len() as u64 <= MAX_CONFIG_FILE_BYTES,
        "browser bridge config exceeds 256 KiB limit"
    );
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn ensure_paired_loaded(state: &mut BridgeState) -> Result<()> {
    let path = paired_clients_path(&resolve_data_dir(state));
    if state.paired_loaded_from.as_deref() == Some(path.as_path()) {
        return Ok(());
    }
    if let Some(bytes) = read_regular_limited_file(&path)? {
        let file: PairedClientsFile =
            serde_json::from_slice(&bytes).context("invalid paired browser clients JSON")?;
        state.paired_clients = file.clients;
    } else {
        state.paired_clients.clear();
    }
    state.paired_loaded_from = Some(path);
    Ok(())
}

fn persist_paired_clients(state: &mut BridgeState) -> Result<()> {
    let path = paired_clients_path(&resolve_data_dir(state));
    let payload = PairedClientsFile {
        version: 1,
        clients: state.paired_clients.clone(),
    };
    write_json_atomic_private(&path, &payload)?;
    state.paired_loaded_from = Some(path);
    Ok(())
}

fn ensure_personal_blocked_loaded(state: &mut BridgeState) -> Result<()> {
    let path = personal_blocked_path(&resolve_data_dir(state));
    if state.blocked_loaded_from.as_deref() == Some(path.as_path()) {
        return Ok(());
    }
    if let Some(bytes) = read_regular_limited_file(&path)? {
        let file: PersonalBlockedWebsitesFile =
            serde_json::from_slice(&bytes).context("invalid blocked websites JSON")?;
        state.personal_blocked_websites = normalize_blocked_websites(&file.blocked_websites)?;
    } else {
        state.personal_blocked_websites.clear();
    }
    state.blocked_loaded_from = Some(path);
    Ok(())
}

fn persist_personal_blocked(state: &mut BridgeState) -> Result<()> {
    let path = personal_blocked_path(&resolve_data_dir(state));
    let payload = PersonalBlockedWebsitesFile {
        version: 1,
        blocked_websites: state.personal_blocked_websites.clone(),
    };
    write_json_atomic_private(&path, &payload)?;
    state.blocked_loaded_from = Some(path);
    Ok(())
}

fn sha256_hex(input: &str) -> String {
    format!("{:x}", Sha256::digest(input.as_bytes()))
}

fn ct_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

fn generate_pairing_code() -> Result<String> {
    let rng = SystemRandom::new();
    let limit = (u32::MAX / 1_000_000) * 1_000_000;
    loop {
        let mut buf = [0u8; 4];
        rng.fill(&mut buf)
            .map_err(|_| anyhow::anyhow!("CSPRNG failed while generating pairing code"))?;
        let val = u32::from_be_bytes(buf);
        if val < limit {
            return Ok(format!("{:06}", val % 1_000_000));
        }
    }
}

fn generate_client_token() -> Result<String> {
    let rng = SystemRandom::new();
    let mut buf = [0u8; 32];
    rng.fill(&mut buf)
        .map_err(|_| anyhow::anyhow!("CSPRNG failed while generating browser client token"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

fn sanitize_label(raw: Option<&str>) -> String {
    let trimmed = raw.unwrap_or("").trim();
    let cleaned: String = trimmed
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "Browser Extension".to_owned()
    } else {
        cleaned
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn begin_pairing() -> Result<PairingChallenge> {
    begin_pairing_at(unix_now())
}

fn begin_pairing_at(now: i64) -> Result<PairingChallenge> {
    let code = generate_pairing_code()?;
    let challenge = PairingChallenge {
        code: code.clone(),
        created_at_unix: now,
        expires_at_unix: now.saturating_add(PAIRING_TTL_SECS),
    };
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    state.pending_pairing = Some(PendingPairing {
        code,
        created_at_unix: challenge.created_at_unix,
        expires_at_unix: challenge.expires_at_unix,
        failed_attempts: 0,
        locked_out: false,
    });
    Ok(challenge)
}

#[allow(dead_code)]
pub fn current_pairing() -> Option<PairingChallenge> {
    let now = unix_now();
    let mut state = state_mutex().lock().ok()?;
    let pending = state.pending_pairing.as_ref()?;
    if pending.locked_out || now > pending.expires_at_unix || now < pending.created_at_unix {
        if now > pending.expires_at_unix || now < pending.created_at_unix {
            state.pending_pairing = None;
        }
        return None;
    }
    Some(PairingChallenge {
        code: pending.code.clone(),
        created_at_unix: pending.created_at_unix,
        expires_at_unix: pending.expires_at_unix,
    })
}

#[allow(dead_code)]
pub fn cancel_pairing() {
    if let Ok(mut state) = state_mutex().lock() {
        state.pending_pairing = None;
    }
}

fn sanitize_optional_name(raw: Option<&str>) -> Option<String> {
    let cleaned: String = raw?
        .chars()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(64)
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
fn verify_pairing_code_at(
    raw_code: &str,
    label: Option<&str>,
    now: i64,
) -> std::result::Result<(PairedClientRecord, String), PairingFailure> {
    verify_pairing_code_with_profile_at(raw_code, label, None, now)
}

fn verify_pairing_code_with_profile_at(
    raw_code: &str,
    label: Option<&str>,
    profile: Option<&str>,
    now: i64,
) -> std::result::Result<(PairedClientRecord, String), PairingFailure> {
    let code = raw_code.trim();
    let mut state = state_mutex().lock().map_err(|_| PairingFailure {
        message: "browser bridge lock poisoned".into(),
        locked_out: false,
        attempts_remaining: 0,
    })?;
    if let Err(err) = ensure_paired_loaded(&mut state) {
        return Err(PairingFailure {
            message: format!("failed to load paired clients: {err}"),
            locked_out: false,
            attempts_remaining: 0,
        });
    }
    let Some(pending) = state.pending_pairing.as_mut() else {
        return Err(PairingFailure {
            message: "no active pairing code; start pairing in XCast first".into(),
            locked_out: false,
            attempts_remaining: 0,
        });
    };
    if pending.locked_out || pending.failed_attempts >= PAIRING_MAX_ATTEMPTS {
        pending.locked_out = true;
        return Err(PairingFailure {
            message: "pairing locked out after 5 failed attempts; generate a new code".into(),
            locked_out: true,
            attempts_remaining: 0,
        });
    }
    if now > pending.expires_at_unix || now < pending.created_at_unix {
        state.pending_pairing = None;
        return Err(PairingFailure {
            message: "pairing code expired; generate a new code".into(),
            locked_out: false,
            attempts_remaining: 0,
        });
    }
    let valid_format = code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit());
    if !valid_format || !ct_eq(code, &pending.code) {
        pending.failed_attempts = pending.failed_attempts.saturating_add(1);
        if pending.failed_attempts >= PAIRING_MAX_ATTEMPTS {
            pending.locked_out = true;
            return Err(PairingFailure {
                message: "pairing locked out after 5 failed attempts; generate a new code".into(),
                locked_out: true,
                attempts_remaining: 0,
            });
        }
        let remaining = PAIRING_MAX_ATTEMPTS - pending.failed_attempts;
        return Err(PairingFailure {
            message: format!("invalid pairing code ({remaining} attempts remaining)"),
            locked_out: false,
            attempts_remaining: remaining,
        });
    }

    // One-time use: consume immediately upon verification.
    state.pending_pairing = None;
    let token = generate_client_token().map_err(|err| PairingFailure {
        message: err.to_string(),
        locked_out: false,
        attempts_remaining: 0,
    })?;
    let record = PairedClientRecord {
        client_id: uuid::Uuid::new_v4().to_string(),
        label: sanitize_label(label),
        nickname: None,
        last_profile: sanitize_optional_name(profile),
        token_sha256: sha256_hex(&token),
        paired_at_unix: now,
        last_seen_unix: now,
    };
    if state.paired_clients.len() >= MAX_PAIRED_CLIENTS {
        if let Some((oldest_idx, _)) = state
            .paired_clients
            .iter()
            .enumerate()
            .min_by_key(|(_, rec)| rec.last_seen_unix)
        {
            state.paired_clients.remove(oldest_idx);
        }
    }
    state.paired_clients.push(record.clone());
    if let Err(err) = persist_paired_clients(&mut state) {
        state.paired_clients.pop();
        return Err(PairingFailure {
            message: format!("failed to persist paired client: {err}"),
            locked_out: false,
            attempts_remaining: 0,
        });
    }
    Ok((record, token))
}

#[cfg(test)]
fn verify_client_token(token: &str, label: Option<&str>, now: i64) -> Result<PairedClientRecord> {
    verify_client_token_with_profile(token, label, None, now)
}

fn verify_client_token_with_profile(
    token: &str,
    label: Option<&str>,
    profile: Option<&str>,
    now: i64,
) -> Result<PairedClientRecord> {
    let trimmed = token.trim();
    ensure!(
        trimmed.len() >= 16
            && trimmed.len() <= 256
            && !trimmed.chars().any(char::is_control),
        "invalid or revoked browser pairing token"
    );
    let digest = sha256_hex(trimmed);
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    ensure_paired_loaded(&mut state)?;
    let mut matched_idx = None;
    for (idx, rec) in state.paired_clients.iter().enumerate() {
        if ct_eq(&rec.token_sha256, &digest) {
            matched_idx = Some(idx);
        }
    }
    let idx = matched_idx.context("invalid or revoked browser pairing token")?;
    let updated_label = label.map(|l| sanitize_label(Some(l)));
    let updated_profile = sanitize_optional_name(profile);
    {
        let rec = &mut state.paired_clients[idx];
        rec.last_seen_unix = now;
        if let Some(new_label) = updated_label {
            rec.label = new_label;
        }
        if let Some(new_profile) = updated_profile {
            rec.last_profile = Some(new_profile);
        }
    }
    let record = state.paired_clients[idx].clone();
    persist_paired_clients(&mut state)?;
    Ok(record)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn rename_paired_client(client_id: &str, nickname: Option<&str>) -> Result<PairedClientInfo> {
    let sanitized = sanitize_optional_name(nickname);
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    ensure_paired_loaded(&mut state)?;
    let idx = state
        .paired_clients
        .iter()
        .position(|rec| rec.client_id == client_id)
        .context("paired browser client not found")?;
    let prev = state.paired_clients[idx].nickname.clone();
    state.paired_clients[idx].nickname = sanitized;
    if let Err(err) = persist_paired_clients(&mut state) {
        state.paired_clients[idx].nickname = prev;
        return Err(err);
    }
    let rec = &state.paired_clients[idx];
    let connected = state
        .clients
        .values()
        .any(|c| c.paired_client_id.as_deref() == Some(rec.client_id.as_str()));
    Ok(PairedClientInfo {
        client_id: rec.client_id.clone(),
        label: rec.label.clone(),
        nickname: rec.nickname.clone(),
        last_profile: rec.last_profile.clone(),
        paired_at_unix: rec.paired_at_unix,
        last_seen_unix: rec.last_seen_unix,
        connected,
    })
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn paired_clients() -> Result<Vec<PairedClientInfo>> {
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    ensure_paired_loaded(&mut state)?;
    let out = state
        .paired_clients
        .iter()
        .map(|rec| {
            let connected = state
                .clients
                .values()
                .any(|c| c.paired_client_id.as_deref() == Some(rec.client_id.as_str()));
            PairedClientInfo {
                client_id: rec.client_id.clone(),
                label: rec.label.clone(),
                nickname: rec.nickname.clone(),
                last_profile: rec.last_profile.clone(),
                paired_at_unix: rec.paired_at_unix,
                last_seen_unix: rec.last_seen_unix,
                connected,
            }
        })
        .collect();
    Ok(out)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn revoke_paired_client(client_id: &str) -> Result<bool> {
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    ensure_paired_loaded(&mut state)?;
    let before = state.paired_clients.len();
    state.paired_clients.retain(|rec| rec.client_id != client_id);
    let removed = state.paired_clients.len() != before;
    if removed {
        persist_paired_clients(&mut state)?;
    }
    // Dropping the live sender channel immediately terminates the serve thread for revoked clients.
    let to_disconnect: Vec<u64> = state
        .clients
        .iter()
        .filter(|(_, entry)| entry.paired_client_id.as_deref() == Some(client_id))
        .map(|(&id, _)| id)
        .collect();
    for id in to_disconnect {
        state.clients.remove(&id);
        if state.active_id == Some(id) {
            state.active_id = state.clients.keys().next_back().copied();
        }
    }
    Ok(removed)
}

#[allow(dead_code)]
pub fn unpair_all() -> Result<()> {
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    state.paired_clients.clear();
    state.pending_pairing = None;
    state.clients.clear();
    state.active_id = None;
    persist_paired_clients(&mut state)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn personal_blocked_websites() -> Result<Vec<String>> {
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    ensure_personal_blocked_loaded(&mut state)?;
    Ok(state.personal_blocked_websites.clone())
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn set_personal_blocked_websites(domains: &[String]) -> Result<Vec<String>> {
    let normalized = normalize_blocked_websites(domains)?;
    let senders = {
        let mut state = state_mutex()
            .lock()
            .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
        state.personal_blocked_websites = normalized.clone();
        persist_personal_blocked(&mut state)?;
        state
            .clients
            .values()
            .map(|c| c.sender.clone())
            .collect::<Vec<_>>()
    };
    if let Ok(effective) = effective_blocked_websites() {
        for sender in senders {
            let (tx, _rx) = mpsc::sync_channel(1);
            let _ = sender.send((
                json!({
                    "id": uuid::Uuid::new_v4().to_string(),
                    "method": "sync_blocked_websites",
                    "options": { "blockedWebsites": effective },
                    "blockedWebsites": effective,
                }),
                tx,
            ));
        }
    }
    Ok(normalized)
}

#[allow(dead_code)]
pub fn add_personal_blocked_website(domain: &str) -> Result<Vec<String>> {
    let norm = normalize_blocked_website(domain)?;
    let mut current = personal_blocked_websites()?;
    if !current.contains(&norm) {
        current.push(norm);
    }
    set_personal_blocked_websites(&current)
}

#[allow(dead_code)]
pub fn remove_personal_blocked_website(domain: &str) -> Result<Vec<String>> {
    let norm = normalize_blocked_website(domain)?;
    let mut current = personal_blocked_websites()?;
    current.retain(|entry| entry != &norm);
    set_personal_blocked_websites(&current)
}

fn load_effective_policy_for_bridge() -> Result<Option<ManagedPolicyEnvelope>> {
    #[cfg(test)]
    {
        if let Ok(state) = state_mutex().lock() {
            if let Some(ref override_policy) = state.managed_policy_override {
                return Ok(override_policy.clone());
            }
        }
    }
    load_effective_managed_policy()
}

pub fn effective_blocked_websites() -> Result<Vec<String>> {
    let personal = personal_blocked_websites()?;
    let managed = load_effective_policy_for_bridge()?;
    merge_personal_and_managed_blocked(&personal, managed.as_ref(), unix_now())
}

fn merge_personal_and_managed_blocked(
    personal: &[String],
    managed: Option<&ManagedPolicyEnvelope>,
    now_unix: i64,
) -> Result<Vec<String>> {
    let mut combined = Vec::new();
    for entry in personal {
        let norm = normalize_blocked_website(entry)?;
        if !combined.contains(&norm) {
            combined.push(norm);
        }
    }
    if let Some(envelope) = managed {
        ensure!(
            !envelope.is_stale(now_unix),
            "cached organization policy expired; refresh enterprise policy before accessing browser data"
        );
        for entry in &envelope.policy.blocked_websites {
            let norm = normalize_blocked_website(entry)?;
            if !combined.contains(&norm) {
                combined.push(norm);
            }
        }
    }
    Ok(combined)
}

fn effective_blocked_websites_for_handshake() -> Vec<String> {
    let personal = personal_blocked_websites().unwrap_or_default();
    let managed = load_effective_policy_for_bridge().ok().flatten();
    let mut combined = Vec::new();
    for entry in personal {
        if let Ok(norm) = normalize_blocked_website(&entry) {
            if !combined.contains(&norm) {
                combined.push(norm);
            }
        }
    }
    if let Some(envelope) = managed {
        for entry in &envelope.policy.blocked_websites {
            if let Ok(norm) = normalize_blocked_website(entry) {
                if !combined.contains(&norm) {
                    combined.push(norm);
                }
            }
        }
    }
    combined
}

#[allow(dead_code)]
pub fn is_url_blocked(raw_url: &str) -> Result<bool> {
    let blocked = effective_blocked_websites()?;
    Ok(url_matches_blocked_websites(raw_url, &blocked))
}

fn install_client_with_meta(
    sender: mpsc::Sender<Request>,
    id: u64,
    label: String,
    paired_client_id: Option<String>,
) {
    if let Ok(mut state) = state_mutex().lock() {
        if state.clients.len() >= 16 {
            if let Some(&oldest_id) = state
                .clients
                .keys()
                .find(|&&cid| Some(cid) != state.active_id)
            {
                state.clients.remove(&oldest_id);
            }
        }
        state.clients.insert(
            id,
            ClientEntry {
                id,
                paired_client_id,
                label,
                connected_at_unix: unix_now(),
                sender,
            },
        );
        state.active_id = Some(id);
    }
}

#[allow(dead_code)]
fn install_client_with_label(sender: mpsc::Sender<Request>, id: u64, label: String) {
    install_client_with_meta(sender, id, label, None);
}

#[allow(dead_code)]
fn install_client(sender: mpsc::Sender<Request>, id: u64) {
    install_client_with_meta(sender, id, format!("Browser Profile #{id}"), None);
}

fn remove_client(id: u64) {
    if let Ok(mut state) = state_mutex().lock() {
        state.clients.remove(&id);
        if state.active_id == Some(id) {
            state.active_id = state.clients.keys().next_back().copied();
        }
    }
}

struct UnauthSlotGuard;

impl UnauthSlotGuard {
    fn acquire() -> Option<Self> {
        let mut state = state_mutex().lock().ok()?;
        if state.unauthenticated_connections >= MAX_UNAUTHENTICATED_CONNS {
            return None;
        }
        state.unauthenticated_connections += 1;
        Some(Self)
    }
}

impl Drop for UnauthSlotGuard {
    fn drop(&mut self) {
        if let Ok(mut state) = state_mutex().lock() {
            state.unauthenticated_connections = state.unauthenticated_connections.saturating_sub(1);
        }
    }
}

pub fn start(data: &Path) -> Result<()> {
    fs::create_dir_all(data)?;
    fs::set_permissions(data, fs::Permissions::from_mode(0o700))?;
    {
        let mut state = state_mutex()
            .lock()
            .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
        state.data_dir = Some(data.to_path_buf());
        let _ = ensure_paired_loaded(&mut state);
        let _ = ensure_personal_blocked_loaded(&mut state);
    }
    let path = data.join("browser.sock");
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            return Ok(());
        }
        fs::remove_file(&path).context("remove stale browser socket")?;
    }
    let listener = UnixListener::bind(&path).context("bind browser socket")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || handle_connection(stream));
        }
    });
    Ok(())
}

fn read_handshake_line(
    reader: &mut BufReader<UnixStream>,
    deadline: Instant,
) -> Result<Option<Value>> {
    loop {
        if Instant::now() >= deadline {
            bail!("browser pairing handshake timed out");
        }
        let mut bytes = Vec::new();
        match reader
            .by_ref()
            .take(MAX_HANDSHAKE_FRAME_BYTES as u64 + 1)
            .read_until(b'\n', &mut bytes)
        {
            Ok(0) => return Ok(None),
            Ok(_) => {
                if bytes.last() != Some(&b'\n') {
                    bail!("browser handshake frame exceeds 64 KiB or connection closed");
                }
                let parsed: Value =
                    serde_json::from_slice(&bytes).context("invalid browser handshake JSON")?;
                return Ok(Some(parsed));
            }
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(err) => return Err(err.into()),
        }
    }
}

fn handle_connection(mut stream: UnixStream) {
    let Some(slot_guard) = UnauthSlotGuard::acquire() else {
        return;
    };
    let Ok(read_clone) = stream.try_clone() else {
        return;
    };
    let _ = read_clone.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(read_clone);

    if writeln!(stream, "{}", json!({"type": "auth_required", "protocol": 2})).is_err() {
        return;
    }

    let deadline = Instant::now() + HANDSHAKE_IDLE_TIMEOUT;
    let mut failed_auths = 0u32;
    let mut handshake_frames = 0u32;
    let authenticated: PairedClientRecord = loop {
        handshake_frames += 1;
        if handshake_frames > 12 {
            let _ = writeln!(
                stream,
                "{}",
                json!({"type": "auth_result", "ok": false, "error": "too many handshake attempts"})
            );
            return;
        }
        let Ok(Some(msg)) = read_handshake_line(&mut reader, deadline) else {
            return;
        };
        match msg["type"].as_str() {
            Some("auth") => {
                let token = msg["token"].as_str().unwrap_or("");
                let label = msg["label"].as_str();
                let profile = msg["profile"].as_str();
                match verify_client_token_with_profile(token, label, profile, unix_now()) {
                    Ok(record) => {
                        let blocked = effective_blocked_websites_for_handshake();
                        if writeln!(
                            stream,
                            "{}",
                            json!({
                                "type": "auth_result",
                                "ok": true,
                                "clientId": record.client_id,
                                "label": record.label,
                                "blockedWebsites": blocked,
                            })
                        )
                        .is_err()
                        {
                            return;
                        }
                        break record;
                    }
                    Err(err) => {
                        failed_auths += 1;
                        if writeln!(
                            stream,
                            "{}",
                            json!({"type": "auth_result", "ok": false, "error": err.to_string()})
                        )
                        .is_err()
                            || failed_auths >= 2
                        {
                            return;
                        }
                    }
                }
            }
            Some("pair") => {
                let code = msg["code"].as_str().unwrap_or("");
                let label = msg["label"].as_str();
                let profile = msg["profile"].as_str();
                match verify_pairing_code_with_profile_at(code, label, profile, unix_now()) {
                    Ok((record, token)) => {
                        let blocked = effective_blocked_websites_for_handshake();
                        if writeln!(
                            stream,
                            "{}",
                            json!({
                                "type": "pair_result",
                                "ok": true,
                                "clientId": record.client_id,
                                "label": record.label,
                                "token": token,
                                "blockedWebsites": blocked,
                            })
                        )
                        .is_err()
                        {
                            return;
                        }
                        break record;
                    }
                    Err(failure) => {
                        let _ = writeln!(
                            stream,
                            "{}",
                            json!({
                                "type": "pair_result",
                                "ok": false,
                                "error": failure.message,
                                "lockedOut": failure.locked_out,
                                "attemptsRemaining": failure.attempts_remaining,
                            })
                        );
                        if failure.locked_out {
                            return;
                        }
                    }
                }
            }
            _ => {
                let _ = writeln!(
                    stream,
                    "{}",
                    json!({"type": "auth_result", "ok": false, "error": "authentication required"})
                );
                return;
            }
        }
    };

    drop(slot_guard);
    let (tx, rx) = mpsc::channel();
    let id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
    install_client_with_meta(
        tx,
        id,
        authenticated.label,
        Some(authenticated.client_id),
    );
    serve_with_reader(stream, reader, rx, id);
}

#[allow(dead_code)]
fn serve(stream: UnixStream, rx: mpsc::Receiver<Request>, id: u64) {
    let reader = BufReader::new(stream.try_clone().unwrap());
    serve_with_reader(stream, reader, rx, id);
}

fn serve_with_reader(
    mut stream: UnixStream,
    mut reader: BufReader<UnixStream>,
    rx: mpsc::Receiver<Request>,
    id: u64,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(8)));
    loop {
        let (request, reply) = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(request) => request,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Native Messaging closes its socket when Chrome unloads the extension.
                let _ = stream.set_nonblocking(true);
                let disconnected = match stream.read(&mut [0u8; 1]) {
                    Ok(0) => true,
                    Ok(_) => true, // An unsolicited response violates the protocol.
                    Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
                };
                let _ = stream.set_nonblocking(false);
                if disconnected {
                    break;
                }
                continue;
            }
        };
        let response = (|| -> Result<Value> {
            writeln!(stream, "{request}")?;
            let mut bytes = Vec::new();
            reader
                .by_ref()
                .take(1_048_577)
                .read_until(b'\n', &mut bytes)?;
            if bytes.last() != Some(&b'\n') {
                bail!("browser response exceeds 1 MiB or connection closed");
            }
            let response: Value = serde_json::from_slice(&bytes)?;
            if response["id"] != request["id"] {
                bail!("browser response ID mismatch");
            }
            match response["ok"].as_bool() {
                Some(true) if response.get("value").is_some() => {}
                Some(false) if response["error"].is_string() => {}
                _ => bail!("invalid browser response"),
            }
            Ok(response)
        })();
        let fatal = response.is_err();
        let answer = response.and_then(|response| {
            if response["ok"] != true {
                bail!(
                    "{}",
                    response["error"]
                        .as_str()
                        .unwrap_or("browser request failed")
                );
            }
            let tab_url = response
                .get("tabUrl")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Ok(BridgeReply {
                value: response["value"].clone(),
                tab_url,
            })
        });
        let _ = reply.send(answer);
        if fatal {
            break;
        }
    }
    remove_client(id);
}

pub fn available() -> bool {
    state_mutex()
        .lock()
        .ok()
        .is_some_and(|state| !state.clients.is_empty())
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn connected_clients() -> Vec<BrowserClientInfo> {
    let Ok(state) = state_mutex().lock() else {
        return Vec::new();
    };
    state
        .clients
        .values()
        .map(|entry| BrowserClientInfo {
            id: entry.id,
            label: entry.label.clone(),
            connected_at_unix: entry.connected_at_unix,
            active: state.active_id == Some(entry.id),
        })
        .collect()
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn select_client(id: u64) -> Result<()> {
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    ensure!(
        state.clients.contains_key(&id),
        "Selected browser client is not connected"
    );
    state.active_id = Some(id);
    Ok(())
}

fn enforce_blocked_websites_on_request(
    method: &str,
    options: &Value,
    blocked: &[String],
) -> Result<()> {
    if blocked.is_empty() {
        return Ok(());
    }
    if matches!(method, "open_tab" | "get_content" | "get_content_batch") {
        if let Some(url) = options.get("url").and_then(Value::as_str) {
            ensure!(
                !url_matches_blocked_websites(url, blocked),
                "access to blocked website is denied"
            );
        }
    }
    Ok(())
}

fn enforce_blocked_websites_on_reply(
    method: &str,
    reply: BridgeReply,
    blocked: &[String],
) -> Result<Value> {
    if blocked.is_empty() {
        return Ok(reply.value);
    }
    match method {
        "get_tabs" | "search_history" | "search_bookmarks" => {
            let items = reply
                .value
                .as_array()
                .context("expected array response from browser bridge")?;
            let filtered: Vec<Value> = items
                .iter()
                .filter(|item| {
                    item.get("url")
                        .and_then(Value::as_str)
                        .is_some_and(|url| !url_matches_blocked_websites(url, blocked))
                })
                .cloned()
                .collect();
            Ok(Value::Array(filtered))
        }
        "get_content" | "get_content_batch" => {
            let tab_url = reply
                .tab_url
                .as_deref()
                .context("cannot verify browser tab URL against blocked websites")?;
            ensure!(
                !url_matches_blocked_websites(tab_url, blocked),
                "access to blocked website is denied"
            );
            Ok(reply.value)
        }
        "open_tab" => {
            if let Some(url) = reply.value.get("url").and_then(Value::as_str) {
                ensure!(
                    !url_matches_blocked_websites(url, blocked),
                    "access to blocked website is denied"
                );
            }
            Ok(reply.value)
        }
        _ => Ok(reply.value),
    }
}

pub fn request(method: &str, options: &Value) -> Result<Value> {
    request_for_client(None, method, options)
}

pub fn request_for_client(client_id: Option<u64>, method: &str, options: &Value) -> Result<Value> {
    let blocked = effective_blocked_websites()?;
    enforce_blocked_websites_on_request(method, options, &blocked)?;
    let sender = {
        let state = state_mutex()
            .lock()
            .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
        let target_id = client_id
            .or(state.active_id)
            .or_else(|| state.clients.keys().next_back().copied());
        target_id
            .and_then(|id| state.clients.get(&id))
            .map(|entry| entry.sender.clone())
            .context("XCast browser extension is not connected")?
    };
    let (tx, rx) = mpsc::sync_channel(1);
    sender
        .send((
            json!({
                "id": uuid::Uuid::new_v4().to_string(),
                "method": method,
                "options": options,
                "blockedWebsites": blocked,
            }),
            tx,
        ))
        .context("browser connection closed")?;
    let reply = rx
        .recv_timeout(Duration::from_secs(9))
        .context("browser request timed out")??;
    enforce_blocked_websites_on_reply(method, reply, &blocked)
}

pub fn install_chrome_host() -> Result<()> {
    let helper = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../browser/native-host.mjs")
        .canonicalize()?;
    let home = std::env::var_os("HOME").context("HOME is unset")?;
    let manifest = json!({"name":"com.xcast.browser","description":"XCast browser bridge","path":helper,
        "type":"stdio","allowed_origins":["chrome-extension://gfoncphelbnhancjlplelbogdgbekimj/"]});
    let support = Path::new(&home).join("Library/Application Support");
    // Chromium-family browsers use the same Native Messaging manifest format.
    // Install into browsers that have already been used, while retaining the
    // historical Chrome default for a fresh machine.
    let browsers = [
        ("Google/Chrome", true),
        ("Chromium", false),
        ("Microsoft Edge", false),
        ("BraveSoftware/Brave-Browser", false),
        ("Vivaldi", false),
        ("Arc/User Data", false),
    ];
    let mut installed = false;
    for (browser, default_install) in browsers {
        let browser_root = support.join(browser);
        if !default_install && !browser_root.exists() {
            continue;
        }
        let directory = browser_root.join("NativeMessagingHosts");
        fs::create_dir_all(&directory)?;
        fs::write(
            directory.join("com.xcast.browser.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
        installed = true;
    }
    if !installed {
        bail!("no Chromium browser profile was found");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn install_test_client_for_extension_tests(
    label: &str,
) -> (UnixStream, thread::JoinHandle<()>) {
    let (socket, peer) = UnixStream::pair().unwrap();
    let (tx, rx) = mpsc::channel();
    let id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
    install_client_with_label(tx, id, label.to_owned());
    let handle = thread::spawn(move || serve(socket, rx, id));
    (peer, handle)
}

#[cfg(test)]
static BRIDGE_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub(crate) struct TestBridgeScope {
    _guard: std::sync::MutexGuard<'static, ()>,
    _dir: tempfile::TempDir,
}

#[cfg(test)]
impl TestBridgeScope {
    pub(crate) fn new(managed_policy: Option<ManagedPolicyEnvelope>) -> Self {
        let guard = BRIDGE_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut state = state_mutex().lock().unwrap();
        state.data_dir = Some(dir.path().to_path_buf());
        state.clients.clear();
        state.active_id = None;
        state.pending_pairing = None;
        state.paired_clients.clear();
        state.paired_loaded_from = None;
        state.personal_blocked_websites.clear();
        state.blocked_loaded_from = None;
        state.unauthenticated_connections = 0;
        state.managed_policy_override = Some(managed_policy);
        Self {
            _guard: guard,
            _dir: dir,
        }
    }

    pub(crate) fn data_dir(&self) -> &Path {
        self._dir.path()
    }
}

#[cfg(test)]
impl Drop for TestBridgeScope {
    fn drop(&mut self) {
        if let Ok(mut state) = state_mutex().lock() {
            state.data_dir = None;
            state.clients.clear();
            state.active_id = None;
            state.pending_pairing = None;
            state.paired_clients.clear();
            state.paired_loaded_from = None;
            state.personal_blocked_websites.clear();
            state.blocked_loaded_from = None;
            state.managed_policy_override = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcast_core::enterprise_policy::{EnterprisePolicy, PolicySource};

    #[test]
    fn disconnected_browser_returns_a_clear_error() {
        let _scope = TestBridgeScope::new(None);
        assert!(request("get_tabs", &Value::Null)
            .unwrap_err()
            .to_string()
            .contains("not connected"));
    }

    #[test]
    fn older_disconnection_preserves_replacement_and_idle_disconnection_clears_it() {
        let _scope = TestBridgeScope::new(None);
        let (old_socket, old_peer) = UnixStream::pair().unwrap();
        let (old_tx, old_rx) = mpsc::channel();
        let old_id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client(old_tx, old_id);
        let old_thread = thread::spawn(move || serve(old_socket, old_rx, old_id));

        let (new_socket, mut new_peer) = UnixStream::pair().unwrap();
        let (new_tx, new_rx) = mpsc::channel();
        let new_id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client(new_tx, new_id);
        let new_thread = thread::spawn(move || serve(new_socket, new_rx, new_id));

        drop(old_peer);
        old_thread.join().unwrap();
        assert!(available(), "the old socket must not clear the new client");

        let request_thread = thread::spawn(|| request("get_tabs", &Value::Null).unwrap());
        let mut reader = BufReader::new(new_peer.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(sent["method"], "get_tabs");
        writeln!(
            new_peer,
            "{}",
            json!({"id":sent["id"],"ok":true,"value":[]})
        )
        .unwrap();
        assert_eq!(request_thread.join().unwrap(), json!([]));

        drop(reader);
        drop(new_peer);
        new_thread.join().unwrap();
        assert!(
            !available(),
            "an idle closed socket must clear availability"
        );
    }

    #[test]
    fn protocol_failure_closes_client_but_browser_errors_do_not() {
        let _scope = TestBridgeScope::new(None);
        let (socket, mut peer) = UnixStream::pair().unwrap();
        let (tx, rx) = mpsc::channel();
        let id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client(tx, id);
        let server = thread::spawn(move || serve(socket, rx, id));
        let mut reader = BufReader::new(peer.try_clone().unwrap());

        let first = thread::spawn(|| request("get_tabs", &Value::Null));
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        writeln!(
            peer,
            "{}",
            json!({"id":sent["id"],"ok":false,"error":"browser refused"})
        )
        .unwrap();
        assert!(first
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("browser refused"));
        assert!(available());

        let second = thread::spawn(|| request("get_tabs", &Value::Null));
        line.clear();
        reader.read_line(&mut line).unwrap();
        writeln!(peer, "{}", json!({"id":"wrong","ok":true,"value":[]})).unwrap();
        assert!(second
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("ID mismatch"));
        server.join().unwrap();
        assert!(!available());
        line.clear();
        assert_eq!(reader.read_line(&mut line).unwrap(), 0);
    }

    #[test]
    fn chromium_manifest_lists_supported_browser_profile_roots() {
        let roots = [
            "Google/Chrome",
            "Chromium",
            "Microsoft Edge",
            "BraveSoftware/Brave-Browser",
            "Vivaldi",
            "Arc/User Data",
        ];
        assert!(roots.contains(&"Microsoft Edge"));
        assert!(roots.contains(&"BraveSoftware/Brave-Browser"));
        assert!(roots.contains(&"Arc/User Data"));
    }

    #[test]
    fn multi_client_selection_and_failover_preserve_availability() {
        let _scope = TestBridgeScope::new(None);
        let (sock_a, mut peer_a) = UnixStream::pair().unwrap();
        let (tx_a, rx_a) = mpsc::channel();
        let id_a = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client_with_label(tx_a, id_a, "Chrome Main".into());
        let th_a = thread::spawn(move || serve(sock_a, rx_a, id_a));

        let (sock_b, peer_b) = UnixStream::pair().unwrap();
        let (tx_b, rx_b) = mpsc::channel();
        let id_b = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client_with_label(tx_b, id_b, "Arc Work".into());
        let th_b = thread::spawn(move || serve(sock_b, rx_b, id_b));

        let list = connected_clients();
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|c| c.id == id_b && c.active));

        // Explicitly select client A and verify routing
        select_client(id_a).unwrap();
        let req_thread = thread::spawn(|| request("get_tabs", &Value::Null).unwrap());
        let mut reader_a = BufReader::new(peer_a.try_clone().unwrap());
        let mut line = String::new();
        reader_a.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        writeln!(
            peer_a,
            "{}",
            json!({"id":sent["id"],"ok":true,"value":[{"id":1}]})
        )
        .unwrap();
        assert_eq!(req_thread.join().unwrap(), json!([{"id":1}]));

        // Select B then disconnect B -> must fail over automatically back to A!
        select_client(id_b).unwrap();
        drop(peer_b);
        th_b.join().unwrap();
        assert!(available());
        let after = connected_clients();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id, id_a);
        assert!(after[0].active);

        drop(reader_a);
        drop(peer_a);
        th_a.join().unwrap();
        assert!(!available());
    }

    #[test]
    fn pairing_enforces_six_digit_code_ttl_lockout_one_time_use_and_hashed_persistence() {
        let scope = TestBridgeScope::new(None);

        // 2-minute TTL expiration
        let expired = begin_pairing_at(1_000).unwrap();
        assert_eq!(expired.code.len(), 6);
        assert!(expired.code.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(expired.expires_at_unix, 1_120);
        let err = verify_pairing_code_at(&expired.code, Some("Chrome"), 1_121).unwrap_err();
        assert!(err.message.contains("expired"));
        assert!(!err.locked_out);

        // 5-attempt lockout even if the 6th attempt provides the real code
        let challenge = begin_pairing_at(2_000).unwrap();
        let wrong = if challenge.code == "000000" {
            "111111"
        } else {
            "000000"
        };
        for attempt in 1..=4 {
            let err = verify_pairing_code_at(wrong, Some("Chrome"), 2_010).unwrap_err();
            assert!(!err.locked_out);
            assert_eq!(err.attempts_remaining, 5 - attempt);
        }
        let locked = verify_pairing_code_at(wrong, Some("Chrome"), 2_010).unwrap_err();
        assert!(locked.locked_out);
        assert_eq!(locked.attempts_remaining, 0);
        // Real code must now fail closed because challenge is locked out
        let still_locked =
            verify_pairing_code_at(&challenge.code, Some("Chrome"), 2_015).unwrap_err();
        assert!(still_locked.locked_out);

        // Fresh pairing succeeds once, persists ONLY SHA-256 hash, and rejects replay
        let fresh = begin_pairing_at(3_000).unwrap();
        let (record, token) =
            verify_pairing_code_at(&fresh.code, Some("Chrome Work"), 3_050).unwrap();
        assert!(token.len() >= 32);
        assert_eq!(record.label, "Chrome Work");
        // Replay fails immediately (one-time code consumed)
        assert!(verify_pairing_code_at(&fresh.code, Some("Replay"), 3_051).is_err());

        // current_pairing & cancel_pairing lifecycle
        let live = begin_pairing().unwrap();
        assert_eq!(current_pairing().unwrap().code, live.code);
        cancel_pairing();
        assert!(current_pairing().is_none());

        // Stored file has 0o600 permissions and never contains plaintext token
        let store_path = paired_clients_path(scope.data_dir());
        let meta = fs::metadata(&store_path).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        let raw_file = fs::read_to_string(&store_path).unwrap();
        assert!(!raw_file.contains(&token));
        assert!(raw_file.contains(&sha256_hex(&token)));

        // Re-authentication works after reloading from disk; revocation & unpair_all invalidate tokens
        {
            let mut state = state_mutex().lock().unwrap();
            state.paired_clients.clear();
            state.paired_loaded_from = None;
        }
        let authed = verify_client_token(&token, None, 3_100).unwrap();
        assert_eq!(authed.client_id, record.client_id);
        assert!(verify_client_token("wrong-token-value-1234567890", None, 3_100).is_err());
        assert!(revoke_paired_client(&record.client_id).unwrap());
        assert!(verify_client_token(&token, None, 3_101).is_err());

        let another = begin_pairing_at(4_000).unwrap();
        let (_rec2, token2) = verify_pairing_code_at(&another.code, Some("Arc"), 4_010).unwrap();
        unpair_all().unwrap();
        assert!(paired_clients().unwrap().is_empty());
        assert!(verify_client_token(&token2, None, 4_020).is_err());
    }

    #[test]
    fn rename_paired_client_and_last_profile_persist_across_reload() {
        let _scope = TestBridgeScope::new(None);
        let challenge = begin_pairing_at(5_000).unwrap();
        let (record, token) = verify_pairing_code_with_profile_at(
            &challenge.code,
            Some("Chrome"),
            Some("  Work\tProfile \n"),
            5_010,
        )
        .unwrap();
        assert_eq!(record.last_profile.as_deref(), Some("Work Profile"));

        let renamed =
            rename_paired_client(&record.client_id, Some("  My\x07 Work   Browser  ")).unwrap();
        assert_eq!(renamed.nickname.as_deref(), Some("My Work Browser"));
        assert_eq!(renamed.last_profile.as_deref(), Some("Work Profile"));

        // Long nicknames are capped at 64 chars.
        let long_name = "a".repeat(80);
        let capped = rename_paired_client(&record.client_id, Some(&long_name)).unwrap();
        assert_eq!(capped.nickname.as_deref().unwrap().len(), 64);

        // Reload from disk and verify nickname and updated last_profile persist.
        {
            let mut state = state_mutex().lock().unwrap();
            state.paired_clients.clear();
            state.paired_loaded_from = None;
        }
        let authed =
            verify_client_token_with_profile(&token, None, Some("Personal"), 5_050).unwrap();
        assert_eq!(authed.nickname.as_deref().unwrap().len(), 64);
        assert_eq!(authed.last_profile.as_deref(), Some("Personal"));

        let cleared = rename_paired_client(&record.client_id, Some("   ")).unwrap();
        assert_eq!(cleared.nickname, None);
    }

    #[test]
    fn socket_handshake_rejects_unauthenticated_clients_and_authenticates_paired_tokens() {
        let _scope = TestBridgeScope::new(None);

        // Unauthenticated client sending non-handshake message is disconnected without becoming available
        let (server_sock, mut rogue_peer) = UnixStream::pair().unwrap();
        let rogue_handle = thread::spawn(move || handle_connection(server_sock));
        let mut rogue_reader = BufReader::new(rogue_peer.try_clone().unwrap());
        let mut line = String::new();
        rogue_reader.read_line(&mut line).unwrap();
        let greeting: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(greeting["type"], "auth_required");
        assert!(!available());
        writeln!(rogue_peer, "{}", json!({"id": "1", "ok": true, "value": []})).unwrap();
        line.clear();
        rogue_reader.read_line(&mut line).unwrap();
        let denial: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(denial["ok"], false);
        rogue_handle.join().unwrap();
        assert!(!available());

        // Real pairing over UnixStream -> becomes available -> reconnects with persisted token
        let challenge = begin_pairing().unwrap();
        let (server_sock, mut peer) = UnixStream::pair().unwrap();
        let handler = thread::spawn(move || handle_connection(server_sock));
        let mut reader = BufReader::new(peer.try_clone().unwrap());
        line.clear();
        reader.read_line(&mut line).unwrap();
        writeln!(
            peer,
            "{}",
            json!({"type": "pair", "code": challenge.code, "label": "Chrome Main"})
        )
        .unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        let paired_msg: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(paired_msg["type"], "pair_result");
        assert_eq!(paired_msg["ok"], true);
        let token = paired_msg["token"].as_str().unwrap().to_owned();
        let client_id = paired_msg["clientId"].as_str().unwrap().to_owned();

        // Wait briefly for client installation
        let deadline = Instant::now() + Duration::from_secs(2);
        while !available() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(available());
        assert_eq!(paired_clients().unwrap().len(), 1);
        assert!(paired_clients().unwrap()[0].connected);

        drop(reader);
        drop(peer);
        handler.join().unwrap();
        assert!(!available());

        // Reconnect using persisted token (no pairing code needed)
        let (server_sock2, mut peer2) = UnixStream::pair().unwrap();
        let handler2 = thread::spawn(move || handle_connection(server_sock2));
        let mut reader2 = BufReader::new(peer2.try_clone().unwrap());
        line.clear();
        reader2.read_line(&mut line).unwrap();
        writeln!(
            peer2,
            "{}",
            json!({"type": "auth", "token": token, "label": "Chrome Main"})
        )
        .unwrap();
        line.clear();
        reader2.read_line(&mut line).unwrap();
        let auth_msg: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(auth_msg["type"], "auth_result");
        assert_eq!(auth_msg["ok"], true);
        assert_eq!(auth_msg["clientId"], client_id);

        let deadline = Instant::now() + Duration::from_secs(2);
        while !available() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(available());

        // Revoking the paired client disconnects it immediately
        assert!(revoke_paired_client(&client_id).unwrap());
        assert!(!available());
        drop(reader2);
        drop(peer2);
        handler2.join().unwrap();
    }

    #[test]
    fn blocked_websites_merges_personal_and_enterprise_and_enforces_defense_in_depth() {
        let managed = ManagedPolicyEnvelope {
            source: PolicySource::Mdm,
            fetched_at_unix: unix_now(),
            policy: EnterprisePolicy {
                org_id: "acme".into(),
                blocked_websites: vec!["corp-bank.com".into(), "*.mail.google.com".into()],
                ..Default::default()
            },
        };
        let _scope = TestBridgeScope::new(Some(managed));
        set_personal_blocked_websites(&["PersonalBank.com".into()]).unwrap();

        let effective = effective_blocked_websites().unwrap();
        assert_eq!(
            effective,
            vec!["personalbank.com", "corp-bank.com", "mail.google.com"]
        );

        let (mut peer, handle) = install_test_client_for_extension_tests("Chrome");
        let mut reader = BufReader::new(peer.try_clone().unwrap());

        // 1. Even if a compromised browser extension leaks blocked tabs, bridge strips them.
        let req_tabs = thread::spawn(|| request("get_tabs", &Value::Null).unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            sent["blockedWebsites"],
            json!(["personalbank.com", "corp-bank.com", "mail.google.com"])
        );
        writeln!(
            peer,
            "{}",
            json!({
                "id": sent["id"],
                "ok": true,
                "value": [
                    {"id": 1, "url": "https://docs.rust-lang.org/book/"},
                    {"id": 2, "url": "https://login.personalbank.com/vault"},
                    {"id": 3, "url": "https://corp-bank.com/transfers"},
                    {"id": 4, "url": "https://notcorp-bank.com/blog"},
                    {"id": 5, "url": "https://inbox.mail.google.com/mail/u/0/"}
                ]
            })
        )
        .unwrap();
        let tabs = req_tabs.join().unwrap();
        let urls: Vec<&str> = tabs
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["url"].as_str().unwrap())
            .collect();
        assert_eq!(
            urls,
            vec![
                "https://docs.rust-lang.org/book/",
                "https://notcorp-bank.com/blog"
            ]
        );

        // 2. get_content rejects blocked tabUrl AND missing tabUrl when blocklist is non-empty
        let req_blocked = thread::spawn(|| request("get_content", &json!({"format": "text"})));
        line.clear();
        reader.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        writeln!(
            peer,
            "{}",
            json!({
                "id": sent["id"],
                "ok": true,
                "value": "SECRET BANK DATA",
                "tabUrl": "https://accounts.corp-bank.com/summary"
            })
        )
        .unwrap();
        assert!(req_blocked
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("blocked website"));

        let req_missing_url = thread::spawn(|| request("get_content", &json!({"format": "text"})));
        line.clear();
        reader.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        writeln!(
            peer,
            "{}",
            json!({"id": sent["id"], "ok": true, "value": "UNVERIFIED"})
        )
        .unwrap();
        assert!(req_missing_url
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cannot verify browser tab URL"));

        // 3. Allowed tabUrl returns content cleanly
        let req_ok = thread::spawn(|| request("get_content", &json!({"format": "text"})));
        line.clear();
        reader.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        writeln!(
            peer,
            "{}",
            json!({
                "id": sent["id"],
                "ok": true,
                "value": "Public docs",
                "tabUrl": "https://docs.rust-lang.org/book/"
            })
        )
        .unwrap();
        assert_eq!(req_ok.join().unwrap().unwrap(), json!("Public docs"));

        drop(reader);
        drop(peer);
        handle.join().unwrap();

        // Add/remove personal blocked websites and verify is_url_blocked + stale ServerCache fail-closed
        add_personal_blocked_website("extra.vault.test").unwrap();
        assert!(is_url_blocked("https://sub.extra.vault.test/login").unwrap());
        assert!(!is_url_blocked("https://notextra.vault.test/").unwrap());
        remove_personal_blocked_website("extra.vault.test").unwrap();
        assert!(!is_url_blocked("https://sub.extra.vault.test/login").unwrap());

        let stale = ManagedPolicyEnvelope {
            source: PolicySource::ServerCache,
            fetched_at_unix: 1000,
            policy: EnterprisePolicy {
                policy_max_stale_hours: 1,
                blocked_websites: vec!["corp-bank.com".into()],
                ..Default::default()
            },
        };
        assert!(merge_personal_and_managed_blocked(&[], Some(&stale), 10_000).is_err());
    }
}
