//! Enterprise OIDC Authorization Code + PKCE (`S256`) and JWKS (`RS256` & `EdDSA`)
//! ID-token verification (`RFC 7515`, `RFC 7517`, `RFC 7519`, `RFC 7636`, `RFC 8017`).
use crate::{
    enterprise::{self, PeerIp},
    error, saas, ApiError, AppState,
};
use argon2::password_hash::rand_core::{OsRng, RngCore};
use axum::{
    extract::{Path, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::Response,
    routing::post,
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::cmp::Ordering;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const DB_ERROR: &str = "database error";
const MAX_JWT_BYTES: usize = 32 * 1024;
const MAX_OIDC_HTTP_BYTES: usize = 256 * 1024;
const MAX_JWKS_KEYS: usize = 128;
const OIDC_HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const OIDC_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// ASN.1 DER DigestInfo prefix for SHA-256 in EMSA-PKCS1-v1_5 (RFC 8017 §9.2 Note 1).
const SHA256_DER_PREFIX: [u8; 19] = [
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05,
    0x00, 0x04, 0x20,
];

async fn no_store_response(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    response
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/sso/{team}/oidc/start", post(start))
        .route(
            "/v1/sso/{team}/oidc/callback",
            post(callback_post).get(callback_get),
        )
        .layer(middleware::from_fn(no_store_response))
}

fn random_base64url_32() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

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

fn unix_now_i64() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub(crate) fn pkce_s256(code_verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(code_verifier.as_bytes()))
}

pub(crate) fn allow_insecure_oidc_loopback() -> bool {
    std::env::var("XCAST_ALLOW_INSECURE_OIDC_LOOPBACK").ok().as_deref() == Some("1")
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !(a == 0
                || a == 10
                || a == 127
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..32).contains(&b))
                || (a == 192
                    && (b == 168
                        || (b == 0 && c == 0)
                        || (b == 0 && c == 2)
                        || (b == 88 && c == 99)))
                || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113))
        }
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            let s = v.segments();
            (0x2000..0x4000).contains(&s[0])
                && !(s[0] == 0x2002
                    || (s[0] == 0x2001
                        && (s[1] == 0x0000
                            || (s[1] == 0x0002 && s[2] == 0x0000)
                            || (s[1] & 0xfff0) == 0x0010
                            || (s[1] & 0xfff0) == 0x0020
                            || s[1] == 0x0db8))
                    || (s[0] == 0x3fff && (s[1] & 0xf000) == 0x0000))
        }
    }
}

fn is_loopback_ip_literal(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v == Ipv4Addr::LOCALHOST,
        IpAddr::V6(v) => v == Ipv6Addr::LOCALHOST,
    }
}

fn parse_ip_host(url: &reqwest::Url) -> Option<IpAddr> {
    if url.domain().is_some() {
        return None;
    }
    let raw = url.host_str()?;
    let unwrapped = raw.trim_start_matches('[').trim_end_matches(']');
    unwrapped.parse::<IpAddr>().ok()
}

fn is_valid_public_domain(domain: &str) -> bool {
    let lower = domain.trim_end_matches('.').to_ascii_lowercase();
    !lower.is_empty()
        && lower != "localhost"
        && !lower.ends_with(".localhost")
        && !lower.ends_with(".local")
        && !lower.ends_with(".internal")
        && lower.contains('.')
}

pub(crate) fn validate_oidc_url_with_loopback(
    raw: &str,
    allow_insecure_loopback: bool,
) -> Result<reqwest::Url, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
        return Err("invalid OIDC URL");
    }
    let url = reqwest::Url::parse(trimmed).map_err(|_| "invalid OIDC URL")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("OIDC URL must not embed credentials");
    }
    if url.fragment().is_some() {
        return Err("OIDC URL must not contain a fragment");
    }
    if url.host_str().is_none() {
        return Err("OIDC URL host required");
    }
    match url.scheme() {
        "https" => {
            if let Some(ip) = parse_ip_host(&url) {
                if allow_insecure_loopback && is_loopback_ip_literal(ip) {
                    return Ok(url);
                }
                if !is_public_ip(ip) {
                    return Err("OIDC URL points to a forbidden private or loopback IP");
                }
                return Ok(url);
            }
            let Some(domain) = url.domain() else {
                return Err("OIDC URL host invalid");
            };
            if !is_valid_public_domain(domain) {
                return Err("OIDC URL domain is forbidden");
            }
            Ok(url)
        }
        "http" => {
            if !allow_insecure_loopback {
                return Err("OIDC URL must use https://");
            }
            let Some(ip) = parse_ip_host(&url) else {
                return Err("insecure OIDC loopback requires literal 127.0.0.1 or [::1]");
            };
            if !is_loopback_ip_literal(ip) {
                return Err("insecure OIDC HTTP is restricted to 127.0.0.1 or [::1]");
            }
            Ok(url)
        }
        _ => Err("OIDC URL must use https://"),
    }
}

pub(crate) fn validate_oidc_url(raw: &str) -> Result<reqwest::Url, &'static str> {
    validate_oidc_url_with_loopback(raw, allow_insecure_oidc_loopback())
}

fn is_xcast_app_callback(url: &reqwest::Url) -> bool {
    (url.scheme() == "xcast"
        && url.host_str() == Some("oauth")
        && url.port().is_none()
        && url.path().is_empty())
        || (url.scheme() == "dev.xcast.xcast"
            && url.host_str().is_none()
            && url.port().is_none()
            && url.path() == "/oauth")
}

fn is_rfc8252_native_loopback_callback(url: &reqwest::Url) -> bool {
    url.scheme() == "http"
        && parse_ip_host(url).is_some_and(is_loopback_ip_literal)
        && url.port().is_some_and(|port| port > 0)
        && url.path() == "/callback"
        && url.query().is_none()
}

pub(crate) fn validate_redirect_uri_with_loopback(
    raw: &str,
    allow_insecure_loopback: bool,
) -> Result<reqwest::Url, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
        return Err("invalid OIDC redirect_uri");
    }
    let url = reqwest::Url::parse(trimmed).map_err(|_| "invalid OIDC redirect_uri")?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("invalid OIDC redirect_uri");
    }
    // RFC 8252 §7.3 loopback and XCast custom-scheme callbacks stay local to the client and are never fetched server-side.
    match url.scheme() {
        "https" => validate_oidc_url_with_loopback(raw, allow_insecure_loopback)
            .map_err(|_| "invalid OIDC redirect_uri"),
        "http" if is_rfc8252_native_loopback_callback(&url) => Ok(url),
        _ if is_xcast_app_callback(&url) && url.query().is_none() => Ok(url),
        _ => Err("invalid OIDC redirect_uri"),
    }
}

pub(crate) fn validate_redirect_uri(raw: &str) -> Result<reqwest::Url, &'static str> {
    validate_redirect_uri_with_loopback(raw, allow_insecure_oidc_loopback())
}

async fn ssrf_safe_client(url: &reqwest::Url) -> Result<reqwest::Client, ApiError> {
    let builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(OIDC_CONNECT_TIMEOUT)
        .timeout(OIDC_HTTP_TIMEOUT);
    if let Some(domain) = url.domain() {
        let port = url
            .port_or_known_default()
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "OIDC endpoint port missing"))?;
        let addrs: Vec<_> = tokio::net::lookup_host((domain, port))
            .await
            .map_err(|_| error(StatusCode::BAD_GATEWAY, "OIDC endpoint DNS lookup failed"))?
            .collect();
        if addrs.is_empty() || !addrs.iter().all(|addr| is_public_ip(addr.ip())) {
            return Err(error(
                StatusCode::FORBIDDEN,
                "OIDC endpoint resolved to a forbidden IP address",
            ));
        }
        builder
            .resolve_to_addrs(domain, &addrs)
            .build()
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "OIDC HTTP client error"))
    } else {
        builder
            .build()
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "OIDC HTTP client error"))
    }
}

