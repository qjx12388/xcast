//! Enterprise identity (SAML/OIDC SSO, SCIM 2.0, Domain Capture, TOTP 2FA),
//! IP & extension/sync/AI policy enforcement, break-glass recovery, and
//! hash-chained audit logs (`TEAM-02`).
use crate::{account_id, bearer_hash, error, saas, ApiError, AppState};
use argon2::password_hash::rand_core::{OsRng, RngCore};
use axum::{
    body::Bytes,
    extract::{ConnectInfo, FromRequestParts, Path, Query, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Row, Transaction};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use uuid::Uuid;
use xcast_core::enterprise_policy::{EnterprisePolicy, OrgRole};

pub struct PeerIp(pub Option<SocketAddr>);

impl<S: Send + Sync> FromRequestParts<S> for PeerIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ci| ci.0),
        ))
    }
}

type HmacSha256 = Hmac<Sha256>;
const DB_ERROR: &str = "database error";

fn random_hex_32() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn sha256_hex(input: &str) -> String {
    hex::encode(Sha256::digest(input.as_bytes()))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ---------------------------------------------------------------------------
// Pure-Rust RFC 3174 SHA-1, RFC 4648 Base32 & RFC 6238 TOTP 2FA
// ---------------------------------------------------------------------------

fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wt) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wt);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut block_key = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha1_digest(key);
        block_key[..20].copy_from_slice(&hashed);
    } else {
        block_key[..key.len()].copy_from_slice(key);
    }
    let mut o_pad = [0x5Cu8; 64];
    let mut i_pad = [0x36u8; 64];
    for i in 0..64 {
        o_pad[i] ^= block_key[i];
        i_pad[i] ^= block_key[i];
    }
    let mut inner = Vec::with_capacity(64 + msg.len());
    inner.extend_from_slice(&i_pad);
    inner.extend_from_slice(msg);
    let inner_hash = sha1_digest(&inner);

    let mut outer = Vec::with_capacity(64 + 20);
    outer.extend_from_slice(&o_pad);
    outer.extend_from_slice(&inner_hash);
    sha1_digest(&outer)
}

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub(crate) fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut buffer = 0u32;
    let mut bits_left = 0u8;
    for &b in bytes {
        buffer = (buffer << 8) | (b as u32);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            out.push(BASE32_ALPHABET[((buffer >> bits_left) & 0x1F) as usize] as char);
        }
    }
    if bits_left > 0 {
        out.push(BASE32_ALPHABET[((buffer << (5 - bits_left)) & 0x1F) as usize] as char);
    }
    out
}

pub(crate) fn base32_decode(encoded: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits_left = 0u8;
    for ch in encoded.bytes() {
        if ch == b'=' || ch.is_ascii_whitespace() || ch == b'-' {
            continue;
        }
        let val = match ch.to_ascii_uppercase() {
            b'A'..=b'Z' => ch.to_ascii_uppercase() - b'A',
            b'2'..=b'7' => 26 + (ch - b'2'),
            _ => return None,
        };
        buffer = (buffer << 5) | (val as u32);
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            out.push(((buffer >> bits_left) & 0xFF) as u8);
        }
    }
    Some(out)
}

pub(crate) fn totp_at(secret: &[u8], unix_secs: u64, digits: u32) -> String {
    let step = unix_secs / 30;
    let digest = hmac_sha1(secret, &step.to_be_bytes());
    let offset = (digest[19] & 0x0F) as usize;
    let binary = (((digest[offset] & 0x7F) as u32) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | (digest[offset + 3] as u32);
    let modulus = 10u32.pow(digits);
    let code = binary % modulus;
    format!("{code:0width$}", width = digits as usize)
}

pub(crate) fn verify_totp(
    secret_b32: &str,
    code: &str,
    unix_secs: u64,
    last_used_step: Option<i64>,
) -> Option<i64> {
    let trimmed = code.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secret = base32_decode(secret_b32)?;
    if secret.len() < 10 {
        return None;
    }
    let current_step = (unix_secs / 30) as i64;
    for delta in [-1i64, 0, 1] {
        let candidate_step = current_step + delta;
        if candidate_step < 0 || candidate_step <= last_used_step.unwrap_or(-1) {
            continue;
        }
        let expected = totp_at(&secret, (candidate_step as u64) * 30, 6);
        if constant_time_eq(expected.as_bytes(), trimmed.as_bytes()) {
            return Some(candidate_step);
        }
    }
    None
}

fn unix_now_u64() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Deserialize, Default)]
pub struct TotpSetupBody {
    #[serde(default)]
    current_code: Option<String>,
}

pub async fn totp_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Option<Json<TotpSetupBody>>,
) -> Result<Json<Value>, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let email: String = sqlx::query_scalar("SELECT email FROM accounts WHERE id=$1")
        .bind(account)
        .fetch_one(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let mut raw_secret = [0u8; 20];
    OsRng.fill_bytes(&mut raw_secret);
    let secret_b32 = base32_encode(&raw_secret);
    let mut recovery_codes = Vec::with_capacity(8);
    let mut recovery_hashes = Vec::with_capacity(8);
    for _ in 0..8 {
        let mut buf = [0u8; 6];
        OsRng.fill_bytes(&mut buf);
        let code = hex::encode(buf);
        recovery_hashes.push(sha256_hex(&code));
        recovery_codes.push(code);
    }
    let recovery_json = json!(recovery_hashes);
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let existing: Option<bool> = sqlx::query_scalar(
        "SELECT enabled FROM account_totp WHERE account_id=$1 FOR UPDATE",
    )
    .bind(account)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if existing == Some(true) {
        let current_code = body.as_ref().and_then(|b| b.current_code.as_deref());
        verify_login_2fa_tx(&mut tx, account, current_code).await?;
        sqlx::query(
            "UPDATE account_totp SET pending_secret_base32=$2,pending_recovery_hashes=$3 WHERE account_id=$1",
        )
        .bind(account)
        .bind(&secret_b32)
        .bind(&recovery_json)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    } else {
        sqlx::query(
            "INSERT INTO account_totp(account_id,secret_base32,enabled,recovery_hashes,pending_secret_base32,pending_recovery_hashes,last_used_step,verified_at)
             VALUES($1,$2,FALSE,$3,$2,$3,NULL,NULL)
             ON CONFLICT(account_id) DO UPDATE SET
             secret_base32=excluded.secret_base32,enabled=FALSE,recovery_hashes=excluded.recovery_hashes,
             pending_secret_base32=excluded.pending_secret_base32,pending_recovery_hashes=excluded.pending_recovery_hashes,
             last_used_step=NULL,verified_at=NULL",
        )
        .bind(account)
        .bind(&secret_b32)
        .bind(&recovery_json)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    }
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let otpauth_url = format!("otpauth://totp/XCast:{email}?secret={secret_b32}&issuer=XCast");
    Ok(Json(json!({
        "secret": secret_b32,
        "otpauth_url": otpauth_url,
        "recovery_codes": recovery_codes,
    })))
}

#[derive(Deserialize)]
pub struct TotpCodeBody {
    code: String,
}

pub async fn totp_confirm(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TotpCodeBody>,
) -> Result<Json<Value>, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let row = sqlx::query(
        "SELECT secret_base32,enabled,recovery_hashes,last_used_step,pending_secret_base32,pending_recovery_hashes
         FROM account_totp WHERE account_id=$1 FOR UPDATE",
    )
    .bind(account)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::BAD_REQUEST, "start 2FA setup first"))?;
    let enabled: bool = row.get("enabled");
    let pending_secret: Option<String> = row.get("pending_secret_base32");
    let pending_recovery: Option<Value> = row.get("pending_recovery_hashes");
    if enabled && pending_secret.is_none() {
        return Err(error(StatusCode::BAD_REQUEST, "start 2FA setup first"));
    }
    let secret = pending_secret.unwrap_or_else(|| row.get("secret_base32"));
    let recovery = pending_recovery.unwrap_or_else(|| row.get("recovery_hashes"));
    let last_step: Option<i64> = if enabled { None } else { row.get("last_used_step") };
    let matched_step = verify_totp(&secret, &body.code, unix_now_u64(), last_step)
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid 2FA code"))?;
    sqlx::query(
        "UPDATE account_totp
         SET secret_base32=$2,recovery_hashes=$3,enabled=TRUE,last_used_step=$4,verified_at=now(),
             pending_secret_base32=NULL,pending_recovery_hashes=NULL
         WHERE account_id=$1",
    )
    .bind(account)
    .bind(&secret)
    .bind(&recovery)
    .bind(matched_step)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(json!({ "enabled": true })))
}

pub async fn totp_disable(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TotpCodeBody>,
) -> Result<StatusCode, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let required_by_org: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM team_members m
            JOIN enterprise_policies p ON p.team_id=m.team_id
            WHERE m.account_id=$1 AND m.disabled_at IS NULL AND COALESCE((p.policy->>'require_2fa')::boolean, false)
        )",
    )
    .bind(account)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if required_by_org {
        return Err(error(
            StatusCode::FORBIDDEN,
            "organization policy requires 2FA",
        ));
    }
    verify_login_2fa_tx(&mut tx, account, Some(&body.code)).await?;
    sqlx::query("DELETE FROM account_totp WHERE account_id=$1")
        .bind(account)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn verify_login_2fa_tx(
    tx: &mut Transaction<'_, Postgres>,
    account_id: Uuid,
    supplied_code: Option<&str>,
) -> Result<(), ApiError> {
    let row = sqlx::query(
        "SELECT secret_base32,enabled,recovery_hashes,last_used_step FROM account_totp WHERE account_id=$1 FOR UPDATE",
    )
    .bind(account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let Some(row) = row else {
        let required: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM team_members m
                JOIN enterprise_policies p ON p.team_id=m.team_id
                WHERE m.account_id=$1 AND m.disabled_at IS NULL AND COALESCE((p.policy->>'require_2fa')::boolean, false)
            )",
        )
        .bind(account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        if required {
            return Err(error(
                StatusCode::FORBIDDEN,
                "2FA setup required by organization policy",
            ));
        }
        return Ok(());
    };
    let enabled: bool = row.get("enabled");
    if !enabled {
        let required: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM team_members m
                JOIN enterprise_policies p ON p.team_id=m.team_id
                WHERE m.account_id=$1 AND m.disabled_at IS NULL AND COALESCE((p.policy->>'require_2fa')::boolean, false)
            )",
        )
        .bind(account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        if required {
            return Err(error(
                StatusCode::FORBIDDEN,
                "2FA setup required by organization policy",
            ));
        }
        return Ok(());
    }
    let code = supplied_code
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "totp_code required"))?;
    let secret: String = row.get("secret_base32");
    let last_step: Option<i64> = row.get("last_used_step");
    if let Some(step) = verify_totp(&secret, code, unix_now_u64(), last_step) {
        sqlx::query("UPDATE account_totp SET last_used_step=$2 WHERE account_id=$1")
            .bind(account_id)
            .bind(step)
            .execute(&mut **tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        return Ok(());
    }
    let candidate_hash = sha256_hex(&code.to_lowercase());
    let mut hashes: Vec<String> = serde_json::from_value(row.get("recovery_hashes")).unwrap_or_default();
    if let Some(pos) = hashes.iter().position(|h| constant_time_eq(h.as_bytes(), candidate_hash.as_bytes())) {
        hashes.remove(pos);
        sqlx::query("UPDATE account_totp SET recovery_hashes=$2 WHERE account_id=$1")
            .bind(account_id)
            .bind(json!(hashes))
            .execute(&mut **tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        return Ok(());
    }
    Err(error(StatusCode::UNAUTHORIZED, "invalid 2FA code"))
}

pub(crate) async fn domain_requires_sso(
    db: &PgPool,
    email: &str,
    account_id: Option<Uuid>,
) -> Result<bool, ApiError> {
    let normalized = email.trim().to_lowercase();
    if let Some((_, domain)) = normalized.split_once('@') {
        let row = sqlx::query(
            "SELECT d.team_id FROM enterprise_domains d
             JOIN enterprise_sso_configs s ON s.team_id=d.team_id
             WHERE lower(d.domain)=$1 AND d.verified_at IS NOT NULL AND d.capture_mode='enforce_sso' AND s.enforced",
        )
        .bind(domain)
        .fetch_optional(db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        if let Some(row) = row {
            let team_id: Uuid = row.get("team_id");
            let mut is_owner = false;
            if let Some(acc) = account_id {
                is_owner = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM team_members WHERE team_id=$1 AND account_id=$2 AND role='owner' AND disabled_at IS NULL)",
                )
                .bind(team_id)
                .bind(acc)
                .fetch_one(db)
                .await
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
            }
            if !is_owner {
                return Ok(true);
            }
        }
    }
    if let Some(acc) = account_id {
        let policy_requires_sso: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM team_members m
                JOIN enterprise_policies p ON p.team_id=m.team_id
                JOIN enterprise_sso_configs s ON s.team_id=m.team_id
                WHERE m.account_id=$1 AND m.disabled_at IS NULL AND m.role<>'owner'
                  AND COALESCE((p.policy->>'require_sso')::boolean, false) AND s.enforced
            )",
        )
        .bind(acc)
        .fetch_one(db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        if policy_requires_sso {
            return Ok(true);
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------------------
// Tamper-Evident Audit Log & Hash Chain
// ---------------------------------------------------------------------------

fn canonical_json_value(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut sorted: BTreeMap<&String, Value> = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k, canonical_json_value(v));
            }
            let mut out = serde_json::Map::with_capacity(sorted.len());
            for (k, v) in sorted {
                out.insert(k.clone(), v);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonical_json_value).collect()),
        other => other.clone(),
    }
}

