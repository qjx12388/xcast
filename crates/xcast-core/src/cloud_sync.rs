//! Cross-platform opt-in Cloud account, OIDC loopback SSO, and E2EE sync client
//! compatible with `xcast-server` and `xcast-desktop`.
use crate::{
    ai_commands::{self, AiCommand},
    ai_key::{delete_platform_secret, load_platform_secret, save_platform_secret, Key},
    ai_workspace::{self, AiAgent, AiProject},
    decode_content_document,
    dictation::{self, DictationSettings},
    encode_content_document, enterprise_policy,
    focus::write_json_atomic,
    mcp::{self, McpServerConfig},
    sync_config::{
        self, merge_mcp_server_preserving_local_secrets, sanitize_mcp_server_for_sync,
        validate_sync_envelope_version, SyncCategory, SyncCategorySettings, SYNC_COLLECTIONS,
    },
    window_layouts::{self, WindowLayout},
    ContentDocument, EntryKind, LauncherSettings, Store, StoreIndex, StoreSafety,
    MAX_STORE_ARCHIVE_BYTES,
};
use anyhow::{bail, ensure, Context, Result};
use reqwest::{blocking::Client, Method, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const MAX_SYNC_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;
const MAX_LOOPBACK_CALLBACK_BYTES: u64 = 16 * 1024;
const MAX_EXTENDED_STATE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TOKEN_BYTES: usize = 16 * 1024;
const MAX_SAML_METADATA_XML_BYTES: usize = 256 * 1024;
const MAX_HOSTED_AI_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_HOSTED_AI_SSE_LINE_BYTES: usize = 262_144;
const MAX_HOSTED_AI_MESSAGES: usize = 100;
const MAX_HOSTED_AI_MESSAGE_BYTES: usize = 50_000;
const MAX_JSON_API_RESPONSE_BYTES: u64 = 1024 * 1024;
const MAX_ERROR_BODY_BYTES: u64 = 64 * 1024;
pub const MAX_STORE_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_STORE_INDEX_AGE_SECS: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CloudSettings {
    pub url: String,
    pub store_public_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub downloaded: usize,
    pub uploaded: usize,
    pub collections: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptionStatus {
    pub enabled: bool,
    pub key_id: Option<String>,
    pub key_verified: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CloudSessionInfo {
    pub id: String,
    pub device_name: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub expires_at: String,
    pub revoked_at: Option<String>,
    pub current: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TotpSetupInfo {
    pub secret: String,
    pub otpauth_url: String,
    pub recovery_codes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditLogEntry {
    pub seq: i64,
    pub id: String,
    pub actor_kind: String,
    pub action: String,
    pub target: Option<String>,
    pub outcome: String,
    pub source_ip: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TeamSsoConfig {
    #[serde(default)]
    pub configured: bool,
    pub protocol: Option<String>,
    pub entity_id: Option<String>,
    pub sso_url: Option<String>,
    pub certificate_sha256: Option<String>,
    pub enforced: Option<bool>,
    pub default_role: Option<String>,
    pub oidc_issuer: Option<String>,
    pub oidc_client_id: Option<String>,
    pub oidc_has_client_secret: Option<bool>,
    pub oidc_authorization_endpoint: Option<String>,
    pub oidc_token_endpoint: Option<String>,
    pub oidc_jwks_uri: Option<String>,
    pub oidc_redirect_uri: Option<String>,
    pub saml_xml_configured: Option<bool>,
    pub saml_sp_entity_id: Option<String>,
    pub saml_acs_url: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SamlIdpMetadataImportOptions {
    pub enforced: Option<bool>,
    pub default_role: Option<String>,
    pub sp_entity_id: Option<String>,
    pub acs_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamDomainInfo {
    pub id: String,
    pub domain: String,
    pub verification_token: String,
    pub verified: bool,
    pub capture_mode: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScimTokenInfo {
    pub id: String,
    pub label: String,
    pub revoked: bool,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CreatedScimToken {
    pub id: String,
    pub label: String,
    pub token: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamPolicyEnvelope {
    pub team_id: String,
    pub version: i64,
    pub updated_at: Option<String>,
    pub policy: crate::enterprise_policy::EnterprisePolicy,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditPruneResult {
    pub team_id: String,
    pub retention_days: i64,
    pub pruned: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostedAiMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostedAiChatResponse {
    pub content: String,
    pub model: Option<String>,
    pub idempotency_key: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamEntitlementLimits {
    #[serde(default)]
    pub ai_requests_per_month: Option<i64>,
    #[serde(default)]
    pub ai_spending_limit_cents: Option<i64>,
    #[serde(default)]
    pub shared_assets_limit: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamEntitlementUsage {
    #[serde(default)]
    pub month: String,
    #[serde(default)]
    pub ai_requests: i64,
    #[serde(default)]
    pub ai_remaining: i64,
    #[serde(default)]
    pub ai_spend_cents: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamEntitlementCredits {
    #[serde(default)]
    pub balance_cents: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamBillingSummary {
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub features: Value,
    #[serde(default)]
    pub limits: TeamEntitlementLimits,
    #[serde(default)]
    pub usage: TeamEntitlementUsage,
    #[serde(default)]
    pub credits: TeamEntitlementCredits,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamAiLedgerEntry {
    pub id: String,
    pub delta_cents: i64,
    pub kind: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamAiLedger {
    #[serde(default)]
    pub balance_cents: i64,
    #[serde(default)]
    pub spending_limit_cents: Option<i64>,
    #[serde(default)]
    pub entries: Vec<TeamAiLedgerEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoreIndexResponse {
    pub index: StoreIndex,
    pub signature_hex: Option<String>,
    pub signature_verified: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoreSafetyResponse {
    pub safety: StoreSafety,
    pub signature_hex: Option<String>,
    pub signature_verified: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorePublisherProfile {
    pub account_id: Uuid,
    pub display_name: String,
    #[serde(default)]
    pub website: String,
    #[serde(default)]
    pub support_url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum StoreSafetyStatus {
    Allowed,
    VersionDisabled { reason: String },
    PackageSuspended { reason: String },
}

#[derive(Deserialize)]
struct EncryptionConfig {
    key_id: Option<String>,
    verifier: Option<Value>,
}

#[derive(Deserialize)]
struct Changes {
    items: Vec<RemoteItem>,
    next_cursor: i64,
}

#[derive(Deserialize)]
struct RemoteItem {
    item_id: String,
    payload: Option<Value>,
    deleted: bool,
    revision: i64,
}

#[derive(Serialize)]
struct PutItem {
    payload: Option<Value>,
    deleted: bool,
    expected_revision: Option<i64>,
}

#[derive(Serialize, Deserialize)]
struct StoredSession {
    server: String,
    token: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CollectionSyncState {
    #[serde(default)]
    revisions: BTreeMap<String, i64>,
    #[serde(default)]
    hashes: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ExtendedSyncState {
    #[serde(default)]
    collections: BTreeMap<String, CollectionSyncState>,
}

impl ExtendedSyncState {
    fn load(data_dir: &Path) -> Result<Self> {
        let path = data_dir.join("sync-extended-state.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut bytes = Vec::new();
        File::open(&path)?
            .take(MAX_EXTENDED_STATE_BYTES)
            .read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes)
            .context("corrupt sync-extended-state.json; refusing to overwrite remote state")
    }

    fn save(&self, data_dir: &Path) -> Result<()> {
        write_json_atomic(&data_dir.join("sync-extended-state.json"), self)
    }
}

pub fn default_data_dir() -> PathBuf {
    crate::default_db_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn cloud_settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cloud.json")
}

fn session_secret_path(data_dir: &Path) -> PathBuf {
    data_dir.join("saas-session.sec")
}

fn policy_cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("enterprise-policy-cache.json")
}

fn sync_key_secret_path(data_dir: &Path, scope: &str, pending: bool) -> PathBuf {
    let digest = &sha256_hex(scope.as_bytes())[..24];
    if pending {
        data_dir.join(format!("sync-key-{digest}.pending.sec"))
    } else {
        data_dir.join(format!("sync-key-{digest}.sec"))
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn validate_sync_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).context("invalid SaaS URL")?;
    let host = url.host_str().unwrap_or_default();
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && local),
        "SaaS URL must use HTTPS, or HTTP on localhost"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "SaaS URL must not contain credentials, query or fragment"
    );
    Ok(url)
}

impl CloudSettings {
    pub fn validate(&self) -> Result<()> {
        if self.url.trim().is_empty() {
            ensure!(
                self.store_public_key.trim().is_empty(),
                "a signing key requires a cloud URL"
            );
            return Ok(());
        }
        let url = validate_sync_url(&self.url)?;
        ensure!(
            url.host_str().is_some() && url.path() == "/",
            "cloud URL must be an origin without a path"
        );
        ensure!(
            self.store_public_key.is_empty()
                || (self.store_public_key.len() == 64
                    && self
                        .store_public_key
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit())),
            "catalog public key must contain 64 hex characters"
        );
        Ok(())
    }
}

pub fn load_cloud_settings(data_dir: &Path) -> CloudSettings {
    fs::read(cloud_settings_path(data_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_cloud_settings(data_dir: &Path, settings: &CloudSettings) -> Result<()> {
    settings.validate()?;
    write_json_atomic(&cloud_settings_path(data_dir), settings)
}

pub fn resolve_sync_url(data_dir: &Path) -> Result<Url> {
    if let Ok(value) = std::env::var("XCAST_SYNC_URL") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return validate_sync_url(trimmed);
        }
    }
    let settings = load_cloud_settings(data_dir);
    ensure!(
        !settings.url.trim().is_empty(),
        "XCAST_SYNC_URL is not configured; set cloud URL first"
    );
    validate_sync_url(&settings.url)
}

pub fn resolve_store_url(data_dir: &Path) -> Result<Url> {
    if let Ok(value) = std::env::var("XCAST_STORE_URL") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return validate_sync_url(trimmed);
        }
    }
    resolve_sync_url(data_dir)
}

pub fn resolve_store_public_key(data_dir: &Path) -> Option<String> {
    if let Ok(value) = std::env::var("XCAST_STORE_PUBLIC_KEY") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    let settings = load_cloud_settings(data_dir);
    let trimmed = settings.store_public_key.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn is_loopback_url(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

fn http_client(timeout_secs: u64) -> Result<Client> {
    Ok(Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

fn http_client_for(base: &Url, timeout_secs: u64) -> Result<Client> {
    let builder = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::none());
    let builder = if is_loopback_url(base) {
        builder.no_proxy()
    } else {
        builder
    };
    Ok(builder.build()?)
}

pub fn endpoint(base: &Url, segments: &[&str]) -> Result<Url> {
    let mut url = base.clone();
    url.set_query(None);
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| anyhow::anyhow!("invalid sync URL"))?;
        path.pop_if_empty().extend(segments);
    }
    Ok(url)
}

fn validate_token(token: &str) -> Result<()> {
    ensure!(
        !token.is_empty()
            && token.len() <= MAX_TOKEN_BYTES
            && !token.chars().any(char::is_control),
        "invalid SaaS session token"
    );
    Ok(())
}

pub fn store_session(data_dir: &Path, base: &Url, token: &str) -> Result<()> {
    validate_token(token)?;
    let bytes = serde_json::to_vec(&StoredSession {
        server: base.to_string(),
        token: token.to_owned(),
    })?;
    save_platform_secret(&session_secret_path(data_dir), &bytes)
        .context("SaaS session storage failed")
}

pub fn load_session_token(data_dir: &Path, base: &Url) -> Result<String> {
    match load_platform_secret(&session_secret_path(data_dir))? {
        Some(bytes) => {
            let session: StoredSession = serde_json::from_slice(&bytes)
                .map_err(|_| anyhow::anyhow!("SaaS session requires a fresh login"))?;
            ensure!(
                session.server == base.as_str(),
                "SaaS session belongs to another server; log in to this server"
            );
            validate_token(&session.token)?;
            Ok(session.token)
        }
        None => {
            let env_tok = std::env::var("XCAST_SYNC_TOKEN")
                .context("SaaS login required (run `login` or `sso-login`)")?;
            validate_token(&env_tok)?;
            Ok(env_tok)
        }
    }
}

pub fn has_saved_session(data_dir: &Path, base: Option<&Url>) -> bool {
    match base {
        Some(b) => load_session_token(data_dir, b).is_ok(),
        None => load_platform_secret(&session_secret_path(data_dir))
            .ok()
            .flatten()
            .is_some(),
    }
}

pub fn clear_session(data_dir: &Path) -> Result<()> {
    delete_platform_secret(&session_secret_path(data_dir))
}

fn load_effective_policy(data_dir: &Path) -> Result<Option<enterprise_policy::ManagedPolicyEnvelope>> {
    enterprise_policy::load_managed_policy_from(
        &enterprise_policy::default_mdm_policy_path(),
        &policy_cache_path(data_dir),
    )
}

enum EnterprisePolicySync {
    Managed(enterprise_policy::EnterprisePolicy),
    Unmanaged,
    Unsupported,
}

fn fetch_enterprise_policy_for_login(base: &Url, token: &str) -> Result<EnterprisePolicySync> {
    let response = http_client(30)?
        .get(endpoint(base, &["v1", "enterprise", "policy"])?)
        .bearer_auth(token)
        .send()
        .context("failed to fetch organization enterprise policy")?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(EnterprisePolicySync::Unsupported);
    }
    if !response.status().is_success() {
        bail!(
            "organization enterprise policy check rejected login (HTTP {})",
            response.status().as_u16()
        );
    }
    let effective: Value = response
        .json()
        .context("invalid enterprise policy response")?;
    let managed = effective
        .get("managed")
        .and_then(Value::as_bool)
        .context("invalid enterprise policy response: missing managed flag")?;
    if managed {
        let raw_policy = effective
            .get("policy")
            .cloned()
            .context("invalid enterprise policy response: missing policy")?;
        let policy: enterprise_policy::EnterprisePolicy =
            serde_json::from_value(raw_policy).context("invalid enterprise policy payload")?;
        policy.validate()?;
        Ok(EnterprisePolicySync::Managed(policy))
    } else {
        Ok(EnterprisePolicySync::Unmanaged)
    }
}

fn revoke_token_best_effort(base: &Url, token: &str) {
    if let (Ok(client), Ok(url)) = (http_client(15), endpoint(base, &["v1", "tokens", "current"])) {
        let _ = client.delete(url).bearer_auth(token).send();
    }
}

fn finalize_login_token(data_dir: &Path, base: &Url, issued: &str) -> Result<()> {
    let policy_sync = match fetch_enterprise_policy_for_login(base, issued) {
        Ok(sync) => sync,
        Err(err) => {
            revoke_token_best_effort(base, issued);
            return Err(err);
        }
    };
    let cache = policy_cache_path(data_dir);
    match policy_sync {
        EnterprisePolicySync::Managed(policy) => {
            if let Err(err) = enterprise_policy::save_cached_policy_at(
                &cache,
                &policy,
                enterprise_policy::unix_now(),
            ) {
                revoke_token_best_effort(base, issued);
                return Err(err).context("failed to persist organization enterprise policy");
            }
            if let Err(err) = store_session(data_dir, base, issued) {
                revoke_token_best_effort(base, issued);
                return Err(err);
            }
        }
        EnterprisePolicySync::Unmanaged => {
            if let Err(err) = store_session(data_dir, base, issued) {
                revoke_token_best_effort(base, issued);
                return Err(err);
            }
            enterprise_policy::clear_cached_policy_at(&cache)
                .context("failed to clear stale enterprise policy cache")?;
        }
        EnterprisePolicySync::Unsupported => {
            if let Err(err) = store_session(data_dir, base, issued) {
                revoke_token_best_effort(base, issued);
                return Err(err);
            }
        }
    }
    Ok(())
}

pub fn login_with_password_and_totp(
    data_dir: &Path,
    base: &Url,
    email: &str,
    password: &str,
    totp_code: Option<&str>,
) -> Result<()> {
    ensure!(
        !email.trim().is_empty() && !password.is_empty(),
        "email and password are required"
    );
    let mut payload = json!({"email": email, "password": password});
    if let Some(code) = totp_code.map(str::trim).filter(|s| !s.is_empty()) {
        payload["totp_code"] = Value::String(code.to_owned());
    }
    let value: Value = http_client(30)?
        .post(endpoint(base, &["v1", "login"])?)
        .json(&payload)
        .send()?
        .error_for_status()
        .context("login failed")?
        .json()?;
    let issued = value["token"]
        .as_str()
        .context("login response has no token")?;
    finalize_login_token(data_dir, base, issued)
}

fn default_sso_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 64 && !s.chars().any(char::is_control))
        .unwrap_or_else(|| "XCast Launcher".to_owned())
}

fn one_query_param(url: &Url, key: &str) -> Result<Option<String>> {
    let values: Vec<_> = url
        .query_pairs()
        .filter(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .collect();
    if values.len() > 1 {
        bail!("duplicate OIDC {key}");
    }
    Ok(values.into_iter().next())
}

fn validate_loopback_redirect_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).context("invalid OIDC redirect_uri")?;
    ensure!(
        url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.port().is_some_and(|p| p > 0)
            && url.path() == "/callback"
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "cross-platform OIDC login requires an http://127.0.0.1:<port>/callback redirect_uri"
    );
    Ok(url)
}

fn accept_loopback_oidc_code(listener: &TcpListener, expected_state: &str) -> Result<String> {
    listener.set_nonblocking(true)?;
    let until = Instant::now() + Duration::from_secs(120);
    while Instant::now() < until {
        match listener.accept() {
            Ok((mut stream, address)) if address.ip().is_loopback() => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let mut first = String::new();
                let headers_ok = (|| -> std::io::Result<bool> {
                    let mut reader = BufReader::new(&stream).take(MAX_LOOPBACK_CALLBACK_BYTES + 1);
                    reader.read_line(&mut first)?;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line)? == 0 {
                            return Ok(false);
                        }
                        if line == "\r\n" {
                            return Ok(reader.limit() > 0);
                        }
                    }
                })();
                let outcome: Option<std::result::Result<String, String>> = if headers_ok
                    .unwrap_or(false)
                {
                    match first.split_whitespace().collect::<Vec<_>>().as_slice() {
                        ["GET", path, "HTTP/1.1" | "HTTP/1.0"] if path.starts_with("/callback?") => {
                            let full = format!("http://{}{path}", listener.local_addr()?);
                            Url::parse(&full).ok().and_then(|cb| {
                                let st = one_query_param(&cb, "state").ok()??;
                                if st != expected_state {
                                    return None;
                                }
                                let code = one_query_param(&cb, "code").ok()?;
                                let err = one_query_param(&cb, "error").ok()?;
                                match (code, err) {
                                    (Some(c), None)
                                        if !c.is_empty() && c.len() <= 8192 =>
                                    {
                                        Some(Ok(c))
                                    }
                                    (None, Some(e)) if !e.is_empty() && e.len() <= 256 => {
                                        Some(Err(format!("OIDC provider denied authorization: {e}")))
                                    }
                                    _ => None,
                                }
                            })
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let (status, body) = match &outcome {
                    Some(Ok(_)) => ("200 OK", "Authorization received. Return to XCast."),
                    Some(Err(_)) => ("400 Bad Request", "OIDC authorization denied."),
                    None => ("400 Bad Request", "Authorization callback rejected."),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nPragma: no-cache\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                if let Some(result) = outcome {
                    return result.map_err(|msg| anyhow::anyhow!("{msg}"));
                }
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => return Err(err).context("OIDC callback accept failed"),
        }
    }
    bail!("OIDC authorization timed out waiting for loopback callback")
}

pub fn write_test_auth_url_if_configured(auth_url: &str) -> Result<bool> {
    if std::env::var("XCAST_OAUTH_TEST_NO_BROWSER").as_deref() != Ok("1") {
        return Ok(false);
    }
    if let Some(path) = std::env::var_os("XCAST_SSO_AUTH_URL_FILE").filter(|v| !v.is_empty()) {
        let dest = PathBuf::from(path);
        if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        if let Ok(meta) = fs::symlink_metadata(&dest) {
            ensure!(
                !meta.file_type().is_symlink(),
                "refusing to overwrite symlinked XCAST_SSO_AUTH_URL_FILE"
            );
        }
        let temp = dest.with_extension(format!("{}.tmp", Uuid::new_v4()));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&temp)?;
        f.write_all(auth_url.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(temp, dest)?;
    }
    Ok(true)
}

fn validate_sso_start_state_and_url(
    expected_state: &str,
    auth_url_str: &str,
    label: &str,
) -> Result<Url> {
    ensure!(
        (16..=256).contains(&expected_state.len())
            && expected_state
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "invalid {label} state"
    );
    let auth_url =
        Url::parse(auth_url_str).with_context(|| format!("invalid {label} authorization URL"))?;
    let auth_local = auth_url
        .host_str()
        .is_some_and(|h| matches!(h, "localhost" | "127.0.0.1" | "::1" | "[::1]"));
    ensure!(
        (auth_url.scheme() == "https" || (auth_url.scheme() == "http" && auth_local))
            && auth_url.username().is_empty()
            && auth_url.password().is_none()
            && auth_url.fragment().is_none(),
        "invalid {label} authorization endpoint URL"
    );
    Ok(auth_url)
}

fn bind_verified_loopback_listener(redirect_url: &Url, label: &str) -> Result<TcpListener> {
    let port = redirect_url
        .port()
        .with_context(|| format!("{label} redirect_uri missing port"))?;
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).with_context(|| {
        format!("{label} callback port unavailable; close conflicting service or retry")
    })?;
    ensure!(
        redirect_url.as_str() == format!("http://{}/callback", listener.local_addr()?),
        "{label} callback listener redirect mismatch"
    );
    Ok(listener)
}

fn exchange_sso_code_and_finalize(
    data_dir: &Path,
    base: &Url,
    team_uuid: &str,
    tail: &[&str],
    code: &str,
    expected_state: &str,
    label: &str,
) -> Result<()> {
    let mut path = Vec::with_capacity(3 + tail.len());
    path.extend_from_slice(&["v1", "sso", team_uuid]);
    path.extend_from_slice(tail);
    let callback_resp: Value = http_client(30)?
        .post(endpoint(base, &path)?)
        .json(&json!({
            "code": code,
            "state": expected_state,
            "device_name": default_sso_device_name(),
        }))
        .send()?
        .error_for_status()
        .with_context(|| format!("{label} SSO callback rejected"))?
        .json()?;
    let issued = callback_resp["token"]
        .as_str()
        .with_context(|| format!("{label} callback response has no token"))?;
    finalize_login_token(data_dir, base, issued)
}

pub fn login_with_oidc_loopback(
    data_dir: &Path,
    base: &Url,
    team_id: &str,
    redirect_uri: Option<&str>,
    open_browser: impl FnOnce(&str) -> Result<()>,
) -> Result<()> {
    let team_uuid = Uuid::parse_str(team_id.trim())
        .context("Team ID must be a valid UUID")?
        .to_string();
    let start_payload = match redirect_uri.map(str::trim).filter(|s| !s.is_empty()) {
        Some(uri) => json!({ "redirect_uri": uri }),
        None => json!({}),
    };
    let start_resp: Value = http_client(30)?
        .post(endpoint(base, &["v1", "sso", &team_uuid, "oidc", "start"])?)
        .json(&start_payload)
        .send()?
        .error_for_status()
        .context("failed to initiate OIDC SSO login")?
        .json()?;
    let auth_url_str = start_resp["authorization_url"]
        .as_str()
        .context("OIDC start response missing authorization_url")?;
    let expected_state = start_resp["state"]
        .as_str()
        .context("OIDC start response missing state")?;
    let auth_url = validate_sso_start_state_and_url(expected_state, auth_url_str, "OIDC")?;
    ensure!(
        one_query_param(&auth_url, "state")?.as_deref() == Some(expected_state),
        "OIDC state mismatch"
    );
    ensure!(
        one_query_param(&auth_url, "response_type")?.as_deref() == Some("code"),
        "OIDC response_type mismatch"
    );
    ensure!(
        one_query_param(&auth_url, "code_challenge_method")?.as_deref() == Some("S256"),
        "OIDC code_challenge_method mismatch"
    );
    let challenge = one_query_param(&auth_url, "code_challenge")?
        .context("OIDC code_challenge missing")?;
    ensure!(
        challenge.len() == 43
            && challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "invalid OIDC PKCE challenge"
    );
    let redirect_str = one_query_param(&auth_url, "redirect_uri")?
        .context("OIDC redirect_uri missing")?;
    let redirect_url = validate_loopback_redirect_url(&redirect_str)?;
    let listener = bind_verified_loopback_listener(&redirect_url, "OIDC")?;

    open_browser(auth_url.as_str())?;
    let code = accept_loopback_oidc_code(&listener, expected_state)?;
    exchange_sso_code_and_finalize(
        data_dir,
        base,
        &team_uuid,
        &["oidc", "callback"],
        &code,
        expected_state,
        "OIDC",
    )
}

pub fn login_with_saml_loopback(
    data_dir: &Path,
    base: &Url,
    team_id: &str,
    redirect_uri: Option<&str>,
    open_browser: impl FnOnce(&str) -> Result<()>,
) -> Result<()> {
    let team_uuid = Uuid::parse_str(team_id.trim())
        .context("Team ID must be a valid UUID")?
        .to_string();
    let (listener, redirect_url) = match redirect_uri.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let url = validate_loopback_redirect_url(raw)?;
            let listener = bind_verified_loopback_listener(&url, "SAML")?;
            (listener, url)
        }
        None => {
            let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .context("failed to bind SAML loopback callback listener")?;
            let url = Url::parse(&format!("http://{}/callback", listener.local_addr()?))?;
            (listener, url)
        }
    };
    let start_resp: Value = http_client(30)?
        .post(endpoint(base, &["v1", "sso", &team_uuid, "saml", "start"])?)
        .json(&json!({ "redirect_uri": redirect_url.as_str() }))
        .send()?
        .error_for_status()
        .context("failed to initiate SAML SSO login")?
        .json()?;
    let auth_url_str = start_resp["authorization_url"]
        .as_str()
        .context("SAML start response missing authorization_url")?;
    let expected_state = start_resp["state"]
        .as_str()
        .context("SAML start response missing state")?;
    let auth_url = validate_sso_start_state_and_url(expected_state, auth_url_str, "SAML")?;
    ensure!(
        one_query_param(&auth_url, "RelayState")?.as_deref() == Some(expected_state),
        "SAML RelayState mismatch"
    );
    ensure!(
        one_query_param(&auth_url, "SAMLRequest")?
            .as_deref()
            .is_some_and(|s| !s.is_empty()),
        "SAML SAMLRequest missing"
    );

    open_browser(auth_url.as_str())?;
    let code = accept_loopback_oidc_code(&listener, expected_state)?;
    exchange_sso_code_and_finalize(
        data_dir,
        base,
        &team_uuid,
        &["saml", "exchange"],
        &code,
        expected_state,
        "SAML",
    )
}

pub fn logout(data_dir: &Path, store: &Store, base: Option<&Url>) -> Result<()> {
    store.set_sync_enabled(false)?;
    let revoke_err = match base {
        Some(url) => match load_session_token(data_dir, url) {
            Ok(token) => http_client(15)
                .and_then(|c| {
                    Ok(c.request(Method::DELETE, endpoint(url, &["v1", "tokens", "current"])?)
                        .bearer_auth(&token)
                        .send()?
                        .error_for_status()?)
                })
                .err(),
            Err(_) => None,
        },
        None => None,
    };
    clear_session(data_dir)?;
    let _ = enterprise_policy::clear_cached_policy_at(&policy_cache_path(data_dir));
    if revoke_err.is_some() {
        bail!("Logged out locally; remote session revocation failed. Unset XCAST_SYNC_TOKEN if configured.");
    }
    Ok(())
}

struct SyncLock(#[cfg_attr(not(unix), allow(dead_code))] File);

#[cfg(unix)]
impl Drop for SyncLock {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        while unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) } != 0 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                break;
            }
        }
    }
}

fn lock_sync(data_dir: &Path) -> Result<SyncLock> {
    fs::create_dir_all(data_dir)?;
    let lock_path = data_dir.join("xcast.sync-lock");
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(0);
    }
    let file = opts.open(&lock_path)?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            bail!("private sync is already running for this data directory");
        }
    }
    Ok(SyncLock(file))
}

fn fetch_account_id(client: &Client, base: &Url, token: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Account {
        id: Uuid,
    }
    let account: Account = client
        .get(endpoint(base, &["v1", "account"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    Ok(account.id.to_string())
}

fn bind_store_for_account(store: &Store, base: &Url, token: &str, account: &str) -> Result<()> {
    let fingerprint = format!(
        "account-v1:{}",
        sha256_hex(format!("{base}\n{account}").as_bytes())
    );
    let legacy = sha256_hex(format!("{base}\n{token}").as_bytes());
    store.bind_sync_account(&fingerprint, &legacy)
}

fn load_key_for_scope(data_dir: &Path, scope: &str) -> Result<Option<Key>> {
    match load_platform_secret(&sync_key_secret_path(data_dir, scope, false))? {
        Some(bytes) => {
            let encoded = std::str::from_utf8(&bytes).context("invalid stored sync key")?;
            Ok(Some(Key::parse(encoded)?))
        }
        None => Ok(None),
    }
}

fn save_key_for_scope(data_dir: &Path, scope: &str, pending: bool, key: &Key) -> Result<()> {
    save_platform_secret(
        &sync_key_secret_path(data_dir, scope, pending),
        key.export().as_bytes(),
    )
}

fn delete_key_for_scope(data_dir: &Path, scope: &str, pending: bool) -> Result<()> {
    delete_platform_secret(&sync_key_secret_path(data_dir, scope, pending))
}

fn load_or_recover_key(
    data_dir: &Path,
    scope: &str,
    account: &str,
    expected_id: &str,
    verifier: &Value,
) -> Result<(Key, bool)> {
    if let Some(key) = load_key_for_scope(data_dir, scope)? {
        if key.id() == expected_id {
            key.verify(account, verifier)?;
            return Ok((key, false));
        }
    }
    if let Some(bytes) = load_platform_secret(&sync_key_secret_path(data_dir, scope, true))? {
        if let Ok(encoded) = std::str::from_utf8(&bytes) {
            if let Ok(pending) = Key::parse(encoded) {
                if pending.id() == expected_id && pending.verify(account, verifier).is_ok() {
                    save_key_for_scope(data_dir, scope, false, &pending)?;
                    let _ = delete_key_for_scope(data_dir, scope, true);
                    return Ok((pending, true));
                }
            }
        }
    }
    bail!("private sync recovery key mismatch; import the correct key")
}

fn content_document(value: Value, id: &str, kind: EntryKind) -> Result<ContentDocument> {
    let document = decode_content_document(value)?;
    ensure!(
        document.entry.id == id && document.entry.kind == kind,
        "remote content identity mismatch"
    );
    Ok(document)
}

fn encode_item(
    key: Option<&Key>,
    account: &str,
    collection: &str,
    id: &str,
    deleted: bool,
    payload: Option<Value>,
) -> Result<(String, Option<Value>)> {
    match key {
        None => Ok((id.to_owned(), payload)),
        Some(key) => {
            let remote_id = key.remote_id(account, collection, id);
            let envelope = key.seal(
                account,
                collection,
                &remote_id,
                deleted,
                &json!({"id": id, "payload": payload}),
            )?;
            Ok((remote_id, Some(envelope)))
        }
    }
}

fn decode_item(
    key: Option<&Key>,
    account: &str,
    collection: &str,
    item: &RemoteItem,
) -> Result<(String, Option<Value>)> {
    if let Some(key) = key {
        let value = key.open(
            account,
            collection,
            &item.item_id,
            item.deleted,
            item.payload.as_ref().context("encrypted payload missing")?,
        )?;
        let id = value["id"].as_str().context("encrypted identity missing")?;
        if key.remote_id(account, collection, id) != item.item_id {
            bail!("encrypted identity mismatch");
        }
        Ok((
            id.to_owned(),
            if item.deleted {
                None
            } else {
                Some(value["payload"].clone())
            },
        ))
    } else {
        if item.item_id.starts_with("enc:") {
            bail!("unexpected encrypted item; local data retained");
        }
        Ok((item.item_id.clone(), item.payload.clone()))
    }
}

fn verify_or_recover_pin(
    store: &Store,
    config: &EncryptionConfig,
    data_dir: &Path,
    scope: &str,
    account: &str,
) -> Result<()> {
    if let Some(pin) = store.encryption_key_id()? {
        if config.key_id.as_deref() != Some(&pin) {
            let mut recovered = false;
            if let (Some(id), Some(verifier)) = (config.key_id.as_deref(), config.verifier.as_ref())
            {
                if let Ok((key, true)) = load_or_recover_key(data_dir, scope, account, id, verifier)
                {
                    store.rotate_encryption_key_pin(&pin, &key.id())?;
                    let _ = fs::remove_file(data_dir.join("sync-extended-state.json"));
                    recovered = true;
                }
            }
            if !recovered {
                bail!("server encryption configuration changed; local data retained");
            }
        }
    }
    Ok(())
}

pub fn import_recovery_key(
    data_dir: &Path,
    store: &Store,
    base: &Url,
    token: &str,
    recovery: &str,
) -> Result<()> {
    let _lock = lock_sync(data_dir)?;
    let key = Key::parse(recovery)?;
    let client = http_client(30)?;
    let account = fetch_account_id(&client, base, token)?;
    bind_store_for_account(store, base, token, &account)?;
    let scope = format!("{base}\n{account}");
    let config: EncryptionConfig = client
        .get(endpoint(base, &["v1", "sync-encryption"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    if config.key_id.as_deref() != Some(&key.id()) {
        bail!("recovery key does not match this account");
    }
    key.verify(
        &account,
        config.verifier.as_ref().context("verifier missing")?,
    )?;
    save_key_for_scope(data_dir, &scope, false, &key)?;
    let _ = delete_key_for_scope(data_dir, &scope, true);
    match store.encryption_key_id()? {
        Some(old_pin) if old_pin != key.id() => {
            store.rotate_encryption_key_pin(&old_pin, &key.id())?;
            let _ = fs::remove_file(data_dir.join("sync-extended-state.json"));
        }
        None => {
            store.pin_encryption_key(&key.id())?;
            let _ = fs::remove_file(data_dir.join("sync-extended-state.json"));
        }
        Some(_) => {
            store.pin_encryption_key(&key.id())?;
        }
    }
    Ok(())
}

pub fn export_recovery_key(data_dir: &Path, base: &Url, token: &str) -> Result<String> {
    let _lock = lock_sync(data_dir)?;
    let client = http_client(30)?;
    let account = fetch_account_id(&client, base, token)?;
    let scope = format!("{base}\n{account}");
    let config: EncryptionConfig = client
        .get(endpoint(base, &["v1", "sync-encryption"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    let key = load_key_for_scope(data_dir, &scope)?
        .context("private sync recovery key not found; enable or import a recovery key first")?;
    if config.key_id.is_some() {
        key.verify(
            &account,
            config.verifier.as_ref().context("verifier missing")?,
        )?;
    }
    Ok(key.export())
}

pub fn encryption_status(
    data_dir: &Path,
    store: &Store,
    base: &Url,
    token: &str,
) -> Result<EncryptionStatus> {
    let _lock = lock_sync(data_dir)?;
    let client = http_client(30)?;
    let account = fetch_account_id(&client, base, token)?;
    bind_store_for_account(store, base, token, &account)?;
    let scope = format!("{base}\n{account}");
    let config: EncryptionConfig = client
        .get(endpoint(base, &["v1", "sync-encryption"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    verify_or_recover_pin(store, &config, data_dir, &scope, &account)?;
    let key_verified = if let Some(ref expected) = config.key_id {
        load_key_for_scope(data_dir, &scope)?.is_some_and(|key| {
            key.id() == *expected
                && config
                    .verifier
                    .as_ref()
                    .is_some_and(|v| key.verify(&account, v).is_ok())
        })
    } else {
        false
    };
    Ok(EncryptionStatus {
        enabled: config.key_id.is_some(),
        key_id: config.key_id,
        key_verified,
    })
}

pub fn enable_encryption(
    data_dir: &Path,
    store: &Store,
    base: &Url,
    token: &str,
    categories: &SyncCategorySettings,
) -> Result<String> {
    {
        let _lock = lock_sync(data_dir)?;
        if let Some(managed) = load_effective_policy(data_dir)? {
            ensure!(
                !managed.is_stale(enterprise_policy::unix_now()),
                "cached organization policy expired; refresh enterprise policy before syncing"
            );
            ensure!(
                managed.policy.sync_allowed,
                "Cloud Sync is disabled by organization enterprise policy"
            );
        }
        let client = http_client(60)?;
        let account = fetch_account_id(&client, base, token)?;
        bind_store_for_account(store, base, token, &account)?;
        let scope = format!("{base}\n{account}");
        let url = endpoint(base, &["v1", "sync-encryption"])?;
        let config: EncryptionConfig = client
            .get(url.clone())
            .bearer_auth(token)
            .send()?
            .error_for_status()?
            .json()?;
        if config.key_id.is_some() {
            verify_or_recover_pin(store, &config, data_dir, &scope, &account)?;
            let id = config.key_id.as_deref().unwrap_or_default();
            let verifier = config.verifier.as_ref().context("verifier missing")?;
            let (key, _) = load_or_recover_key(data_dir, &scope, &account, id, verifier)?;
            store.pin_encryption_key(&key.id())?;
            return Ok(key.export());
        }
        let key = match load_key_for_scope(data_dir, &scope)? {
            Some(k) => k,
            None => {
                let k = Key::generate()?;
                save_key_for_scope(data_dir, &scope, false, &k)?;
                k
            }
        };
        let mut snapshot = Vec::new();
        let mut remaining = MAX_SYNC_DOWNLOAD_BYTES;
        for collection in SYNC_COLLECTIONS {
            let mut cursor = 0i64;
            loop {
                let changes = fetch_page(&client, base, token, collection, cursor, &mut remaining)?;
                let count = changes.items.len();
                for item in changes.items {
                    if item.revision <= cursor {
                        bail!("invalid migration revision");
                    }
                    if !item.deleted {
                        let kind = match *collection {
                            "quicklinks" => Some(EntryKind::Quicklink),
                            "snippets" => Some(EntryKind::Snippet),
                            "notes" => Some(EntryKind::Note),
                            _ => None,
                        };
                        if let Some(kind) = kind {
                            content_document(
                                item.payload.clone().context("remote payload missing")?,
                                &item.item_id,
                                kind,
                            )?;
                        }
                    }
                    cursor = item.revision;
                    let (encrypted_id, payload) = encode_item(
                        Some(&key),
                        &account,
                        collection,
                        &item.item_id,
                        item.deleted,
                        item.payload,
                    )?;
                    snapshot.push(json!({
                        "collection": collection,
                        "item_id": item.item_id,
                        "expected_revision": item.revision,
                        "encrypted_id": encrypted_id,
                        "payload": payload,
                        "deleted": item.deleted
                    }));
                }
                if count < 500 {
                    break;
                }
                if cursor != changes.next_cursor {
                    bail!("invalid migration cursor");
                }
            }
        }
        let body = serde_json::to_vec(&json!({
            "key_id": key.id(),
            "verifier": key.verifier(&account)?,
            "items": snapshot
        }))?;
        ensure!(
            body.len() <= MAX_SYNC_DOWNLOAD_BYTES,
            "encryption upgrade exceeds 64 MiB; server data was not changed"
        );
        client
            .put(url)
            .bearer_auth(token)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()?
            .error_for_status()
            .context("encryption upgrade failed; no partial migration, retry after syncing")?;
        store.pin_encryption_key(&key.id())?;
        drop(_lock);
        run_sync(data_dir, store, base, token, categories)?;
        Ok(key.export())
    }
}

pub fn rotate_recovery_key(
    data_dir: &Path,
    store: &Store,
    base: &Url,
    token: &str,
) -> Result<String> {
    let _lock = lock_sync(data_dir)?;
    if let Some(managed) = load_effective_policy(data_dir)? {
        ensure!(
            !managed.is_stale(enterprise_policy::unix_now()),
            "cached organization policy expired; refresh enterprise policy before rotating keys"
        );
        ensure!(
            managed.policy.sync_allowed,
            "Cloud Sync is disabled by organization enterprise policy"
        );
    }
    let client = http_client(60)?;
    let account = fetch_account_id(&client, base, token)?;
    bind_store_for_account(store, base, token, &account)?;
    let scope = format!("{base}\n{account}");
    let config: EncryptionConfig = client
        .get(endpoint(base, &["v1", "sync-encryption"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    let old_key_id = config
        .key_id
        .as_deref()
        .context("enable private sync encryption before rotating keys")?;
    let verifier = config
        .verifier
        .as_ref()
        .context("encryption verifier missing")?;
    verify_or_recover_pin(store, &config, data_dir, &scope, &account)?;
    let (old_key, _) = load_or_recover_key(data_dir, &scope, &account, old_key_id, verifier)?;

    let new_key = Key::generate()?;
    save_key_for_scope(data_dir, &scope, true, &new_key)?;

    let mut snapshot = Vec::new();
    let mut remaining = MAX_SYNC_DOWNLOAD_BYTES;
    for collection in SYNC_COLLECTIONS {
        let mut cursor = 0i64;
        loop {
            let changes = fetch_page(&client, base, token, collection, cursor, &mut remaining)?;
            let count = changes.items.len();
            for item in changes.items {
                if item.revision <= cursor {
                    bail!("invalid rotation revision");
                }
                let (plain_id, plain_payload) =
                    decode_item(Some(&old_key), &account, collection, &item)?;
                let (encrypted_id, reencoded_payload) = encode_item(
                    Some(&new_key),
                    &account,
                    collection,
                    &plain_id,
                    item.deleted,
                    plain_payload,
                )?;
                cursor = item.revision;
                snapshot.push(json!({
                    "collection": collection,
                    "item_id": item.item_id,
                    "expected_revision": item.revision,
                    "encrypted_id": encrypted_id,
                    "payload": reencoded_payload,
                    "deleted": item.deleted,
                }));
            }
            if count < 500 {
                break;
            }
            if cursor != changes.next_cursor {
                bail!("invalid rotation cursor");
            }
        }
    }

    let body = serde_json::to_vec(&json!({
        "old_key_id": old_key.id(),
        "new_key_id": new_key.id(),
        "verifier": new_key.verifier(&account)?,
        "items": snapshot,
    }))?;
    ensure!(
        body.len() <= MAX_SYNC_DOWNLOAD_BYTES,
        "key rotation snapshot exceeds 64 MiB; server data was not changed"
    );
    client
        .post(endpoint(base, &["v1", "sync-encryption", "rotate"])?)
        .bearer_auth(token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()?
        .error_for_status()
        .context("key rotation failed; retry after syncing")?;

    match store.encryption_key_id()? {
        Some(_) => store.rotate_encryption_key_pin(&old_key.id(), &new_key.id())?,
        None => store.pin_encryption_key(&new_key.id())?,
    }
    let _ = fs::remove_file(data_dir.join("sync-extended-state.json"));
    save_key_for_scope(data_dir, &scope, false, &new_key)?;
    let _ = delete_key_for_scope(data_dir, &scope, true);
    Ok(new_key.export())
}

pub fn wipe_cloud_sync(data_dir: &Path, store: &Store, base: &Url, token: &str) -> Result<()> {
    let _lock = lock_sync(data_dir)?;
    let client = http_client(30)?;
    let account = fetch_account_id(&client, base, token)?;
    let scope = format!("{base}\n{account}");
    client
        .delete(endpoint(base, &["v1", "sync"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()
        .context("remote sync wipe failed")?;
    store.reset_sync_state()?;
    let _ = fs::remove_file(data_dir.join("sync-extended-state.json"));
    let _ = delete_key_for_scope(data_dir, &scope, false);
    let _ = delete_key_for_scope(data_dir, &scope, true);
    Ok(())
}

fn send_json_request(
    base: &Url,
    token: &str,
    method: Method,
    segments: &[&str],
    query: &[(&str, String)],
    body: Option<&Value>,
) -> Result<Value> {
    let mut url = endpoint(base, segments)?;
    if !query.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (k, v) in query {
            pairs.append_pair(k, v);
        }
    }
    let mut req = http_client(30)?.request(method, url).bearer_auth(token);
    if let Some(body) = body {
        req = req.json(body);
    }
    let resp = req.send()?;
    let status = resp.status();
    if status == StatusCode::NO_CONTENT {
        return Ok(Value::Null);
    }
    let bytes = resp.bytes()?;
    if !status.is_success() {
        let detail = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        bail!("{detail}");
    }
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn validate_device_name_input(device_name: &str) -> Result<&str> {
    let trimmed = device_name.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.len() <= 100 && !trimmed.chars().any(char::is_control),
        "device name must be 1..=100 non-control characters"
    );
    Ok(trimmed)
}

pub fn list_sessions(base: &Url, token: &str) -> Result<Vec<CloudSessionInfo>> {
    let val = send_json_request(base, token, Method::GET, &["v1", "sessions"], &[], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn rename_current_session(base: &Url, token: &str, device_name: &str) -> Result<()> {
    let clean = validate_device_name_input(device_name)?;
    send_json_request(
        base,
        token,
        Method::PATCH,
        &["v1", "sessions", "current"],
        &[],
        Some(&json!({ "device_name": clean })),
    )?;
    Ok(())
}

pub fn rename_session(base: &Url, token: &str, id: &str, device_name: &str) -> Result<()> {
    let uuid = Uuid::parse_str(id.trim()).context("invalid session UUID")?;
    let clean = validate_device_name_input(device_name)?;
    send_json_request(
        base,
        token,
        Method::PATCH,
        &["v1", "sessions", &uuid.to_string()],
        &[],
        Some(&json!({ "device_name": clean })),
    )?;
    Ok(())
}

pub fn revoke_session(base: &Url, token: &str, id: &str) -> Result<()> {
    let uuid = Uuid::parse_str(id.trim()).context("invalid session UUID")?;
    send_json_request(
        base,
        token,
        Method::DELETE,
        &["v1", "sessions", &uuid.to_string()],
        &[],
        None,
    )?;
    Ok(())
}

pub fn revoke_other_sessions(base: &Url, token: &str) -> Result<()> {
    send_json_request(
        base,
        token,
        Method::DELETE,
        &["v1", "sessions", "others"],
        &[],
        None,
    )?;
    Ok(())
}

pub fn totp_setup(
    base: &Url,
    token: &str,
    current_code: Option<&str>,
) -> Result<TotpSetupInfo> {
    let body = current_code
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|code| json!({ "current_code": code }));
    let val = send_json_request(
        base,
        token,
        Method::POST,
        &["v1", "account", "2fa", "setup"],
        &[],
        body.as_ref(),
    )?;
    Ok(serde_json::from_value(val)?)
}

pub fn totp_confirm(base: &Url, token: &str, code: &str) -> Result<()> {
    let clean = code.trim();
    ensure!(!clean.is_empty(), "2FA confirmation code required");
    send_json_request(
        base,
        token,
        Method::POST,
        &["v1", "account", "2fa", "confirm"],
        &[],
        Some(&json!({ "code": clean })),
    )?;
    Ok(())
}

pub fn totp_disable(base: &Url, token: &str, code: &str) -> Result<()> {
    let clean = code.trim();
    ensure!(!clean.is_empty(), "2FA or recovery code required to disable 2FA");
    send_json_request(
        base,
        token,
        Method::DELETE,
        &["v1", "account", "2fa"],
        &[],
        Some(&json!({ "code": clean })),
    )?;
    Ok(())
}

fn parse_team_uuid(team: &str) -> Result<String> {
    Ok(Uuid::parse_str(team.trim())
        .context("invalid team UUID")?
        .to_string())
}

pub fn list_audit_logs(
    base: &Url,
    token: &str,
    team: &str,
    limit: usize,
) -> Result<Vec<AuditLogEntry>> {
    let team_id = parse_team_uuid(team)?;
    let clamped = limit.clamp(1, 500);
    let val = send_json_request(
        base,
        token,
        Method::GET,
        &["v1", "teams", &team_id, "audit-logs"],
        &[("limit", clamped.to_string())],
        None,
    )?;
    let entries = val
        .get("entries")
        .cloned()
        .context("audit log response missing entries")?;
    Ok(serde_json::from_value(entries)?)
}

pub fn get_team_sso(base: &Url, token: &str, team: &str) -> Result<TeamSsoConfig> {
    let team_id = parse_team_uuid(team)?;
    let val = send_json_request(base, token, Method::GET, &["v1", "teams", &team_id, "sso"], &[], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn configure_team_sso(base: &Url, token: &str, team: &str, config: &Value) -> Result<()> {
    let team_id = parse_team_uuid(team)?;
    send_json_request(
        base,
        token,
        Method::PUT,
        &["v1", "teams", &team_id, "sso"],
        &[],
        Some(config),
    )?;
    Ok(())
}

pub fn get_saml_metadata(base: &Url, team: &str) -> Result<String> {
    let team_id = parse_team_uuid(team)?;
    let resp = http_client(30)?
        .get(endpoint(base, &["v1", "sso", &team_id, "saml", "metadata"])?)
        .send()?;
    let status = resp.status();
    let bytes = resp.bytes()?;
    if !status.is_success() {
        let detail = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        bail!("{detail}");
    }
    String::from_utf8(bytes.to_vec()).context("SAML metadata is not valid UTF-8")
}

pub fn read_saml_metadata_xml_reader<R: Read>(reader: R) -> Result<String> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_SAML_METADATA_XML_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_SAML_METADATA_XML_BYTES,
        "SAML IdP metadata XML exceeds 256 KiB limit"
    );
    let xml = String::from_utf8(bytes).context("SAML IdP metadata XML is not valid UTF-8")?;
    ensure!(!xml.trim().is_empty(), "SAML IdP metadata XML is empty");
    Ok(xml)
}

pub fn read_saml_metadata_xml_file(path: &Path) -> Result<String> {
    let meta = fs::metadata(path).with_context(|| format!("failed to inspect {}", path.display()))?;
    ensure!(
        meta.is_file(),
        "SAML IdP metadata path must be a regular file"
    );
    ensure!(
        meta.len() <= MAX_SAML_METADATA_XML_BYTES as u64,
        "SAML IdP metadata XML file exceeds 256 KiB limit"
    );
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    read_saml_metadata_xml_reader(file)
}

pub fn parse_saml_metadata_import_cli_args(
    args: &[String],
) -> Result<(Option<PathBuf>, SamlIdpMetadataImportOptions)> {
    let mut file_path: Option<PathBuf> = None;
    let mut saw_stdin_dash = false;
    let mut opts = SamlIdpMetadataImportOptions::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--enforced" {
            opts.enforced = Some(true);
        } else if arg == "--no-enforced" {
            opts.enforced = Some(false);
        } else if let Some(val) = arg.strip_prefix("--enforced=") {
            match val {
                "true" => opts.enforced = Some(true),
                "false" => opts.enforced = Some(false),
                _ => bail!("--enforced must be true or false"),
            }
        } else if arg == "--default-role" {
            i += 1;
            let val = args.get(i).context("--default-role requires a value")?;
            opts.default_role = Some(val.trim().to_owned());
        } else if let Some(val) = arg.strip_prefix("--default-role=") {
            opts.default_role = Some(val.trim().to_owned());
        } else if arg == "--sp-entity-id" {
            i += 1;
            let val = args.get(i).context("--sp-entity-id requires a value")?;
            opts.sp_entity_id = Some(val.trim().to_owned());
        } else if let Some(val) = arg.strip_prefix("--sp-entity-id=") {
            opts.sp_entity_id = Some(val.trim().to_owned());
        } else if arg == "--acs-url" {
            i += 1;
            let val = args.get(i).context("--acs-url requires a value")?;
            opts.acs_url = Some(val.trim().to_owned());
        } else if let Some(val) = arg.strip_prefix("--acs-url=") {
            opts.acs_url = Some(val.trim().to_owned());
        } else if arg == "-" {
            ensure!(
                file_path.is_none() && !saw_stdin_dash,
                "multiple metadata input paths specified"
            );
            saw_stdin_dash = true;
        } else if arg.starts_with("--") {
            bail!("unknown sso-import-metadata option: {arg}");
        } else {
            ensure!(
                file_path.is_none() && !saw_stdin_dash,
                "multiple metadata input paths specified"
            );
            file_path = Some(PathBuf::from(arg));
        }
        i += 1;
    }
    Ok((file_path, opts))
}

pub fn build_saml_metadata_import_payload(
    metadata_xml: &str,
    options: &SamlIdpMetadataImportOptions,
) -> Result<Value> {
    ensure!(
        metadata_xml.len() <= MAX_SAML_METADATA_XML_BYTES,
        "SAML IdP metadata XML exceeds 256 KiB limit"
    );
    let trimmed = metadata_xml.trim();
    ensure!(!trimmed.is_empty(), "SAML IdP metadata XML is required");
    let mut payload = serde_json::Map::new();
    payload.insert("metadata_xml".into(), Value::String(trimmed.to_owned()));
    if let Some(enforced) = options.enforced {
        payload.insert("enforced".into(), Value::Bool(enforced));
    }
    if let Some(role) = options
        .default_role
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        ensure!(
            matches!(role, "admin" | "security_admin" | "member" | "auditor"),
            "invalid default_role"
        );
        payload.insert("default_role".into(), Value::String(role.to_owned()));
    }
    if let Some(sp) = options
        .sp_entity_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        payload.insert("sp_entity_id".into(), Value::String(sp.to_owned()));
    }
    if let Some(acs) = options
        .acs_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        payload.insert("acs_url".into(), Value::String(acs.to_owned()));
    }
    Ok(Value::Object(payload))
}

pub fn import_saml_idp_metadata(
    base: &Url,
    token: &str,
    team: &str,
    metadata_xml: &str,
    options: &SamlIdpMetadataImportOptions,
) -> Result<TeamSsoConfig> {
    let team_id = parse_team_uuid(team)?;
    let payload = build_saml_metadata_import_payload(metadata_xml, options)?;
    let val = send_json_request(
        base,
        token,
        Method::POST,
        &["v1", "teams", &team_id, "sso", "import-metadata"],
        &[],
        Some(&payload),
    )?;
    Ok(serde_json::from_value(val)?)
}

pub fn list_domains(base: &Url, token: &str, team: &str) -> Result<Vec<TeamDomainInfo>> {
    let team_id = parse_team_uuid(team)?;
    let val = send_json_request(base, token, Method::GET, &["v1", "teams", &team_id, "domains"], &[], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn add_domain(
    base: &Url,
    token: &str,
    team: &str,
    domain: &str,
    capture_mode: &str,
) -> Result<TeamDomainInfo> {
    let team_id = parse_team_uuid(team)?;
    let clean = domain.trim().to_ascii_lowercase();
    ensure!(
        !clean.is_empty() && clean.contains('.') && !clean.chars().any(char::is_whitespace),
        "invalid domain name"
    );
    ensure!(
        matches!(capture_mode, "none" | "invite" | "enforce_sso"),
        "capture_mode must be none, invite, or enforce_sso"
    );
    let val = send_json_request(
        base,
        token,
        Method::POST,
        &["v1", "teams", &team_id, "domains"],
        &[],
        Some(&json!({ "domain": clean, "capture_mode": capture_mode })),
    )?;
    Ok(serde_json::from_value(val)?)
}

pub fn verify_domain(
    base: &Url,
    token: &str,
    team: &str,
    domain_id: &str,
    proof_token: Option<&str>,
) -> Result<()> {
    let team_id = parse_team_uuid(team)?;
    let dom_id = parse_team_uuid(domain_id)?;
    let body = proof_token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|tok| json!({ "proof_token": tok }));
    send_json_request(
        base,
        token,
        Method::POST,
        &["v1", "teams", &team_id, "domains", &dom_id, "verify"],
        &[],
        body.as_ref(),
    )?;
    Ok(())
}

pub fn remove_domain(base: &Url, token: &str, team: &str, domain_id: &str) -> Result<()> {
    let team_id = parse_team_uuid(team)?;
    let dom_id = parse_team_uuid(domain_id)?;
    send_json_request(
        base,
        token,
        Method::DELETE,
        &["v1", "teams", &team_id, "domains", &dom_id],
        &[],
        None,
    )?;
    Ok(())
}

pub fn list_scim_tokens(base: &Url, token: &str, team: &str) -> Result<Vec<ScimTokenInfo>> {
    let team_id = parse_team_uuid(team)?;
    let val = send_json_request(
        base,
        token,
        Method::GET,
        &["v1", "teams", &team_id, "scim-tokens"],
        &[],
        None,
    )?;
    Ok(serde_json::from_value(val)?)
}

pub fn create_scim_token(
    base: &Url,
    token: &str,
    team: &str,
    label: &str,
) -> Result<CreatedScimToken> {
    let team_id = parse_team_uuid(team)?;
    let clean = validate_device_name_input(label)?;
    let val = send_json_request(
        base,
        token,
        Method::POST,
        &["v1", "teams", &team_id, "scim-tokens"],
        &[],
        Some(&json!({ "label": clean })),
    )?;
    Ok(serde_json::from_value(val)?)
}

pub fn revoke_scim_token(base: &Url, token: &str, team: &str, token_id: &str) -> Result<()> {
    let team_id = parse_team_uuid(team)?;
    let tok_id = parse_team_uuid(token_id)?;
    send_json_request(
        base,
        token,
        Method::DELETE,
        &["v1", "teams", &team_id, "scim-tokens", &tok_id],
        &[],
        None,
    )?;
    Ok(())
}

pub fn get_team_policy(base: &Url, token: &str, team: &str) -> Result<TeamPolicyEnvelope> {
    let team_id = parse_team_uuid(team)?;
    let val = send_json_request(base, token, Method::GET, &["v1", "teams", &team_id, "policy"], &[], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn put_team_policy(
    base: &Url,
    token: &str,
    team: &str,
    policy: &crate::enterprise_policy::EnterprisePolicy,
) -> Result<TeamPolicyEnvelope> {
    let team_id = parse_team_uuid(team)?;
    policy.validate()?;
    let val = serde_json::to_value(policy)?;
    let resp = send_json_request(
        base,
        token,
        Method::PUT,
        &["v1", "teams", &team_id, "policy"],
        &[],
        Some(&val),
    )?;
    Ok(serde_json::from_value(resp)?)
}

pub fn prune_audit_logs(base: &Url, token: &str, team: &str) -> Result<AuditPruneResult> {
    let team_id = parse_team_uuid(team)?;
    let resp = send_json_request(
        base,
        token,
        Method::POST,
        &["v1", "teams", &team_id, "audit-logs", "prune"],
        &[],
        None,
    )?;
    Ok(serde_json::from_value(resp)?)
}

pub fn format_cents(cents: i64) -> String {
    let abs = cents.unsigned_abs();
    let dollars = abs / 100;
    let rem = abs % 100;
    if cents < 0 {
        format!("-${dollars}.{rem:02}")
    } else {
        format!("${dollars}.{rem:02}")
    }
}

pub fn enforce_hosted_ai_policy(data_dir: &Path, base: &Url, model: &str) -> Result<()> {
    if let Some(managed) = load_effective_policy(data_dir)? {
        managed.enforce_ai_request("saas", base.as_str(), model, enterprise_policy::unix_now())?;
    }
    Ok(())
}

fn decode_hex_bytes(value: &str) -> Result<Vec<u8>> {
    let trimmed = value.trim();
    ensure!(
        trimmed.len().is_multiple_of(2) && trimmed.is_ascii(),
        "invalid hexadecimal value"
    );
    (0..trimmed.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&trimmed[i..i + 2], 16).context("invalid hexadecimal value"))
        .collect()
}

fn read_bounded_body(
    mut response: reqwest::blocking::Response,
    max_bytes: u64,
    label: &str,
) -> Result<Vec<u8>> {
    ensure!(
        response.content_length().is_none_or(|len| len <= max_bytes),
        "{label} exceeds {max_bytes} byte limit"
    );
    let mut bytes = Vec::new();
    response
        .by_ref()
        .take(max_bytes + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= max_bytes,
        "{label} exceeds {max_bytes} byte limit"
    );
    Ok(bytes)
}

fn extract_http_error(status: StatusCode, bytes: &[u8]) -> anyhow::Error {
    let detail = serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|v| {
            v.get("error").and_then(|e| {
                e.as_str()
                    .map(str::to_owned)
                    .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_owned))
            })
        })
        .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
    anyhow::anyhow!("{detail}")
}

fn send_bounded_json_get(
    base: &Url,
    token: Option<&str>,
    segments: &[&str],
    max_bytes: u64,
    label: &str,
) -> Result<(StatusCode, Vec<u8>)> {
    let validated = validate_sync_url(base.as_str())?;
    let mut req = http_client_for(&validated, 30)?.get(endpoint(&validated, segments)?);
    if let Some(tok) = token {
        validate_token(tok)?;
        req = req.bearer_auth(tok);
    }
    let resp = req.send()?;
    let status = resp.status();
    if !status.is_success() {
        let mut err_bytes = Vec::new();
        let _ = resp.take(MAX_ERROR_BODY_BYTES).read_to_end(&mut err_bytes);
        return Ok((status, err_bytes));
    }
    let bytes = read_bounded_body(resp, max_bytes, label)?;
    Ok((status, bytes))
}

pub fn list_hosted_ai_models(base: &Url, token: &str) -> Result<Vec<String>> {
    let (status, bytes) = send_bounded_json_get(
        base,
        Some(token),
        &["v1", "ai", "models"],
        MAX_JSON_API_RESPONSE_BYTES,
        "hosted AI models response",
    )?;
    if !status.is_success() {
        return Err(extract_http_error(status, &bytes));
    }
    let val: Value = serde_json::from_slice(&bytes).context("invalid hosted AI models response")?;
    let arr = val
        .get("models")
        .and_then(Value::as_array)
        .context("hosted AI models response missing models array")?;
    let mut models = Vec::with_capacity(arr.len());
    for item in arr {
        let model = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            .context("invalid model entry in hosted AI models response")?;
        models.push(model.to_owned());
    }
    Ok(models)
}

pub fn get_team_entitlements(
    base: &Url,
    token: &str,
    team: &str,
) -> Result<TeamBillingSummary> {
    let team_id = parse_team_uuid(team)?;
    let (status, bytes) = send_bounded_json_get(
        base,
        Some(token),
        &["v1", "teams", &team_id, "entitlements"],
        MAX_JSON_API_RESPONSE_BYTES,
        "team entitlements response",
    )?;
    if !status.is_success() {
        return Err(extract_http_error(status, &bytes));
    }
    serde_json::from_slice(&bytes).context("invalid team entitlements response")
}

pub fn get_team_billing(base: &Url, token: &str, team: &str) -> Result<TeamBillingSummary> {
    let team_id = parse_team_uuid(team)?;
    let (status, bytes) = send_bounded_json_get(
        base,
        Some(token),
        &["v1", "teams", &team_id, "entitlements"],
        MAX_JSON_API_RESPONSE_BYTES,
        "team entitlements response",
    )?;
    if status.is_success() {
        return serde_json::from_slice(&bytes).context("invalid team entitlements response");
    }
    if status == StatusCode::NOT_FOUND {
        let (billing_status, billing_bytes) = send_bounded_json_get(
            base,
            Some(token),
            &["v1", "teams", &team_id, "billing"],
            MAX_JSON_API_RESPONSE_BYTES,
            "team billing response",
        )?;
        if !billing_status.is_success() {
            return Err(extract_http_error(billing_status, &billing_bytes));
        }
        return serde_json::from_slice(&billing_bytes).context("invalid team billing response");
    }
    Err(extract_http_error(status, &bytes))
}

pub fn get_team_ai_ledger(base: &Url, token: &str, team: &str) -> Result<TeamAiLedger> {
    let team_id = parse_team_uuid(team)?;
    let (status, bytes) = send_bounded_json_get(
        base,
        Some(token),
        &["v1", "teams", &team_id, "ai", "ledger"],
        MAX_JSON_API_RESPONSE_BYTES,
        "team AI ledger response",
    )?;
    if !status.is_success() {
        return Err(extract_http_error(status, &bytes));
    }
    serde_json::from_slice(&bytes).context("invalid team AI ledger response")
}

fn read_bounded_sse_line<R: BufRead>(reader: &mut R, line: &mut String) -> Result<usize> {
    let mut buf = Vec::new();
    let n = reader
        .by_ref()
        .take((MAX_HOSTED_AI_SSE_LINE_BYTES + 1) as u64)
        .read_until(b'\n', &mut buf)?;
    ensure!(
        buf.len() <= MAX_HOSTED_AI_SSE_LINE_BYTES,
        "hosted AI stream line exceeds 256 KiB limit"
    );
    *line = String::from_utf8(buf).context("hosted AI stream is not valid UTF-8")?;
    Ok(n)
}

fn apply_hosted_ai_sse_event(
    event_data: &mut String,
    output: &mut String,
    model: &mut Option<String>,
) -> Result<bool> {
    if event_data.is_empty() {
        return Ok(false);
    }
    if event_data == "[DONE]" {
        event_data.clear();
        return Ok(true);
    }
    let event: Value =
        serde_json::from_str(event_data).context("invalid hosted AI stream event")?;
    event_data.clear();
    if let Some(error) = event.get("error") {
        let detail = error
            .as_str()
            .map(str::to_owned)
            .or_else(|| {
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| error.to_string());
        bail!("hosted AI provider error: {detail}");
    }
    if model.is_none() {
        if let Some(m) = event
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            *model = Some(m.to_owned());
        }
    }
    if let Some(chunk) = event["choices"][0]["delta"]["content"]
        .as_str()
        .or_else(|| event["choices"][0]["message"]["content"].as_str())
    {
        ensure!(
            output.len().saturating_add(chunk.len()) <= MAX_HOSTED_AI_RESPONSE_BYTES,
            "hosted AI response exceeds 2 MiB limit"
        );
        output.push_str(chunk);
    }
    Ok(false)
}

fn parse_hosted_ai_sse<R: BufRead>(mut reader: R) -> Result<(String, Option<String>)> {
    let mut line = String::new();
    let mut event_data = String::new();
    let mut output = String::new();
    let mut model = None;
    loop {
        line.clear();
        if read_bounded_sse_line(&mut reader, &mut line)? == 0 {
            break;
        }
        if line.trim().is_empty() {
            if apply_hosted_ai_sse_event(&mut event_data, &mut output, &mut model)? {
                return Ok((output, model));
            }
        } else if let Some(data) = line.strip_prefix("data:") {
            let trimmed = data.trim();
            if !event_data.is_empty() {
                event_data.push('\n');
            }
            ensure!(
                event_data.len().saturating_add(trimmed.len()) <= MAX_HOSTED_AI_RESPONSE_BYTES,
                "hosted AI stream event exceeds 2 MiB limit"
            );
            event_data.push_str(trimmed);
        }
    }
    let _ = apply_hosted_ai_sse_event(&mut event_data, &mut output, &mut model)?;
    Ok((output, model))
}

pub fn send_hosted_team_ai_chat(
    base: &Url,
    token: &str,
    team: &str,
    model: Option<&str>,
    messages: &[HostedAiMessage],
) -> Result<HostedAiChatResponse> {
    let validated = validate_sync_url(base.as_str())?;
    validate_token(token)?;
    let team_id = parse_team_uuid(team)?;
    ensure!(
        !messages.is_empty() && messages.len() <= MAX_HOSTED_AI_MESSAGES,
        "hosted AI chat requires 1..=100 messages"
    );
    for msg in messages {
        ensure!(
            matches!(msg.role.as_str(), "system" | "user" | "assistant"),
            "invalid hosted AI message role"
        );
        ensure!(
            !msg.content.is_empty() && msg.content.len() <= MAX_HOSTED_AI_MESSAGE_BYTES,
            "hosted AI message content must be 1..=50000 bytes"
        );
    }
    let requested_model = match model.map(str::trim).filter(|s| !s.is_empty()) {
        Some(m) => {
            ensure!(
                m.len() <= 256 && !m.chars().any(char::is_control),
                "invalid hosted AI model name"
            );
            Some(m.to_owned())
        }
        None => None,
    };
    let idempotency_key = Uuid::new_v4().to_string();
    let payload = match &requested_model {
        Some(m) => json!({ "messages": messages, "model": m }),
        None => json!({ "messages": messages }),
    };
    let resp = http_client_for(&validated, 120)?
        .post(endpoint(&validated, &["v1", "teams", &team_id, "ai", "chat"])?)
        .bearer_auth(token)
        .header("Idempotency-Key", &idempotency_key)
        .json(&payload)
        .send()?;
    let status = resp.status();
    if !status.is_success() {
        let mut err_bytes = Vec::new();
        let _ = resp.take(MAX_ERROR_BODY_BYTES).read_to_end(&mut err_bytes);
        return Err(extract_http_error(status, &err_bytes));
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let (content, response_model) = if content_type.starts_with("text/event-stream") {
        parse_hosted_ai_sse(BufReader::new(resp))?
    } else if content_type.starts_with("application/json") {
        let bytes = read_bounded_body(
            resp,
            MAX_HOSTED_AI_RESPONSE_BYTES as u64,
            "hosted AI JSON response",
        )?;
        let val: Value =
            serde_json::from_slice(&bytes).context("invalid hosted AI JSON response")?;
        if let Some(error) = val.get("error") {
            let detail = error
                .as_str()
                .map(str::to_owned)
                .or_else(|| {
                    error
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| error.to_string());
            bail!("hosted AI provider error: {detail}");
        }
        let text = val["choices"][0]["message"]["content"]
            .as_str()
            .or_else(|| val["choices"][0]["delta"]["content"].as_str())
            .or_else(|| val["content"].as_str())
            .context("hosted AI JSON response missing assistant content")?;
        let m = val
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        (text.to_owned(), m)
    } else {
        bail!("hosted AI endpoint returned unsupported content type: {content_type}");
    };
    Ok(HostedAiChatResponse {
        content,
        model: response_model.or(requested_model),
        idempotency_key,
    })
}

fn verify_optional_store_signature(
    bytes: &[u8],
    signature_hex: Option<&str>,
    store_public_key: Option<&str>,
    label: &str,
) -> Result<bool> {
    let Some(raw_key) = store_public_key.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(false);
    };
    let key_bytes = decode_hex_bytes(raw_key)?;
    ensure!(key_bytes.len() == 32, "store public key must be 32 bytes");
    let sig_hex = signature_hex.with_context(|| format!("missing {label} signature header"))?;
    let sig_bytes = decode_hex_bytes(sig_hex)?;
    ensure!(
        crate::verify_store_index(bytes, &sig_bytes, &key_bytes),
        "invalid {label} signature"
    );
    Ok(true)
}

fn check_store_timestamp(generated_at: u64, label: &str) -> Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    ensure!(
        generated_at <= now.saturating_add(300)
            && now.saturating_sub(generated_at) <= MAX_STORE_INDEX_AGE_SECS,
        "{label} timestamp is stale or from the future"
    );
    Ok(())
}

pub fn fetch_store_index(
    base: &Url,
    store_public_key: Option<&str>,
) -> Result<StoreIndexResponse> {
    let validated = validate_sync_url(base.as_str())?;
    let resp = http_client_for(&validated, 30)?
        .get(endpoint(&validated, &["v1", "store", "index"])?)
        .send()?;
    let status = resp.status();
    let signature_hex = resp
        .headers()
        .get("x-xcast-signature")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if !status.is_success() {
        let mut err_bytes = Vec::new();
        let _ = resp.take(MAX_ERROR_BODY_BYTES).read_to_end(&mut err_bytes);
        return Err(extract_http_error(status, &err_bytes));
    }
    let bytes = read_bounded_body(resp, MAX_STORE_RESPONSE_BYTES, "store index")?;
    let signature_verified = verify_optional_store_signature(
        &bytes,
        signature_hex.as_deref(),
        store_public_key,
        "store index",
    )?;
    let index: StoreIndex = serde_json::from_slice(&bytes).context("invalid store index JSON")?;
    if signature_verified {
        check_store_timestamp(index.generated_at, "store index")?;
    }
    let mut pkg_names = HashSet::new();
    for package in &index.packages {
        package.validate()?;
        ensure!(
            package.size_bytes <= MAX_STORE_ARCHIVE_BYTES,
            "store package archive exceeds 64 MiB limit"
        );
        ensure!(
            pkg_names.insert(package.name.as_str()),
            "duplicate store package in index"
        );
    }
    let mut container_names = HashSet::new();
    for container in &index.containers {
        container.validate()?;
        ensure!(
            container_names.insert(container.name.as_str()),
            "duplicate container package in index"
        );
    }
    Ok(StoreIndexResponse {
        index,
        signature_hex,
        signature_verified,
    })
}

pub fn fetch_store_safety(
    base: &Url,
    store_public_key: Option<&str>,
) -> Result<StoreSafetyResponse> {
    let validated = validate_sync_url(base.as_str())?;
    let resp = http_client_for(&validated, 30)?
        .get(endpoint(&validated, &["v1", "store", "safety"])?)
        .send()?;
    let status = resp.status();
    let signature_hex = resp
        .headers()
        .get("x-xcast-signature")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if !status.is_success() {
        let mut err_bytes = Vec::new();
        let _ = resp.take(MAX_ERROR_BODY_BYTES).read_to_end(&mut err_bytes);
        return Err(extract_http_error(status, &err_bytes));
    }
    let bytes = read_bounded_body(resp, MAX_STORE_RESPONSE_BYTES, "store safety")?;
    let signature_verified = verify_optional_store_signature(
        &bytes,
        signature_hex.as_deref(),
        store_public_key,
        "store safety",
    )?;
    let safety: StoreSafety =
        serde_json::from_slice(&bytes).context("invalid store safety JSON")?;
    if signature_verified {
        check_store_timestamp(safety.generated_at, "store safety")?;
    }
    Ok(StoreSafetyResponse {
        safety,
        signature_hex,
        signature_verified,
    })
}

pub fn fetch_store_publisher(base: &Url, publisher_id: &str) -> Result<StorePublisherProfile> {
    let pub_id = parse_team_uuid(publisher_id)?;
    let (status, bytes) = send_bounded_json_get(
        base,
        None,
        &["v1", "store", "publishers", &pub_id],
        MAX_ERROR_BODY_BYTES,
        "store publisher profile",
    )?;
    if !status.is_success() {
        return Err(extract_http_error(status, &bytes));
    }
    serde_json::from_slice(&bytes).context("invalid store publisher profile JSON")
}

pub fn evaluate_store_safety(
    safety: Option<&StoreSafety>,
    kind: &str,
    name: &str,
    publisher_account_id: Uuid,
    version: &semver::Version,
) -> StoreSafetyStatus {
    let Some(safety) = safety else {
        return StoreSafetyStatus::Allowed;
    };
    if let Some(rule) = safety.restrictions.iter().find(|r| {
        r.kind == kind
            && r.name == name
            && r.publisher_account_id == publisher_account_id
            && r.version.is_none()
    }) {
        return StoreSafetyStatus::PackageSuspended {
            reason: rule.reason.clone(),
        };
    }
    if let Some(rule) = safety.restrictions.iter().find(|r| {
        r.kind == kind
            && r.name == name
            && r.publisher_account_id == publisher_account_id
            && r.version.as_ref().is_some_and(|v| v == version)
    }) {
        return StoreSafetyStatus::VersionDisabled {
            reason: rule.reason.clone(),
        };
    }
    StoreSafetyStatus::Allowed
}

type DecodedChanges = Vec<(String, Option<Value>, i64)>;

fn fetch_page(
    client: &Client,
    base: &Url,
    token: &str,
    collection: &str,
    cursor: i64,
    remaining: &mut usize,
) -> Result<Changes> {
    let response = client
        .get(endpoint(base, &["v1", "sync", collection])?)
        .query(&[("after", cursor)])
        .bearer_auth(token)
        .send()?
        .error_for_status()?;
    let mut bytes = Vec::new();
    response.take(*remaining as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= *remaining,
        "private sync download exceeds 64 MiB; local data retained"
    );
    *remaining -= bytes.len();
    let changes: Changes = serde_json::from_slice(&bytes)?;
    ensure!(changes.items.len() <= 500, "server returned too many sync items");
    Ok(changes)
}

#[allow(clippy::too_many_arguments)]
fn fetch_collection_changes(
    client: &Client,
    base: &Url,
    token: &str,
    account: &str,
    collection: &str,
    key: Option<&Key>,
    mut cursor: i64,
    remaining: &mut usize,
) -> Result<(DecodedChanges, i64)> {
    let mut out = Vec::new();
    loop {
        let changes = fetch_page(client, base, token, collection, cursor, remaining)?;
        let count = changes.items.len();
        for item in changes.items {
            if item.revision <= cursor {
                bail!("server returned a non-increasing revision");
            }
            let (id, payload) = decode_item(key, account, collection, &item)?;
            out.push((id, payload, item.revision));
            cursor = item.revision;
        }
        if count < 500 {
            break;
        }
        if changes.next_cursor != cursor {
            bail!("server cursor mismatch");
        }
    }
    Ok((out, cursor))
}

fn prepare_wire_value(cat: SyncCategory, value: &Value) -> Value {
    match cat {
        SyncCategory::McpConfigs => sanitize_mcp_server_for_sync(value).0,
        _ => value.clone(),
    }
}

fn load_extended_local_items(cat: SyncCategory, data_dir: &Path) -> Result<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    match cat {
        SyncCategory::AiCommands => {
            for cmd in ai_commands::load_commands_at(&data_dir.join("ai-commands.json"))? {
                if !cmd.builtin {
                    out.insert(cmd.id.clone(), serde_json::to_value(cmd)?);
                }
            }
        }
        SyncCategory::AiAgents => {
            for agent in ai_workspace::load_agents_at(&data_dir.join("ai-agents.json"))? {
                if !agent.builtin {
                    out.insert(agent.id.clone(), serde_json::to_value(agent)?);
                }
            }
        }
        SyncCategory::AiProjects => {
            for project in ai_workspace::load_projects_at(&data_dir.join("ai-projects.json"))? {
                out.insert(project.id.clone(), serde_json::to_value(project)?);
            }
        }
        SyncCategory::McpConfigs => {
            for srv in mcp::load_user_servers_at(&data_dir.join("mcp-servers.json"))? {
                out.insert(srv.name.clone(), srv.to_registry_value()?);
            }
        }
        SyncCategory::WindowLayouts => {
            for layout in window_layouts::load_layouts_from(&data_dir.join("window-layouts.json"))? {
                out.insert(layout.id.clone(), serde_json::to_value(layout)?);
            }
        }
        SyncCategory::DictationStyles => {
            let path = data_dir.join("dictation-settings.json");
            if path.exists() {
                let settings = dictation::load_dictation_settings_at(&path)?;
                out.insert("settings".to_owned(), serde_json::to_value(settings)?);
            }
        }
        _ => {}
    }
    Ok(out)
}

fn save_extended_local_items(
    cat: SyncCategory,
    data_dir: &Path,
    items: &BTreeMap<String, Value>,
) -> Result<()> {
    match cat {
        SyncCategory::AiCommands => {
            let mut cmds = Vec::with_capacity(items.len());
            for v in items.values() {
                let mut cmd: AiCommand = serde_json::from_value(v.clone())?;
                cmd.builtin = false;
                ai_commands::validate_command(&cmd)?;
                cmds.push(cmd);
            }
            ai_commands::save_commands_at(&data_dir.join("ai-commands.json"), &cmds)?;
        }
        SyncCategory::AiAgents => {
            let path = data_dir.join("ai-agents.json");
            for old in ai_workspace::load_agents_at(&path)? {
                if !items.contains_key(&old.id) {
                    let _ = ai_workspace::delete_agent_at(&path, &old.id);
                }
            }
            for v in items.values() {
                let mut agent: AiAgent = serde_json::from_value(v.clone())?;
                agent.builtin = false;
                ai_workspace::upsert_agent_at(&path, agent)?;
            }
        }
        SyncCategory::AiProjects => {
            let path = data_dir.join("ai-projects.json");
            for old in ai_workspace::load_projects_at(&path)? {
                if !items.contains_key(&old.id) {
                    let _ = ai_workspace::delete_project_at(&path, &old.id);
                }
            }
            for v in items.values() {
                let project: AiProject = serde_json::from_value(v.clone())?;
                ai_workspace::upsert_project_at(&path, project)?;
            }
        }
        SyncCategory::McpConfigs => {
            let mut servers = Vec::with_capacity(items.len());
            for v in items.values() {
                servers.push(McpServerConfig::from_registry_value(None, v)?);
            }
            mcp::save_user_servers_at(&data_dir.join("mcp-servers.json"), &servers)?;
        }
        SyncCategory::WindowLayouts => {
            let mut layouts = Vec::with_capacity(items.len());
            for v in items.values() {
                layouts.push(serde_json::from_value::<WindowLayout>(v.clone())?);
            }
            window_layouts::save_layouts_to(&data_dir.join("window-layouts.json"), &layouts)?;
        }
        SyncCategory::DictationStyles => {
            if let Some(v) = items.get("settings") {
                let settings: DictationSettings = serde_json::from_value(v.clone())?;
                dictation::save_dictation_settings_at(
                    &data_dir.join("dictation-settings.json"),
                    &settings,
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn run_sync(
    data_dir: &Path,
    store: &Store,
    base: &Url,
    token: &str,
    categories: &SyncCategorySettings,
) -> Result<SyncReport> {
    let _lock = lock_sync(data_dir)?;
    if let Some(managed) = load_effective_policy(data_dir)? {
        managed.enforce_sync(true, categories, enterprise_policy::unix_now())?;
    }
    let client = http_client(15)?;
    let account = fetch_account_id(&client, base, token)?;
    bind_store_for_account(store, base, token, &account)?;
    let scope = format!("{base}\n{account}");
    let config: EncryptionConfig = client
        .get(endpoint(base, &["v1", "sync-encryption"])?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?
        .json()?;
    let key = match config.key_id {
        Some(id) => {
            let verifier = config.verifier.as_ref().context("encryption verifier missing")?;
            let (key, recovered) = load_or_recover_key(data_dir, &scope, &account, &id, verifier)?;
            if recovered {
                match store.encryption_key_id()? {
                    Some(old_pin) if old_pin != id => {
                        store.rotate_encryption_key_pin(&old_pin, &id)?;
                        let _ = fs::remove_file(data_dir.join("sync-extended-state.json"));
                    }
                    _ => store.pin_encryption_key(&id)?,
                }
            } else {
                store.pin_encryption_key(&id)?;
            }
            Some(key)
        }
        None => {
            if store.encryption_key_id()?.is_some() {
                bail!("server attempted private sync encryption downgrade");
            }
            None
        }
    };
    if let Some(managed) = load_effective_policy(data_dir)? {
        managed.enforce_sync(key.is_some(), categories, enterprise_policy::unix_now())?;
    }

    let mut report = SyncReport::default();
    let mut remaining = MAX_SYNC_DOWNLOAD_BYTES;
    let all_core = [
        (SyncCategory::Quicklinks, "quicklinks", EntryKind::Quicklink),
        (SyncCategory::Snippets, "snippets", EntryKind::Snippet),
        (SyncCategory::Notes, "notes", EntryKind::Note),
    ];
    let core_collections: Vec<_> = all_core
        .into_iter()
        .filter(|(cat, _, _)| categories.is_enabled(*cat))
        .map(|(_, name, kind)| (name, kind))
        .collect();

    // Decode all remote pages before applying local merges so malformed remote payloads stay atomic.
    let mut downloaded = Vec::new();
    for &(collection, kind) in &core_collections {
        let cursor = store.cursor(collection)?;
        let (changes, _) = fetch_collection_changes(
            &client,
            base,
            token,
            &account,
            collection,
            key.as_ref(),
            cursor,
            &mut remaining,
        )?;
        for (id, payload, revision) in changes {
            let document = match payload {
                None => None,
                Some(val) => Some(content_document(val, &id, kind)?),
            };
            downloaded.push((collection, kind, id, document, revision));
        }
    }
    report.downloaded += downloaded.len();
    for (collection, kind, id, document, revision) in &downloaded {
        store.merge_sync_content_document(collection, *kind, id, document.as_ref(), *revision)?;
    }
    for &(collection, kind) in &core_collections {
        for change in store.pending_content_documents(kind)? {
            let deleted = change.document.is_none();
            let plain = change
                .document
                .as_ref()
                .map(encode_content_document)
                .transpose()?;
            let (remote_id, payload) = encode_item(
                key.as_ref(),
                &account,
                collection,
                &change.id,
                deleted,
                plain,
            )?;
            let uploaded: RemoteItem = client
                .put(endpoint(base, &["v1", "sync", collection, &remote_id])?)
                .bearer_auth(token)
                .json(&PutItem {
                    payload,
                    deleted,
                    expected_revision: change.expected_revision,
                })
                .send()?
                .error_for_status()
                .with_context(|| format!("upload {} failed; local data is retained", change.id))?
                .json()?;
            ensure!(
                uploaded.item_id == remote_id
                    && uploaded.revision > change.expected_revision.unwrap_or(0),
                "server returned an invalid upload acknowledgment"
            );
            store.mark_uploaded(&change.id, uploaded.revision, change.local_version)?;
            report.uploaded += 1;
        }
        report.collections.push(collection.to_owned());
    }

    if categories.is_enabled(SyncCategory::Settings) {
        let collection = "settings";
        let cursor = store.cursor(collection)?;
        let (changes, _) = fetch_collection_changes(
            &client,
            base,
            token,
            &account,
            collection,
            key.as_ref(),
            cursor,
            &mut remaining,
        )?;
        for (wire_id, payload, revision) in changes {
            if let Some(id) = wire_id.strip_prefix("launcher:") {
                let settings = match payload {
                    None => LauncherSettings::default(),
                    Some(val) => serde_json::from_value(val)?,
                };
                store.merge_launcher_settings(id, &settings, revision)?;
                report.downloaded += 1;
            } else {
                store.set_cursor(collection, revision)?;
            }
        }
        for change in store.pending_launcher_settings()? {
            let id = format!("launcher:{}", change.id);
            let (remote_id, payload) = encode_item(
                key.as_ref(),
                &account,
                collection,
                &id,
                false,
                Some(serde_json::to_value(&change.settings)?),
            )?;
            let uploaded: RemoteItem = client
                .put(endpoint(base, &["v1", "sync", collection, &remote_id])?)
                .bearer_auth(token)
                .json(&PutItem {
                    payload,
                    deleted: false,
                    expected_revision: change.expected_revision,
                })
                .send()?
                .error_for_status()
                .context("launcher settings upload failed; local changes retained")?
                .json()?;
            ensure!(
                uploaded.item_id == remote_id
                    && uploaded.revision > change.expected_revision.unwrap_or(0),
                "invalid launcher settings acknowledgment"
            );
            store.mark_launcher_settings_uploaded(
                &change.id,
                uploaded.revision,
                change.local_version,
            )?;
            report.uploaded += 1;
        }
        report.collections.push(collection.to_owned());
    }

    let extended = [
        SyncCategory::AiCommands,
        SyncCategory::AiAgents,
        SyncCategory::AiProjects,
        SyncCategory::McpConfigs,
        SyncCategory::WindowLayouts,
        SyncCategory::DictationStyles,
    ];
    let active_ext: Vec<SyncCategory> = extended
        .into_iter()
        .filter(|cat| categories.is_enabled(*cat))
        .collect();
    if !active_ext.is_empty() {
        let mut ext_state = ExtendedSyncState::load(data_dir)?;
        for cat in active_ext {
            let collection = cat.collection_name();
            let prev_cursor = store.cursor(collection)?;
            let (changes, next_cursor) = fetch_collection_changes(
                &client,
                base,
                token,
                &account,
                collection,
                key.as_ref(),
                prev_cursor,
                &mut remaining,
            )?;
            let col_state = ext_state.collections.entry(collection.to_owned()).or_default();
            let mut local_items = load_extended_local_items(cat, data_dir)?;
            let mut changed_local = false;
            for (id, payload, rev) in changes {
                col_state.revisions.insert(id.clone(), rev);
                match payload {
                    None => {
                        let local_dirty = local_items
                            .get(&id)
                            .and_then(|v| serde_json::to_vec(&prepare_wire_value(cat, v)).ok())
                            .map(|b| sha256_hex(&b))
                            .is_some_and(|h| col_state.hashes.get(&id) != Some(&h));
                        if !local_dirty && local_items.remove(&id).is_some() {
                            col_state.hashes.remove(&id);
                            changed_local = true;
                            report.downloaded += 1;
                        } else if !local_dirty {
                            col_state.hashes.remove(&id);
                        }
                    }
                    Some(remote_val) => {
                        validate_sync_envelope_version(&remote_val, 1)?;
                        let wire_val = prepare_wire_value(cat, &remote_val);
                        let remote_hash = sha256_hex(&serde_json::to_vec(&wire_val)?);
                        let existing_local = local_items.get(&id);
                        let local_dirty = existing_local
                            .and_then(|v| serde_json::to_vec(&prepare_wire_value(cat, v)).ok())
                            .map(|b| sha256_hex(&b))
                            .is_some_and(|h| col_state.hashes.get(&id) != Some(&h));
                        let take_remote = if !local_dirty {
                            true
                        } else {
                            let local_ts = existing_local
                                .and_then(|v| v.get("updated_at_unix").and_then(Value::as_i64))
                                .unwrap_or(0);
                            let remote_ts = remote_val
                                .get("updated_at_unix")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            sync_config::merge_versioned_record(local_ts, remote_ts, false, false)
                                == sync_config::MergeDecision::TakeRemote
                        };
                        if take_remote {
                            let stored = if cat == SyncCategory::McpConfigs {
                                merge_mcp_server_preserving_local_secrets(
                                    &remote_val,
                                    existing_local,
                                )
                            } else {
                                remote_val
                            };
                            col_state.hashes.insert(id.clone(), remote_hash);
                            local_items.insert(id, stored);
                            changed_local = true;
                            report.downloaded += 1;
                        }
                    }
                }
            }
            if changed_local {
                save_extended_local_items(cat, data_dir, &local_items)?;
            }
            if next_cursor > prev_cursor {
                store.set_cursor(collection, next_cursor)?;
            }
            let mut dirty_uploads = Vec::new();
            for (id, value) in &local_items {
                let wire_val = prepare_wire_value(cat, value);
                let h = sha256_hex(&serde_json::to_vec(&wire_val)?);
                if col_state.hashes.get(id) != Some(&h) {
                    dirty_uploads.push((id.clone(), Some(wire_val), Some(h)));
                }
            }
            let deleted_ids: Vec<String> = col_state
                .hashes
                .keys()
                .filter(|id| !local_items.contains_key(*id) && col_state.revisions.contains_key(*id))
                .cloned()
                .collect();
            for id in deleted_ids {
                dirty_uploads.push((id, None, None));
            }
            for (id, payload_opt, hash_opt) in dirty_uploads {
                let deleted = payload_opt.is_none();
                let expected_revision = col_state.revisions.get(&id).copied();
                let (remote_id, wire_payload) =
                    encode_item(key.as_ref(), &account, collection, &id, deleted, payload_opt)?;
                let uploaded: RemoteItem = client
                    .put(endpoint(base, &["v1", "sync", collection, &remote_id])?)
                    .bearer_auth(token)
                    .json(&PutItem {
                        payload: wire_payload,
                        deleted,
                        expected_revision,
                    })
                    .send()?
                    .error_for_status()
                    .with_context(|| {
                        format!("upload {collection}/{id} failed; local data is retained")
                    })?
                    .json()?;
                ensure!(
                    uploaded.item_id == remote_id
                        && uploaded.revision > expected_revision.unwrap_or(0),
                    "server returned invalid upload acknowledgment for {collection}/{id}"
                );
                col_state.revisions.insert(id.clone(), uploaded.revision);
                match hash_opt {
                    Some(h) => {
                        col_state.hashes.insert(id, h);
                    }
                    None => {
                        col_state.hashes.remove(&id);
                    }
                }
                report.uploaded += 1;
            }
            ext_state.save(data_dir)?;
            report.collections.push(collection.to_owned());
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    #[derive(Default)]
    struct MockServerState {
        account_id: String,
        token: String,
        key_id: Option<String>,
        verifier: Option<Value>,
        rev_seq: i64,
        items: HashMap<String, Vec<Value>>,
        policy_status: u16,
        policy_body: Value,
        revoked: bool,
    }

    fn spawn_mock_sync_server(state: Arc<Mutex<MockServerState>>) -> (Url, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                if reader.read_line(&mut first).unwrap_or(0) == 0 {
                    continue;
                }
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let parts: Vec<&str> = first.split_whitespace().collect();
                if parts.len() < 2 {
                    continue;
                }
                let method = parts[0];
                let path_query = parts[1];
                let (path, query) = path_query.split_once('?').unwrap_or((path_query, ""));
                if path == "/__shutdown" {
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
                    break;
                }
                let mut st = state.lock().unwrap();
                let send_json = |s: &mut std::net::TcpStream, code: u16, val: Value| {
                    let body = val.to_string();
                    write!(
                        s,
                        "HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                };
                match (method, path) {
                    ("POST", p) if p.ends_with("/oidc/start") => {
                        let cb_port = query
                            .strip_prefix("cb=")
                            .unwrap_or("18443");
                        let _ = cb_port;
                        let body: Value = serde_json::from_slice(&req_body).unwrap_or_default();
                        let redir = body["redirect_uri"].as_str().unwrap_or("http://127.0.0.1:18443/callback");
                        let challenge = "c".repeat(43);
                        let mut auth = Url::parse("https://idp.example/auth").unwrap();
                        auth.query_pairs_mut().extend_pairs([
                            ("response_type", "code"),
                            ("client_id", "xcast"),
                            ("redirect_uri", redir),
                            ("state", "oidcstate1234567890"),
                            ("code_challenge", &challenge),
                            ("code_challenge_method", "S256"),
                        ]);
                        send_json(
                            &mut stream,
                            200,
                            json!({"authorization_url": auth.to_string(), "state": "oidcstate1234567890"}),
                        );
                    }
                    ("POST", p) if p.ends_with("/oidc/callback") => {
                        let tok = st.token.clone();
                        send_json(&mut stream, 200, json!({"token": tok}));
                    }
                    ("GET", "/v1/enterprise/policy") => {
                        send_json(&mut stream, st.policy_status, st.policy_body.clone());
                    }
                    ("DELETE", "/v1/tokens/current") => {
                        st.revoked = true;
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    ("GET", "/v1/account") => {
                        let id = st.account_id.clone();
                        send_json(&mut stream, 200, json!({"id": id, "email": "sync@acme.test"}));
                    }
                    ("GET", "/v1/sync-encryption") => {
                        let body = json!({"key_id": st.key_id, "verifier": st.verifier});
                        send_json(&mut stream, 200, body);
                    }
                    ("PUT", "/v1/sync-encryption") => {
                        let body: Value = serde_json::from_slice(&req_body).unwrap();
                        st.key_id = body["key_id"].as_str().map(str::to_owned);
                        st.verifier = Some(body["verifier"].clone());
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    ("POST", "/v1/sync-encryption/rotate") => {
                        let body: Value = serde_json::from_slice(&req_body).unwrap();
                        if st.key_id.as_deref() != body["old_key_id"].as_str() {
                            send_json(&mut stream, 409, json!({"error": "old_key_id mismatch"}));
                        } else {
                            st.key_id = body["new_key_id"].as_str().map(str::to_owned);
                            st.verifier = Some(body["verifier"].clone());
                            for item in body["items"].as_array().into_iter().flatten() {
                                let col = item["collection"].as_str().unwrap();
                                let old_id = item["item_id"].as_str().unwrap();
                                let new_id = item["encrypted_id"].as_str().unwrap();
                                st.rev_seq += 1;
                                let rev = st.rev_seq;
                                let vec = st.items.entry(col.to_owned()).or_default();
                                vec.retain(|x| x["item_id"] != old_id);
                                vec.push(json!({
                                    "item_id": new_id,
                                    "payload": item["payload"],
                                    "deleted": item["deleted"].as_bool().unwrap_or(false),
                                    "revision": rev
                                }));
                            }
                            write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                        }
                    }
                    ("DELETE", "/v1/sync") => {
                        st.items.clear();
                        st.key_id = None;
                        st.verifier = None;
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    ("GET", p) if p.starts_with("/v1/sync/") => {
                        let col = p.trim_start_matches("/v1/sync/");
                        let after: i64 = query.strip_prefix("after=").and_then(|s| s.parse().ok()).unwrap_or(0);
                        let list: Vec<Value> = st
                            .items
                            .get(col)
                            .into_iter()
                            .flatten()
                            .filter(|it| it["revision"].as_i64().unwrap_or(0) > after)
                            .cloned()
                            .collect();
                        let next_cursor = list.last().and_then(|v| v["revision"].as_i64()).unwrap_or(after);
                        send_json(&mut stream, 200, json!({"items": list, "next_cursor": next_cursor}));
                    }
                    ("PUT", p) if p.starts_with("/v1/sync/") => {
                        let rest = p.trim_start_matches("/v1/sync/");
                        let (col, item_id) = rest.split_once('/').unwrap();
                        let body: Value = serde_json::from_slice(&req_body).unwrap();
                        st.rev_seq += 1;
                        let rev = st.rev_seq;
                        let row = json!({
                            "item_id": item_id,
                            "payload": body["payload"],
                            "deleted": body["deleted"].as_bool().unwrap_or(false),
                            "revision": rev
                        });
                        let vec = st.items.entry(col.to_owned()).or_default();
                        vec.retain(|x| x["item_id"] != item_id);
                        vec.push(row.clone());
                        send_json(&mut stream, 200, row);
                    }
                    _ => send_json(&mut stream, 404, json!({"error": "not found"})),
                }
            }
        });
        (base, handle)
    }

    #[test]
    fn cloud_settings_session_oidc_rollback_and_e2ee_roundtrip_work() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        CloudSettings {
            url: "https://sync.acme.example".into(),
            store_public_key: "ab".repeat(32),
        }
        .validate()
        .unwrap();
        assert!(CloudSettings {
            url: "http://remote.example".into(),
            store_public_key: String::new(),
        }
        .validate()
        .is_err());

        let state = Arc::new(Mutex::new(MockServerState {
            account_id: "11111111-1111-1111-1111-111111111111".into(),
            token: "tok-oidc-1".into(),
            policy_status: 200,
            policy_body: json!({"managed": true, "policy": {"schema_version": 1, "org_id": "acme", "sync_allowed": true, "sync_require_e2ee": true}}),
            ..Default::default()
        }));
        let (base, server_thread) = spawn_mock_sync_server(Arc::clone(&state));
        let team_id = "22222222-2222-2222-2222-222222222222";

        // 1. OIDC loopback login with live local HTTP callback & managed policy persistence
        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let redir = format!("http://127.0.0.1:{port}/callback");
        login_with_oidc_loopback(dir_a.path(), &base, team_id, Some(&redir), |auth| {
            let parsed = Url::parse(auth).unwrap();
            let st_val = one_query_param(&parsed, "state").unwrap().unwrap();
            std::thread::spawn(move || {
                let r = reqwest::blocking::Client::new()
                    .get(format!("http://127.0.0.1:{port}/callback?state={st_val}&code=cb-code"))
                    .send()
                    .unwrap();
                assert_eq!(r.status().as_u16(), 200);
            });
            Ok(())
        })
        .unwrap();
        assert_eq!(load_session_token(dir_a.path(), &base).unwrap(), "tok-oidc-1");
        assert!(load_session_token(
            dir_a.path(),
            &Url::parse("https://other.example/").unwrap()
        )
        .is_err());

        // 2. Device A enables E2EE and uploads encrypted Note + MCP config (with secret stripped!)
        let store_a = Store::open(&dir_a.path().join("xcast.sqlite")).unwrap();
        store_a
            .upsert(&Entry {
                id: "note-a".into(),
                kind: EntryKind::Note,
                title: "Cross Client".into(),
                subtitle: String::new(),
                target: "E2EE Secret Note Body".into(),
            })
            .unwrap();
        mcp::save_user_servers_at(
            &dir_a.path().join("mcp-servers.json"),
            &[McpServerConfig {
                name: "demo".into(),
                transport: "stdio".into(),
                command: Some("npx".into()),
                args: vec!["server".into()],
                env: BTreeMap::from([("API_KEY".into(), "top-secret-local".into())]),
                url: None,
                headers: BTreeMap::new(),
                description: None,
                source: None,
            }],
        )
        .unwrap();
        let mut cats = SyncCategorySettings::default();
        cats.set_enabled(SyncCategory::McpConfigs, true);
        let recovery_key =
            enable_encryption(dir_a.path(), &store_a, &base, "tok-oidc-1", &cats).unwrap();

        // Confirm zero plaintext reached mock server
        {
            let st = state.lock().unwrap();
            let dumped = json!(st.items).to_string();
            assert!(!dumped.contains("E2EE Secret Note Body"));
            assert!(!dumped.contains("top-secret-local"));
            assert!(dumped.contains("enc:"));
        }

        // 3. Device B imports recovery key, downloads encrypted Note & sanitized MCP config
        let store_b = Store::open(&dir_b.path().join("xcast.sqlite")).unwrap();
        store_session(dir_b.path(), &base, "tok-oidc-1").unwrap();
        import_recovery_key(dir_b.path(), &store_b, &base, "tok-oidc-1", &recovery_key).unwrap();
        let rep = run_sync(dir_b.path(), &store_b, &base, "tok-oidc-1", &cats).unwrap();
        assert!(rep.downloaded >= 2);
        let synced_note = store_b
            .search("", 50)
            .unwrap()
            .into_iter()
            .find(|e| e.id == "note-a")
            .unwrap();
        assert_eq!(synced_note.target, "E2EE Secret Note Body");
        let synced_mcp = mcp::load_user_servers_at(&dir_b.path().join("mcp-servers.json")).unwrap();
        assert_eq!(synced_mcp[0].name, "demo");
        assert!(!synced_mcp[0].env.contains_key("API_KEY"));

        // Downgrade guard: if server clears key_id after client pinned one, run_sync fails closed.
        let saved_key_id = {
            let mut st = state.lock().unwrap();
            st.key_id.take()
        };
        let downgrade_err = run_sync(dir_b.path(), &store_b, &base, "tok-oidc-1", &cats)
            .unwrap_err()
            .to_string();
        assert!(downgrade_err.contains("downgrade"), "unexpected error: {downgrade_err}");
        state.lock().unwrap().key_id = saved_key_id;

        // 3b. Recovery key rotation: Device A rotates, Device B fails closed until importing new key,
        // then syncs bidirectionally; wipe clears server state while preserving local SQLite entries.
        let rotated_key = rotate_recovery_key(dir_a.path(), &store_a, &base, "tok-oidc-1").unwrap();
        assert_ne!(rotated_key, recovery_key);
        assert!(!sync_key_secret_path(
            dir_a.path(),
            &format!("{base}\n11111111-1111-1111-1111-111111111111"),
            true
        )
        .exists());
        assert!(export_recovery_key(dir_a.path(), &base, "tok-oidc-1").unwrap() == rotated_key);

        store_b
            .upsert(&Entry {
                id: "note-offline-b".into(),
                kind: EntryKind::Note,
                title: "Offline B".into(),
                subtitle: String::new(),
                target: "Survived Key Rotation".into(),
            })
            .unwrap();
        assert!(run_sync(dir_b.path(), &store_b, &base, "tok-oidc-1", &cats).is_err());
        import_recovery_key(dir_b.path(), &store_b, &base, "tok-oidc-1", &rotated_key).unwrap();
        let rep_rot_b = run_sync(dir_b.path(), &store_b, &base, "tok-oidc-1", &cats).unwrap();
        assert!(rep_rot_b.uploaded >= 1);
        let rep_rot_a = run_sync(dir_a.path(), &store_a, &base, "tok-oidc-1", &cats).unwrap();
        assert!(rep_rot_a.downloaded >= 1);
        assert!(store_a
            .search("", 50)
            .unwrap()
            .into_iter()
            .any(|e| e.id == "note-offline-b" && e.target == "Survived Key Rotation"));

        wipe_cloud_sync(dir_b.path(), &store_b, &base, "tok-oidc-1").unwrap();
        {
            let st = state.lock().unwrap();
            assert!(st.items.is_empty());
            assert!(st.key_id.is_none());
        }
        assert!(store_b.encryption_key_id().unwrap().is_none());
        assert!(store_b
            .search("", 50)
            .unwrap()
            .into_iter()
            .any(|e| e.id == "note-offline-b"));

        // 4. Policy rejection on OIDC login revokes token and stores nothing
        {
            let mut st = state.lock().unwrap();
            st.policy_status = 403;
            st.policy_body = json!({"error": "IP blocked"});
            st.revoked = false;
        }
        let dir_fail = tempfile::tempdir().unwrap();
        let probe2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let port2 = probe2.local_addr().unwrap().port();
        drop(probe2);
        let redir2 = format!("http://127.0.0.1:{port2}/callback");
        assert!(login_with_oidc_loopback(
            dir_fail.path(),
            &base,
            team_id,
            Some(&redir2),
            |auth| {
                let parsed = Url::parse(auth).unwrap();
                let st_val = one_query_param(&parsed, "state").unwrap().unwrap();
                std::thread::spawn(move || {
                    let _ = reqwest::blocking::Client::new()
                        .get(format!("http://127.0.0.1:{port2}/callback?state={st_val}&code=cb-403"))
                        .send();
                });
                Ok(())
            },
        )
        .is_err());
        assert!(state.lock().unwrap().revoked);
        assert!(!has_saved_session(dir_fail.path(), Some(&base)));

        // Logout cleans session & disables sync
        logout(dir_a.path(), &store_a, Some(&base)).unwrap();
        assert!(!has_saved_session(dir_a.path(), Some(&base)));
        assert!(!store_a.sync_enabled().unwrap());

        let _ = reqwest::blocking::Client::new()
            .get(format!("{base}__shutdown"))
            .send();
        server_thread.join().unwrap();
    }

    #[test]
    fn cloud_sessions_totp_and_audit_logs_work_over_http() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let sess_id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
        let team_id = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
        let handle = std::thread::spawn(move || {
            for idx in 0..9 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let parts: Vec<&str> = first.split_whitespace().collect();
                let (method, path_query) = (parts[0], parts[1]);
                let send_json = |s: &mut std::net::TcpStream, status: &str, body: Value| {
                    let raw = body.to_string();
                    write!(
                        s,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",
                        raw.len()
                    )
                    .unwrap();
                };
                match (idx, method, path_query) {
                    (0, "GET", "/v1/sessions") => send_json(
                        &mut stream,
                        "200 OK",
                        json!([{
                            "id": sess_id,
                            "device_name": "Linux Desk",
                            "created_at": "2026-12-03T18:00:00Z",
                            "last_used_at": null,
                            "expires_at": "2026-12-10T18:00:00Z",
                            "revoked_at": null,
                            "current": true
                        }]),
                    ),
                    (1, "PATCH", "/v1/sessions/current") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["device_name"], "Workstation");
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    (2, "PATCH", p) if p == format!("/v1/sessions/{sess_id}") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["device_name"], "Laptop");
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    (3, "DELETE", p) if p == format!("/v1/sessions/{sess_id}") => {
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    (4, "DELETE", "/v1/sessions/others") => {
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    (5, "POST", "/v1/account/2fa/setup") => send_json(
                        &mut stream,
                        "200 OK",
                        json!({
                            "secret": "JBSWY3DPEHPK3PXP",
                            "otpauth_url": "otpauth://totp/XCast:u@e?secret=JBSWY3DPEHPK3PXP&issuer=XCast",
                            "recovery_codes": ["a1b2c3d4e5f6"]
                        }),
                    ),
                    (6, "POST", "/v1/account/2fa/confirm") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["code"], "123456");
                        send_json(&mut stream, "200 OK", json!({ "enabled": true }));
                    }
                    (7, "DELETE", "/v1/account/2fa") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["code"], "123456");
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    (8, "GET", p) if p == format!("/v1/teams/{team_id}/audit-logs?limit=50") => send_json(
                        &mut stream,
                        "200 OK",
                        json!({
                            "team_id": team_id,
                            "checkpoint": null,
                            "entries": [{
                                "seq": 7,
                                "id": sess_id,
                                "actor_kind": "user",
                                "action": "sso.login",
                                "target": "u@e",
                                "outcome": "success",
                                "source_ip": "127.0.0.1",
                                "created_at": "2026-12-03T18:01:00Z"
                            }]
                        }),
                    ),
                    other => panic!("unexpected mock request: {other:?}"),
                }
            }
        });

        let sessions = list_sessions(&base, "tok").unwrap();
        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].current);
        rename_current_session(&base, "tok", "Workstation").unwrap();
        rename_session(&base, "tok", sess_id, "Laptop").unwrap();
        revoke_session(&base, "tok", sess_id).unwrap();
        revoke_other_sessions(&base, "tok").unwrap();

        let setup = totp_setup(&base, "tok", None).unwrap();
        assert_eq!(setup.secret, "JBSWY3DPEHPK3PXP");
        assert!(setup.otpauth_url.starts_with("otpauth://totp/"));
        assert_eq!(setup.recovery_codes, vec!["a1b2c3d4e5f6"]);
        totp_confirm(&base, "tok", "123456").unwrap();
        totp_disable(&base, "tok", "123456").unwrap();

        let logs = list_audit_logs(&base, "tok", team_id, 50).unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].action, "sso.login");
        handle.join().unwrap();
    }

    #[test]
    fn saml_loopback_login_validates_params_and_stores_or_revokes_on_403() {
        let team_id = "22222222-3333-4444-8555-666666666666";
        let state = Arc::new(Mutex::new((200u16, false)));
        let st_srv = state.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                if reader.read_line(&mut first).unwrap_or(0) == 0 {
                    continue;
                }
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let parts: Vec<&str> = first.split_whitespace().collect();
                if parts.len() < 2 {
                    continue;
                }
                if parts[1] == "/__shutdown" {
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
                    break;
                }
                let mut st = st_srv.lock().unwrap();
                let send_json = |s: &mut std::net::TcpStream, code: u16, val: Value| {
                    let raw = val.to_string();
                    write!(
                        s,
                        "HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",
                        raw.len()
                    )
                    .unwrap();
                };
                match (parts[0], parts[1]) {
                    ("POST", p) if p.ends_with("/saml/start") => {
                        let body: Value = serde_json::from_slice(&req_body).unwrap();
                        let redir = body["redirect_uri"].as_str().unwrap();
                        assert!(redir.starts_with("http://127.0.0.1:") && redir.ends_with("/callback"));
                        let mut auth = Url::parse("https://idp.example/saml").unwrap();
                        auth.query_pairs_mut().extend_pairs([
                            ("SAMLRequest", "fZJNT8MwDIbv"),
                            ("RelayState", "samlstate1234567890"),
                            ("redirect_uri", redir),
                        ]);
                        send_json(
                            &mut stream,
                            200,
                            json!({"authorization_url": auth.to_string(), "state": "samlstate1234567890"}),
                        );
                    }
                    ("POST", p) if p.ends_with("/saml/exchange") => {
                        let body: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(body["code"], "saml-code-1");
                        assert_eq!(body["state"], "samlstate1234567890");
                        send_json(&mut stream, 200, json!({"token": "tok-saml-1"}));
                    }
                    ("GET", "/v1/enterprise/policy") => {
                        let code = st.0;
                        let body = if code == 200 {
                            json!({"managed": true, "policy": {"schema_version": 1, "org_id": "acme-saml"}})
                        } else {
                            json!({"error": "IP blocked"})
                        };
                        send_json(&mut stream, code, body);
                    }
                    ("DELETE", "/v1/tokens/current") => {
                        st.1 = true;
                        write!(stream, "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    }
                    other => panic!("unexpected SAML mock request: {other:?}"),
                }
            }
        });

        let dir_ok = tempfile::tempdir().unwrap();
        login_with_saml_loopback(dir_ok.path(), &base, team_id, None, |auth| {
            let parsed = Url::parse(auth).unwrap();
            let redir = one_query_param(&parsed, "redirect_uri").unwrap().unwrap();
            let relay = one_query_param(&parsed, "RelayState").unwrap().unwrap();
            std::thread::spawn(move || {
                let _ = reqwest::blocking::Client::new()
                    .get(format!("{redir}?state={relay}&code=saml-code-1"))
                    .send();
            });
            Ok(())
        })
        .unwrap();
        assert!(has_saved_session(dir_ok.path(), Some(&base)));

        state.lock().unwrap().0 = 403;
        let dir_fail = tempfile::tempdir().unwrap();
        assert!(login_with_saml_loopback(dir_fail.path(), &base, team_id, None, |auth| {
            let parsed = Url::parse(auth).unwrap();
            let redir = one_query_param(&parsed, "redirect_uri").unwrap().unwrap();
            let relay = one_query_param(&parsed, "RelayState").unwrap().unwrap();
            std::thread::spawn(move || {
                let _ = reqwest::blocking::Client::new()
                    .get(format!("{redir}?state={relay}&code=saml-code-1"))
                    .send();
            });
            Ok(())
        })
        .is_err());
        assert!(state.lock().unwrap().1);
        assert!(!has_saved_session(dir_fail.path(), Some(&base)));

        let _ = reqwest::blocking::Client::new()
            .get(format!("{base}__shutdown"))
            .send();
        server.join().unwrap();
    }

    #[test]
    fn enterprise_admin_endpoints_roundtrip_over_http() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let team_id = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
        let dom_id = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
        let tok_id = "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee";
        let handle = std::thread::spawn(move || {
            for idx in 0..13 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let parts: Vec<&str> = first.split_whitespace().collect();
                let (method, path) = (parts[0], parts[1]);
                let send = |s: &mut std::net::TcpStream, status: &str, ct: &str, body: &str| {
                    write!(
                        s,
                        "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                };
                match (idx, method, path) {
                    (0, "GET", p) if p == format!("/v1/teams/{team_id}/sso") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!({
                            "configured": true,
                            "protocol": "saml",
                            "entity_id": "https://idp.example/saml",
                            "sso_url": "https://idp.example/sso",
                            "certificate_sha256": "deadbeef",
                            "enforced": true,
                            "default_role": "member",
                            "saml_xml_configured": true,
                            "saml_sp_entity_id": "https://sp.example",
                            "saml_acs_url": "https://sp.example/acs"
                        })
                        .to_string(),
                    ),
                    (1, "PUT", p) if p == format!("/v1/teams/{team_id}/sso") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["protocol"], "saml");
                        send(&mut stream, "204 No Content", "text/plain", "");
                    }
                    (2, "GET", p) if p == format!("/v1/sso/{team_id}/saml/metadata") => send(
                        &mut stream,
                        "200 OK",
                        "application/samlmetadata+xml",
                        "<md:EntityDescriptor entityID=\"https://sp.example\"/>",
                    ),
                    (3, "GET", p) if p == format!("/v1/teams/{team_id}/domains") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!([{
                            "id": dom_id,
                            "domain": "corp.example",
                            "verification_token": "xcast-domain-verify=abc",
                            "verified": false,
                            "capture_mode": "enforce_sso"
                        }])
                        .to_string(),
                    ),
                    (4, "POST", p) if p == format!("/v1/teams/{team_id}/domains") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["domain"], "acme.example");
                        assert_eq!(b["capture_mode"], "enforce_sso");
                        send(
                            &mut stream,
                            "201 Created",
                            "application/json",
                            &json!({
                                "id": dom_id,
                                "domain": "acme.example",
                                "verification_token": "xcast-domain-verify=xyz",
                                "verified": false,
                                "capture_mode": "enforce_sso"
                            })
                            .to_string(),
                        );
                    }
                    (5, "POST", p) if p == format!("/v1/teams/{team_id}/domains/{dom_id}/verify") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["proof_token"], "xcast-domain-verify=xyz");
                        send(&mut stream, "204 No Content", "text/plain", "");
                    }
                    (6, "DELETE", p) if p == format!("/v1/teams/{team_id}/domains/{dom_id}") => {
                        send(&mut stream, "204 No Content", "text/plain", "");
                    }
                    (7, "GET", p) if p == format!("/v1/teams/{team_id}/scim-tokens") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!([{
                            "id": tok_id,
                            "label": "okta",
                            "revoked": false,
                            "created_at": "2026-12-03T18:00:00Z"
                        }])
                        .to_string(),
                    ),
                    (8, "POST", p) if p == format!("/v1/teams/{team_id}/scim-tokens") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["label"], "entra");
                        send(
                            &mut stream,
                            "201 Created",
                            "application/json",
                            &json!({ "id": tok_id, "label": "entra", "token": "scim-secret-once" }).to_string(),
                        );
                    }
                    (9, "DELETE", p) if p == format!("/v1/teams/{team_id}/scim-tokens/{tok_id}") => {
                        send(&mut stream, "204 No Content", "text/plain", "");
                    }
                    (10, "GET", p) if p == format!("/v1/teams/{team_id}/policy") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!({
                            "team_id": team_id,
                            "version": 2,
                            "updated_at": null,
                            "policy": { "schema_version": 1, "org_id": team_id, "require_sso": true }
                        })
                        .to_string(),
                    ),
                    (11, "PUT", p) if p == format!("/v1/teams/{team_id}/policy") => {
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["require_2fa"], true);
                        send(
                            &mut stream,
                            "200 OK",
                            "application/json",
                            &json!({
                                "team_id": team_id,
                                "version": 3,
                                "updated_at": null,
                                "policy": b
                            })
                            .to_string(),
                        );
                    }
                    (12, "POST", p) if p == format!("/v1/teams/{team_id}/audit-logs/prune") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!({ "team_id": team_id, "retention_days": 365, "pruned": 4 }).to_string(),
                    ),
                    other => panic!("unexpected enterprise admin mock request: {other:?}"),
                }
            }
        });

        let sso = get_team_sso(&base, "tok", team_id).unwrap();
        assert!(sso.configured && sso.saml_xml_configured == Some(true));
        configure_team_sso(&base, "tok", team_id, &json!({"protocol": "saml"})).unwrap();
        assert!(get_saml_metadata(&base, team_id).unwrap().contains("EntityDescriptor"));
        let domains = list_domains(&base, "tok", team_id).unwrap();
        assert_eq!(domains[0].domain, "corp.example");
        let added = add_domain(&base, "tok", team_id, "Acme.Example", "enforce_sso").unwrap();
        assert_eq!(added.domain, "acme.example");
        verify_domain(&base, "tok", team_id, dom_id, Some(&added.verification_token)).unwrap();
        remove_domain(&base, "tok", team_id, dom_id).unwrap();
        let scim = list_scim_tokens(&base, "tok", team_id).unwrap();
        assert_eq!(scim[0].label, "okta");
        let created = create_scim_token(&base, "tok", team_id, "entra").unwrap();
        assert_eq!(created.token, "scim-secret-once");
        revoke_scim_token(&base, "tok", team_id, tok_id).unwrap();
        let mut env = get_team_policy(&base, "tok", team_id).unwrap();
        assert!(env.policy.require_sso && env.version == 2);
        env.policy.require_2fa = true;
        let updated = put_team_policy(&base, "tok", team_id, &env.policy).unwrap();
        assert_eq!(updated.version, 3);
        let pruned = prune_audit_logs(&base, "tok", team_id).unwrap();
        assert_eq!(pruned.pruned, 4);
        handle.join().unwrap();
    }

    #[test]
    fn import_saml_idp_metadata_roundtrip_cli_args_and_bounds_work() {
        let team_id = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
        let sample_xml = "<md:EntityDescriptor xmlns:md=\"urn:oasis:names:tc:SAML:2.0:metadata\" entityID=\"https://idp.example\"/>";

        // File & reader bounds
        let dir = tempfile::tempdir().unwrap();
        let valid_path = dir.path().join("idp.xml");
        fs::write(&valid_path, sample_xml).unwrap();
        assert_eq!(
            read_saml_metadata_xml_file(&valid_path).unwrap(),
            sample_xml
        );
        let empty_path = dir.path().join("empty.xml");
        fs::write(&empty_path, "   \n").unwrap();
        assert!(read_saml_metadata_xml_file(&empty_path).is_err());
        let big_path = dir.path().join("big.xml");
        fs::write(&big_path, vec![b'a'; MAX_SAML_METADATA_XML_BYTES + 1]).unwrap();
        assert!(read_saml_metadata_xml_file(&big_path).is_err());
        assert!(read_saml_metadata_xml_file(dir.path()).is_err());

        // CLI argument parsing
        let parsed_args = parse_saml_metadata_import_cli_args(&[
            valid_path.to_string_lossy().into_owned(),
            "--enforced".into(),
            "--default-role".into(),
            "security_admin".into(),
            "--sp-entity-id=https://sp.example".into(),
            "--acs-url".into(),
            "https://sp.example/acs".into(),
        ])
        .unwrap();
        assert_eq!(parsed_args.0.as_deref(), Some(valid_path.as_path()));
        assert_eq!(parsed_args.1.enforced, Some(true));
        assert_eq!(
            parsed_args.1.default_role.as_deref(),
            Some("security_admin")
        );
        assert_eq!(
            parsed_args.1.sp_entity_id.as_deref(),
            Some("https://sp.example")
        );
        assert_eq!(
            parsed_args.1.acs_url.as_deref(),
            Some("https://sp.example/acs")
        );
        assert!(parse_saml_metadata_import_cli_args(&["--unknown".into()]).is_err());
        assert!(parse_saml_metadata_import_cli_args(&["a.xml".into(), "b.xml".into()]).is_err());

        // HTTP roundtrip + validation rejections
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut req_body = vec![0; length];
            reader.read_exact(&mut req_body).unwrap();
            let parts: Vec<&str> = first.split_whitespace().collect();
            assert_eq!(parts[0], "POST");
            assert_eq!(parts[1], format!("/v1/teams/{team_id}/sso/import-metadata"));
            let b: Value = serde_json::from_slice(&req_body).unwrap();
            assert_eq!(b["metadata_xml"], sample_xml);
            assert_eq!(b["enforced"], true);
            assert_eq!(b["default_role"], "security_admin");
            assert_eq!(b["sp_entity_id"], "https://sp.example");
            assert_eq!(b["acs_url"], "https://sp.example/acs");
            let resp = json!({
                "configured": true,
                "protocol": "saml",
                "entity_id": "https://idp.example",
                "sso_url": "https://idp.example/sso",
                "certificate_sha256": "aa".repeat(32),
                "enforced": true,
                "default_role": "security_admin",
                "saml_xml_configured": true,
                "saml_sp_entity_id": "https://sp.example",
                "saml_acs_url": "https://sp.example/acs"
            })
            .to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                resp.len()
            )
            .unwrap();
        });

        let imported =
            import_saml_idp_metadata(&base, "tok", team_id, sample_xml, &parsed_args.1).unwrap();
        assert!(imported.configured);
        assert_eq!(imported.protocol.as_deref(), Some("saml"));
        assert_eq!(imported.entity_id.as_deref(), Some("https://idp.example"));
        assert_eq!(imported.saml_xml_configured, Some(true));
        handle.join().unwrap();

        // Client-side validation rejects empty, oversized, bad UUID, bad role
        assert!(
            import_saml_idp_metadata(&base, "tok", team_id, "   ", &Default::default()).is_err()
        );
        assert!(import_saml_idp_metadata(
            &base,
            "tok",
            team_id,
            &"x".repeat(MAX_SAML_METADATA_XML_BYTES + 1),
            &Default::default()
        )
        .is_err());
        assert!(import_saml_idp_metadata(
            &base,
            "tok",
            "not-a-uuid",
            sample_xml,
            &Default::default()
        )
        .is_err());
        assert!(import_saml_idp_metadata(
            &base,
            "tok",
            team_id,
            sample_xml,
            &SamlIdpMetadataImportOptions {
                default_role: Some("owner".into()),
                ..Default::default()
            }
        )
        .is_err());
    }

    #[test]
    fn hosted_team_ai_models_billing_ledger_and_chat_roundtrip_and_errors() {
        assert_eq!(format_cents(0), "$0.00");
        assert_eq!(format_cents(1250), "$12.50");
        assert_eq!(format_cents(-5), "-$0.05");

        let team_id = "11111111-2222-4333-8444-555555555555";
        let seen_keys: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_srv = Arc::clone(&seen_keys);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();

        let handle = std::thread::spawn(move || {
            for idx in 0..9 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0usize;
                let mut idem_key: Option<String> = None;
                let mut auth_hdr: Option<String> = None;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    } else if lower.starts_with("idempotency-key:") {
                        idem_key = line.split_once(':').map(|(_, v)| v.trim().to_owned());
                    } else if lower.starts_with("authorization:") {
                        auth_hdr = line.split_once(':').map(|(_, v)| v.trim().to_owned());
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let parts: Vec<&str> = first.split_whitespace().collect();
                let (method, path) = (parts[0], parts[1]);
                assert_eq!(auth_hdr.as_deref(), Some("Bearer tok-ai"));
                let send = |s: &mut std::net::TcpStream, status: &str, ct: &str, body: &str| {
                    write!(
                        s,
                        "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                };
                match (idx, method, path) {
                    (0, "GET", "/v1/ai/models") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!({"models": ["gpt-4o-mini", "claude-sonnet"]}).to_string(),
                    ),
                    (1, "GET", p) if p == format!("/v1/teams/{team_id}/entitlements") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!({
                            "plan": "pro",
                            "status": "active",
                            "provider": "stripe",
                            "features": {"teamSync": true, "ai": true, "privateExtensions": true},
                            "limits": {"aiRequestsPerMonth": 1000, "aiSpendingLimitCents": 2500, "sharedAssetsLimit": null},
                            "usage": {"month": "2026-12", "aiRequests": 14, "aiRemaining": 986, "aiSpendCents": 35},
                            "credits": {"balanceCents": 1500}
                        })
                        .to_string(),
                    ),
                    // 404 on /entitlements -> fallback to /billing
                    (2, "GET", p) if p == format!("/v1/teams/{team_id}/entitlements") => send(
                        &mut stream,
                        "404 Not Found",
                        "application/json",
                        &json!({"error": "not found"}).to_string(),
                    ),
                    (3, "GET", p) if p == format!("/v1/teams/{team_id}/billing") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!({"plan": "free", "status": "inactive", "provider": "none"}).to_string(),
                    ),
                    (4, "GET", p) if p == format!("/v1/teams/{team_id}/ai/ledger") => send(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        &json!({
                            "balanceCents": 1500,
                            "spendingLimitCents": 2500,
                            "entries": [
                                {"id": "e1", "deltaCents": -5, "kind": "usage", "note": "AI request (gpt-4o-mini)", "createdAt": "2026-12-03T20:00:00Z"},
                                {"id": "e2", "deltaCents": 1505, "kind": "topup", "note": "Initial topup", "createdAt": "2026-12-03T19:00:00Z"}
                            ]
                        })
                        .to_string(),
                    ),
                    (5, "POST", p) if p == format!("/v1/teams/{team_id}/ai/chat") => {
                        let key = idem_key.expect("Idempotency-Key header missing");
                        assert!((8..=128).contains(&key.len()));
                        seen_srv.lock().unwrap().push(key);
                        let b: Value = serde_json::from_slice(&req_body).unwrap();
                        assert_eq!(b["model"], "gpt-4o-mini");
                        assert_eq!(b["messages"][0]["role"], "user");
                        let sse = concat!(
                            "data: {\"model\":\"gpt-4o-mini\",\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
                            "data: {\"choices\":[{\"delta\":{\"content\":\"team!\"}}]}\n\n",
                            "data: [DONE]\n\n"
                        );
                        send(&mut stream, "200 OK", "text/event-stream", sse);
                    }
                    (6, "POST", p) if p == format!("/v1/teams/{team_id}/ai/chat") => {
                        let key = idem_key.expect("Idempotency-Key header missing");
                        seen_srv.lock().unwrap().push(key);
                        let resp = json!({
                            "model": "claude-sonnet",
                            "choices": [{"message": {"role": "assistant", "content": "JSON answer"}}]
                        })
                        .to_string();
                        send(&mut stream, "200 OK", "application/json", &resp);
                    }
                    (7, "POST", p) if p == format!("/v1/teams/{team_id}/ai/chat") => send(
                        &mut stream,
                        "402 Payment Required",
                        "application/json",
                        &json!({"error": "AI monthly quota, credits and spending cap reached"}).to_string(),
                    ),
                    (8, "POST", p) if p == format!("/v1/teams/{team_id}/ai/chat") => send(
                        &mut stream,
                        "200 OK",
                        "text/event-stream",
                        "data: {\"error\":\"upstream timeout\"}\n\n",
                    ),
                    other => panic!("unexpected hosted AI mock request: {other:?}"),
                }
            }
        });

        let models = list_hosted_ai_models(&base, "tok-ai").unwrap();
        assert_eq!(models, vec!["gpt-4o-mini", "claude-sonnet"]);

        let billing = get_team_billing(&base, "tok-ai", team_id).unwrap();
        assert_eq!(billing.plan, "pro");
        assert_eq!(billing.status, "active");
        assert_eq!(billing.limits.ai_requests_per_month, Some(1000));
        assert_eq!(billing.limits.ai_spending_limit_cents, Some(2500));
        assert_eq!(billing.usage.ai_requests, 14);
        assert_eq!(billing.usage.ai_remaining, 986);
        assert_eq!(billing.credits.balance_cents, 1500);

        let fallback_billing = get_team_billing(&base, "tok-ai", team_id).unwrap();
        assert_eq!(fallback_billing.plan, "free");
        assert_eq!(fallback_billing.status, "inactive");

        let ledger = get_team_ai_ledger(&base, "tok-ai", team_id).unwrap();
        assert_eq!(ledger.balance_cents, 1500);
        assert_eq!(ledger.spending_limit_cents, Some(2500));
        assert_eq!(ledger.entries.len(), 2);
        assert_eq!(ledger.entries[0].delta_cents, -5);

        let msg = vec![HostedAiMessage {
            role: "user".into(),
            content: "Summarize sprint".into(),
        }];
        let sse_reply =
            send_hosted_team_ai_chat(&base, "tok-ai", team_id, Some("gpt-4o-mini"), &msg).unwrap();
        assert_eq!(sse_reply.content, "Hello team!");
        assert_eq!(sse_reply.model.as_deref(), Some("gpt-4o-mini"));

        let json_reply =
            send_hosted_team_ai_chat(&base, "tok-ai", team_id, Some("claude-sonnet"), &msg)
                .unwrap();
        assert_eq!(json_reply.content, "JSON answer");
        assert_ne!(sse_reply.idempotency_key, json_reply.idempotency_key);

        let err_402 = send_hosted_team_ai_chat(&base, "tok-ai", team_id, None, &msg)
            .unwrap_err()
            .to_string();
        assert!(err_402.contains("quota"));

        let err_sse = send_hosted_team_ai_chat(&base, "tok-ai", team_id, None, &msg)
            .unwrap_err()
            .to_string();
        assert!(err_sse.contains("upstream timeout"));

        handle.join().unwrap();

        let keys = seen_keys.lock().unwrap();
        assert_eq!(keys.len(), 2);
        assert_ne!(keys[0], keys[1]);

        // Client-side validation guards (no HTTP call)
        let bad_url = Url::parse("http://remote.example/").unwrap();
        assert!(list_hosted_ai_models(&bad_url, "tok-ai").is_err());
        assert!(send_hosted_team_ai_chat(&bad_url, "tok-ai", team_id, None, &msg).is_err());
        assert!(send_hosted_team_ai_chat(&base, "tok-ai", "bad-uuid", None, &msg).is_err());
        assert!(send_hosted_team_ai_chat(&base, "tok-ai", team_id, None, &[]).is_err());
        assert!(send_hosted_team_ai_chat(
            &base,
            "tok-ai",
            team_id,
            None,
            &[HostedAiMessage {
                role: "tool".into(),
                content: "nope".into(),
            }]
        )
        .is_err());
        assert!(send_hosted_team_ai_chat(
            &base,
            "tok-ai",
            team_id,
            None,
            &[HostedAiMessage {
                role: "user".into(),
                content: "x".repeat(MAX_HOSTED_AI_MESSAGE_BYTES + 1),
            }]
        )
        .is_err());
    }

    #[test]
    fn extension_store_index_safety_publisher_and_caps_work_over_http() {
        use ed25519_dalek::{Signer, SigningKey};

        let signing_key = SigningKey::from_bytes(&[9u8; 32]);
        let pub_hex: String = signing_key
            .verifying_key()
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let pub_id = Uuid::parse_str("d26da655-e370-4a6b-bae1-f31b90a7b6cc").unwrap();
        let pkg_sha = "0123456789abcdef".repeat(4);
        let ctr_digest = "fedcba9876543210".repeat(4);

        let index_bytes = serde_json::to_vec(&json!({
            "generated_at": now_secs,
            "packages": [{
                "name": "demo-ext",
                "publisher_account_id": pub_id,
                "version": "1.2.0",
                "sha256": pkg_sha,
                "size_bytes": 4096,
                "min_xcast_version": "0.1.0",
                "tarball_path": "/v1/store/extensions/demo-ext/versions/1.2.0/tarball"
            }],
            "containers": [{
                "name": "demo-ctr",
                "publisher_account_id": pub_id,
                "version": "2.0.0",
                "min_xcast_version": "0.1.0",
                "image": format!("registry.example/demo@sha256:{ctr_digest}")
            }]
        }))
        .unwrap();
        let index_sig: String = signing_key
            .sign(&index_bytes)
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

        let safety_bytes = serde_json::to_vec(&json!({
            "generated_at": now_secs,
            "revision": 7,
            "restrictions": [
                {
                    "kind": "extensions",
                    "name": "demo-ext",
                    "publisher_account_id": pub_id,
                    "version": "1.2.0",
                    "reason": "Credential leak in 1.2.0"
                },
                {
                    "kind": "containers",
                    "name": "demo-ctr",
                    "publisher_account_id": pub_id,
                    "version": null,
                    "reason": "Publisher suspended"
                }
            ]
        }))
        .unwrap();
        let safety_sig: String = signing_key
            .sign(&safety_bytes)
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

        let pub_bytes = serde_json::to_vec(&json!({
            "account_id": pub_id,
            "display_name": "Acme Extensions",
            "website": "https://acme.example",
            "support_url": "https://acme.example/support"
        }))
        .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();

        let idx_b = index_bytes.clone();
        let idx_s = index_sig.clone();
        let saf_b = safety_bytes.clone();
        let saf_s = safety_sig.clone();
        let p_b = pub_bytes.clone();
        let pub_id_str = pub_id.to_string();

        let handle = std::thread::spawn(move || {
            for step in 0..6 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                let parts: Vec<&str> = first.split_whitespace().collect();
                let (method, path) = (parts[0], parts[1]);
                let send_bytes =
                    |s: &mut std::net::TcpStream, status: &str, sig: Option<&str>, body: &[u8]| {
                        let sig_hdr = sig
                            .map(|h| format!("x-xcast-signature: {h}\r\n"))
                            .unwrap_or_default();
                        write!(
                            s,
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{sig_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .unwrap();
                        s.write_all(body).unwrap();
                    };
                match (step, method, path) {
                    (0, "GET", "/v1/store/index") => {
                        send_bytes(&mut stream, "200 OK", Some(&idx_s), &idx_b);
                    }
                    (1, "GET", "/v1/store/safety") => {
                        send_bytes(&mut stream, "200 OK", Some(&saf_s), &saf_b);
                    }
                    (2, "GET", p) if p == format!("/v1/store/publishers/{pub_id_str}") => {
                        send_bytes(&mut stream, "200 OK", None, &p_b);
                    }
                    // Unsigned read-only index succeeds when caller passes None key
                    (3, "GET", "/v1/store/index") => {
                        send_bytes(&mut stream, "200 OK", None, &idx_b);
                    }
                    // Tampered body with pinned public key must fail closed
                    (4, "GET", "/v1/store/index") => {
                        let mut tampered = idx_b.clone();
                        tampered.push(b' ');
                        send_bytes(&mut stream, "200 OK", Some(&idx_s), &tampered);
                    }
                    // Oversized > 4 MiB index must be rejected
                    (5, "GET", "/v1/store/index") => {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            MAX_STORE_RESPONSE_BYTES + 1
                        );
                        let _ = stream.write_all(header.as_bytes());
                    }
                    other => panic!("unexpected store mock request: {other:?}"),
                }
            }
        });

        let idx_resp = fetch_store_index(&base, Some(&pub_hex)).unwrap();
        assert!(idx_resp.signature_verified);
        assert_eq!(idx_resp.index.packages.len(), 1);
        assert_eq!(idx_resp.index.containers.len(), 1);
        assert_eq!(idx_resp.index.packages[0].name, "demo-ext");

        let safety_resp = fetch_store_safety(&base, Some(&pub_hex)).unwrap();
        assert!(safety_resp.signature_verified);
        assert_eq!(safety_resp.safety.revision, 7);
        assert_eq!(safety_resp.safety.restrictions.len(), 2);

        let publisher = fetch_store_publisher(&base, &pub_id.to_string()).unwrap();
        assert_eq!(publisher.display_name, "Acme Extensions");

        assert_eq!(
            evaluate_store_safety(
                Some(&safety_resp.safety),
                "extensions",
                "demo-ext",
                pub_id,
                &idx_resp.index.packages[0].version,
            ),
            StoreSafetyStatus::VersionDisabled {
                reason: "Credential leak in 1.2.0".into(),
            }
        );
        assert_eq!(
            evaluate_store_safety(
                Some(&safety_resp.safety),
                "extensions",
                "demo-ext",
                pub_id,
                &semver::Version::new(1, 3, 0),
            ),
            StoreSafetyStatus::Allowed
        );
        assert_eq!(
            evaluate_store_safety(
                Some(&safety_resp.safety),
                "containers",
                "demo-ctr",
                pub_id,
                &idx_resp.index.containers[0].version,
            ),
            StoreSafetyStatus::PackageSuspended {
                reason: "Publisher suspended".into(),
            }
        );

        let unverified = fetch_store_index(&base, None).unwrap();
        assert!(!unverified.signature_verified);
        assert_eq!(unverified.index.packages.len(), 1);

        assert!(fetch_store_index(&base, Some(&pub_hex)).is_err());
        assert!(fetch_store_index(&base, None).is_err());

        handle.join().unwrap();
    }
}