async fn read_bounded_body(mut response: reqwest::Response) -> Result<Vec<u8>, ApiError> {
    if response.content_length().is_some_and(|len| len > MAX_OIDC_HTTP_BYTES as u64) {
        return Err(error(StatusCode::BAD_GATEWAY, "OIDC provider response too large"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "OIDC provider stream failed"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_OIDC_HTTP_BYTES {
            return Err(error(StatusCode::BAD_GATEWAY, "OIDC provider response too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn encode_form_pairs(pairs: &[(&str, &str)]) -> String {
    let mut url = reqwest::Url::parse("http://localhost/").expect("static URL");
    url.query_pairs_mut().extend_pairs(pairs.iter().copied());
    url.query().unwrap_or("").to_owned()
}

// ---------------------------------------------------------------------------
// Self-contained Big-Integer Montgomery Modular Exponentiation & RSA-2048+ RS256
// ---------------------------------------------------------------------------

fn be_bytes_to_limbs(bytes: &[u8], limb_count: usize) -> Vec<u64> {
    let mut limbs = vec![0u64; limb_count];
    for (idx, &b) in bytes.iter().rev().enumerate() {
        let limb_idx = idx / 8;
        let shift = (idx % 8) * 8;
        limbs[limb_idx] |= (b as u64) << shift;
    }
    limbs
}

fn limbs_to_be_bytes(limbs: &[u64], out_len: usize) -> Vec<u8> {
    let mut out = vec![0u8; out_len];
    for (idx, byte) in out.iter_mut().rev().enumerate() {
        let limb_idx = idx / 8;
        let shift = (idx % 8) * 8;
        if limb_idx < limbs.len() {
            *byte = ((limbs[limb_idx] >> shift) & 0xff) as u8;
        }
    }
    out
}

fn cmp_limbs(a: &[u64], b: &[u64]) -> Ordering {
    for (&x, &y) in a.iter().zip(b.iter()).rev() {
        match x.cmp(&y) {
            Ordering::Equal => continue,
            ord => return ord,
        }
    }
    Ordering::Equal
}

fn sub_assign_limbs(a: &mut [u64], b: &[u64]) {
    let mut borrow = 0u64;
    for (ai, &bi) in a.iter_mut().zip(b.iter()) {
        let (d1, b1) = ai.overflowing_sub(bi);
        let (d2, b2) = d1.overflowing_sub(borrow);
        *ai = d2;
        borrow = (b1 as u64) + (b2 as u64);
    }
}

/// Computes `-n0^{-1} mod 2^64` for odd `n0`.
fn mont_inv_u64(n0: u64) -> u64 {
    let mut inv = 1u64;
    for _ in 0..6 {
        inv = inv.wrapping_mul(2u64.wrapping_sub(n0.wrapping_mul(inv)));
    }
    inv.wrapping_neg()
}

/// Computes `(2^{64 * n.len()})^2 mod n` by repeated modular doubling.
fn r2_mod_n(n: &[u64]) -> Vec<u64> {
    let k = n.len();
    let mut val = vec![0u64; k];
    val[0] = 1;
    for _ in 0..(2 * 64 * k) {
        let mut carry = 0u64;
        for limb in &mut val {
            let next_carry = *limb >> 63;
            *limb = (*limb << 1) | carry;
            carry = next_carry;
        }
        if carry != 0 || cmp_limbs(&val, n) != Ordering::Less {
            sub_assign_limbs(&mut val, n);
        }
    }
    val
}

/// CIOS Montgomery multiplication: `a * b * R^{-1} mod n` (`a < n`, `b < n`, `n` odd).
fn mont_mul(a: &[u64], b: &[u64], n: &[u64], n0_inv: u64) -> Vec<u64> {
    let k = n.len();
    let mut t = vec![0u64; k + 2];
    for &bi in b.iter().take(k) {
        let mut carry = 0u128;
        for j in 0..k {
            let sum = (a[j] as u128) * (bi as u128) + (t[j] as u128) + carry;
            t[j] = sum as u64;
            carry = sum >> 64;
        }
        let sum = (t[k] as u128) + carry;
        t[k] = sum as u64;
        t[k + 1] = (sum >> 64) as u64;

        let m = t[0].wrapping_mul(n0_inv);
        let first = (t[0] as u128) + (m as u128) * (n[0] as u128);
        let mut carry = first >> 64;
        for j in 1..k {
            let sum = (t[j] as u128) + (m as u128) * (n[j] as u128) + carry;
            t[j - 1] = sum as u64;
            carry = sum >> 64;
        }
        let sum = (t[k] as u128) + carry;
        t[k - 1] = sum as u64;
        t[k] = t[k + 1] + (sum >> 64) as u64;
        t[k + 1] = 0;
    }
    if t[k] != 0 || cmp_limbs(&t[..k], n) != Ordering::Less {
        sub_assign_limbs(&mut t[..k], n);
    }
    t.truncate(k);
    t
}

fn mod_pow_be(base_be: &[u8], exp_be: &[u8], mod_be: &[u8]) -> Result<Vec<u8>, &'static str> {
    let k_bytes = mod_be.len();
    if k_bytes == 0 || base_be.len() != k_bytes || exp_be.is_empty() || exp_be[0] == 0 {
        return Err("invalid modular exponentiation inputs");
    }
    if mod_be.last().is_none_or(|b| b & 1 == 0) {
        return Err("RSA modulus must be odd");
    }
    let k_limbs = k_bytes.div_ceil(8);
    let n = be_bytes_to_limbs(mod_be, k_limbs);
    let s = be_bytes_to_limbs(base_be, k_limbs);
    if cmp_limbs(&s, &n) != Ordering::Less {
        return Err("RSA signature representative out of range");
    }
    let n0_inv = mont_inv_u64(n[0]);
    let r2 = r2_mod_n(&n);
    let mut one = vec![0u64; k_limbs];
    one[0] = 1;

    let mut base_m = mont_mul(&s, &r2, &n, n0_inv);
    let mut acc_m = mont_mul(&one, &r2, &n, n0_inv);
    let exp_bits = (exp_be.len() - 1) * 8 + (8 - exp_be[0].leading_zeros() as usize);
    for bit in 0..exp_bits {
        let byte_idx = exp_be.len() - 1 - (bit / 8);
        let bit_in_byte = bit % 8;
        if (exp_be[byte_idx] >> bit_in_byte) & 1 == 1 {
            acc_m = mont_mul(&acc_m, &base_m, &n, n0_inv);
        }
        if bit + 1 < exp_bits {
            base_m = mont_mul(&base_m, &base_m, &n, n0_inv);
        }
    }
    let res = mont_mul(&acc_m, &one, &n, n0_inv);
    Ok(limbs_to_be_bytes(&res, k_bytes))
}

pub(crate) fn verify_rs256(
    n_bytes: &[u8],
    e_bytes: &[u8],
    signing_input: &[u8],
    sig_bytes: &[u8],
) -> Result<(), &'static str> {
    if n_bytes.len() < 256 || n_bytes.len() > 1024 || n_bytes[0] == 0 {
        return Err("RSA modulus must be 2048 to 8192 bits");
    }
    let n_bits = (n_bytes.len() - 1) * 8 + (8 - n_bytes[0].leading_zeros() as usize);
    if !(2048..=8192).contains(&n_bits) {
        return Err("RSA modulus bit length out of bounds");
    }
    if n_bytes.last().is_none_or(|b| b & 1 == 0) {
        return Err("RSA modulus must be odd");
    }
    let e_trimmed = match e_bytes.iter().position(|&b| b != 0) {
        Some(idx) => &e_bytes[idx..],
        None => return Err("RSA exponent must not be zero"),
    };
    if e_trimmed.len() > 8
        || e_trimmed.last().is_none_or(|b| b & 1 == 0)
        || e_trimmed == [1]
    {
        return Err("RSA exponent must be odd, >= 3, and <= 64 bits");
    }
    if sig_bytes.len() != n_bytes.len() {
        return Err("RSA signature length mismatch");
    }

    let em = mod_pow_be(sig_bytes, e_trimmed, n_bytes)?;
    let k = n_bytes.len();
    let ps_len = k - 3 - SHA256_DER_PREFIX.len() - 32;
    let digest = Sha256::digest(signing_input);

    let mut expected_em = Vec::with_capacity(k);
    expected_em.push(0x00);
    expected_em.push(0x01);
    expected_em.resize(2 + ps_len, 0xff);
    expected_em.push(0x00);
    expected_em.extend_from_slice(&SHA256_DER_PREFIX);
    expected_em.extend_from_slice(&digest);

    if !constant_time_eq(&em, &expected_em) {
        return Err("RS256 signature verification failed");
    }
    Ok(())
}

pub(crate) fn verify_eddsa(x_bytes: &[u8], signing_input: &[u8], sig_bytes: &[u8]) -> Result<(), &'static str> {
    let key_bytes: &[u8; 32] = x_bytes
        .try_into()
        .map_err(|_| "Ed25519 JWK public key must be 32 bytes")?;
    let verifying_key =
        VerifyingKey::from_bytes(key_bytes).map_err(|_| "invalid Ed25519 public key")?;
    let signature =
        Signature::try_from(sig_bytes).map_err(|_| "Ed25519 signature must be 64 bytes")?;
    verifying_key
        .verify_strict(signing_input, &signature)
        .map_err(|_| "EdDSA signature verification failed")
}

// ---------------------------------------------------------------------------
// JWT / JWKS / OIDC ID Token Verification
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Jwks {
    pub(crate) keys: Vec<Jwk>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Jwk {
    pub(crate) kty: String,
    #[serde(default)]
    pub(crate) crv: Option<String>,
    #[serde(default)]
    pub(crate) x: Option<String>,
    #[serde(default)]
    pub(crate) n: Option<String>,
    #[serde(default)]
    pub(crate) e: Option<String>,
    #[serde(default)]
    pub(crate) kid: Option<String>,
    #[serde(default, rename = "use")]
    pub(crate) use_: Option<String>,
    #[serde(default)]
    pub(crate) key_ops: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) alg: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedIdToken {
    pub(crate) subject: String,
    pub(crate) email: String,
    pub(crate) replay_key: String,
    pub(crate) expires_at: i64,
}

fn jwk_is_compatible(jwk: &Jwk, alg: &str) -> bool {
    if let Some(use_) = jwk.use_.as_deref() {
        if use_ != "sig" {
            return false;
        }
    }
    if let Some(ops) = jwk.key_ops.as_ref() {
        if !ops.iter().any(|op| op == "verify") {
            return false;
        }
    }
    if let Some(jwk_alg) = jwk.alg.as_deref() {
        if jwk_alg != alg {
            return false;
        }
    }
    match alg {
        "EdDSA" => jwk.kty == "OKP" && jwk.crv.as_deref() == Some("Ed25519") && jwk.x.is_some(),
        "RS256" => jwk.kty == "RSA" && jwk.n.is_some() && jwk.e.is_some(),
        _ => false,
    }
}

fn verify_with_jwk(jwk: &Jwk, alg: &str, signing_input: &[u8], sig_bytes: &[u8]) -> Result<(), &'static str> {
    match alg {
        "EdDSA" => {
            let x_b64 = jwk.x.as_deref().ok_or("Ed25519 JWK missing x")?;
            let x_bytes = URL_SAFE_NO_PAD
                .decode(x_b64.as_bytes())
                .map_err(|_| "invalid base64url in JWK x")?;
            verify_eddsa(&x_bytes, signing_input, sig_bytes)
        }
        "RS256" => {
            let n_b64 = jwk.n.as_deref().ok_or("RSA JWK missing n")?;
            let e_b64 = jwk.e.as_deref().ok_or("RSA JWK missing e")?;
            let n_bytes = URL_SAFE_NO_PAD
                .decode(n_b64.as_bytes())
                .map_err(|_| "invalid base64url in JWK n")?;
            let e_bytes = URL_SAFE_NO_PAD
                .decode(e_b64.as_bytes())
                .map_err(|_| "invalid base64url in JWK e")?;
            verify_rs256(&n_bytes, &e_bytes, signing_input, sig_bytes)
        }
        _ => Err("unsupported JWT algorithm"),
    }
}

fn parse_jwt_header(header_bytes: &[u8]) -> Result<(String, Option<String>), &'static str> {
    let header_val: Value =
        serde_json::from_slice(header_bytes).map_err(|_| "invalid JWT header JSON")?;
    let header = header_val
        .as_object()
        .ok_or("JWT header must be a JSON object")?;
    if header.contains_key("crit") {
        return Err("unsupported critical JWT header extension");
    }
    for forbidden in ["jwk", "jku", "x5u", "x5c"] {
        if header.contains_key(forbidden) {
            return Err("embedded JWT key headers are forbidden");
        }
    }
    if let Some(typ_val) = header.get("typ") {
        if !typ_val.is_null() {
            let typ = typ_val.as_str().ok_or("invalid JWT typ header")?;
            if !typ.eq_ignore_ascii_case("JWT") && !typ.eq_ignore_ascii_case("application/jwt") {
                return Err("unsupported JWT typ header");
            }
        }
    }
    let alg = header
        .get("alg")
        .and_then(Value::as_str)
        .ok_or("missing JWT alg header")?;
    if !matches!(alg, "RS256" | "EdDSA") {
        return Err("unsupported or insecure JWT algorithm");
    }
    let kid = match header.get("kid") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if s.is_empty() || s.len() > 256 {
                return Err("invalid JWT kid header");
            }
            Some(s.clone())
        }
        Some(_) => return Err("invalid JWT kid header"),
    };
    Ok((alg.to_owned(), kid))
}