fn canonical_json_string(val: &Value) -> String {
    canonical_json_value(val).to_string()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_audit_hash(
    prev_hash: &str,
    team_id: Uuid,
    actor_id: Option<Uuid>,
    actor_kind: &str,
    action: &str,
    target: Option<&str>,
    outcome: &str,
    source_ip: Option<&str>,
    details: &Value,
) -> String {
    let canonical = canonical_json_string(&json!({
        "prev": prev_hash,
        "team": team_id.to_string(),
        "actor_id": actor_id.map(|u| u.to_string()).unwrap_or_default(),
        "actor_kind": actor_kind,
        "action": action,
        "target": target.unwrap_or(""),
        "outcome": outcome,
        "source_ip": source_ip.unwrap_or(""),
        "details": details,
    }));
    hex::encode(Sha256::digest(canonical.as_bytes()))
}

#[cfg(test)]
#[allow(dead_code)]
#[derive(Clone)]
pub(crate) struct AuditChainRow {
    prev_hash: String,
    team_id: Uuid,
    actor_id: Option<Uuid>,
    actor_kind: String,
    action: String,
    target: Option<String>,
    outcome: String,
    source_ip: Option<String>,
    details: Value,
    entry_hash: String,
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn verify_audit_chain(entries: &[AuditChainRow], start_prev: &str) -> bool {
    let mut expected_prev = start_prev.to_owned();
    for entry in entries {
        if entry.prev_hash != expected_prev {
            return false;
        }
        let recomputed = compute_audit_hash(
            &entry.prev_hash,
            entry.team_id,
            entry.actor_id,
            &entry.actor_kind,
            &entry.action,
            entry.target.as_deref(),
            &entry.outcome,
            entry.source_ip.as_deref(),
            &entry.details,
        );
        if !constant_time_eq(recomputed.as_bytes(), entry.entry_hash.as_bytes()) {
            return false;
        }
        expected_prev = entry.entry_hash.clone();
    }
    true
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn append_audit_event(
    tx: &mut Transaction<'_, Postgres>,
    team_id: Uuid,
    actor_id: Option<Uuid>,
    actor_kind: &str,
    action: &str,
    target: Option<&str>,
    outcome: &str,
    source_ip: Option<&str>,
    details: Value,
) -> Result<(), ApiError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 1))")
        .bind(team_id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let prev_hash: String = sqlx::query_scalar(
        "SELECT COALESCE(
            (SELECT entry_hash FROM enterprise_audit_log WHERE team_id=$1 ORDER BY seq DESC LIMIT 1),
            (SELECT last_pruned_hash FROM enterprise_audit_checkpoints WHERE team_id=$1),
            repeat('0', 64)
        )",
    )
    .bind(team_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let entry_hash = compute_audit_hash(
        &prev_hash,
        team_id,
        actor_id,
        actor_kind,
        action,
        target,
        outcome,
        source_ip,
        &details,
    );
    sqlx::query(
        "INSERT INTO enterprise_audit_log(team_id,actor_id,actor_kind,action,target,outcome,source_ip,details,prev_hash,entry_hash)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    )
    .bind(team_id)
    .bind(actor_id)
    .bind(actor_kind)
    .bind(action)
    .bind(target)
    .bind(outcome)
    .bind(source_ip)
    .bind(&details)
    .bind(&prev_hash)
    .bind(&entry_hash)
    .execute(&mut **tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// IP Extraction & Policy Endpoints
// ---------------------------------------------------------------------------

pub(crate) fn extract_client_ip(headers: &HeaderMap, peer: Option<SocketAddr>) -> Option<IpAddr> {
    if std::env::var("XCAST_TRUST_PROXY").ok().as_deref() == Some("1") {
        if let Some(forwarded) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit(',').find_map(|p| p.trim().parse::<IpAddr>().ok()))
        {
            return Some(forwarded);
        }
        if let Some(real_ip) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
        {
            return Some(real_ip);
        }
    }
    peer.map(|a| a.ip())
}

pub(crate) async fn check_team_ip_policy(
    db: &PgPool,
    team: Uuid,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
) -> Result<(), ApiError> {
    let raw: Option<Value> =
        sqlx::query_scalar("SELECT policy FROM enterprise_policies WHERE team_id=$1")
            .bind(team)
            .fetch_optional(db)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let Some(raw) = raw else {
        return Ok(());
    };
    let policy: EnterprisePolicy = serde_json::from_value(raw)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid enterprise policy"))?;
    if policy.ip_allowlist.is_empty() {
        return Ok(());
    }
    let Some(ip) = extract_client_ip(headers, peer) else {
        return Err(error(
            StatusCode::FORBIDDEN,
            "client IP unavailable for enterprise IP allowlist check",
        ));
    };
    policy
        .check_ip(ip)
        .map_err(|_| error(StatusCode::FORBIDDEN, "client IP blocked by organization policy"))
}

pub(crate) async fn check_account_ip_policies(
    db: &PgPool,
    account: Uuid,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
) -> Result<(), ApiError> {
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT p.policy FROM enterprise_policies p
         JOIN team_members m ON m.team_id=p.team_id
         WHERE m.account_id=$1 AND m.disabled_at IS NULL",
    )
    .bind(account)
    .fetch_all(db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if rows.is_empty() {
        return Ok(());
    }
    let policies: Vec<EnterprisePolicy> = rows
        .into_iter()
        .map(|raw| {
            serde_json::from_value(raw)
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid enterprise policy"))
        })
        .collect::<Result<_, _>>()?;
    if policies.iter().all(|p| p.ip_allowlist.is_empty()) {
        return Ok(());
    }
    let Some(ip) = extract_client_ip(headers, peer) else {
        return Err(error(
            StatusCode::FORBIDDEN,
            "client IP unavailable for enterprise IP allowlist check",
        ));
    };
    for policy in policies {
        if !policy.ip_allowlist.is_empty() {
            policy
                .check_ip(ip)
                .map_err(|_| error(StatusCode::FORBIDDEN, "client IP blocked by organization policy"))?;
        }
    }
    Ok(())
}

async fn require_owner_role(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    team: Uuid,
) -> Result<Uuid, ApiError> {
    let account = account_id(headers, &state.db).await?;
    if saas::role(state, headers, peer, team).await? != "owner" {
        return Err(error(StatusCode::FORBIDDEN, "team owner required"));
    }
    Ok(account)
}

async fn require_policy_role(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    team: Uuid,
) -> Result<(Uuid, OrgRole), ApiError> {
    let account = account_id(headers, &state.db).await?;
    let role_str = saas::role(state, headers, peer, team).await?;
    let role = OrgRole::parse(&role_str)
        .filter(|r| r.can_manage_policy())
        .ok_or_else(|| error(StatusCode::FORBIDDEN, "owner, admin, or security_admin required"))?;
    Ok((account, role))
}

async fn require_audit_role(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    team: Uuid,
) -> Result<(Uuid, OrgRole), ApiError> {
    let account = account_id(headers, &state.db).await?;
    let role_str = saas::role(state, headers, peer, team).await?;
    let role = OrgRole::parse(&role_str)
        .filter(|r| r.can_read_audit())
        .ok_or_else(|| error(StatusCode::FORBIDDEN, "audit log role required"))?;
    Ok((account, role))
}

fn prepare_policy_for_save(
    team: Uuid,
    mut policy: EnterprisePolicy,
) -> Result<EnterprisePolicy, ApiError> {
    if policy.org_id.is_empty() {
        policy.org_id = team.to_string();
    }
    policy
        .validate()
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid enterprise policy"))?;
    policy.blocked_websites =
        xcast_core::enterprise_policy::normalize_blocked_websites(&policy.blocked_websites)
            .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid enterprise policy"))?;
    Ok(policy)
}

pub async fn get_policy(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    saas::role(&state, &headers, peer, team).await?;
    let row = sqlx::query(
        "SELECT policy,version,to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at
         FROM enterprise_policies WHERE team_id=$1",
    )
    .bind(team)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(match row {
        Some(r) => {
            let pol: EnterprisePolicy = serde_json::from_value(r.get::<Value, _>("policy"))
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid enterprise policy"))?;
            json!({
                "team_id": team,
                "version": r.get::<i64, _>("version"),
                "updated_at": r.get::<String, _>("updated_at"),
                "policy": pol,
            })
        }
        None => {
            let def = EnterprisePolicy {
                org_id: team.to_string(),
                ..Default::default()
            };
            json!({
                "team_id": team,
                "version": 0,
                "updated_at": Value::Null,
                "policy": def,
            })
        }
    }))
}

pub async fn put_policy(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(policy): Json<EnterprisePolicy>,
) -> Result<Json<Value>, ApiError> {
    let (actor, _) = require_policy_role(&state, &headers, peer, team).await?;
    let policy = prepare_policy_for_save(team, policy)?;
    let val = serde_json::to_value(&policy)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid policy JSON"))?;
    let ip_str = extract_client_ip(&headers, peer).map(|ip| ip.to_string());
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO enterprise_policies(team_id,policy,version,updated_by,updated_at)
         VALUES($1,$2,1,$3,now())
         ON CONFLICT(team_id) DO UPDATE SET
         policy=excluded.policy,version=enterprise_policies.version+1,updated_by=excluded.updated_by,updated_at=now()
         RETURNING version",
    )
    .bind(team)
    .bind(&val)
    .bind(actor)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "policy.update",
        Some(&team.to_string()),
        "success",
        ip_str.as_deref(),
        json!({ "version": version }),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(json!({
        "team_id": team,
        "version": version,
        "policy": val,
    })))
}