fn validate_aud_and_azp(
    claims: &Map<String, Value>,
    expected_client_id: &str,
) -> Result<(), &'static str> {
    let aud_val = claims.get("aud").ok_or("missing ID token aud claim")?;
    let mut multiple_aud = false;
    let aud_matches = match aud_val {
        Value::String(s) => s == expected_client_id,
        Value::Array(arr) => {
            if arr.is_empty() {
                return Err("ID token aud array must not be empty");
            }
            multiple_aud = arr.len() > 1;
            let mut found = false;
            for item in arr {
                let s = item.as_str().ok_or("ID token aud entries must be strings")?;
                if s == expected_client_id {
                    found = true;
                }
            }
            found
        }
        _ => return Err("invalid ID token aud claim"),
    };
    if !aud_matches {
        return Err("ID token aud does not match client_id");
    }
    match claims.get("azp") {
        Some(Value::String(azp)) => {
            if azp != expected_client_id {
                return Err("ID token azp does not match client_id");
            }
        }
        Some(Value::Null) | None => {
            if multiple_aud {
                return Err("ID token azp required when aud has multiple entries");
            }
        }
        Some(_) => return Err("invalid ID token azp claim"),
    }
    Ok(())
}

pub(crate) fn verify_id_token_at(
    id_token: &str,
    jwks: &Jwks,
    expected_issuer: &str,
    expected_client_id: &str,
    expected_nonce: &str,
    now_unix: i64,
) -> Result<VerifiedIdToken, &'static str> {
    if id_token.is_empty() || id_token.len() > MAX_JWT_BYTES {
        return Err("invalid ID token length");
    }
    if jwks.keys.is_empty() || jwks.keys.len() > MAX_JWKS_KEYS {
        return Err("invalid JWKS key set");
    }

    let mut parts = id_token.split('.');
    let header_b64 = parts.next().ok_or("malformed JWT")?;
    let payload_b64 = parts.next().ok_or("malformed JWT")?;
    let sig_b64 = parts.next().ok_or("malformed JWT")?;
    if parts.next().is_some()
        || header_b64.is_empty()
        || payload_b64.is_empty()
        || sig_b64.is_empty()
    {
        return Err("malformed JWT structure");
    }

    let header_bytes = URL_SAFE_NO_PAD
        .decode(header_b64.as_bytes())
        .map_err(|_| "invalid base64url JWT header")?;
    let (alg, kid) = parse_jwt_header(&header_bytes)?;

    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64.as_bytes())
        .map_err(|_| "invalid base64url JWT signature")?;
    let signing_input = format!("{header_b64}.{payload_b64}");

    let candidates: Vec<&Jwk> = match kid.as_deref() {
        Some(expected_kid) => {
            let matching: Vec<&Jwk> = jwks
                .keys
                .iter()
                .filter(|k| k.kid.as_deref() == Some(expected_kid) && jwk_is_compatible(k, &alg))
                .collect();
            if matching.is_empty() {
                return Err("no compatible JWK matching token kid");
            }
            matching
        }
        None => {
            let matching: Vec<&Jwk> = jwks
                .keys
                .iter()
                .filter(|k| jwk_is_compatible(k, &alg))
                .collect();
            if matching.is_empty() {
                return Err("no compatible JWK for token algorithm");
            }
            matching
        }
    };

    let mut verified = false;
    let mut last_err = "ID token signature verification failed";
    for jwk in candidates {
        match verify_with_jwk(jwk, &alg, signing_input.as_bytes(), &sig_bytes) {
            Ok(()) => {
                verified = true;
                break;
            }
            Err(err) => last_err = err,
        }
    }
    if !verified {
        return Err(last_err);
    }

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64.as_bytes())
        .map_err(|_| "invalid base64url JWT payload")?;
    let claims_val: Value =
        serde_json::from_slice(&payload_bytes).map_err(|_| "invalid JWT payload JSON")?;
    let claims = claims_val
        .as_object()
        .ok_or("JWT payload must be a JSON object")?;

    let iss = claims
        .get("iss")
        .and_then(Value::as_str)
        .ok_or("missing ID token iss claim")?;
    if iss != expected_issuer {
        return Err("ID token iss mismatch");
    }

    validate_aud_and_azp(claims, expected_client_id)?;

    let nonce = claims
        .get("nonce")
        .and_then(Value::as_str)
        .ok_or("missing ID token nonce claim")?;
    if !constant_time_eq(nonce.as_bytes(), expected_nonce.as_bytes()) {
        return Err("ID token nonce mismatch");
    }

    let exp = claims
        .get("exp")
        .and_then(Value::as_i64)
        .ok_or("missing or invalid ID token exp claim")?;
    if now_unix > exp.saturating_add(60) {
        return Err("ID token expired");
    }

    if let Some(nbf_val) = claims.get("nbf") {
        if !nbf_val.is_null() {
            let nbf = nbf_val
                .as_i64()
                .ok_or("invalid ID token nbf claim")?;
            if nbf > now_unix.saturating_add(60) {
                return Err("ID token not yet valid");
            }
        }
    }

    let iat = claims
        .get("iat")
        .and_then(Value::as_i64)
        .ok_or("missing or invalid ID token iat claim")?;
    if iat > now_unix.saturating_add(300) {
        return Err("ID token issued in the future");
    }

    let sub = claims
        .get("sub")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 256)
        .ok_or("missing or invalid ID token sub claim")?;

    if claims.get("email_verified").and_then(Value::as_bool) != Some(true) {
        return Err("ID token email_verified must be true");
    }
    let email_raw = claims
        .get("email")
        .and_then(Value::as_str)
        .ok_or("missing ID token email claim")?;
    let email = saas::validate_invite_email(email_raw).map_err(|_| "invalid ID token email")?;

    let replay_key = match claims.get("jti") {
        Some(Value::String(jti)) => {
            let trimmed = jti.trim();
            if trimmed.is_empty() || trimmed.len() > 256 {
                return Err("invalid ID token jti claim");
            }
            format!("jti:{}", sha256_hex(trimmed))
        }
        Some(Value::Null) | None => {
            format!("tok:{}", sha256_hex(&format!("{iss}|{sub}|{iat}|{nonce}")))
        }
        Some(_) => return Err("invalid ID token jti claim"),
    };

    Ok(VerifiedIdToken {
        subject: sub.to_owned(),
        email,
        replay_key,
        expires_at: exp,
    })
}