pub async fn account_effective_policy(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    check_account_ip_policies(&state.db, account, &headers, peer).await?;
    let rows = sqlx::query(
        "SELECT p.team_id,p.policy,p.version FROM enterprise_policies p
         JOIN team_members m ON m.team_id=p.team_id
         WHERE m.account_id=$1 AND m.disabled_at IS NULL
         ORDER BY p.updated_at DESC",
    )
    .bind(account)
    .fetch_all(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if rows.is_empty() {
        return Ok(Json(json!({ "managed": false, "policy": Value::Null })));
    }
    let mut team_ids = Vec::with_capacity(rows.len());
    let mut policies = Vec::with_capacity(rows.len());
    let mut total_version: i64 = 0;
    for r in &rows {
        let tid: Uuid = r.get("team_id");
        let pol: EnterprisePolicy = serde_json::from_value(r.get("policy"))
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid enterprise policy"))?;
        let ver: i64 = r.get("version");
        team_ids.push(tid);
        policies.push(pol);
        total_version = total_version.saturating_add(ver);
    }
    let merged = EnterprisePolicy::merge_all(&policies);
    Ok(Json(json!({
        "managed": true,
        "team_id": team_ids[0],
        "team_ids": team_ids,
        "version": total_version,
        "policy": merged,
    })))
}

pub async fn reset_lockout(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let actor = account_id(&headers, &state.db).await?;
    if saas::role_without_ip_check(&state, &headers, team).await? != "owner" {
        return Err(error(StatusCode::FORBIDDEN, "team owner required for break-glass recovery"));
    }
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    clear_lockout_tx(&mut tx, team, Some(actor)).await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn cli_reset_lockout(db: &PgPool, team: Uuid) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    clear_lockout_tx(&mut tx, team, None)
        .await
        .map_err(|(_, e)| anyhow::anyhow!(e.error))?;
    tx.commit().await?;
    Ok(())
}

async fn clear_lockout_tx(
    tx: &mut Transaction<'_, Postgres>,
    team: Uuid,
    actor: Option<Uuid>,
) -> Result<(), ApiError> {
    sqlx::query("UPDATE enterprise_sso_configs SET enforced=FALSE,updated_at=now() WHERE team_id=$1")
        .bind(team)
        .execute(&mut **tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query(
        "UPDATE enterprise_domains SET capture_mode=CASE WHEN capture_mode='enforce_sso' THEN 'invite' ELSE capture_mode END WHERE team_id=$1",
    )
    .bind(team)
    .execute(&mut **tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let existing: Option<Value> =
        sqlx::query_scalar("SELECT policy FROM enterprise_policies WHERE team_id=$1 FOR UPDATE")
            .bind(team)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if let Some(raw) = existing {
        let mut pol: EnterprisePolicy = serde_json::from_value(raw).unwrap_or_default();
        pol.ip_allowlist.clear();
        pol.require_sso = false;
        sqlx::query("UPDATE enterprise_policies SET policy=$2,version=version+1,updated_at=now() WHERE team_id=$1")
            .bind(team)
            .bind(serde_json::to_value(&pol).map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?)
            .execute(&mut **tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    }
    append_audit_event(
        tx,
        team,
        actor,
        if actor.is_some() { "owner" } else { "cli" },
        "recovery.reset_lockout",
        Some(&team.to_string()),
        "success",
        None,
        json!({ "cleared_ip_allowlist": true, "disabled_sso_enforcement": true }),
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// SSO Configuration & Signed Assertion Consumer Service (ACS)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ConfigureSso {
    protocol: String,
    #[serde(default)]
    entity_id: Option<String>,
    #[serde(default)]
    sso_url: Option<String>,
    #[serde(default)]
    certificate_sha256: Option<String>,
    #[serde(default)]
    assertion_secret: Option<String>,
    #[serde(default)]
    enforced: bool,
    #[serde(default = "default_member")]
    default_role: String,
    #[serde(default)]
    oidc_issuer: Option<String>,
    #[serde(default)]
    oidc_client_id: Option<String>,
    #[serde(default)]
    oidc_client_secret: Option<String>,
    #[serde(default)]
    oidc_authorization_endpoint: Option<String>,
    #[serde(default)]
    oidc_token_endpoint: Option<String>,
    #[serde(default)]
    oidc_jwks_uri: Option<String>,
    #[serde(default)]
    oidc_redirect_uri: Option<String>,
    #[serde(default)]
    saml_certificate_pem: Option<String>,
    #[serde(default)]
    saml_sp_entity_id: Option<String>,
    #[serde(default)]
    saml_acs_url: Option<String>,
    #[serde(default)]
    idp_metadata_xml: Option<String>,
}

#[derive(Deserialize)]
pub struct ImportSamlMetadataBody {
    metadata_xml: String,
    #[serde(default)]
    enforced: Option<bool>,
    #[serde(default)]
    default_role: Option<String>,
    #[serde(default)]
    sp_entity_id: Option<String>,
    #[serde(default)]
    acs_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExistingSsoDefaults {
    enforced: bool,
    default_role: String,
    saml_sp_entity_id: Option<String>,
    saml_acs_url: Option<String>,
}

fn resolve_import_metadata_overrides(
    body: &ImportSamlMetadataBody,
    existing: Option<&ExistingSsoDefaults>,
) -> (bool, String, Option<String>, Option<String>) {
    let enforced = body
        .enforced
        .unwrap_or_else(|| existing.is_some_and(|e| e.enforced));
    let default_role = match body.default_role.as_deref() {
        Some(raw) => raw.trim().to_owned(),
        None => existing
            .map(|e| e.default_role.clone())
            .unwrap_or_else(default_member),
    };
    let resolve_opt = |incoming: Option<&str>, fallback: Option<&String>| -> Option<String> {
        match incoming.map(str::trim).filter(|s| !s.is_empty()) {
            Some(v) => Some(v.to_owned()),
            None => fallback.cloned(),
        }
    };
    let sp_entity_id = resolve_opt(
        body.sp_entity_id.as_deref(),
        existing.and_then(|e| e.saml_sp_entity_id.as_ref()),
    );
    let acs_url = resolve_opt(
        body.acs_url.as_deref(),
        existing.and_then(|e| e.saml_acs_url.as_ref()),
    );
    (enforced, default_role, sp_entity_id, acs_url)
}

fn default_member() -> String {
    "member".to_owned()
}

pub async fn get_sso(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_policy_role(&state, &headers, peer, team).await?;
    let row = sqlx::query(
        "SELECT protocol,entity_id,sso_url,certificate_sha256,enforced,default_role,
                oidc_issuer,oidc_client_id,oidc_client_secret IS NOT NULL AS oidc_has_client_secret,
                oidc_authorization_endpoint,oidc_token_endpoint,oidc_jwks_uri,oidc_redirect_uri,
                saml_certificate_pem IS NOT NULL AS saml_xml_configured,saml_sp_entity_id,saml_acs_url,
                to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at
         FROM enterprise_sso_configs WHERE team_id=$1",
    )
    .bind(team)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(match row {
        Some(r) => json!({
            "configured": true,
            "protocol": r.get::<String, _>("protocol"),
            "entity_id": r.get::<String, _>("entity_id"),
            "sso_url": r.get::<String, _>("sso_url"),
            "certificate_sha256": r.get::<String, _>("certificate_sha256"),
            "enforced": r.get::<bool, _>("enforced"),
            "default_role": r.get::<String, _>("default_role"),
            "oidc_issuer": r.get::<Option<String>, _>("oidc_issuer"),
            "oidc_client_id": r.get::<Option<String>, _>("oidc_client_id"),
            "oidc_has_client_secret": r.get::<bool, _>("oidc_has_client_secret"),
            "oidc_authorization_endpoint": r.get::<Option<String>, _>("oidc_authorization_endpoint"),
            "oidc_token_endpoint": r.get::<Option<String>, _>("oidc_token_endpoint"),
            "oidc_jwks_uri": r.get::<Option<String>, _>("oidc_jwks_uri"),
            "oidc_redirect_uri": r.get::<Option<String>, _>("oidc_redirect_uri"),
            "saml_xml_configured": r.get::<bool, _>("saml_xml_configured"),
            "saml_sp_entity_id": r.get::<Option<String>, _>("saml_sp_entity_id"),
            "saml_acs_url": r.get::<Option<String>, _>("saml_acs_url"),
            "updated_at": r.get::<String, _>("updated_at"),
        }),
        None => json!({ "configured": false }),
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClientSecretUpdate {
    Preserve,
    Clear,
    Set(String),
}

fn resolve_client_secret_update(
    has_oidc: bool,
    raw: Option<&str>,
) -> Result<ClientSecretUpdate, &'static str> {
    if !has_oidc {
        return Ok(ClientSecretUpdate::Clear);
    }
    match raw {
        None => Ok(ClientSecretUpdate::Preserve),
        Some(raw_val) => {
            let trimmed = raw_val.trim();
            if trimmed.is_empty() {
                Ok(ClientSecretUpdate::Clear)
            } else if trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
                Err("invalid OIDC client_secret")
            } else {
                Ok(ClientSecretUpdate::Set(trimmed.to_owned()))
            }
        }
    }
}

struct ValidatedOidcConfig {
    issuer: String,
    client_id: String,
    client_secret: ClientSecretUpdate,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    redirect_uri: String,
}

fn validate_optional_oidc_fields(body: &ConfigureSso) -> Result<Option<ValidatedOidcConfig>, ApiError> {
    let any_oidc = body.oidc_issuer.is_some()
        || body.oidc_client_id.is_some()
        || body.oidc_client_secret.is_some()
        || body.oidc_authorization_endpoint.is_some()
        || body.oidc_token_endpoint.is_some()
        || body.oidc_jwks_uri.is_some()
        || body.oidc_redirect_uri.is_some();
    if !any_oidc {
        return Ok(None);
    }
    if body.protocol != "oidc" {
        return Err(error(StatusCode::BAD_REQUEST, "OIDC fields require protocol oidc"));
    }
    let req_str = |opt: Option<&str>| -> Result<String, ApiError> {
        opt.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid OIDC configuration"))
    };
    let issuer = req_str(body.oidc_issuer.as_deref())?;
    let client_id = req_str(body.oidc_client_id.as_deref())?;
    if client_id.len() > 256 || client_id.chars().any(char::is_control) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid OIDC client_id"));
    }
    let client_secret = resolve_client_secret_update(true, body.oidc_client_secret.as_deref())
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let authorization_endpoint = req_str(body.oidc_authorization_endpoint.as_deref())?;
    let token_endpoint = req_str(body.oidc_token_endpoint.as_deref())?;
    let jwks_uri = req_str(body.oidc_jwks_uri.as_deref())?;
    let redirect_uri = req_str(body.oidc_redirect_uri.as_deref())?;

    crate::oidc::validate_oidc_url(&issuer).map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    crate::oidc::validate_oidc_url(&authorization_endpoint)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    crate::oidc::validate_oidc_url(&token_endpoint)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    crate::oidc::validate_oidc_url(&jwks_uri)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    crate::oidc::validate_redirect_uri(&redirect_uri)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;

    Ok(Some(ValidatedOidcConfig {
        issuer,
        client_id,
        client_secret,
        authorization_endpoint,
        token_endpoint,
        jwks_uri,
        redirect_uri,
    }))
}

struct ValidatedSamlXmlConfig {
    certificate_pem: String,
    fingerprint_sha256: String,
    sp_entity_id: Option<String>,
    acs_url: Option<String>,
}

fn validate_optional_saml_xml_fields(
    body: &ConfigureSso,
) -> Result<Option<ValidatedSamlXmlConfig>, ApiError> {
    let trim_opt = |opt: &Option<String>| {
        opt.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let pem = trim_opt(&body.saml_certificate_pem);
    let sp_entity_id = trim_opt(&body.saml_sp_entity_id);
    let acs_url = trim_opt(&body.saml_acs_url);
    if pem.is_none() && sp_entity_id.is_none() && acs_url.is_none() {
        return Ok(None);
    }
    if body.protocol != "saml" {
        return Err(error(StatusCode::BAD_REQUEST, "SAML fields require protocol saml"));
    }
    let pem = pem.ok_or_else(|| {
        error(
            StatusCode::BAD_REQUEST,
            "saml_sp_entity_id and saml_acs_url require saml_certificate_pem",
        )
    })?;
    let parsed = crate::saml::parse_x509_pem(&pem)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    if let Some(ref sp) = sp_entity_id {
        if sp.len() > 256 || sp.chars().any(char::is_control) {
            return Err(error(StatusCode::BAD_REQUEST, "invalid saml_sp_entity_id"));
        }
    }
    if let Some(ref acs) = acs_url {
        crate::oidc::validate_oidc_url(acs).map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    }
    Ok(Some(ValidatedSamlXmlConfig {
        certificate_pem: pem,
        fingerprint_sha256: parsed.fingerprint_sha256,
        sp_entity_id,
        acs_url,
    }))
}

struct ValidatedSsoUpsert {
    protocol: String,
    entity_id: String,
    sso_url: String,
    certificate_sha256: String,
    secret_hex: String,
    enforced: bool,
    default_role: String,
    oidc: Option<ValidatedOidcConfig>,
    saml_xml: Option<ValidatedSamlXmlConfig>,
}

fn prepare_validated_sso_config(mut body: ConfigureSso) -> Result<ValidatedSsoUpsert, ApiError> {
    if !matches!(body.protocol.as_str(), "saml" | "oidc")
        || !matches!(
            body.default_role.as_str(),
            "admin" | "security_admin" | "member" | "auditor"
        )
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid SSO configuration"));
    }
    if let Some(raw_xml) = body
        .idp_metadata_xml
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if body.protocol != "saml" {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "idp_metadata_xml requires protocol saml",
            ));
        }
        let parsed = crate::saml::parse_idp_metadata_xml(raw_xml)
            .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
        if body
            .entity_id
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            body.entity_id = Some(parsed.entity_id);
        }
        if body
            .sso_url
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            body.sso_url = Some(parsed.sso_url);
        }
        if body
            .saml_certificate_pem
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            body.saml_certificate_pem = Some(parsed.certificate_pem);
        }
    }
    let oidc = validate_optional_oidc_fields(&body)?;
    let saml_xml = validate_optional_saml_xml_fields(&body)?;
    let (entity_id, sso_url, certificate_sha256, secret_hex) = if let Some(ref oidc_cfg) = oidc {
        let entity_id = match body.entity_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(eid) if eid.len() <= 256 => eid.to_owned(),
            Some(_) => return Err(error(StatusCode::BAD_REQUEST, "invalid SSO configuration")),
            None => oidc_cfg.issuer.clone(),
        };
        let sso_url = match body.sso_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(u) => {
                crate::oidc::validate_oidc_url(u)
                    .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
                u.to_owned()
            }
            None => oidc_cfg.authorization_endpoint.clone(),
        };
        let cert = match body
            .certificate_sha256
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(c) if c.len() == 64 && c.bytes().all(|b| b.is_ascii_hexdigit()) => {
                c.to_ascii_lowercase()
            }
            Some(_) => return Err(error(StatusCode::BAD_REQUEST, "invalid SSO configuration")),
            None => "0".repeat(64),
        };
        let secret_hex = match body
            .assertion_secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(s) if s.len() >= 16 => sha256_hex(s),
            Some(_) => return Err(error(StatusCode::BAD_REQUEST, "invalid SSO configuration")),
            None => String::new(),
        };
        (entity_id, sso_url, cert, secret_hex)
    } else if let Some(ref saml_cfg) = saml_xml {
        let entity_id = body
            .entity_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid SSO configuration"))?
            .to_owned();
        let raw_sso_url = body
            .sso_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid SSO configuration"))?;
        let sso_url = crate::saml::validate_saml_sso_url(raw_sso_url)
            .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
        if let Some(raw_sha) = body
            .certificate_sha256
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if raw_sha.len() != 64
                || !raw_sha.bytes().all(|b| b.is_ascii_hexdigit())
                || !raw_sha.eq_ignore_ascii_case(&saml_cfg.fingerprint_sha256)
            {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "SAML certificate_sha256 does not match PEM certificate",
                ));
            }
        }
        let secret_hex = match body
            .assertion_secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(s) if s.len() >= 16 => sha256_hex(s),
            Some(_) => return Err(error(StatusCode::BAD_REQUEST, "invalid SSO configuration")),
            None => String::new(),
        };
        (
            entity_id,
            sso_url,
            saml_cfg.fingerprint_sha256.clone(),
            secret_hex,
        )
    } else {
        let entity_id = body
            .entity_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid SSO configuration"))?
            .to_owned();
        let sso_url = body
            .sso_url
            .as_deref()
            .map(str::trim)
            .filter(|s| s.starts_with("https://") && s.len() <= 512)
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid SSO configuration"))?
            .to_owned();
        let cert = body
            .certificate_sha256
            .as_deref()
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid SSO configuration"))?
            .to_ascii_lowercase();
        let secret = body
            .assertion_secret
            .as_deref()
            .filter(|s| s.len() >= 16)
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid SSO configuration"))?;
        (entity_id, sso_url, cert, sha256_hex(secret.trim()))
    };

    Ok(ValidatedSsoUpsert {
        protocol: body.protocol,
        entity_id,
        sso_url,
        certificate_sha256,
        secret_hex,
        enforced: body.enforced,
        default_role: body.default_role,
        oidc,
        saml_xml,
    })
}