// ---------------------------------------------------------------------------
// HTTP Endpoints: /v1/sso/{team}/oidc/start & /v1/sso/{team}/oidc/callback
// ---------------------------------------------------------------------------

struct OidcTeamConfig {
    default_role: String,
    issuer: String,
    client_id: String,
    client_secret: Option<String>,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    redirect_uri: String,
}

async fn load_oidc_team_config(
    db: &sqlx::PgPool,
    team: Uuid,
) -> Result<OidcTeamConfig, ApiError> {
    let row = sqlx::query(
        "SELECT protocol, default_role, oidc_issuer, oidc_client_id, oidc_client_secret,
                oidc_authorization_endpoint, oidc_token_endpoint, oidc_jwks_uri, oidc_redirect_uri
         FROM enterprise_sso_configs
         WHERE team_id=$1",
    )
    .bind(team)
    .fetch_optional(db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "SSO not configured for team"))?;

    let protocol: String = row.get("protocol");
    if protocol != "oidc" {
        return Err(error(StatusCode::BAD_REQUEST, "team SSO protocol is not oidc"));
    }

    let req_non_empty = |col: &str| -> Result<String, ApiError> {
        row.get::<Option<String>, _>(col)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| error(StatusCode::BAD_REQUEST, "native OIDC endpoints are not configured"))
    };

    Ok(OidcTeamConfig {
        default_role: row.get("default_role"),
        issuer: req_non_empty("oidc_issuer")?,
        client_id: req_non_empty("oidc_client_id")?,
        client_secret: row
            .get::<Option<String>, _>("oidc_client_secret")
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
        authorization_endpoint: req_non_empty("oidc_authorization_endpoint")?,
        token_endpoint: req_non_empty("oidc_token_endpoint")?,
        jwks_uri: req_non_empty("oidc_jwks_uri")?,
        redirect_uri: req_non_empty("oidc_redirect_uri")?,
    })
}

#[derive(Deserialize, Default)]
pub struct OidcStartBody {
    #[serde(default)]
    redirect_uri: Option<String>,
}

pub async fn start(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    body: Option<Json<OidcStartBody>>,
) -> Result<Json<Value>, ApiError> {
    enterprise::check_team_ip_policy(&state.db, team, &headers, peer).await?;
    let cfg = load_oidc_team_config(&state.db, team).await?;

    if let Some(requested) = body.as_ref().and_then(|b| b.redirect_uri.as_deref()) {
        if requested.trim() != cfg.redirect_uri {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "redirect_uri does not match configured OIDC redirect_uri",
            ));
        }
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
            "verified organization domain required for OIDC SSO",
        ));
    }

    let allow_loopback = allow_insecure_oidc_loopback();
    validate_oidc_url_with_loopback(&cfg.issuer, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let mut auth_url = validate_oidc_url_with_loopback(&cfg.authorization_endpoint, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    validate_oidc_url_with_loopback(&cfg.token_endpoint, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    validate_oidc_url_with_loopback(&cfg.jwks_uri, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    validate_redirect_uri_with_loopback(&cfg.redirect_uri, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;

    let oidc_state = random_base64url_32();
    let nonce = random_base64url_32();
    let code_verifier = random_base64url_32();
    let code_challenge = pkce_s256(&code_verifier);

    sqlx::query("DELETE FROM sso_oidc_states WHERE expires_at <= now()")
        .execute(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    let expires_at: String = sqlx::query_scalar(
        "INSERT INTO sso_oidc_states(state, team_id, code_verifier, nonce, redirect_uri, expires_at)
         VALUES($1, $2, $3, $4, $5, now() + interval '10 minutes')
         RETURNING to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .bind(&oidc_state)
    .bind(team)
    .bind(&code_verifier)
    .bind(&nonce)
    .bind(&cfg.redirect_uri)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    auth_url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", cfg.client_id.as_str()),
        ("redirect_uri", cfg.redirect_uri.as_str()),
        ("scope", "openid email profile"),
        ("state", oidc_state.as_str()),
        ("nonce", nonce.as_str()),
        ("code_challenge", code_challenge.as_str()),
        ("code_challenge_method", "S256"),
    ]);

    Ok(Json(json!({
        "authorization_url": auth_url.to_string(),
        "state": oidc_state,
        "code_challenge_method": "S256",
        "expires_at": expires_at,
    })))
}

#[derive(Deserialize)]
pub struct OidcCallbackBody {
    code: String,
    state: String,
    #[serde(default)]
    device_name: Option<String>,
}

#[derive(Deserialize)]
pub struct OidcCallbackQuery {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    device_name: Option<String>,
}

pub async fn callback_post(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<OidcCallbackBody>,
) -> Result<Json<Value>, ApiError> {
    enterprise::check_team_ip_policy(&state.db, team, &headers, peer).await?;
    finish_oidc_callback(
        state,
        peer,
        headers,
        team,
        body.code,
        body.state,
        body.device_name,
    )
    .await
}

pub async fn callback_get(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Query(query): Query<OidcCallbackQuery>,
) -> Result<Json<Value>, ApiError> {
    enterprise::check_team_ip_policy(&state.db, team, &headers, peer).await?;
    if query.error.is_some() {
        return Err(error(StatusCode::UNAUTHORIZED, "OIDC provider denied authorization"));
    }
    let code = query
        .code
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "missing OIDC authorization code"))?;
    let oidc_state = query
        .state
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "missing OIDC state"))?;
    finish_oidc_callback(
        state,
        peer,
        headers,
        team,
        code,
        oidc_state,
        query.device_name,
    )
    .await
}