async fn upsert_sso_config_tx(
    tx: &mut Transaction<'_, Postgres>,
    team: Uuid,
    cfg: &ValidatedSsoUpsert,
) -> Result<String, ApiError> {
    let secret_update = match cfg.oidc.as_ref() {
        Some(c) => &c.client_secret,
        None => &ClientSecretUpdate::Clear,
    };
    let preserve_client_secret = matches!(secret_update, ClientSecretUpdate::Preserve);
    let new_client_secret = match secret_update {
        ClientSecretUpdate::Set(s) => Some(s.as_str()),
        ClientSecretUpdate::Preserve | ClientSecretUpdate::Clear => None,
    };

    let updated_at: String = sqlx::query_scalar(
        "INSERT INTO enterprise_sso_configs(
             team_id,protocol,entity_id,sso_url,certificate_sha256,assertion_secret_hash,enforced,default_role,
             oidc_issuer,oidc_client_id,oidc_client_secret,oidc_authorization_endpoint,oidc_token_endpoint,oidc_jwks_uri,oidc_redirect_uri,
             saml_certificate_pem,saml_sp_entity_id,saml_acs_url,updated_at
         )
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$17,$18,$19,now())
         ON CONFLICT(team_id) DO UPDATE SET
         protocol=excluded.protocol,entity_id=excluded.entity_id,sso_url=excluded.sso_url,
         certificate_sha256=excluded.certificate_sha256,assertion_secret_hash=excluded.assertion_secret_hash,
         enforced=excluded.enforced,default_role=excluded.default_role,
         oidc_issuer=excluded.oidc_issuer,oidc_client_id=excluded.oidc_client_id,
         oidc_client_secret=CASE WHEN $16 THEN enterprise_sso_configs.oidc_client_secret ELSE excluded.oidc_client_secret END,
         oidc_authorization_endpoint=excluded.oidc_authorization_endpoint,oidc_token_endpoint=excluded.oidc_token_endpoint,
         oidc_jwks_uri=excluded.oidc_jwks_uri,oidc_redirect_uri=excluded.oidc_redirect_uri,
         saml_certificate_pem=excluded.saml_certificate_pem,
         saml_sp_entity_id=excluded.saml_sp_entity_id,
         saml_acs_url=excluded.saml_acs_url,
         updated_at=now()
         RETURNING to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .bind(team)
    .bind(&cfg.protocol)
    .bind(&cfg.entity_id)
    .bind(&cfg.sso_url)
    .bind(&cfg.certificate_sha256)
    .bind(&cfg.secret_hex)
    .bind(cfg.enforced)
    .bind(&cfg.default_role)
    .bind(cfg.oidc.as_ref().map(|c| c.issuer.as_str()))
    .bind(cfg.oidc.as_ref().map(|c| c.client_id.as_str()))
    .bind(new_client_secret)
    .bind(cfg.oidc.as_ref().map(|c| c.authorization_endpoint.as_str()))
    .bind(cfg.oidc.as_ref().map(|c| c.token_endpoint.as_str()))
    .bind(cfg.oidc.as_ref().map(|c| c.jwks_uri.as_str()))
    .bind(cfg.oidc.as_ref().map(|c| c.redirect_uri.as_str()))
    .bind(preserve_client_secret)
    .bind(cfg.saml_xml.as_ref().map(|c| c.certificate_pem.as_str()))
    .bind(cfg.saml_xml.as_ref().and_then(|c| c.sp_entity_id.as_deref()))
    .bind(cfg.saml_xml.as_ref().and_then(|c| c.acs_url.as_deref()))
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    sqlx::query("DELETE FROM sso_oidc_states WHERE team_id=$1")
        .bind(team)
        .execute(&mut **tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query("DELETE FROM sso_saml_states WHERE team_id=$1")
        .bind(team)
        .execute(&mut **tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(updated_at)
}

pub async fn configure_sso(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<ConfigureSso>,
) -> Result<StatusCode, ApiError> {
    let actor = require_owner_role(&state, &headers, peer, team).await?;
    let cfg = prepare_validated_sso_config(body)?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let _ = upsert_sso_config_tx(&mut tx, team, &cfg).await?;
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "sso.configure",
        Some(&cfg.entity_id),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({
            "protocol": cfg.protocol,
            "enforced": cfg.enforced,
            "oidc_configured": cfg.oidc.is_some(),
            "saml_xml_configured": cfg.saml_xml.is_some(),
        }),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn import_saml_metadata(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<ImportSamlMetadataBody>,
) -> Result<Json<Value>, ApiError> {
    let (actor, _) = require_policy_role(&state, &headers, peer, team).await?;
    let parsed = crate::saml::parse_idp_metadata_xml(&body.metadata_xml)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let existing = sqlx::query(
        "SELECT enforced, default_role, saml_sp_entity_id, saml_acs_url
         FROM enterprise_sso_configs WHERE team_id=$1 FOR UPDATE",
    )
    .bind(team)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .map(|r| ExistingSsoDefaults {
        enforced: r.get("enforced"),
        default_role: r.get("default_role"),
        saml_sp_entity_id: r.get("saml_sp_entity_id"),
        saml_acs_url: r.get("saml_acs_url"),
    });

    let (enforced, default_role, sp_entity_id, acs_url) =
        resolve_import_metadata_overrides(&body, existing.as_ref());

    let cfg = prepare_validated_sso_config(ConfigureSso {
        protocol: "saml".to_owned(),
        entity_id: Some(parsed.entity_id),
        sso_url: Some(parsed.sso_url),
        certificate_sha256: Some(parsed.certificate_sha256),
        assertion_secret: None,
        enforced,
        default_role,
        oidc_issuer: None,
        oidc_client_id: None,
        oidc_client_secret: None,
        oidc_authorization_endpoint: None,
        oidc_token_endpoint: None,
        oidc_jwks_uri: None,
        oidc_redirect_uri: None,
        saml_certificate_pem: Some(parsed.certificate_pem),
        saml_sp_entity_id: sp_entity_id,
        saml_acs_url: acs_url,
        idp_metadata_xml: None,
    })?;

    let updated_at = upsert_sso_config_tx(&mut tx, team, &cfg).await?;
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "sso.import_metadata",
        Some(&cfg.entity_id),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({
            "protocol": cfg.protocol,
            "sso_url": cfg.sso_url,
            "certificate_sha256": cfg.certificate_sha256,
            "enforced": cfg.enforced,
            "default_role": cfg.default_role,
            "saml_xml_configured": true,
        }),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    Ok(Json(json!({
        "configured": true,
        "protocol": cfg.protocol,
        "entity_id": cfg.entity_id,
        "sso_url": cfg.sso_url,
        "certificate_sha256": cfg.certificate_sha256,
        "enforced": cfg.enforced,
        "default_role": cfg.default_role,
        "oidc_issuer": Value::Null,
        "oidc_client_id": Value::Null,
        "oidc_has_client_secret": false,
        "oidc_authorization_endpoint": Value::Null,
        "oidc_token_endpoint": Value::Null,
        "oidc_jwks_uri": Value::Null,
        "oidc_redirect_uri": Value::Null,
        "saml_xml_configured": true,
        "saml_sp_entity_id": cfg.saml_xml.as_ref().and_then(|s| s.sp_entity_id.as_deref()),
        "saml_acs_url": cfg.saml_xml.as_ref().and_then(|s| s.acs_url.as_deref()),
        "updated_at": updated_at,
    })))
}

#[derive(Deserialize)]
pub struct SsoAssertion {
    pub assertion_id: String,
    pub issuer: String,
    pub email: String,
    pub not_before: i64,
    pub not_on_or_after: i64,
    pub signature_hex: String,
    #[serde(default)]
    pub device_name: Option<String>,
}

pub(crate) fn verify_sso_assertion(
    team_id: Uuid,
    expected_issuer: &str,
    secret_hash_hex: &str,
    assertion: &SsoAssertion,
    now_unix: i64,
) -> Result<String, &'static str> {
    if secret_hash_hex.is_empty() {
        return Err("SSO HMAC assertion not configured");
    }
    if assertion.assertion_id.trim().is_empty()
        || assertion.assertion_id.len() > 128
        || assertion.issuer.trim() != expected_issuer
    {
        return Err("invalid SSO assertion issuer or ID");
    }
    if now_unix < assertion.not_before || now_unix > assertion.not_on_or_after {
        return Err("SSO assertion expired or not yet valid");
    }
    let email = saas::validate_invite_email(&assertion.email).map_err(|_| "invalid assertion email")?;
    let canonical = format!(
        "{}|{}|{}|{}|{}|{}",
        assertion.assertion_id.trim(),
        assertion.issuer.trim(),
        email,
        assertion.not_before,
        assertion.not_on_or_after,
        team_id
    );
    let mut mac = HmacSha256::new_from_slice(secret_hash_hex.as_bytes())
        .map_err(|_| "SSO verification key error")?;
    mac.update(canonical.as_bytes());
    let expected = hex::encode(mac.finalize().into_bytes());
    if !constant_time_eq(expected.as_bytes(), assertion.signature_hex.trim().to_ascii_lowercase().as_bytes()) {
        return Err("SSO assertion signature mismatch");
    }
    Ok(email)
}

enum SsoAcsInput {
    Hmac(SsoAssertion),
    SamlXml {
        saml_response: String,
        relay_state: Option<String>,
        device_name: Option<String>,
    },
}

fn no_store_response(mut resp: Response) -> Response {
    let headers = resp.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    resp
}

fn public_base_url(headers: &HeaderMap) -> Result<String, ApiError> {
    if let Ok(raw) = std::env::var("XCAST_PUBLIC_URL") {
        let trimmed = raw.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
    }
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::trim)
        .filter(|h| !h.is_empty() && !h.chars().any(|c| c.is_control() || c.is_whitespace() || c == '/'))
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "unable to determine public base URL"))?;
    Ok(format!("http://{host}"))
}

fn resolve_saml_sp_endpoints(
    headers: &HeaderMap,
    team: Uuid,
    configured_sp: Option<&str>,
    configured_acs: Option<&str>,
) -> Result<(String, String), ApiError> {
    let sp = configured_sp
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let acs = configured_acs
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if let (Some(sp), Some(acs)) = (&sp, &acs) {
        return Ok((sp.clone(), acs.clone()));
    }
    let base = public_base_url(headers)?;
    Ok((
        sp.unwrap_or_else(|| format!("{base}/v1/sso/{team}/saml/metadata")),
        acs.unwrap_or_else(|| format!("{base}/v1/sso/{team}/acs")),
    ))
}

fn decode_form_component(raw: &[u8]) -> Result<String, &'static str> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= raw.len() {
                    return Err("invalid percent encoding in form body");
                }
                let hi = (raw[i + 1] as char).to_digit(16);
                let lo = (raw[i + 2] as char).to_digit(16);
                let (Some(h), Some(l)) = (hi, lo) else {
                    return Err("invalid hex digit in form body");
                };
                out.push(((h << 4) | l) as u8);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "invalid UTF-8 in form body")
}

pub(crate) fn parse_form_urlencoded(bytes: &[u8]) -> Result<Vec<(String, String)>, &'static str> {
    let mut pairs = Vec::new();
    for part in bytes.split(|&b| b == b'&') {
        if part.is_empty() {
            continue;
        }
        let (k_raw, v_raw) = match part.iter().position(|&b| b == b'=') {
            Some(pos) => (&part[..pos], &part[pos + 1..]),
            None => (part, &[][..]),
        };
        pairs.push((decode_form_component(k_raw)?, decode_form_component(v_raw)?));
    }
    Ok(pairs)
}

fn parse_sso_acs_input(
    headers: &HeaderMap,
    bytes: &[u8],
) -> Result<SsoAcsInput, ApiError> {
    if bytes.len() > 512 * 1024 {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "SSO payload too large"));
    }
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").trim().to_ascii_lowercase());
    if matches!(
        content_type.as_deref(),
        Some("application/x-www-form-urlencoded")
    ) {
        let pairs = parse_form_urlencoded(bytes)
            .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
        let mut saml_response = None;
        let mut relay_state = None;
        let mut device_name = None;
        for (k, v) in pairs {
            if k == "SAMLResponse" {
                saml_response = Some(v);
            } else if k == "RelayState" && !v.trim().is_empty() {
                relay_state = Some(v.trim().to_owned());
            } else if k == "device_name" && !v.trim().is_empty() {
                device_name = Some(v);
            }
        }
        let saml_response = saml_response
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "missing SAMLResponse field"))?;
        return Ok(SsoAcsInput::SamlXml {
            saml_response,
            relay_state,
            device_name,
        });
    }

    let val: Value = serde_json::from_slice(bytes)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid JSON SSO assertion payload"))?;
    if let Some(raw_saml) = val.get("saml_response") {
        let saml_response = raw_saml
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid saml_response field"))?;
        let relay_state = val
            .get("relay_state")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let device_name = val
            .get("device_name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        return Ok(SsoAcsInput::SamlXml {
            saml_response,
            relay_state,
            device_name,
        });
    }
    let assertion: SsoAssertion = serde_json::from_value(val)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid SSO assertion fields"))?;
    Ok(SsoAcsInput::Hmac(assertion))
}

#[derive(Deserialize, Default)]
pub struct SamlStartBody {
    #[serde(default)]
    redirect_uri: Option<String>,
}

#[derive(Deserialize)]
pub struct SamlExchangeBody {
    code: String,
    state: String,
    #[serde(default)]
    device_name: Option<String>,
}

pub async fn saml_metadata(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Response, ApiError> {
    check_team_ip_policy(&state.db, team, &headers, peer).await?;
    let row = sqlx::query(
        "SELECT protocol, saml_certificate_pem IS NOT NULL AS saml_xml, saml_sp_entity_id, saml_acs_url
         FROM enterprise_sso_configs WHERE team_id=$1",
    )
    .bind(team)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "SSO not configured for team"))?;
    let protocol: String = row.get("protocol");
    let saml_xml: bool = row.get("saml_xml");
    if protocol != "saml" || !saml_xml {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "SAML XML configuration not enabled for team",
        ));
    }
    let sp_opt: Option<String> = row.get("saml_sp_entity_id");
    let acs_opt: Option<String> = row.get("saml_acs_url");
    let (sp_entity_id, acs_url) =
        resolve_saml_sp_endpoints(&headers, team, sp_opt.as_deref(), acs_opt.as_deref())?;
    let xml = crate::saml::build_sp_metadata_xml(&sp_entity_id, &acs_url);
    Ok(no_store_response(
        (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                "application/samlmetadata+xml; charset=utf-8",
            )],
            xml,
        )
            .into_response(),
    ))
}

pub async fn saml_start(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    body: Option<Json<SamlStartBody>>,
) -> Result<Response, ApiError> {
    check_team_ip_policy(&state.db, team, &headers, peer).await?;
    let row = sqlx::query(
        "SELECT protocol, sso_url, saml_certificate_pem IS NOT NULL AS saml_xml, saml_sp_entity_id, saml_acs_url
         FROM enterprise_sso_configs WHERE team_id=$1",
    )
    .bind(team)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "SSO not configured for team"))?;
    let protocol: String = row.get("protocol");
    let sso_url: String = row.get("sso_url");
    let saml_xml: bool = row.get("saml_xml");
    if protocol != "saml" || !saml_xml {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "SAML XML configuration not enabled for team",
        ));
    }

    let verified_domain_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM enterprise_domains WHERE team_id=$1 AND verified_at IS NOT NULL)",
    )
    .bind(team)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if !verified_domain_exists {
        return Err(error(
            StatusCode::FORBIDDEN,
            "verified organization domain required for SAML SSO",
        ));
    }

    let redirect_uri = body
        .as_ref()
        .and_then(|b| b.redirect_uri.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "redirect_uri is required"))?;
    let allow_loopback = crate::oidc::allow_insecure_oidc_loopback();
    crate::oidc::validate_redirect_uri_with_loopback(redirect_uri, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    crate::oidc::validate_oidc_url(&sso_url).map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;

    let sp_opt: Option<String> = row.get("saml_sp_entity_id");
    let acs_opt: Option<String> = row.get("saml_acs_url");
    let (sp_entity_id, acs_url) =
        resolve_saml_sp_endpoints(&headers, team, sp_opt.as_deref(), acs_opt.as_deref())?;

    let relay_state = random_hex_32();
    let request_id = format!("_xcast_{}", random_hex_32());
    let issue_instant = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let authorization_url = crate::saml::build_authn_request_redirect_url(
        &sso_url,
        &request_id,
        &issue_instant,
        &sp_entity_id,
        &acs_url,
        &relay_state,
    )
    .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;

    sqlx::query("DELETE FROM sso_saml_states WHERE expires_at <= now()")
        .execute(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    let expires_at: String = sqlx::query_scalar(
        "INSERT INTO sso_saml_states(relay_state, team_id, request_id, redirect_uri, expires_at)
         VALUES($1, $2, $3, $4, now() + interval '10 minutes')
         RETURNING to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .bind(&relay_state)
    .bind(team)
    .bind(&request_id)
    .bind(redirect_uri)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    Ok(no_store_response(
        Json(json!({
            "authorization_url": authorization_url,
            "state": relay_state,
            "request_id": request_id,
            "sp_entity_id": sp_entity_id,
            "acs_url": acs_url,
            "expires_at": expires_at,
        }))
        .into_response(),
    ))
}

pub async fn sso_acs(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    check_team_ip_policy(&state.db, team, &headers, peer).await?;
    let input = parse_sso_acs_input(&headers, &bytes)?;
    let row = sqlx::query(
        "SELECT protocol,entity_id,certificate_sha256,assertion_secret_hash,default_role,
                saml_certificate_pem,saml_sp_entity_id,saml_acs_url
         FROM enterprise_sso_configs WHERE team_id=$1",
    )
    .bind(team)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "SSO not configured for team"))?;
    let protocol: String = row.get("protocol");
    let entity_id: String = row.get("entity_id");
    let cert_sha256: String = row.get("certificate_sha256");
    let secret_hash: String = row.get("assertion_secret_hash");
    let default_role: String = row.get("default_role");
    let saml_cert_pem: Option<String> = row.get("saml_certificate_pem");
    let saml_sp_entity_id: Option<String> = row.get("saml_sp_entity_id");
    let saml_acs_url: Option<String> = row.get("saml_acs_url");

    let now = unix_now_u64() as i64;
    let (assertion_id, email, not_on_or_after, device_name_opt, sp_relay_state, verified_in_response_to) =
        match input {
            SsoAcsInput::Hmac(body) => {
                let email = verify_sso_assertion(team, &entity_id, &secret_hash, &body, now)
                    .map_err(|msg| error(StatusCode::UNAUTHORIZED, msg))?;
                (
                    body.assertion_id.trim().to_owned(),
                    email,
                    body.not_on_or_after,
                    body.device_name,
                    None,
                    None,
                )
            }
            SsoAcsInput::SamlXml {
                saml_response,
                relay_state,
                device_name,
            } => {
                if protocol != "saml" {
                    return Err(error(StatusCode::BAD_REQUEST, "team SSO is not configured for SAML"));
                }
                let pem = saml_cert_pem.as_deref().ok_or_else(|| {
                    error(
                        StatusCode::UNAUTHORIZED,
                        "SAML XML signing certificate not configured",
                    )
                })?;
                let cert = crate::saml::parse_x509_pem(pem)
                    .map_err(|msg| error(StatusCode::INTERNAL_SERVER_ERROR, msg))?;
                if !cert.fingerprint_sha256.eq_ignore_ascii_case(&cert_sha256) {
                    return Err(error(
                        StatusCode::UNAUTHORIZED,
                        "pinned SAML certificate fingerprint mismatch",
                    ));
                }
                let verified = crate::saml::verify_saml_response(
                    &saml_response,
                    &entity_id,
                    &cert,
                    saml_sp_entity_id.as_deref(),
                    saml_acs_url.as_deref(),
                    now,
                )
                .map_err(|msg| error(StatusCode::UNAUTHORIZED, msg))?;
                (
                    verified.assertion_id,
                    verified.email,
                    verified.not_on_or_after,
                    device_name,
                    relay_state,
                    verified.in_response_to,
                )
            }
        };

    let email_domain = email.split_once('@').map(|(_, d)| d).unwrap_or("");
    let domain_verified: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM enterprise_domains WHERE team_id=$1 AND lower(domain)=$2 AND verified_at IS NOT NULL)",
    )
    .bind(team)
    .bind(email_domain)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if !domain_verified {
        return Err(error(
            StatusCode::FORBIDDEN,
            "email domain is not verified for this organization",
        ));
    }

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let nonce_ok = sqlx::query(
        "INSERT INTO enterprise_sso_nonces(assertion_id,team_id,expires_at)
         VALUES($1,$2,to_timestamp($3)) ON CONFLICT DO NOTHING",
    )
    .bind(&assertion_id)
    .bind(team)
    .bind(not_on_or_after.saturating_add(300) as f64)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if nonce_ok.rows_affected() == 0 {
        return Err(error(StatusCode::UNAUTHORIZED, "replayed SSO assertion"));
    }

    let account_id: Uuid = sqlx::query_scalar(
        "INSERT INTO accounts(id,email,email_verified_at) VALUES($1,$2,now())
         ON CONFLICT(email) DO UPDATE SET email_verified_at=COALESCE(accounts.email_verified_at,now())
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(&email)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    let disabled: bool = sqlx::query_scalar(
        "SELECT COALESCE(disabled_at IS NOT NULL, FALSE) FROM team_members WHERE team_id=$1 AND account_id=$2",
    )
    .bind(team)
    .bind(account_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .unwrap_or(false);
    if disabled {
        return Err(error(StatusCode::FORBIDDEN, "account deprovisioned in this organization"));
    }

    sqlx::query(
        "INSERT INTO team_members(team_id,account_id,role) VALUES($1,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(team)
    .bind(account_id)
    .bind(&default_role)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    if let Some(ref relay_state) = sp_relay_state {
        let state_row = sqlx::query(
            "SELECT request_id, redirect_uri, exchange_code_hash IS NULL AS unexchanged, expires_at > now() AS active
             FROM sso_saml_states WHERE relay_state=$1 AND team_id=$2 FOR UPDATE",
        )
        .bind(relay_state)
        .bind(team)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid or expired SAML relay state"))?;

        let unexchanged: bool = state_row.get("unexchanged");
        let active: bool = state_row.get("active");
        if !unexchanged || !active {
            return Err(error(StatusCode::UNAUTHORIZED, "invalid or expired SAML relay state"));
        }
        let expected_req_id: String = state_row.get("request_id");
        if verified_in_response_to.as_deref() != Some(expected_req_id.as_str()) {
            return Err(error(StatusCode::UNAUTHORIZED, "SAML InResponseTo mismatch"));
        }
        let redirect_uri: String = state_row.get("redirect_uri");
        let exchange_code = random_hex_32();
        let code_hash = sha256_hex(&exchange_code);
        sqlx::query(
            "UPDATE sso_saml_states
             SET exchange_code_hash=$2, account_id=$3, expires_at=LEAST(expires_at, now() + interval '2 minutes')
             WHERE relay_state=$1",
        )
        .bind(relay_state)
        .bind(&code_hash)
        .bind(account_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

        append_audit_event(
            &mut tx,
            team,
            Some(account_id),
            "sso",
            "sso.saml_acs",
            Some(&email),
            "success",
            extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
            json!({ "issuer": entity_id, "sp_initiated": true }),
        )
        .await?;
        tx.commit()
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

        let mut target_url = reqwest::Url::parse(&redirect_uri)
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid SAML redirect URL"))?;
        target_url
            .query_pairs_mut()
            .extend_pairs([("code", exchange_code.as_str()), ("state", relay_state.as_str())]);
        let location_hdr = HeaderValue::from_str(target_url.as_str())
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid redirect location"))?;
        return Ok(no_store_response(
            (StatusCode::SEE_OTHER, [(header::LOCATION, location_hdr)], ()).into_response(),
        ));
    }

    let token = random_hex_32();
    let token_hash = sha256_hex(&token);
    let device_name = device_name_opt
        .as_deref()
        .filter(|n| crate::security::valid_name(n))
        .unwrap_or("XCast SSO");
    sqlx::query("INSERT INTO api_tokens(token_hash,account_id,device_name) VALUES($1,$2,$3)")
        .bind(token_hash)
        .bind(account_id)
        .bind(device_name)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    append_audit_event(
        &mut tx,
        team,
        Some(account_id),
        "sso",
        "sso.login",
        Some(&email),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({ "issuer": entity_id }),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(no_store_response(
        Json(json!({ "token": token, "account_id": account_id, "team_id": team })).into_response(),
    ))
}

pub async fn saml_exchange(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<SamlExchangeBody>,
) -> Result<Response, ApiError> {
    check_team_ip_policy(&state.db, team, &headers, peer).await?;
    let code = body.code.trim();
    let relay_state = body.state.trim();
    if code.is_empty()
        || code.len() > 256
        || code.chars().any(char::is_control)
        || relay_state.is_empty()
        || relay_state.len() > 256
        || relay_state.chars().any(char::is_control)
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid SAML exchange parameters"));
    }
    if let Some(ref name) = body.device_name {
        if !crate::security::valid_name(name) {
            return Err(error(StatusCode::BAD_REQUEST, "invalid device name"));
        }
    }

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let code_hash = sha256_hex(code);
    let account_id: Uuid = sqlx::query_scalar(
        "DELETE FROM sso_saml_states
         WHERE relay_state=$1 AND team_id=$2 AND exchange_code_hash=$3
           AND account_id IS NOT NULL AND expires_at > now()
         RETURNING account_id",
    )
    .bind(relay_state)
    .bind(team)
    .bind(&code_hash)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid or expired SAML exchange code"))?;

    let email: String = sqlx::query_scalar("SELECT email FROM accounts WHERE id=$1")
        .bind(account_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let email_domain = email.split_once('@').map(|(_, d)| d).unwrap_or("");
    let domain_verified: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM enterprise_domains WHERE team_id=$1 AND lower(domain)=$2 AND verified_at IS NOT NULL)",
    )
    .bind(team)
    .bind(email_domain)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if !domain_verified {
        return Err(error(
            StatusCode::FORBIDDEN,
            "email domain is not verified for this organization",
        ));
    }

    let disabled: bool = sqlx::query_scalar(
        "SELECT COALESCE(disabled_at IS NOT NULL, FALSE) FROM team_members WHERE team_id=$1 AND account_id=$2",
    )
    .bind(team)
    .bind(account_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .unwrap_or(true);
    if disabled {
        return Err(error(StatusCode::FORBIDDEN, "account deprovisioned in this organization"));
    }

    let token = random_hex_32();
    let token_hash = sha256_hex(&token);
    let device_name = body
        .device_name
        .as_deref()
        .filter(|n| crate::security::valid_name(n))
        .unwrap_or("XCast SAML SSO");
    sqlx::query("INSERT INTO api_tokens(token_hash,account_id,device_name) VALUES($1,$2,$3)")
        .bind(token_hash)
        .bind(account_id)
        .bind(device_name)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    append_audit_event(
        &mut tx,
        team,
        Some(account_id),
        "sso",
        "sso.saml_login",
        Some(&email),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({ "sp_initiated": true }),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    Ok(no_store_response(
        Json(json!({ "token": token, "account_id": account_id, "team_id": team, "email": email }))
            .into_response(),
    ))
}

// ---------------------------------------------------------------------------
// Verified Domain Capture
// ---------------------------------------------------------------------------

const CONSUMER_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "icloud.com",
    "me.com",
    "yahoo.com",
    "proton.me",
    "protonmail.com",
];

pub(crate) fn validate_capture_domain(raw: &str) -> Result<String, &'static str> {
    let domain = raw.trim().to_ascii_lowercase();
    if domain.is_empty()
        || domain.len() > 253
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
        || !domain
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
    {
        return Err("invalid enterprise domain");
    }
    if CONSUMER_DOMAINS.contains(&domain.as_str()) {
        return Err("consumer email domains cannot be claimed");
    }
    Ok(domain)
}

#[derive(Deserialize)]
pub struct AddDomain {
    domain: String,
    #[serde(default = "default_capture")]
    capture_mode: String,
}

fn default_capture() -> String {
    "invite".to_owned()
}

pub async fn list_domains(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_policy_role(&state, &headers, peer, team).await?;
    let rows = sqlx::query(
        "SELECT id,domain,verification_token,verified_at IS NOT NULL AS verified,capture_mode FROM enterprise_domains WHERE team_id=$1 ORDER BY domain",
    )
    .bind(team)
    .fetch_all(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.get::<Uuid, _>("id"),
                    "domain": r.get::<String, _>("domain"),
                    "verification_token": r.get::<String, _>("verification_token"),
                    "verified": r.get::<bool, _>("verified"),
                    "capture_mode": r.get::<String, _>("capture_mode"),
                })
            })
            .collect(),
    ))
}

pub async fn add_domain(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<AddDomain>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let actor = require_owner_role(&state, &headers, peer, team).await?;
    let domain = validate_capture_domain(&body.domain)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    if !matches!(body.capture_mode.as_str(), "none" | "invite" | "enforce_sso") {
        return Err(error(StatusCode::BAD_REQUEST, "invalid capture_mode"));
    }
    let id = Uuid::new_v4();
    let vtoken = format!("xcast-domain-verify={}", random_hex_32());
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let inserted = sqlx::query(
        "INSERT INTO enterprise_domains(id,team_id,domain,verification_token,capture_mode) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(team)
    .bind(&domain)
    .bind(&vtoken)
    .bind(&body.capture_mode)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if inserted.rows_affected() == 0 {
        return Err(error(StatusCode::CONFLICT, "domain already claimed"));
    }
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "domain.claim",
        Some(&domain),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({ "capture_mode": body.capture_mode }),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id,
            "domain": domain,
            "verification_token": vtoken,
            "verified": false,
            "capture_mode": body.capture_mode,
        })),
    ))
}

#[derive(Deserialize, Default)]
pub struct VerifyDomainBody {
    #[serde(default)]
    proof_token: Option<String>,
}