async fn finish_oidc_callback(
    state: AppState,
    peer: Option<std::net::SocketAddr>,
    headers: HeaderMap,
    team: Uuid,
    raw_code: String,
    raw_state: String,
    device_name: Option<String>,
) -> Result<Json<Value>, ApiError> {

    let code = raw_code.trim();
    let oidc_state = raw_state.trim();
    if code.is_empty()
        || code.len() > 4096
        || code.chars().any(char::is_control)
        || oidc_state.is_empty()
        || oidc_state.len() > 512
        || oidc_state.chars().any(char::is_control)
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid OIDC callback parameters"));
    }
    if let Some(ref name) = device_name {
        if !crate::security::valid_name(name) {
            return Err(error(StatusCode::BAD_REQUEST, "invalid device name"));
        }
    }

    let cfg = load_oidc_team_config(&state.db, team).await?;
    let allow_loopback = allow_insecure_oidc_loopback();
    validate_oidc_url_with_loopback(&cfg.issuer, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let token_url = validate_oidc_url_with_loopback(&cfg.token_endpoint, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let jwks_url = validate_oidc_url_with_loopback(&cfg.jwks_uri, allow_loopback)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;

    let consumed = sqlx::query(
        "DELETE FROM sso_oidc_states
         WHERE state=$1 AND team_id=$2 AND expires_at > now()
         RETURNING code_verifier, nonce, redirect_uri",
    )
    .bind(oidc_state)
    .bind(team)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid or expired OIDC state"))?;

    let code_verifier: String = consumed.get("code_verifier");
    let expected_nonce: String = consumed.get("nonce");
    let redirect_uri: String = consumed.get("redirect_uri");

    let token_client = ssrf_safe_client(&token_url).await?;
    let mut form_pairs = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect_uri.as_str()),
        ("client_id", cfg.client_id.as_str()),
        ("code_verifier", code_verifier.as_str()),
    ];
    if let Some(ref secret) = cfg.client_secret {
        form_pairs.push(("client_secret", secret.as_str()));
    }
    let form_body = encode_form_pairs(&form_pairs);

    let token_resp = token_client
        .post(token_url)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ACCEPT, "application/json")
        .body(form_body)
        .send()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "OIDC token endpoint unavailable"))?;
    if token_resp.status().is_redirection() {
        return Err(error(StatusCode::BAD_GATEWAY, "OIDC token endpoint redirects are blocked"));
    }
    if token_resp.status().is_client_error() {
        return Err(error(StatusCode::UNAUTHORIZED, "OIDC authorization code rejected"));
    }
    if !token_resp.status().is_success() {
        return Err(error(StatusCode::BAD_GATEWAY, "OIDC token endpoint failed"));
    }
    let token_bytes = read_bounded_body(token_resp).await?;
    let token_json: Value = serde_json::from_slice(&token_bytes)
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "invalid OIDC token response"))?;
    let id_token = token_json
        .get("id_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "OIDC response missing id_token"))?;

    let jwks_client = ssrf_safe_client(&jwks_url).await?;
    let jwks_resp = jwks_client
        .get(jwks_url)
        .header(header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "OIDC JWKS endpoint unavailable"))?;
    if jwks_resp.status().is_redirection() || !jwks_resp.status().is_success() {
        return Err(error(StatusCode::BAD_GATEWAY, "OIDC JWKS request failed"));
    }
    let jwks_bytes = read_bounded_body(jwks_resp).await?;
    let jwks: Jwks = serde_json::from_slice(&jwks_bytes)
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "invalid OIDC JWKS payload"))?;

    let verified = verify_id_token_at(
        id_token,
        &jwks,
        &cfg.issuer,
        &cfg.client_id,
        &expected_nonce,
        unix_now_i64(),
    )
    .map_err(|msg| error(StatusCode::UNAUTHORIZED, msg))?;

    let email_domain = verified.email.split_once('@').map(|(_, d)| d).unwrap_or("");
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

    let assertion_id = format!("oidc:{team}:{}", verified.replay_key);
    let replay_ok = sqlx::query(
        "INSERT INTO enterprise_sso_nonces(assertion_id, team_id, expires_at)
         VALUES($1, $2, to_timestamp($3)) ON CONFLICT DO NOTHING",
    )
    .bind(&assertion_id)
    .bind(team)
    .bind(verified.expires_at.saturating_add(300) as f64)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if replay_ok.rows_affected() == 0 {
        return Err(error(StatusCode::UNAUTHORIZED, "replayed OIDC ID token"));
    }

    let account_id: Uuid = sqlx::query_scalar(
        "INSERT INTO accounts(id, email, email_verified_at) VALUES($1, $2, now())
         ON CONFLICT(email) DO UPDATE SET email_verified_at=COALESCE(accounts.email_verified_at, now())
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(&verified.email)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    let member_row = sqlx::query(
        "INSERT INTO team_members(team_id, account_id, role)
         VALUES($1, $2, $3)
         ON CONFLICT (team_id, account_id) DO UPDATE SET team_id = team_members.team_id
         RETURNING role, disabled_at IS NOT NULL AS disabled",
    )
    .bind(team)
    .bind(account_id)
    .bind(&cfg.default_role)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    let disabled: bool = member_row.get("disabled");
    if disabled {
        return Err(error(
            StatusCode::FORBIDDEN,
            "account deprovisioned in this organization",
        ));
    }
    let role: String = member_row.get("role");

    let token = random_hex_32();
    let token_hash = sha256_hex(&token);
    let dev_name = device_name
        .as_deref()
        .filter(|n| crate::security::valid_name(n))
        .unwrap_or("XCast SSO");
    sqlx::query("INSERT INTO api_tokens(token_hash, account_id, device_name) VALUES($1, $2, $3)")
        .bind(&token_hash)
        .bind(account_id)
        .bind(dev_name)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    enterprise::append_audit_event(
        &mut tx,
        team,
        Some(account_id),
        "sso",
        "sso.oidc_login",
        Some(&verified.email),
        "success",
        enterprise::extract_client_ip(&headers, peer)
            .map(|ip| ip.to_string())
            .as_deref(),
        json!({ "issuer": cfg.issuer, "sub": verified.subject }),
    )
    .await?;

    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    Ok(Json(json!({
        "token": token,
        "account_id": account_id,
        "email": verified.email,
        "team_id": team,
        "role": role,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use hmac::{Hmac, Mac};

    const TEST_RSA2048_N: &str = "srDvXbpZR-hQBtng6xcwihRKHbNJSv2Rc3QpA_2NS4v-XjBbBTyq6qsOjFNpEuLmzkvk7mt4fNfDFefWnfuJzP-QgZpJioKuUXC3oot3HKpukrlDho-8hHaR1z6DyEICl0Xldg6ZgTd_6Ep8I2XBX0PAm5s79ZC8l1qg339M3PnX-k1t9KyVJHHJIaTNkzeCSer0hj6aez5y9IFVIWqKiMVK3SEUq9MU6u-DifDC-GbwtM1xc3EZUwLuPNWh_URO6iPYIGd5baGlnyRkrBK1UttszO6WnIFt5k3wf7HIQxv0Oo-KQXGRAQTsDwCslIcFI9t25G04E18CmVSZ0d6m1w";
    const TEST_RSA2048_E: &str = "AQAB";
    const TEST_RSA2048_D: &str = "OzJQaf2E_ERi1pIxZ9BL3UJxdztgyX4NRHEz8UV7HI7pGqzsSmTZvloivKwZQA95JNiRo8ZoqPsVftlKCRY-hXIYnkbNnBxEwWgU_b00HYP8k5DaZOaTLlLVZ7gnEh2EHDckmCKoCd2n-v1J-LQKBpQ8Z5BaobRsNbvpVYEnpoB0oBscYWJIjZ4uCXeksSV5gPM-44wn-UErPhG0_aV4zNmcsYsdHhHeN56hRGXcJA7YejoQOWfFRbhXDT2pof9nxEYepDuO7H2OkX-oZFtmX3jH7kjX1vONOzitE3wUvl39kGvh7-JAMvnzJpnOrYtkc2d2BaaednnkmpFMsz8DuQ";
    const OPENSSL_RSA2048_TOKEN: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6Im9wZW5zc2wtcnNhLTEiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL2lkcC5hY21lLmV4YW1wbGUiLCJzdWIiOiJ1c2VyLW9wZW5zc2wtMSIsImF1ZCI6InhjYXN0LWNsaWVudC0xIiwibm9uY2UiOiJub25jZS1vcGVuc3NsLTEyMzQiLCJpYXQiOjE3MDAwMDAwMDAsImV4cCI6MTcwMDAwMDYwMCwiZW1haWwiOiJhbGljZUBhY21lLmV4YW1wbGUiLCJlbWFpbF92ZXJpZmllZCI6dHJ1ZSwianRpIjoianRpLW9wZW5zc2wtMSJ9.dkqYa4j6-xM6ZzoHz_sB1_uT1QxSKcmWj3FLYRAC1GWZq-2UaUeS579k7z_t3mgkk1J3k-la_PEHQp9XLITW7j_d9Kw8jczR-856J-UyKs9k9WmI8-Zn0jPnKUzyACLGMfm0kyNGC3oCD9I0st60AFFJszcwDwV5M0YyZOkepH8C3nZ5wMiRk3eNQ_-BC78-x0KBHGRTfmw_ERl7ZiLme3DQVwhVxU_Ncuczx1Psxe2lMYTGHQJ4E6xPQjxFY0ZO9U2Hy9Oih0Uk94gq0EVleW67G8AQFecY8aO_rYilsYVAauUXLHzXqAjij4SQX_MrQIue8XRSxsVVw97Q8GjpQA";

    const TEST_RSA1024_N: &str = "mY3-hatNgnBqAJARxYM76_-aLS9kVSKxB7XETocKm6NJsLSN6FQaUiDDyADVoQw3Uxy6M8yFo6bLXYBvd-OAMxb-3hR1C9melE5GRq5P8whPURllTsqcPx4mHXY25-TGSvz09qLzfck0qtKm9OkT3xMmq8ZAmicG5hX2ilBvLjs";
    const TEST_RSA1024_D: &str = "fDyGUV_ntkF9gjcOKd-j-60x8J0HcFpBIRvPWDmqO4JBfNaYegCRyyD3RjpmnYZkvLnhbUdsWJv6rgvcJAPNFEgOHC4yf1ctCtSzLryNWMZcZv2Q2L1VWfWVedSQ1bnnQ4jhwfv5VpFgemAhDsEDAs3K7x9znTmcxBTWcdri5AE";

    fn ed25519_jwk(kid: &str, key: &SigningKey) -> Jwk {
        Jwk {
            kty: "OKP".into(),
            crv: Some("Ed25519".into()),
            x: Some(URL_SAFE_NO_PAD.encode(key.verifying_key().to_bytes())),
            n: None,
            e: None,
            kid: Some(kid.into()),
            use_: Some("sig".into()),
            key_ops: Some(vec!["verify".into()]),
            alg: Some("EdDSA".into()),
        }
    }

    fn rsa_jwk(kid: &str, n_b64: &str, e_b64: &str) -> Jwk {
        Jwk {
            kty: "RSA".into(),
            crv: None,
            x: None,
            n: Some(n_b64.into()),
            e: Some(e_b64.into()),
            kid: Some(kid.into()),
            use_: Some("sig".into()),
            key_ops: Some(vec!["verify".into()]),
            alg: Some("RS256".into()),
        }
    }

    fn sign_eddsa_jwt(header: Value, payload: Value, key: &SigningKey) -> String {
        let h_b64 = URL_SAFE_NO_PAD.encode(header.to_string().as_bytes());
        let p_b64 = URL_SAFE_NO_PAD.encode(payload.to_string().as_bytes());
        let signing_input = format!("{h_b64}.{p_b64}");
        let sig = key.sign(signing_input.as_bytes());
        format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    }

    fn sign_rs256_raw_em(em: &[u8], n_b64: &str, d_b64: &str) -> Vec<u8> {
        let n = URL_SAFE_NO_PAD.decode(n_b64.as_bytes()).unwrap();
        let d = URL_SAFE_NO_PAD.decode(d_b64.as_bytes()).unwrap();
        mod_pow_be(em, &d, &n).unwrap()
    }

    fn sign_rs256_jwt(header: Value, payload: Value, n_b64: &str, d_b64: &str) -> String {
        let h_b64 = URL_SAFE_NO_PAD.encode(header.to_string().as_bytes());
        let p_b64 = URL_SAFE_NO_PAD.encode(payload.to_string().as_bytes());
        let signing_input = format!("{h_b64}.{p_b64}");
        let n = URL_SAFE_NO_PAD.decode(n_b64.as_bytes()).unwrap();
        let k = n.len();
        let ps_len = k - 3 - SHA256_DER_PREFIX.len() - 32;
        let mut em = Vec::with_capacity(k);
        em.push(0x00);
        em.push(0x01);
        em.resize(2 + ps_len, 0xff);
        em.push(0x00);
        em.extend_from_slice(&SHA256_DER_PREFIX);
        em.extend_from_slice(&Sha256::digest(signing_input.as_bytes()));
        let sig = sign_rs256_raw_em(&em, n_b64, d_b64);
        format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(&sig))
    }

    fn flip_b64url_bit(part: &str) -> String {
        let mut bytes = URL_SAFE_NO_PAD.decode(part.as_bytes()).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0x01;
        URL_SAFE_NO_PAD.encode(bytes)
    }

    #[test]
    fn pkce_s256_matches_rfc7636_test_vector() {
        assert_eq!(
            pkce_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn eddsa_id_token_verification_and_security_rejections() {
        let signing_key = SigningKey::from_bytes(&[0x42u8; 32]);
        let jwks = Jwks {
            keys: vec![ed25519_jwk("ed-1", &signing_key)],
        };
        let now = 1_700_000_100i64;
        let base_header = json!({ "alg": "EdDSA", "kid": "ed-1", "typ": "JWT" });
        let base_payload = json!({
            "iss": "https://idp.acme.example",
            "sub": "sub-123",
            "aud": ["xcast-client", "other-client"],
            "azp": "xcast-client",
            "nonce": "nonce-abc",
            "iat": now - 10,
            "nbf": now - 10,
            "exp": now + 300,
            "email": "Alice@Acme.Example",
            "email_verified": true,
            "jti": "jti-1"
        });

        let valid = sign_eddsa_jwt(base_header.clone(), base_payload.clone(), &signing_key);
        let verified = verify_id_token_at(
            &valid,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "nonce-abc",
            now,
        )
        .unwrap();
        assert_eq!(verified.email, "alice@acme.example");
        assert_eq!(verified.subject, "sub-123");

        // Tampered payload
        let segs: Vec<&str> = valid.split('.').collect();
        let tampered_payload = format!("{}.{}.{}", segs[0], flip_b64url_bit(segs[1]), segs[2]);
        assert!(verify_id_token_at(
            &tampered_payload,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "nonce-abc",
            now,
        )
        .is_err());

        // Wrong kid
        let wrong_kid = sign_eddsa_jwt(
            json!({ "alg": "EdDSA", "kid": "unknown-kid" }),
            base_payload.clone(),
            &signing_key,
        );
        assert!(verify_id_token_at(
            &wrong_kid,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "nonce-abc",
            now,
        )
        .is_err());

        // Wrong nonce
        assert!(verify_id_token_at(
            &valid,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "wrong-nonce",
            now,
        )
        .is_err());

        // Expired exp (beyond +60s clock skew)
        let mut expired_payload = base_payload.clone();
        expired_payload["exp"] = json!(now - 61);
        let expired = sign_eddsa_jwt(base_header.clone(), expired_payload, &signing_key);
        assert!(verify_id_token_at(
            &expired,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "nonce-abc",
            now,
        )
        .is_err());

        // email_verified: false
        let mut unverified_payload = base_payload.clone();
        unverified_payload["email_verified"] = json!(false);
        let unverified = sign_eddsa_jwt(base_header.clone(), unverified_payload, &signing_key);
        assert!(verify_id_token_at(
            &unverified,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "nonce-abc",
            now,
        )
        .is_err());

        // alg: "none" rejected
        let alg_none = format!(
            "{}.{}.",
            URL_SAFE_NO_PAD.encode(json!({ "alg": "none" }).to_string().as_bytes()),
            URL_SAFE_NO_PAD.encode(base_payload.to_string().as_bytes()),
        );
        assert!(verify_id_token_at(
            &alg_none,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "nonce-abc",
            now,
        )
        .is_err());

        // HS256 key-confusion attack using public key bytes as HMAC secret
        let h_hs = URL_SAFE_NO_PAD.encode(json!({ "alg": "HS256", "kid": "ed-1" }).to_string().as_bytes());
        let p_hs = URL_SAFE_NO_PAD.encode(base_payload.to_string().as_bytes());
        let hs_input = format!("{h_hs}.{p_hs}");
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&signing_key.verifying_key().to_bytes()).unwrap();
        mac.update(hs_input.as_bytes());
        let hs_token = format!("{hs_input}.{}", URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()));
        assert!(verify_id_token_at(
            &hs_token,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "nonce-abc",
            now,
        )
        .is_err());

        // Critical header extension rejected
        let crit_tok = sign_eddsa_jwt(
            json!({ "alg": "EdDSA", "kid": "ed-1", "crit": ["x-unknown"] }),
            base_payload,
            &signing_key,
        );
        assert!(verify_id_token_at(
            &crit_tok,
            &jwks,
            "https://idp.acme.example",
            "xcast-client",
            "nonce-abc",
            now,
        )
        .is_err());
    }

    #[test]
    fn rs256_verification_checks_openssl_vector_tampering_key_size_and_padding() {
        let jwks = Jwks {
            keys: vec![rsa_jwk("openssl-rsa-1", TEST_RSA2048_N, TEST_RSA2048_E)],
        };
        let verified = verify_id_token_at(
            OPENSSL_RSA2048_TOKEN,
            &jwks,
            "https://idp.acme.example",
            "xcast-client-1",
            "nonce-openssl-1234",
            1_700_000_100,
        )
        .unwrap();
        assert_eq!(verified.email, "alice@acme.example");
        assert_eq!(verified.subject, "user-openssl-1");

        // 1-bit tampered payload fails
        let segs: Vec<&str> = OPENSSL_RSA2048_TOKEN.split('.').collect();
        let bad_payload = format!("{}.{}.{}", segs[0], flip_b64url_bit(segs[1]), segs[2]);
        assert!(verify_id_token_at(
            &bad_payload,
            &jwks,
            "https://idp.acme.example",
            "xcast-client-1",
            "nonce-openssl-1234",
            1_700_000_100,
        )
        .is_err());

        // 1-bit tampered signature fails
        let bad_sig = format!("{}.{}.{}", segs[0], segs[1], flip_b64url_bit(segs[2]));
        assert!(verify_id_token_at(
            &bad_sig,
            &jwks,
            "https://idp.acme.example",
            "xcast-client-1",
            "nonce-openssl-1234",
            1_700_000_100,
        )
        .is_err());

        // < 2048-bit key (1024-bit RSA) rejected even with mathematically valid signature
        let header_1024 = json!({ "alg": "RS256", "kid": "rsa-1024", "typ": "JWT" });
        let payload_1024 = json!({
            "iss": "https://idp.acme.example",
            "sub": "u1",
            "aud": "xcast-client-1",
            "nonce": "n1",
            "iat": 1_700_000_000i64,
            "exp": 1_700_000_600i64,
            "email": "alice@acme.example",
            "email_verified": true
        });
        let tok_1024 = sign_rs256_jwt(header_1024, payload_1024, TEST_RSA1024_N, TEST_RSA1024_D);
        let jwks_1024 = Jwks {
            keys: vec![rsa_jwk("rsa-1024", TEST_RSA1024_N, TEST_RSA2048_E)],
        };
        assert!(verify_id_token_at(
            &tok_1024,
            &jwks_1024,
            "https://idp.acme.example",
            "xcast-client-1",
            "n1",
            1_700_000_100,
        )
        .is_err());

        // Even, < 3, or > 64-bit exponent rejected directly
        let n2048 = URL_SAFE_NO_PAD.decode(TEST_RSA2048_N.as_bytes()).unwrap();
        let sig2048 = URL_SAFE_NO_PAD.decode(segs[2].as_bytes()).unwrap();
        let signing_input = format!("{}.{}", segs[0], segs[1]);
        assert!(verify_rs256(&n2048, &[2], signing_input.as_bytes(), &sig2048).is_err());
        assert!(verify_rs256(&n2048, &[1], signing_input.as_bytes(), &sig2048).is_err());
        assert!(verify_rs256(&n2048, &[1, 0, 0, 0, 0, 0, 0, 0, 1], signing_input.as_bytes(), &sig2048).is_err());

        // Malformed PKCS#1 padding: wrong block type (0x02), short PS with trailing bytes
        let digest = Sha256::digest(signing_input.as_bytes());
        let k = n2048.len();
        let ps_len = k - 3 - SHA256_DER_PREFIX.len() - 32;
        let mut wrong_bt = Vec::with_capacity(k);
        wrong_bt.push(0x00);
        wrong_bt.push(0x02);
        wrong_bt.resize(2 + ps_len, 0xff);
        wrong_bt.push(0x00);
        wrong_bt.extend_from_slice(&SHA256_DER_PREFIX);
        wrong_bt.extend_from_slice(&digest);
        let wrong_bt_sig = sign_rs256_raw_em(&wrong_bt, TEST_RSA2048_N, TEST_RSA2048_D);
        assert!(verify_rs256(&n2048, &[1, 0, 1], signing_input.as_bytes(), &wrong_bt_sig).is_err());

        let mut trailing_garbage = Vec::with_capacity(k);
        trailing_garbage.push(0x00);
        trailing_garbage.push(0x01);
        trailing_garbage.resize(2 + ps_len - 4, 0xff);
        trailing_garbage.push(0x00);
        trailing_garbage.extend_from_slice(&SHA256_DER_PREFIX);
        trailing_garbage.extend_from_slice(&digest);
        trailing_garbage.extend_from_slice(b"junk");
        let trailing_sig = sign_rs256_raw_em(&trailing_garbage, TEST_RSA2048_N, TEST_RSA2048_D);
        assert!(verify_rs256(&n2048, &[1, 0, 1], signing_input.as_bytes(), &trailing_sig).is_err());

        // Signature length != n.len() and sig >= n rejected
        assert!(verify_rs256(&n2048, &[1, 0, 1], signing_input.as_bytes(), &sig2048[..255]).is_err());
        assert!(verify_rs256(&n2048, &[1, 0, 1], signing_input.as_bytes(), &n2048).is_err());

        // Zero-padded < 2048-bit modulus rejected even if padded to 256 bytes
        let n1024 = URL_SAFE_NO_PAD.decode(TEST_RSA1024_N.as_bytes()).unwrap();
        let mut zero_padded_1024 = vec![0u8; 128];
        zero_padded_1024.extend_from_slice(&n1024);
        assert!(verify_rs256(&zero_padded_1024, &[1, 0, 1], signing_input.as_bytes(), &sig2048).is_err());

        // Short PS (< 8 bytes) rejected
        let mut short_ps = vec![0x00, 0x01, 0xff, 0xff, 0x00];
        short_ps.extend_from_slice(&SHA256_DER_PREFIX);
        short_ps.extend_from_slice(&digest);
        short_ps.resize(k, 0x00);
        let short_ps_sig = sign_rs256_raw_em(&short_ps, TEST_RSA2048_N, TEST_RSA2048_D);
        assert!(verify_rs256(&n2048, &[1, 0, 1], signing_input.as_bytes(), &short_ps_sig).is_err());
    }

    #[test]
    fn id_token_claims_and_jwk_matching_enforce_strict_oidc_rules() {
        let signing_key = SigningKey::from_bytes(&[0x55u8; 32]);
        let now = 1_700_000_100i64;
        let base_header = json!({ "alg": "EdDSA", "kid": "k1", "typ": "JWT" });
        let base_payload = json!({
            "iss": "https://idp.acme.example",
            "sub": "user-1",
            "aud": "client-1",
            "nonce": "nonce-1",
            "iat": now,
            "nbf": now,
            "exp": now + 300,
            "email": "bob@acme.example",
            "email_verified": true
        });
        let jwks = Jwks {
            keys: vec![ed25519_jwk("k1", &signing_key)],
        };

        // Multi-aud requires azp == client_id
        let mut multi_no_azp = base_payload.clone();
        multi_no_azp["aud"] = json!(["client-1", "client-2"]);
        let tok_no_azp = sign_eddsa_jwt(base_header.clone(), multi_no_azp.clone(), &signing_key);
        assert!(verify_id_token_at(&tok_no_azp, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_err());

        let mut multi_wrong_azp = multi_no_azp.clone();
        multi_wrong_azp["azp"] = json!("client-2");
        let tok_wrong_azp = sign_eddsa_jwt(base_header.clone(), multi_wrong_azp, &signing_key);
        assert!(verify_id_token_at(&tok_wrong_azp, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_err());

        // nbf in future (> +60s) and iat in future (> +300s) rejected
        let mut future_nbf = base_payload.clone();
        future_nbf["nbf"] = json!(now + 61);
        let tok_nbf = sign_eddsa_jwt(base_header.clone(), future_nbf, &signing_key);
        assert!(verify_id_token_at(&tok_nbf, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_err());

        let mut future_iat = base_payload.clone();
        future_iat["iat"] = json!(now + 301);
        let tok_iat = sign_eddsa_jwt(base_header.clone(), future_iat, &signing_key);
        assert!(verify_id_token_at(&tok_iat, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_err());

        // Empty sub rejected; missing jti produces deterministic fallback replay_key
        let mut empty_sub = base_payload.clone();
        empty_sub["sub"] = json!("   ");
        let tok_sub = sign_eddsa_jwt(base_header.clone(), empty_sub, &signing_key);
        assert!(verify_id_token_at(&tok_sub, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_err());

        // at+jwt typ rejected
        let at_tok = sign_eddsa_jwt(json!({ "alg": "EdDSA", "kid": "k1", "typ": "at+jwt" }), base_payload.clone(), &signing_key);
        assert!(verify_id_token_at(&at_tok, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_err());

        // crit: null and embedded key headers (jwk, jku, x5u, x5c) rejected; x5t / x5t#S256 allowed
        for bad_hdr in [
            json!({ "alg": "EdDSA", "kid": "k1", "crit": null }),
            json!({ "alg": "EdDSA", "kid": "k1", "jwk": { "kty": "OKP" } }),
            json!({ "alg": "EdDSA", "kid": "k1", "jku": "https://evil.example/jwks.json" }),
            json!({ "alg": "EdDSA", "kid": "k1", "x5u": "https://evil.example/cert.pem" }),
            json!({ "alg": "EdDSA", "kid": "k1", "x5c": ["AAAA"] }),
        ] {
            let tok = sign_eddsa_jwt(bad_hdr, base_payload.clone(), &signing_key);
            assert!(verify_id_token_at(&tok, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_err());
        }
        let x5t_tok = sign_eddsa_jwt(
            json!({ "alg": "EdDSA", "kid": "k1", "x5t": "thumb", "x5t#S256": "sha-thumb" }),
            base_payload.clone(),
            &signing_key,
        );
        assert!(verify_id_token_at(&x5t_tok, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_ok());

        // JWK with use="enc" rejected
        let mut enc_jwk = ed25519_jwk("k1", &signing_key);
        enc_jwk.use_ = Some("enc".into());
        let enc_jwks = Jwks { keys: vec![enc_jwk] };
        let valid_tok = sign_eddsa_jwt(base_header, base_payload, &signing_key);
        assert!(verify_id_token_at(&valid_tok, &enc_jwks, "https://idp.acme.example", "client-1", "nonce-1", now).is_err());

        let verified = verify_id_token_at(&valid_tok, &jwks, "https://idp.acme.example", "client-1", "nonce-1", now).unwrap();
        assert!(verified.replay_key.starts_with("tok:"));
    }

    #[test]
    fn ssrf_url_validation_blocks_private_and_loopback_unless_explicitly_enabled() {
        assert!(validate_oidc_url_with_loopback("https://idp.okta.com/oauth2/default/v1/token", false).is_ok());

        for bad in [
            "http://idp.okta.com/token",
            "http://127.0.0.1:8080/token",
            "http://[::1]:8080/token",
            "https://127.0.0.1/token",
            "https://[::1]/token",
            "https://localhost/token",
            "https://10.0.0.1/token",
            "https://172.16.0.5/token",
            "https://192.168.1.1/token",
            "https://192.88.99.1/token",
            "https://169.254.169.254/latest/meta-data/",
            "https://[::ffff:127.0.0.1]/token",
            "https://[fe80::1]/token",
            "https://[fc00::1]/token",
            "https://[2002:7f00:1::1]/token",
            "https://[2001::1]/token",
            "https://[2001:2::1]/token",
            "https://[2001:10::1]/token",
            "https://[2001:20::1]/token",
            "https://[3fff::1]/token",
            "https://metadata.google.internal/computeMetadata/v1/",
            "https://user:pass@idp.okta.com/token",
            "https://idp.okta.com/token#frag",
        ] {
            assert!(
                validate_oidc_url_with_loopback(bad, false).is_err(),
                "expected SSRF rejection for {bad}"
            );
        }

        // With XCAST_ALLOW_INSECURE_OIDC_LOOPBACK=1 semantics: loopback allowed, other private/http still blocked
        assert!(validate_oidc_url_with_loopback("http://127.0.0.1:9000/token", true).is_ok());
        assert!(validate_oidc_url_with_loopback("http://[::1]:9000/jwks", true).is_ok());
        assert!(validate_oidc_url_with_loopback("http://idp.okta.com/token", true).is_err());
        assert!(validate_oidc_url_with_loopback("http://169.254.169.254/token", true).is_err());
        assert!(validate_oidc_url_with_loopback("https://10.0.0.1/token", true).is_err());
    }

    #[test]
    fn redirect_uri_allows_rfc8252_native_loopback_and_app_schemes_without_relaxing_ssrf() {
        for allow in [false, true] {
            for ok in [
                "http://127.0.0.1:18443/callback",
                "http://[::1]:18443/callback",
                "xcast://oauth",
                "dev.xcast.xcast:/oauth",
                "https://app.acme.example/callback",
            ] {
                assert!(
                    validate_redirect_uri_with_loopback(ok, allow).is_ok(),
                    "expected valid redirect_uri {ok} (allow={allow})"
                );
            }
            for bad in [
                "http://127.0.0.1/callback",
                "http://127.0.0.1:0/callback",
                "http://127.0.0.1:18443/other",
                "http://127.0.0.1:18443/callback?x=1",
                "http://localhost:18443/callback",
                "http://169.254.169.254/callback",
                "http://10.0.0.1:18443/callback",
                "https://10.0.0.1/callback",
                "xcast://evil",
                "xcast://oauth?foo=bar",
                "xcast://oauth/extra",
                "javascript:alert(1)",
            ] {
                assert!(
                    validate_redirect_uri_with_loopback(bad, allow).is_err(),
                    "expected rejection for redirect_uri {bad} (allow={allow})"
                );
            }
        }
    }
}