pub async fn verify_domain(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, id)): Path<(Uuid, Uuid)>,
    body: Option<Json<VerifyDomainBody>>,
) -> Result<StatusCode, ApiError> {
    let actor = require_owner_role(&state, &headers, peer, team).await?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let row = sqlx::query(
        "SELECT domain,verification_token FROM enterprise_domains WHERE team_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(team)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "domain not found"))?;
    let expected: String = row.get("verification_token");
    let domain: String = row.get("domain");
    if std::env::var("XCAST_ALLOW_TOKEN_DOMAIN_VERIFY").ok().as_deref() == Some("1") {
        let supplied = body
            .as_ref()
            .and_then(|b| b.proof_token.as_deref())
            .map(str::trim)
            .unwrap_or("");
        if !constant_time_eq(expected.as_bytes(), supplied.as_bytes()) {
            return Err(error(StatusCode::FORBIDDEN, "domain verification token mismatch"));
        }
    } else {
        let record_host = format!("_xcast-verification.{domain}");
        let output = tokio::process::Command::new("dig")
            .args(["+short", "+time=3", "+tries=1", "TXT", &record_host])
            .output()
            .await
            .map_err(|_| {
                error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "DNS lookup utility unavailable for domain verification",
                )
            })?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let matched = stdout.lines().any(|line| {
            let cleaned = line.trim().replace('"', "");
            constant_time_eq(expected.as_bytes(), cleaned.trim().as_bytes())
        });
        if !output.status.success() || !matched {
            return Err(error(
                StatusCode::FORBIDDEN,
                "DNS TXT verification record not found",
            ));
        }
    }
    if let Err(err) = sqlx::query("UPDATE enterprise_domains SET verified_at=now() WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
    {
        if err
            .as_database_error()
            .and_then(|d| d.code())
            .as_deref()
            == Some("23505")
        {
            return Err(error(
                StatusCode::CONFLICT,
                "domain already verified by another organization",
            ));
        }
        return Err(error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR));
    }
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "domain.verify",
        Some(&domain),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({}),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_domain(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let actor = require_owner_role(&state, &headers, peer, team).await?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let res = sqlx::query("DELETE FROM enterprise_domains WHERE team_id=$1 AND id=$2")
        .bind(team)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if res.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "domain not found"));
    }
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "domain.remove",
        Some(&id.to_string()),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({}),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// SCIM 2.0 Tokens & Provisioning / Deprovisioning
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct CreateScimToken {
    label: String,
}

pub async fn list_scim_tokens(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_policy_role(&state, &headers, peer, team).await?;
    let rows = sqlx::query(
        "SELECT id,label,revoked_at IS NOT NULL AS revoked,
                to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
         FROM enterprise_scim_tokens WHERE team_id=$1 ORDER BY created_at DESC",
    )
    .bind(team)
    .fetch_all(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.get::<Uuid, _>("id"),
                    "label": r.get::<String, _>("label"),
                    "revoked": r.get::<bool, _>("revoked"),
                    "created_at": r.get::<String, _>("created_at"),
                })
            })
            .collect(),
    ))
}

pub async fn create_scim_token(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<CreateScimToken>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let actor = require_owner_role(&state, &headers, peer, team).await?;
    if !crate::security::valid_name(&body.label) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid SCIM token label"));
    }
    let id = Uuid::new_v4();
    let token = random_hex_32();
    let hash = sha256_hex(&token);
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query(
        "INSERT INTO enterprise_scim_tokens(id,team_id,label,token_hash,created_by) VALUES($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(team)
    .bind(body.label.trim())
    .bind(&hash)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "scim.token.create",
        Some(body.label.trim()),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({}),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "label": body.label.trim(), "token": token })),
    ))
}

pub async fn revoke_scim_token(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, token_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let actor = require_owner_role(&state, &headers, peer, team).await?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let res = sqlx::query(
        "UPDATE enterprise_scim_tokens SET revoked_at=COALESCE(revoked_at,now()) WHERE team_id=$1 AND id=$2",
    )
    .bind(team)
    .bind(token_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if res.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "SCIM token not found"));
    }
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "scim.token.revoke",
        Some(&token_id.to_string()),
        "success",
        extract_client_ip(&headers, peer).map(|i| i.to_string()).as_deref(),
        json!({}),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn scim_team(headers: &HeaderMap, db: &PgPool) -> Result<Uuid, ApiError> {
    let hash = bearer_hash(headers)?;
    sqlx::query_scalar::<_, Uuid>(
        "UPDATE enterprise_scim_tokens SET last_used_at=now() WHERE token_hash=$1 AND revoked_at IS NULL RETURNING team_id",
    )
    .bind(hash)
    .fetch_optional(db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid SCIM bearer token"))
}

async fn is_verified_team_domain(
    tx: &mut Transaction<'_, Postgres>,
    team: Uuid,
    email: &str,
) -> Result<bool, crate::scim::ScimError> {
    let normalized = email.trim().to_ascii_lowercase();
    let Some((_, domain)) = normalized.split_once('@') else {
        return Ok(false);
    };
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM enterprise_domains WHERE team_id=$1 AND lower(domain)=$2 AND verified_at IS NOT NULL)",
    )
    .bind(team)
    .bind(domain)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))
}

const ENTERPRISE_SCHEMA_LOWER: &str = "urn:ietf:params:scim:schemas:extension:enterprise:2.0:user";

fn canonical_enterprise_attr(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "employeenumber" => Some("employeeNumber"),
        "costcenter" => Some("costCenter"),
        "organization" => Some("organization"),
        "division" => Some("division"),
        "department" => Some("department"),
        "manager" => Some("manager"),
        _ => None,
    }
}

fn validate_enterprise_attr_value(
    canonical: &str,
    val: &Value,
) -> Result<Option<Value>, &'static str> {
    if val.is_null() {
        return Ok(None);
    }
    if canonical == "manager" {
        let obj = val
            .as_object()
            .ok_or("SCIM Enterprise manager attribute must be an object")?;
        let mut out = serde_json::Map::new();
        for (k, v) in obj {
            let trimmed = v
                .as_str()
                .map(str::trim)
                .ok_or("SCIM Enterprise manager sub-attribute must be a string")?;
            if trimmed.chars().any(char::is_control) {
                return Err("SCIM Enterprise manager sub-attribute contains control chars");
            }
            match k.as_str() {
                "value" => {
                    if trimmed.is_empty() || trimmed.len() > 128 {
                        return Err("SCIM Enterprise manager.value must be 1..=128 chars");
                    }
                    out.insert("value".into(), json!(trimmed));
                }
                "displayName" => {
                    if trimmed.len() > 128 {
                        return Err("SCIM Enterprise manager.displayName exceeds 128 chars");
                    }
                    if !trimmed.is_empty() {
                        out.insert("displayName".into(), json!(trimmed));
                    }
                }
                "$ref" => {
                    if trimmed.len() > 512 {
                        return Err("SCIM Enterprise manager.$ref exceeds 512 chars");
                    }
                    if !trimmed.is_empty() {
                        out.insert("$ref".into(), json!(trimmed));
                    }
                }
                _ => return Err("unsupported SCIM Enterprise manager sub-attribute"),
            }
        }
        if !out.contains_key("value") {
            return Err("SCIM Enterprise manager object requires value");
        }
        return Ok(Some(Value::Object(out)));
    }

    let s = val
        .as_str()
        .ok_or("SCIM Enterprise attribute must be a string")?;
    let trimmed = s.trim();
    if trimmed.len() > 128 || trimmed.chars().any(char::is_control) {
        return Err("SCIM Enterprise attribute is too long or contains control chars");
    }
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(json!(trimmed)))
    }
}

pub(crate) fn normalize_scim_enterprise_user(
    raw: Option<&Value>,
) -> Result<Option<Value>, &'static str> {
    let Some(val) = raw else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let obj = val
        .as_object()
        .ok_or("SCIM Enterprise User extension must be a JSON object")?;
    let mut out = serde_json::Map::new();
    for (k, v) in obj {
        let canonical =
            canonical_enterprise_attr(k).ok_or("unsupported SCIM Enterprise User attribute")?;
        if let Some(cleaned) = validate_enterprise_attr_value(canonical, v)? {
            out.insert(canonical.into(), cleaned);
        }
    }
    if out.is_empty() {
        Ok(None)
    } else {
        Ok(Some(Value::Object(out)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EnterprisePatchOp {
    ReplaceAll(Option<Value>),
    MergeMap(serde_json::Map<String, Value>),
    SetField(&'static str, Option<Value>),
}

pub(crate) fn apply_enterprise_patch_ops(
    current: Option<Value>,
    ops: &[EnterprisePatchOp],
) -> Option<Value> {
    if ops.is_empty() {
        return current;
    }
    let mut map = match current {
        Some(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    for op in ops {
        match op {
            EnterprisePatchOp::ReplaceAll(None) => map.clear(),
            EnterprisePatchOp::ReplaceAll(Some(Value::Object(m))) => {
                map = m.clone();
            }
            EnterprisePatchOp::ReplaceAll(Some(_)) => {}
            EnterprisePatchOp::MergeMap(m) => {
                for (k, v) in m {
                    map.insert(k.clone(), v.clone());
                }
            }
            EnterprisePatchOp::SetField(k, Some(v)) => {
                map.insert((*k).to_owned(), v.clone());
            }
            EnterprisePatchOp::SetField(k, None) => {
                map.remove(*k);
            }
        }
    }
    if map.is_empty() {
        None
    } else {
        Some(Value::Object(map))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ScimUserPatch {
    pub(crate) active: Option<bool>,
    pub(crate) xcast_role: Option<String>,
    pub(crate) enterprise_ops: Vec<EnterprisePatchOp>,
}

#[cfg(test)]
pub(crate) fn parse_scim_patch(body: &ScimPatchBody) -> Result<(Option<bool>, Option<String>), &'static str> {
    let parsed = parse_scim_user_patch(body)?;
    Ok((parsed.active, parsed.xcast_role))
}

fn push_enterprise_target_op(
    enterprise_ops: &mut Vec<EnterprisePatchOp>,
    op: &str,
    sub_attr: Option<&str>,
    val: Option<&Value>,
) -> Result<(), &'static str> {
    if let Some(raw_attr) = sub_attr {
        let canonical = canonical_enterprise_attr(raw_attr)
            .ok_or("unsupported SCIM Enterprise User attribute")?;
        if op == "remove" {
            enterprise_ops.push(EnterprisePatchOp::SetField(canonical, None));
        } else {
            let v = val.ok_or("SCIM Enterprise patch requires value")?;
            let cleaned = validate_enterprise_attr_value(canonical, v)?;
            enterprise_ops.push(EnterprisePatchOp::SetField(canonical, cleaned));
        }
        return Ok(());
    }

    if op == "remove" {
        enterprise_ops.push(EnterprisePatchOp::ReplaceAll(None));
        return Ok(());
    }
    let v = val.ok_or("SCIM Enterprise patch requires value")?;
    let normalized = normalize_scim_enterprise_user(Some(v))?;
    if op == "add" {
        if let Some(Value::Object(map)) = normalized {
            enterprise_ops.push(EnterprisePatchOp::MergeMap(map));
        }
    } else {
        enterprise_ops.push(EnterprisePatchOp::ReplaceAll(normalized));
    }
    Ok(())
}

pub(crate) fn parse_scim_user_patch(body: &ScimPatchBody) -> Result<ScimUserPatch, &'static str> {
    let mut active = body.active;
    let mut new_role = body.xcast_role.clone();
    let mut enterprise_ops = Vec::new();
    if let Some(ref ent_val) = body.enterprise_user {
        let normalized = normalize_scim_enterprise_user(Some(ent_val))?;
        enterprise_ops.push(EnterprisePatchOp::ReplaceAll(normalized));
    }
    for op_val in &body.operations {
        let Some(obj) = op_val.as_object() else {
            return Err("invalid SCIM patch operation");
        };
        let op = obj
            .get("op")
            .and_then(Value::as_str)
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !matches!(op.as_str(), "replace" | "add" | "remove") {
            return Err("unsupported SCIM patch op");
        }
        let path = obj
            .get("path")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase());
        match path.as_deref() {
            Some("active") => {
                if op == "remove" {
                    active = Some(false);
                } else {
                    let b = obj
                        .get("value")
                        .and_then(Value::as_bool)
                        .ok_or("SCIM patch active value must be boolean")?;
                    active = Some(b);
                }
            }
            Some("xcastrole") => {
                if op == "remove" {
                    return Err("cannot remove xcastRole");
                }
                let r = obj
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or("SCIM patch xcastRole value must be string")?;
                new_role = Some(r.to_owned());
            }
            Some(p) if p == ENTERPRISE_SCHEMA_LOWER => {
                push_enterprise_target_op(&mut enterprise_ops, &op, None, obj.get("value"))?;
            }
            Some(p) if p.starts_with(ENTERPRISE_SCHEMA_LOWER) => {
                let Some(attr) = p[ENTERPRISE_SCHEMA_LOWER.len()..].strip_prefix(':') else {
                    return Err("unsupported SCIM patch path");
                };
                push_enterprise_target_op(&mut enterprise_ops, &op, Some(attr), obj.get("value"))?;
            }
            None | Some("") => {
                if op == "remove" {
                    return Err("SCIM remove op requires a supported path");
                }
                let val_obj = obj
                    .get("value")
                    .and_then(Value::as_object)
                    .ok_or("SCIM patch value must be a JSON object")?;
                let mut touched = false;
                for (k, v) in val_obj {
                    let k_lower = k.to_ascii_lowercase();
                    if k.as_str() == "active" {
                        active = Some(
                            v.as_bool()
                                .ok_or("SCIM patch active value must be boolean")?,
                        );
                        touched = true;
                    } else if k.as_str() == "xcastRole" {
                        new_role = Some(
                            v.as_str()
                                .ok_or("SCIM patch xcastRole value must be string")?
                                .to_owned(),
                        );
                        touched = true;
                    } else if k_lower == ENTERPRISE_SCHEMA_LOWER {
                        push_enterprise_target_op(&mut enterprise_ops, &op, None, Some(v))?;
                        touched = true;
                    } else if let Some(attr) = k_lower
                        .strip_prefix(ENTERPRISE_SCHEMA_LOWER)
                        .and_then(|s| s.strip_prefix(':'))
                    {
                        push_enterprise_target_op(&mut enterprise_ops, &op, Some(attr), Some(v))?;
                        touched = true;
                    } else {
                        return Err("unsupported SCIM patch attribute");
                    }
                }
                if !touched {
                    return Err("empty SCIM patch value");
                }
            }
            _ => return Err("unsupported SCIM patch path"),
        }
    }
    if active.is_none() && new_role.is_none() && enterprise_ops.is_empty() {
        return Err("no valid SCIM attributes to update");
    }
    Ok(ScimUserPatch {
        active,
        xcast_role: new_role,
        enterprise_ops,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScimCreateUser {
    #[serde(default)]
    schemas: Option<Vec<String>>,
    user_name: String,
    #[serde(default)]
    external_id: Option<String>,
    #[serde(default = "default_active")]
    active: bool,
    #[serde(default = "default_member")]
    xcast_role: String,
    #[serde(
        default,
        rename = "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User"
    )]
    enterprise_user: Option<Value>,
}

fn default_active() -> bool {
    true
}

pub(crate) async fn scim_create_user_tx(
    tx: &mut Transaction<'_, Postgres>,
    team: Uuid,
    ip: Option<&str>,
    body: ScimCreateUser,
) -> Result<(Uuid, Value), crate::scim::ScimError> {
    if let Some(ref schemas) = body.schemas {
        if !schemas.iter().any(|s| s == crate::scim::SCHEMA_USER) {
            return Err(crate::scim::ScimError::bad_request(
                "invalidSyntax",
                "User schemas must include urn:ietf:params:scim:schemas:core:2.0:User",
            ));
        }
    }
    let email = saas::validate_invite_email(&body.user_name)
        .map_err(|msg| crate::scim::ScimError::bad_request("invalidValue", msg))?;
    if !matches!(
        body.xcast_role.as_str(),
        "admin" | "security_admin" | "member" | "auditor"
    ) {
        return Err(crate::scim::ScimError::bad_request(
            "invalidValue",
            "invalid xcastRole",
        ));
    }
    let enterprise_provided = body.enterprise_user.is_some();
    let normalized_ent = normalize_scim_enterprise_user(body.enterprise_user.as_ref())
        .map_err(|msg| crate::scim::ScimError::bad_request("invalidValue", msg))?;

    if !is_verified_team_domain(tx, team, &email).await? {
        return Err(crate::scim::ScimError::new(
            StatusCode::FORBIDDEN,
            None,
            "SCIM provisioning requires a verified domain for this organization",
        ));
    }
    let account_id: Uuid = sqlx::query_scalar(
        "INSERT INTO accounts(id,email,email_verified_at) VALUES($1,$2,now())
         ON CONFLICT(email) DO UPDATE SET email=excluded.email RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(&email)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    let row = sqlx::query(
        "INSERT INTO team_members(team_id,account_id,role,disabled_at,scim_external_id,scim_enterprise)
         VALUES($1,$2,$3,CASE WHEN $4 THEN NULL ELSE now() END,$5,$6)
         ON CONFLICT(team_id,account_id) DO UPDATE SET
         role=CASE WHEN team_members.role='owner' THEN 'owner' ELSE excluded.role END,
         disabled_at=CASE WHEN team_members.role='owner' THEN NULL ELSE excluded.disabled_at END,
         scim_external_id=COALESCE(excluded.scim_external_id, team_members.scim_external_id),
         scim_enterprise=CASE WHEN $7 THEN excluded.scim_enterprise ELSE team_members.scim_enterprise END
         RETURNING role, scim_external_id, scim_enterprise",
    )
    .bind(team)
    .bind(account_id)
    .bind(&body.xcast_role)
    .bind(body.active)
    .bind(body.external_id.as_deref())
    .bind(&normalized_ent)
    .bind(enterprise_provided)
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    let resulting_role: String = row.get("role");
    let resulting_ext: Option<String> = row.get("scim_external_id");
    let resulting_ent: Option<Value> = row.get("scim_enterprise");
    let resulting_active = if resulting_role == "owner" { true } else { body.active };
    if !resulting_active {
        sqlx::query("UPDATE api_tokens SET revoked_at=COALESCE(revoked_at,now()) WHERE account_id=$1")
            .bind(account_id)
            .execute(&mut **tx)
            .await
            .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    }
    let groups = crate::scim::fetch_user_groups_tx(tx, team, account_id).await?;
    append_audit_event(
        tx,
        team,
        None,
        "scim",
        "scim.user.provision",
        Some(&email),
        "success",
        ip,
        json!({ "active": resulting_active, "role": resulting_role }),
    )
    .await
    .map_err(|e| crate::scim::ScimError::new(e.0, None, e.1 .0.error))?;
    Ok((
        account_id,
        crate::scim::scim_user_json(
            account_id,
            &email,
            resulting_ext.as_deref(),
            resulting_active,
            &resulting_role,
            &groups,
            resulting_ent.as_ref(),
        ),
    ))
}

pub async fn scim_create_user(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<crate::scim::ScimJson, crate::scim::ScimError> {
    let team = scim_team(&headers, &state.db)
        .await
        .map_err(crate::scim::from_api_error)?;
    check_team_ip_policy(&state.db, team, &headers, peer)
        .await
        .map_err(crate::scim::from_api_error)?;
    let body: ScimCreateUser = crate::scim::parse_scim_json_body(&headers, &bytes)?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    let ip = extract_client_ip(&headers, peer).map(|i| i.to_string());
    let (user_id, user_json) = scim_create_user_tx(&mut tx, team, ip.as_deref(), body).await?;
    tx.commit()
        .await
        .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    Ok(crate::scim::ScimJson::created(
        format!("/v1/scim/v2/Users/{user_id}"),
        user_json,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScimPatchBody {
    #[serde(default)]
    active: Option<bool>,
    #[serde(default)]
    xcast_role: Option<String>,
    #[serde(
        default,
        rename = "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User"
    )]
    enterprise_user: Option<Value>,
    #[serde(default, rename = "Operations")]
    operations: Vec<Value>,
}

pub(crate) async fn scim_patch_user_tx(
    tx: &mut Transaction<'_, Postgres>,
    team: Uuid,
    ip: Option<&str>,
    member_id: Uuid,
    body: ScimPatchBody,
) -> Result<Value, crate::scim::ScimError> {
    let patch = parse_scim_user_patch(&body)
        .map_err(|msg| crate::scim::ScimError::bad_request("invalidValue", msg))?;
    if let Some(ref r) = patch.xcast_role {
        if !matches!(r.as_str(), "admin" | "security_admin" | "member" | "auditor") {
            return Err(crate::scim::ScimError::bad_request(
                "invalidValue",
                "invalid xcastRole",
            ));
        }
    }
    let row = sqlx::query(
        "SELECT a.email,m.role,m.disabled_at IS NULL AS active,m.scim_external_id,m.scim_enterprise
         FROM team_members m JOIN accounts a ON a.id=m.account_id
         WHERE m.team_id=$1 AND m.account_id=$2 FOR UPDATE",
    )
    .bind(team)
    .bind(member_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?
    .ok_or_else(|| crate::scim::ScimError::not_found("SCIM user not found"))?;
    let current_role: String = row.get("role");
    if current_role == "owner" && patch.active == Some(false) {
        return Err(crate::scim::ScimError::new(
            StatusCode::FORBIDDEN,
            None,
            "cannot deactivate team owner via SCIM",
        ));
    }
    let resolved_active = patch.active.unwrap_or_else(|| row.get("active"));
    let resolved_role = if current_role == "owner" {
        current_role
    } else {
        patch.xcast_role.unwrap_or(current_role)
    };
    let current_ent: Option<Value> = row.get("scim_enterprise");
    let resolved_ent = apply_enterprise_patch_ops(current_ent, &patch.enterprise_ops);
    sqlx::query(
        "UPDATE team_members
         SET role=$3,disabled_at=CASE WHEN $4 THEN NULL ELSE now() END,scim_enterprise=$5
         WHERE team_id=$1 AND account_id=$2",
    )
    .bind(team)
    .bind(member_id)
    .bind(&resolved_role)
    .bind(resolved_active)
    .bind(&resolved_ent)
    .execute(&mut **tx)
    .await
    .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    let email: String = row.get("email");
    let domain_verified = if !resolved_active {
        let verified = is_verified_team_domain(tx, team, &email).await?;
        if verified {
            sqlx::query("UPDATE api_tokens SET revoked_at=COALESCE(revoked_at,now()) WHERE account_id=$1")
                .bind(member_id)
                .execute(&mut **tx)
                .await
                .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
        }
        verified
    } else {
        false
    };
    let groups = crate::scim::fetch_user_groups_tx(tx, team, member_id).await?;
    append_audit_event(
        tx,
        team,
        None,
        "scim",
        if resolved_active {
            "scim.user.update"
        } else {
            "scim.user.deactivate"
        },
        Some(&email),
        "success",
        ip,
        json!({
            "active": resolved_active,
            "role": resolved_role,
            "revoked_sessions": domain_verified,
        }),
    )
    .await
    .map_err(|e| crate::scim::ScimError::new(e.0, None, e.1 .0.error))?;
    Ok(crate::scim::scim_user_json(
        member_id,
        &email,
        row.get::<Option<String>, _>("scim_external_id").as_deref(),
        resolved_active,
        &resolved_role,
        &groups,
        resolved_ent.as_ref(),
    ))
}

pub async fn scim_patch_user(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(member_id): Path<Uuid>,
    bytes: Bytes,
) -> Result<crate::scim::ScimJson, crate::scim::ScimError> {
    let team = scim_team(&headers, &state.db)
        .await
        .map_err(crate::scim::from_api_error)?;
    check_team_ip_policy(&state.db, team, &headers, peer)
        .await
        .map_err(crate::scim::from_api_error)?;
    let body: ScimPatchBody = crate::scim::parse_scim_json_body(&headers, &bytes)?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    let ip = extract_client_ip(&headers, peer).map(|i| i.to_string());
    let user_json = scim_patch_user_tx(&mut tx, team, ip.as_deref(), member_id, body).await?;
    tx.commit()
        .await
        .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    Ok(crate::scim::ScimJson::ok(user_json))
}

pub(crate) async fn scim_delete_user_tx(
    tx: &mut Transaction<'_, Postgres>,
    team: Uuid,
    ip: Option<&str>,
    member_id: Uuid,
) -> Result<(), crate::scim::ScimError> {
    let email: String = sqlx::query_scalar(
        "DELETE FROM team_members m USING accounts a
         WHERE m.account_id=a.id AND m.team_id=$1 AND m.account_id=$2 AND m.role<>'owner'
         RETURNING a.email",
    )
    .bind(team)
    .bind(member_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?
    .ok_or_else(|| crate::scim::ScimError::not_found("SCIM user not found or is owner"))?;
    sqlx::query(
        "DELETE FROM scim_group_members gm USING scim_groups g
         WHERE gm.group_id=g.id AND g.team_id=$1 AND gm.account_id=$2",
    )
    .bind(team)
    .bind(member_id)
    .execute(&mut **tx)
    .await
    .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    let domain_verified = is_verified_team_domain(tx, team, &email).await?;
    if domain_verified {
        sqlx::query("UPDATE api_tokens SET revoked_at=COALESCE(revoked_at,now()) WHERE account_id=$1")
            .bind(member_id)
            .execute(&mut **tx)
            .await
            .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    }
    append_audit_event(
        tx,
        team,
        None,
        "scim",
        "scim.user.deprovision",
        Some(&member_id.to_string()),
        "success",
        ip,
        json!({ "revoked_sessions": domain_verified }),
    )
    .await
    .map_err(|e| crate::scim::ScimError::new(e.0, None, e.1 .0.error))?;
    Ok(())
}

pub async fn scim_delete_user(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(member_id): Path<Uuid>,
) -> Result<StatusCode, crate::scim::ScimError> {
    let team = scim_team(&headers, &state.db)
        .await
        .map_err(crate::scim::from_api_error)?;
    check_team_ip_policy(&state.db, team, &headers, peer)
        .await
        .map_err(crate::scim::from_api_error)?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    let ip = extract_client_ip(&headers, peer).map(|i| i.to_string());
    scim_delete_user_tx(&mut tx, team, ip.as_deref(), member_id).await?;
    tx.commit()
        .await
        .map_err(|_| crate::scim::ScimError::internal(DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Audit Log Read & Retention Pruning
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct AuditQuery {
    action: Option<String>,
    limit: Option<i64>,
}

pub async fn list_audit_logs(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Value>, ApiError> {
    require_audit_role(&state, &headers, peer, team).await?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let rows = sqlx::query(
        "SELECT seq,id,actor_id,actor_kind,action,target,outcome,source_ip,details,prev_hash,entry_hash,
                to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
         FROM enterprise_audit_log
         WHERE team_id=$1 AND ($2::text IS NULL OR action=$2)
         ORDER BY seq DESC LIMIT $3",
    )
    .bind(team)
    .bind(query.action.as_deref())
    .bind(limit)
    .fetch_all(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let checkpoint = sqlx::query(
        "SELECT last_pruned_seq,last_pruned_hash FROM enterprise_audit_checkpoints WHERE team_id=$1",
    )
    .bind(team)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .map(|r| {
        json!({
            "last_pruned_seq": r.get::<i64, _>("last_pruned_seq"),
            "last_pruned_hash": r.get::<String, _>("last_pruned_hash"),
        })
    })
    .unwrap_or(Value::Null);
    let entries: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "seq": r.get::<i64, _>("seq"),
                "id": r.get::<Uuid, _>("id"),
                "actor_id": r.get::<Option<Uuid>, _>("actor_id"),
                "actor_kind": r.get::<String, _>("actor_kind"),
                "action": r.get::<String, _>("action"),
                "target": r.get::<Option<String>, _>("target"),
                "outcome": r.get::<String, _>("outcome"),
                "source_ip": r.get::<Option<String>, _>("source_ip"),
                "details": r.get::<Value, _>("details"),
                "prev_hash": r.get::<String, _>("prev_hash"),
                "entry_hash": r.get::<String, _>("entry_hash"),
                "created_at": r.get::<String, _>("created_at"),
            })
        })
        .collect();
    Ok(Json(json!({ "team_id": team, "checkpoint": checkpoint, "entries": entries })))
}

pub async fn prune_audit_logs(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let (actor, _) = require_policy_role(&state, &headers, peer, team).await?;
    let ip_str = extract_client_ip(&headers, peer).map(|i| i.to_string());
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 1))")
        .bind(team.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let raw_pol: Option<Value> =
        sqlx::query_scalar("SELECT policy FROM enterprise_policies WHERE team_id=$1")
            .bind(team)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let retention_days = raw_pol
        .and_then(|v| serde_json::from_value::<EnterprisePolicy>(v).ok())
        .map(|p| p.audit_retention_days)
        .unwrap_or(365) as i64;
    let deleted_rows = sqlx::query(
        "DELETE FROM enterprise_audit_log
         WHERE team_id=$1 AND created_at < now() - ($2::bigint * interval '1 day')
         RETURNING seq,entry_hash",
    )
    .bind(team)
    .bind(retention_days)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if let Some((max_seq, max_hash)) = deleted_rows
        .iter()
        .map(|r| (r.get::<i64, _>("seq"), r.get::<String, _>("entry_hash")))
        .max_by_key(|(seq, _)| *seq)
    {
        sqlx::query(
            "INSERT INTO enterprise_audit_checkpoints(team_id,last_pruned_seq,last_pruned_hash,updated_at)
             VALUES($1,$2,$3,now())
             ON CONFLICT(team_id) DO UPDATE SET
             last_pruned_seq=GREATEST(enterprise_audit_checkpoints.last_pruned_seq, excluded.last_pruned_seq),
             last_pruned_hash=CASE WHEN excluded.last_pruned_seq >= enterprise_audit_checkpoints.last_pruned_seq THEN excluded.last_pruned_hash ELSE enterprise_audit_checkpoints.last_pruned_hash END,
             updated_at=now()",
        )
        .bind(team)
        .bind(max_seq)
        .bind(&max_hash)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    }
    let pruned = deleted_rows.len() as u64;
    append_audit_event(
        &mut tx,
        team,
        Some(actor),
        "user",
        "audit.prune",
        None,
        "success",
        ip_str.as_deref(),
        json!({ "retention_days": retention_days, "pruned": pruned }),
    )
    .await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(json!({
        "retention_days": retention_days,
        "pruned": pruned,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_totp_matches_official_vector_and_prevents_replay() {
        // Official RFC 6238 SHA-1 test vector: secret = "12345678901234567890", T = 59s -> 94287082 (8 digits)
        let secret = b"12345678901234567890";
        assert_eq!(totp_at(secret, 59, 8), "94287082");
        let code6 = totp_at(secret, 59, 6);
        assert_eq!(code6, "287082");

        let b32 = base32_encode(secret);
        let decoded = base32_decode(&b32).unwrap();
        assert_eq!(decoded, secret);

        // Fresh step succeeds and returns step 1 (59 / 30 == 1)
        let step = verify_totp(&b32, &code6, 59, None).unwrap();
        assert_eq!(step, 1);
        // Replaying the same code in step 1 with last_used_step == 1 is rejected
        assert!(verify_totp(&b32, &code6, 59, Some(step)).is_none());
        // Next window (T=90s -> step 3) succeeds with fresh code
        let code_next = totp_at(secret, 90, 6);
        assert_eq!(verify_totp(&b32, &code_next, 90, Some(step)), Some(3));
    }

    #[test]
    fn domain_capture_rejects_consumer_domains_and_malformed_hosts() {
        assert_eq!(validate_capture_domain("  Acme-Corp.COM ").unwrap(), "acme-corp.com");
        assert!(validate_capture_domain("gmail.com").is_err());
        assert!(validate_capture_domain("icloud.com").is_err());
        assert!(validate_capture_domain("bad domain.com").is_err());
        assert!(validate_capture_domain("localhost").is_err());
    }

    #[test]
    fn audit_hash_chain_detects_tampering_and_verifies_valid_sequence() {
        let team = Uuid::new_v4();
        let actor = Some(Uuid::new_v4());
        let p0 = "0".repeat(64);
        let h1 = compute_audit_hash(
            &p0,
            team,
            actor,
            "user",
            "policy.update",
            Some("org"),
            "success",
            Some("203.0.113.10"),
            &json!({"v":1}),
        );
        let h2 = compute_audit_hash(
            &h1,
            team,
            None,
            "scim",
            "scim.user.deactivate",
            Some("bob@acme.com"),
            "success",
            None,
            &json!({}),
        );

        let chain = vec![
            AuditChainRow {
                prev_hash: p0.clone(),
                team_id: team,
                actor_id: actor,
                actor_kind: "user".into(),
                action: "policy.update".into(),
                target: Some("org".into()),
                outcome: "success".into(),
                source_ip: Some("203.0.113.10".into()),
                details: json!({"v":1}),
                entry_hash: h1.clone(),
            },
            AuditChainRow {
                prev_hash: h1.clone(),
                team_id: team,
                actor_id: None,
                actor_kind: "scim".into(),
                action: "scim.user.deactivate".into(),
                target: Some("bob@acme.com".into()),
                outcome: "success".into(),
                source_ip: None,
                details: json!({}),
                entry_hash: h2.clone(),
            },
        ];
        assert!(verify_audit_chain(&chain, &p0));

        let mut tampered = chain.clone();
        tampered[0].details = json!({"v":999});
        assert!(!verify_audit_chain(&tampered, &p0));

        let mut tampered_ip = chain;
        tampered_ip[0].source_ip = Some("198.51.100.1".into());
        assert!(!verify_audit_chain(&tampered_ip, &p0));
    }

    #[test]
    fn extract_client_ip_uses_peer_or_rightmost_trusted_xff() {
        let peer: SocketAddr = "10.0.0.5:4321".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "198.51.100.1, 203.0.113.7".parse().unwrap());
        let prev = std::env::var("XCAST_TRUST_PROXY").ok();
        std::env::set_var("XCAST_TRUST_PROXY", "0");
        assert_eq!(extract_client_ip(&headers, Some(peer)), Some("10.0.0.5".parse().unwrap()));
        std::env::set_var("XCAST_TRUST_PROXY", "1");
        assert_eq!(extract_client_ip(&headers, Some(peer)), Some("203.0.113.7".parse().unwrap()));
        match prev {
            Some(v) => std::env::set_var("XCAST_TRUST_PROXY", v),
            None => std::env::remove_var("XCAST_TRUST_PROXY"),
        }
    }

    #[test]
    fn parse_scim_patch_validates_rfc7644_paths_and_ops() {
        let ok_body: ScimPatchBody = serde_json::from_value(json!({
            "Operations": [
                { "op": "Replace", "path": "active", "value": false },
                { "op": "replace", "value": { "xcastRole": "auditor" } }
            ]
        }))
        .unwrap();
        assert_eq!(parse_scim_patch(&ok_body), Ok((Some(false), Some("auditor".into()))));

        let bad_op: ScimPatchBody = serde_json::from_value(json!({
            "Operations": [{ "op": "merge", "path": "active", "value": false }]
        }))
        .unwrap();
        assert!(parse_scim_patch(&bad_op).is_err());

        let bad_path: ScimPatchBody = serde_json::from_value(json!({
            "Operations": [{ "op": "replace", "path": "emails", "value": [] }]
        }))
        .unwrap();
        assert!(parse_scim_patch(&bad_path).is_err());

        let empty_ops: ScimPatchBody = serde_json::from_value(json!({ "Operations": [] })).unwrap();
        assert!(parse_scim_patch(&empty_ops).is_err());
    }

    #[test]
    fn sso_assertion_validator_checks_signature_expiry_and_issuer() {
        let team = Uuid::new_v4();
        let issuer = "https://idp.acme.test/saml";
        let secret_hash = sha256_hex("super-secret-idp-shared-key");
        let assertion_id = "assert-001";
        let email = "alice@acme.test";
        let nb = 1_700_000_000i64;
        let na = 1_700_000_300i64;
        let canonical = format!("{assertion_id}|{issuer}|{email}|{nb}|{na}|{team}");
        let mut mac = HmacSha256::new_from_slice(secret_hash.as_bytes()).unwrap();
        mac.update(canonical.as_bytes());
        let sig = hex::encode(mac.finalize().into_bytes());

        let assertion = SsoAssertion {
            assertion_id: assertion_id.into(),
            issuer: issuer.into(),
            email: " Alice@Acme.Test ".into(),
            not_before: nb,
            not_on_or_after: na,
            signature_hex: sig,
            device_name: None,
        };
        assert_eq!(
            verify_sso_assertion(team, issuer, &secret_hash, &assertion, 1_700_000_100).unwrap(),
            "alice@acme.test"
        );
        assert!(verify_sso_assertion(team, issuer, &secret_hash, &assertion, 1_700_000_999).is_err());
        assert!(verify_sso_assertion(team, "https://other.idp", &secret_hash, &assertion, 1_700_000_100).is_err());
    }

    #[test]
    fn oidc_client_secret_update_preserves_on_omission_clears_on_empty_and_rotates() {
        assert_eq!(
            resolve_client_secret_update(true, None).unwrap(),
            ClientSecretUpdate::Preserve
        );
        assert_eq!(
            resolve_client_secret_update(true, Some("")).unwrap(),
            ClientSecretUpdate::Clear
        );
        assert_eq!(
            resolve_client_secret_update(true, Some("   ")).unwrap(),
            ClientSecretUpdate::Clear
        );
        assert_eq!(
            resolve_client_secret_update(true, Some(" new-secret ")).unwrap(),
            ClientSecretUpdate::Set("new-secret".into())
        );
        assert_eq!(
            resolve_client_secret_update(false, Some("anything")).unwrap(),
            ClientSecretUpdate::Clear
        );
        assert!(resolve_client_secret_update(true, Some("bad\nsecret")).is_err());
        assert!(resolve_client_secret_update(true, Some(&"s".repeat(513))).is_err());
    }

    #[test]
    fn parse_form_urlencoded_decodes_saml_post_payload() {
        let raw = b"SAMLResponse=PD94bWwg%2B%2F%3D&RelayState=app%20state&device_name=Corrin+MacBook";
        let pairs = parse_form_urlencoded(raw).unwrap();
        assert_eq!(
            pairs,
            vec![
                ("SAMLResponse".into(), "PD94bWwg+/=".into()),
                ("RelayState".into(), "app state".into()),
                ("device_name".into(), "Corrin MacBook".into()),
            ]
        );
        assert!(parse_form_urlencoded(b"SAMLResponse=%ZZ").is_err());
    }

    #[test]
    fn scim_enterprise_user_normalization_and_patch_ops_work() {
        let normalized = normalize_scim_enterprise_user(Some(&json!({
            "employeeNumber": " E-42 ",
            "costCenter": "CC-9",
            "organization": "Acme",
            "division": "Platform",
            "department": "Engineering",
            "manager": { "value": "mgr-1", "displayName": "VP Eng" }
        })))
        .unwrap()
        .unwrap();
        assert_eq!(normalized["employeeNumber"], "E-42");
        assert_eq!(normalized["manager"]["value"], "mgr-1");
        assert!(normalize_scim_enterprise_user(Some(&json!({ "unknownField": "x" }))).is_err());
        assert!(
            normalize_scim_enterprise_user(Some(&json!({ "manager": { "displayName": "NoId" } })))
                .is_err()
        );

        let patch_body: ScimPatchBody = serde_json::from_value(json!({
            "Operations": [
                {
                    "op": "add",
                    "path": "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User",
                    "value": { "department": "Security", "costCenter": "CC-SEC" }
                },
                {
                    "op": "replace",
                    "path": "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User:division",
                    "value": "Trust"
                },
                {
                    "op": "remove",
                    "path": "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User:costCenter"
                }
            ]
        }))
        .unwrap();
        let parsed = parse_scim_user_patch(&patch_body).unwrap();
        let next = apply_enterprise_patch_ops(Some(normalized), &parsed.enterprise_ops).unwrap();
        assert_eq!(next["department"], "Security");
        assert_eq!(next["division"], "Trust");
        assert_eq!(next["employeeNumber"], "E-42");
        assert!(next.get("costCenter").is_none());
    }

    #[test]
    fn import_metadata_override_resolution_preserves_existing_or_applies_explicit() {
        let existing = ExistingSsoDefaults {
            enforced: true,
            default_role: "security_admin".into(),
            saml_sp_entity_id: Some("https://sp.acme.example".into()),
            saml_acs_url: Some("https://sp.acme.example/acs".into()),
        };
        let omit_body = ImportSamlMetadataBody {
            metadata_xml: "<md:EntityDescriptor/>".into(),
            enforced: None,
            default_role: None,
            sp_entity_id: None,
            acs_url: Some("   ".into()),
        };
        assert_eq!(
            resolve_import_metadata_overrides(&omit_body, Some(&existing)),
            (
                true,
                "security_admin".into(),
                Some("https://sp.acme.example".into()),
                Some("https://sp.acme.example/acs".into()),
            )
        );

        let override_body = ImportSamlMetadataBody {
            metadata_xml: "<md:EntityDescriptor/>".into(),
            enforced: Some(false),
            default_role: Some("auditor".into()),
            sp_entity_id: Some("https://sp2.acme.example".into()),
            acs_url: Some("https://sp2.acme.example/acs".into()),
        };
        assert_eq!(
            resolve_import_metadata_overrides(&override_body, Some(&existing)),
            (
                false,
                "auditor".into(),
                Some("https://sp2.acme.example".into()),
                Some("https://sp2.acme.example/acs".into()),
            )
        );

        assert_eq!(
            resolve_import_metadata_overrides(&omit_body, None),
            (false, "member".into(), None, None)
        );
    }

    #[test]
    fn enterprise_policy_blocked_websites_validation_normalization_and_merge() {
        let team = Uuid::new_v4();
        let saved = prepare_policy_for_save(
            team,
            EnterprisePolicy {
                blocked_websites: vec![
                    "https://Portal.Bank.com/login".into(),
                    "*.chase.com".into(),
                    "CHASE.COM.".into(),
                ],
                ..Default::default()
            },
        )
        .ok()
        .expect("valid enterprise policy should succeed");
        assert_eq!(saved.org_id, team.to_string());
        assert_eq!(
            saved.blocked_websites,
            vec!["portal.bank.com", "chase.com"]
        );

        let bad = prepare_policy_for_save(
            team,
            EnterprisePolicy {
                blocked_websites: vec!["*".into()],
                ..Default::default()
            },
        );
        assert_eq!(bad.err().expect("wildcard must fail").0, StatusCode::BAD_REQUEST);

        let bad_scheme = prepare_policy_for_save(
            team,
            EnterprisePolicy {
                blocked_websites: vec!["javascript:alert(1)".into()],
                ..Default::default()
            },
        );
        assert_eq!(
            bad_scheme.err().expect("bad scheme must fail").0,
            StatusCode::BAD_REQUEST
        );

        // Legacy persisted policy JSON without blocked_websites defaults cleanly to []
        let legacy: EnterprisePolicy = serde_json::from_value(json!({
            "schema_version": 1,
            "org_id": team.to_string(),
            "sync_allowed": true
        }))
        .unwrap();
        assert!(legacy.blocked_websites.is_empty());

        let merged = EnterprisePolicy::merge_all(&[
            saved,
            EnterprisePolicy {
                org_id: "other-org".into(),
                blocked_websites: vec!["mail.google.com".into()],
                ..Default::default()
            },
        ]);
        assert_eq!(
            merged.blocked_websites,
            vec!["portal.bank.com", "chase.com", "mail.google.com"]
        );
    }
}
