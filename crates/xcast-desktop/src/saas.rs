use crate::session;
use anyhow::{bail, Context, Result};
use reqwest::{blocking::Client, Url};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    time::Duration,
};

const MAX_AI_RESPONSE: usize = 2 * 1024 * 1024;

fn stream_sse<R: Read, F: FnMut(&str) -> Result<()>>(reader: R, mut on_chunk: F) -> Result<()> {
    let mut reader = reader;
    let mut line = String::new();
    let mut event_data = String::new();
    let mut answer_len = 0usize;
    loop {
        line.clear();
        if read_bounded_line(&mut reader, &mut line)? == 0 {
            break;
        }
        if line.len() > 262_144 {
            bail!("AI stream line too large");
        }
        if line.trim().is_empty() {
            if event_data == "[DONE]" {
                return Ok(());
            }
            if !event_data.is_empty() {
                let event: Value =
                    serde_json::from_str(&event_data).context("invalid AI stream event")?;
                if let Some(error) = event.get("error") {
                    bail!("AI provider error: {error}");
                }
                if let Some(chunk) = event["choices"][0]["delta"]["content"].as_str() {
                    answer_len += chunk.len();
                    if answer_len > MAX_AI_RESPONSE {
                        bail!("AI response exceeds 2 MiB");
                    }
                    on_chunk(chunk)?;
                }
                event_data.clear();
            }
        } else if let Some(data) = line.strip_prefix("data:") {
            if !event_data.is_empty() {
                event_data.push('\n');
            }
            if event_data.len() + data.trim().len() > MAX_AI_RESPONSE {
                bail!("AI stream event exceeds 2 MiB");
            }
            event_data.push_str(data.trim());
        }
    }
    if event_data == "[DONE]" {
        return Ok(());
    }
    if !event_data.is_empty() {
        let event: Value = serde_json::from_str(&event_data).context("invalid AI stream event")?;
        if let Some(error) = event.get("error") {
            bail!("AI provider error: {error}");
        }
        if let Some(chunk) = event["choices"][0]["delta"]["content"].as_str() {
            answer_len += chunk.len();
            if answer_len > MAX_AI_RESPONSE {
                bail!("AI response exceeds 2 MiB");
            }
            on_chunk(chunk)?;
        }
    }
    Ok(())
}

pub(crate) fn read_bounded_line<R: Read>(reader: &mut R, line: &mut String) -> Result<usize> {
    const MAX_LINE: usize = 262_144;
    let mut bytes = Vec::with_capacity(256);
    loop {
        let mut byte = [0u8; 1];
        let count = reader.read(&mut byte)?;
        if count == 0 {
            break;
        }
        if bytes.len() == MAX_LINE {
            bail!("AI stream line too large");
        }
        bytes.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
    }
    *line = String::from_utf8(bytes).context("AI stream is not UTF-8")?;
    Ok(line.len())
}

pub(crate) fn base_url() -> Result<Url> {
    let url = Url::parse(&crate::cloud::setting("XCAST_SYNC_URL")?)?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "https"
        && !(url.scheme() == "http" && matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]"))
    {
        bail!("SaaS URL must use HTTPS, or HTTP on localhost");
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("SaaS URL must not contain credentials, query or fragment");
    }
    Ok(url)
}

pub(crate) fn endpoint(base: &Url, segments: &[&str]) -> Result<Url> {
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|_| anyhow::anyhow!("invalid SaaS URL"))?
        .pop_if_empty()
        .extend(segments);
    Ok(url)
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

pub(crate) fn token(base: &Url) -> Result<String> {
    match session::load(base) {
        Ok(token) => Ok(token),
        Err(error) if session::is_not_found(&error) => std::env::var("XCAST_SYNC_TOKEN")
            .context("SaaS login required (run `xcast-desktop login EMAIL`)")
            .map_err(|_| error),
        Err(error) => Err(error),
    }
}

fn redact_sensitive(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for (key, child) in object.iter_mut() {
                let normalized = key.to_ascii_lowercase().replace('-', "_");
                if matches!(
                    normalized.as_str(),
                    "token"
                        | "access_token"
                        | "accesstoken"
                        | "refresh_token"
                        | "refreshtoken"
                        | "id_token"
                        | "idtoken"
                        | "bearer_token"
                        | "bearertoken"
                        | "authorization"
                ) {
                    *child = Value::String("[REDACTED]".to_owned());
                } else {
                    redact_sensitive(child);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_sensitive),
        _ => {}
    }
}

fn normalize_totp_code(totp_code: Option<&str>) -> Option<&str> {
    totp_code.map(str::trim).filter(|s| !s.is_empty())
}

enum EnterprisePolicySync {
    Managed(xcast_core::enterprise_policy::EnterprisePolicy),
    Unmanaged,
    Unsupported,
}

fn fetch_enterprise_policy_for_login(base: &Url, auth_token: &str) -> Result<EnterprisePolicySync> {
    let response = client()?
        .get(endpoint(base, &["v1", "enterprise", "policy"])?)
        .bearer_auth(auth_token)
        .send()
        .context("failed to fetch organization enterprise policy")?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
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
        let policy: xcast_core::enterprise_policy::EnterprisePolicy =
            serde_json::from_value(raw_policy).context("invalid enterprise policy payload")?;
        policy.validate()?;
        Ok(EnterprisePolicySync::Managed(policy))
    } else {
        Ok(EnterprisePolicySync::Unmanaged)
    }
}

fn revoke_login_token_best_effort(base: &Url, auth_token: &str) {
    if let (Ok(client), Ok(url)) = (client(), endpoint(base, &["v1", "tokens", "current"])) {
        let _ = client.delete(url).bearer_auth(auth_token).send();
    }
}

fn login_with_base_and_store<F>(
    base: &Url,
    email: &str,
    password: &str,
    totp_code: Option<&str>,
    policy_cache_path: &std::path::Path,
    store_session: F,
) -> Result<()>
where
    F: FnOnce(&Url, &str) -> Result<()>,
{
    if email.trim().is_empty() || password.is_empty() {
        bail!("email and password are required");
    }
    let mut payload = json!({"email": email, "password": password});
    if let Some(code) = normalize_totp_code(totp_code) {
        payload["totp_code"] = Value::String(code.to_owned());
    }
    let value: Value = client()?
        .post(endpoint(base, &["v1", "login"])?)
        .json(&payload)
        .send()?
        .error_for_status()
        .context("login failed")?
        .json()?;
    let issued = value["token"]
        .as_str()
        .context("login response has no token")?;
    finalize_login_token_with_store(base, issued, policy_cache_path, store_session)
}

fn finalize_login_token_with_store<F>(
    base: &Url,
    issued: &str,
    policy_cache_path: &std::path::Path,
    store_session: F,
) -> Result<()>
where
    F: FnOnce(&Url, &str) -> Result<()>,
{
    let policy_sync = match fetch_enterprise_policy_for_login(base, issued) {
        Ok(sync) => sync,
        Err(err) => {
            revoke_login_token_best_effort(base, issued);
            return Err(err);
        }
    };
    match policy_sync {
        EnterprisePolicySync::Managed(policy) => {
            if let Err(err) = xcast_core::enterprise_policy::save_cached_policy_at(
                policy_cache_path,
                &policy,
                xcast_core::enterprise_policy::unix_now(),
            ) {
                revoke_login_token_best_effort(base, issued);
                return Err(err).context("failed to persist organization enterprise policy");
            }
            if let Err(err) = store_session(base, issued) {
                revoke_login_token_best_effort(base, issued);
                return Err(err);
            }
        }
        EnterprisePolicySync::Unmanaged => {
            if let Err(err) = store_session(base, issued) {
                revoke_login_token_best_effort(base, issued);
                return Err(err);
            }
            xcast_core::enterprise_policy::clear_cached_policy_at(policy_cache_path)
                .context("failed to clear stale enterprise policy cache")?;
        }
        EnterprisePolicySync::Unsupported => {
            if let Err(err) = store_session(base, issued) {
                revoke_login_token_best_effort(base, issued);
                return Err(err);
            }
        }
    }
    Ok(())
}

fn default_sso_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 64 && !s.chars().any(char::is_control))
        .unwrap_or_else(|| "XCast Desktop".to_owned())
}

fn exchange_sso_token(
    base: &Url,
    team_uuid: &str,
    tail: &[&str],
    code: &str,
    state: &str,
    label: &str,
) -> Result<String> {
    let mut path = Vec::with_capacity(3 + tail.len());
    path.extend_from_slice(&["v1", "sso", team_uuid]);
    path.extend_from_slice(tail);
    let callback_resp: Value = client()?
        .post(endpoint(base, &path)?)
        .json(&json!({
            "code": code,
            "state": state,
            "device_name": default_sso_device_name(),
        }))
        .send()?
        .error_for_status()
        .with_context(|| format!("{label} SSO callback rejected"))?
        .json()?;
    callback_resp["token"]
        .as_str()
        .map(str::to_owned)
        .with_context(|| format!("{label} callback response has no token"))
}

pub(crate) fn login_with_oidc_using<A, F>(
    base: &Url,
    team_id: &str,
    redirect_uri: Option<&str>,
    policy_cache_path: &std::path::Path,
    authorize_fn: A,
    store_session: F,
) -> Result<()>
where
    A: FnOnce(&str, &str) -> Result<String>,
    F: FnOnce(&Url, &str) -> Result<()>,
{
    let team_uuid = uuid::Uuid::parse_str(team_id.trim())
        .context("Team ID must be a valid UUID")?
        .to_string();
    let start_payload = match redirect_uri.map(str::trim).filter(|s| !s.is_empty()) {
        Some(uri) => json!({ "redirect_uri": uri }),
        None => json!({}),
    };
    let start_resp: Value = client()?
        .post(endpoint(base, &["v1", "sso", &team_uuid, "oidc", "start"])?)
        .json(&start_payload)
        .send()?
        .error_for_status()
        .context("failed to initiate OIDC SSO login")?
        .json()?;
    let auth_url = start_resp["authorization_url"]
        .as_str()
        .context("OIDC start response missing authorization_url")?;
    let state = start_resp["state"]
        .as_str()
        .context("OIDC start response missing state")?;
    let code = authorize_fn(auth_url, state)?;
    let issued = exchange_sso_token(
        base,
        &team_uuid,
        &["oidc", "callback"],
        &code,
        state,
        "OIDC",
    )?;
    finalize_login_token_with_store(base, &issued, policy_cache_path, store_session)
}

pub(crate) fn login_with_saml_using<A, F>(
    base: &Url,
    team_id: &str,
    redirect_uri: Option<&str>,
    policy_cache_path: &std::path::Path,
    authorize_fn: A,
    store_session: F,
) -> Result<()>
where
    A: FnOnce(&str, &str, &str, Option<std::net::TcpListener>) -> Result<String>,
    F: FnOnce(&Url, &str) -> Result<()>,
{
    let team_uuid = uuid::Uuid::parse_str(team_id.trim())
        .context("Team ID must be a valid UUID")?
        .to_string();
    let (effective_redirect, reserved) =
        match redirect_uri.map(str::trim).filter(|s| !s.is_empty()) {
            Some(uri) => (uri.to_owned(), None),
            None => {
                let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                    .context("failed to bind SAML callback listener")?;
                let uri = format!("http://{}/callback", listener.local_addr()?);
                (uri, Some(listener))
            }
        };
    let start_resp: Value = client()?
        .post(endpoint(base, &["v1", "sso", &team_uuid, "saml", "start"])?)
        .json(&json!({ "redirect_uri": effective_redirect }))
        .send()?
        .error_for_status()
        .context("failed to initiate SAML SSO login")?
        .json()?;
    let auth_url = start_resp["authorization_url"]
        .as_str()
        .context("SAML start response missing authorization_url")?;
    let state = start_resp["state"]
        .as_str()
        .context("SAML start response missing state")?;
    let code = authorize_fn(auth_url, &effective_redirect, state, reserved)?;
    let issued = exchange_sso_token(
        base,
        &team_uuid,
        &["saml", "exchange"],
        &code,
        state,
        "SAML",
    )?;
    finalize_login_token_with_store(base, &issued, policy_cache_path, store_session)
}

pub fn login_with_oidc(team_id: &str, redirect_uri: Option<&str>) -> Result<()> {
    let base = base_url()?;
    let cache_path = xcast_core::enterprise_policy::default_policy_cache_path();
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    login_with_oidc_using(
        &base,
        team_id,
        redirect_uri,
        &cache_path,
        |auth_url, state| crate::oauth::authorize_server_oidc(auth_url, state, &cancelled),
        session::store,
    )
}

pub fn login_with_saml(team_id: &str, redirect_uri: Option<&str>) -> Result<()> {
    let base = base_url()?;
    let cache_path = xcast_core::enterprise_policy::default_policy_cache_path();
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    login_with_saml_using(
        &base,
        team_id,
        redirect_uri,
        &cache_path,
        |auth_url, redirect, state, reserved| {
            crate::oauth::authorize_server_saml(auth_url, redirect, state, reserved, &cancelled)
        },
        session::store,
    )
}

fn env_sso_redirect_uri() -> Option<String> {
    std::env::var("XCAST_SSO_REDIRECT_URI")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub fn sso_login(team_id: &str) -> Result<()> {
    login_with_oidc(team_id, env_sso_redirect_uri().as_deref())?;
    println!("Logged in via SSO successfully");
    Ok(())
}

pub fn saml_login(team_id: &str) -> Result<()> {
    login_with_saml(team_id, env_sso_redirect_uri().as_deref())?;
    println!("Logged in via SAML SSO successfully");
    Ok(())
}

pub fn login(email: &str) -> Result<()> {
    let _ = base_url()?;
    let mut password = String::new();
    std::io::stdin().read_to_string(&mut password)?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.is_empty() {
        bail!("password must be supplied on stdin");
    }
    let totp = std::env::var("XCAST_TOTP_CODE").ok();
    login_with_password_and_totp(email, password, normalize_totp_code(totp.as_deref()))?;
    println!("Logged in successfully");
    Ok(())
}

#[allow(dead_code)]
pub fn login_with_password(email: &str, password: &str) -> Result<()> {
    login_with_password_and_totp(email, password, None)
}

pub fn login_with_password_and_totp(
    email: &str,
    password: &str,
    totp_code: Option<&str>,
) -> Result<()> {
    let base = base_url()?;
    let cache_path = xcast_core::enterprise_policy::default_policy_cache_path();
    login_with_base_and_store(
        &base,
        email,
        password,
        totp_code,
        &cache_path,
        session::store,
    )
}

pub fn post_json_body(segments: &[&str], body: Value) -> Result<Value> {
    let mut value = post_json_body_raw(segments, body)?;
    redact_sensitive(&mut value);
    Ok(value)
}

pub fn post_json_body_raw(segments: &[&str], body: Value) -> Result<Value> {
    let base = base_url()?;
    let response = client()?
        .post(endpoint(&base, segments)?)
        .bearer_auth(token(&base)?)
        .json(&body)
        .send()?
        .error_for_status()?;
    Ok(response.json().unwrap_or_else(|_| json!({})))
}
pub fn auth_post_json(segments: &[&str], body: Value) -> Result<Value> {
    let response = client()?
        .post(endpoint(&base_url()?, segments)?)
        .json(&body)
        .send()?
        .error_for_status()?;
    Ok(response.json().unwrap_or_else(|_| json!({})))
}
pub fn mutate_json(
    method: reqwest::Method,
    segments: &[&str],
    body: Option<Value>,
) -> Result<Value> {
    let base = base_url()?;
    let mut request = client()?
        .request(method, endpoint(&base, segments)?)
        .bearer_auth(token(&base)?);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send()?.error_for_status()?;
    Ok(response.json().unwrap_or_else(|_| json!({})))
}

fn read_password(label: &str) -> Result<String> {
    let mut value = String::new();
    std::io::stdin().read_to_string(&mut value)?;
    let value = value.trim_end_matches(['\r', '\n']).to_owned();
    if value.is_empty() {
        bail!("{label} must be supplied on stdin");
    }
    Ok(value)
}

fn public_post(path: &[&str], body: Value) -> Result<()> {
    let response = client()?
        .post(endpoint(&base_url()?, path)?)
        .json(&body)
        .send()?
        .error_for_status()?;
    let mut value: Value = response.json()?;
    redact_sensitive(&mut value);
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

pub fn get_public_text(segments: &[&str]) -> Result<String> {
    let response = client()?
        .get(endpoint(&base_url()?, segments)?)
        .send()?
        .error_for_status()?;
    Ok(response.text()?)
}

pub fn register(email: &str) -> Result<()> {
    public_post(
        &["v1", "auth", "register"],
        json!({"email": email, "password": read_password("password")?}),
    )
}

pub fn verify_email(token: &str) -> Result<()> {
    let mut url = endpoint(&base_url()?, &["v1", "auth", "verify"])?;
    url.query_pairs_mut().append_pair("token", token);
    let mut value: Value = client()?.get(url).send()?.error_for_status()?.json()?;
    redact_sensitive(&mut value);
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

pub fn verify_email_stdin() -> Result<()> {
    let token = read_password("verification token")?;
    verify_email(&token)
}

pub fn forgot_password(email: &str) -> Result<()> {
    public_post(&["v1", "auth", "forgot-password"], json!({"email": email}))
}

pub fn reset_password(token: &str) -> Result<()> {
    public_post(
        &["v1", "auth", "reset-password"],
        json!({"token": token, "password": read_password("new password")?}),
    )
}

pub fn reset_password_stdin() -> Result<()> {
    let token = read_password("reset token")?;
    reset_password(&token)
}

fn logout_with_handlers<FRevoke, FClear>(
    store: &xcast_core::Store,
    policy_cache_path: &std::path::Path,
    revoke_remote: FRevoke,
    clear_session: FClear,
) -> Result<()>
where
    FRevoke: FnOnce() -> Result<Value>,
    FClear: FnOnce() -> Result<()>,
{
    store.set_sync_enabled(false)?;
    let remote = revoke_remote();
    clear_session()?;
    let _ = xcast_core::enterprise_policy::clear_cached_policy_at(policy_cache_path);
    if remote.is_err() {
        bail!("Logged out locally; remote session revocation failed. Revoke it from another signed-in device. Environment tokens must also be unset.");
    }
    println!("Logged out; current server session revoked. Unset XCAST_SYNC_TOKEN if configured.");
    Ok(())
}

pub fn logout(store: &xcast_core::Store) -> Result<()> {
    let cache_path = xcast_core::enterprise_policy::default_policy_cache_path();
    logout_with_handlers(
        store,
        &cache_path,
        || mutate_json(reqwest::Method::DELETE, &["v1", "tokens", "current"], None),
        session::clear,
    )
}

pub fn get(segments: &[&str]) -> Result<()> {
    let value = get_json(segments)?;
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

/// Fetches a SaaS resource for launcher views with credentials redacted.
pub fn get_json(segments: &[&str]) -> Result<Value> {
    let base = base_url()?;
    get_json_with(&base, &token(&base)?, segments)
}

pub(crate) fn get_json_with(base: &Url, token: &str, segments: &[&str]) -> Result<Value> {
    let response = client()?
        .get(endpoint(base, segments)?)
        .bearer_auth(token)
        .send()?
        .error_for_status()?;
    let mut value: Value = response.json()?;
    redact_sensitive(&mut value);
    Ok(value)
}

pub fn post_json(segments: &[&str]) -> Result<Value> {
    let base = base_url()?;
    let response = client()?
        .post(endpoint(&base, segments)?)
        .bearer_auth(token(&base)?)
        .json(&json!({}))
        .send()?
        .error_for_status()?;
    let mut value: Value = response.json()?;
    redact_sensitive(&mut value);
    Ok(value)
}

/// Streams a bounded conversation through the existing authenticated SSE endpoint.
pub fn chat_stream(server: &str, team: &str, model: &str, messages: &[xcast_core::ai_history::Message], on_chunk: impl FnMut(&str) -> Result<()>) -> Result<()> {
    let base = base_url()?;
    anyhow::ensure!(base.as_str() == server, "Cloud server changed; start a new conversation");
    xcast_core::ai_history::validate_messages(messages)?;
    anyhow::ensure!(!messages.is_empty(), "AI conversation is empty");
    if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
        managed.enforce_ai_request("saas", base.as_str(), model, xcast_core::enterprise_policy::unix_now())?;
    }
    let mut response = client()?
        .post(endpoint(
            &base,
            &["v1", "teams", team, "ai", "chat"],
        )?)
        .bearer_auth(token(&base)?)
        .header("Idempotency-Key", uuid::Uuid::new_v4().to_string())
        .json(&json!({"messages":messages,"model":model}))
        .send()?
        .error_for_status()?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !content_type.starts_with("text/event-stream") {
        bail!("SaaS AI endpoint did not return an SSE stream");
    }
    stream_sse(&mut response, on_chunk)
}

pub fn chat(team: &str) -> Result<()> {
    let base = base_url()?;
    let mut prompt = String::new();
    std::io::stdin().read_to_string(&mut prompt)?;
    if prompt.trim().is_empty() {
        bail!("AI prompt must be supplied on stdin");
    }
    if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
        managed.enforce_ai_request("saas", base.as_str(), "", xcast_core::enterprise_policy::unix_now())?;
    }
    let mut response = client()?
        .post(endpoint(
            &base,
            &["v1", "teams", team, "ai", "chat"],
        )?)
        .bearer_auth(token(&base)?)
        .header("Idempotency-Key", uuid::Uuid::new_v4().to_string())
        .json(&json!({"messages":[{"role":"user","content":prompt}]}))
        .send()?
        .error_for_status()?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !content_type.starts_with("text/event-stream") {
        bail!("SaaS AI endpoint did not return an SSE stream");
    }
    stream_sse(&mut response, |chunk| {
        print!("{chunk}");
        std::io::stdout().flush()?;
        Ok(())
    })?;
    println!();
    Ok(())
}

pub fn entitlements(team: &str) -> Result<()> {
    get(&["v1", "teams", team, "entitlements"])
}

pub fn sessions(args: &[String]) -> Result<()> {
    match args {
        [op] if op == "list" => return get(&["v1", "sessions"]),
        [op, name] if op == "rename" => {
            mutate_json(
                reqwest::Method::PATCH,
                &["v1", "sessions", "current"],
                Some(json!({"device_name":name})),
            )?;
        }
        [op, id] if op == "revoke" => {
            let id = uuid::Uuid::parse_str(id)?.to_string();
            mutate_json(reqwest::Method::DELETE, &["v1", "sessions", &id], None)?;
        }
        [op] if op == "revoke-others" => {
            mutate_json(reqwest::Method::DELETE, &["v1", "sessions", "others"], None)?;
        }
        _ => bail!("usage: xcast-desktop sessions list|rename NAME|revoke UUID|revoke-others"),
    }
    Ok(())
}

fn read_json_stdin(label: &str) -> Result<Value> {
    let mut raw = String::new();
    std::io::stdin().read_to_string(&mut raw)?;
    if raw.trim().is_empty() {
        bail!("{label} JSON must be supplied on stdin");
    }
    Ok(serde_json::from_str(&raw)?)
}

pub fn enterprise(args: &[String]) -> Result<()> {
    let Some((team_raw, rest)) = args.split_first() else {
        bail!("usage: xcast-desktop enterprise TEAM_UUID sso|sso-set|sso-import-metadata|saml-metadata|domains|domain-add|domain-verify|domain-remove|scim-list|scim-create|scim-revoke|policy|policy-set|audit-prune ...");
    };
    let team = uuid::Uuid::parse_str(team_raw.trim())
        .context("Team ID must be a valid UUID")?
        .to_string();
    let print_val = |v: Value| -> Result<()> {
        println!("{}", serde_json::to_string_pretty(&v)?);
        Ok(())
    };
    match rest {
        [op] if op == "sso" => get(&["v1", "teams", &team, "sso"]),
        [op] if op == "sso-set" => {
            let body = read_json_stdin("SSO configuration")?;
            print_val(mutate_json(
                reqwest::Method::PUT,
                &["v1", "teams", &team, "sso"],
                Some(body),
            )?)
        }
        [op, tail @ ..] if op == "sso-import-metadata" => {
            let (file_path, opts) =
                xcast_core::cloud_sync::parse_saml_metadata_import_cli_args(tail)?;
            let xml = match file_path {
                Some(path) => xcast_core::cloud_sync::read_saml_metadata_xml_file(&path)?,
                None => xcast_core::cloud_sync::read_saml_metadata_xml_reader(std::io::stdin())?,
            };
            let payload = xcast_core::cloud_sync::build_saml_metadata_import_payload(&xml, &opts)?;
            print_val(post_json_body(
                &["v1", "teams", &team, "sso", "import-metadata"],
                payload,
            )?)
        }
        [op] if op == "saml-metadata" => {
            println!("{}", get_public_text(&["v1", "sso", &team, "saml", "metadata"])?);
            Ok(())
        }
        [op] if op == "domains" => get(&["v1", "teams", &team, "domains"]),
        [op, domain, mode] if op == "domain-add" => print_val(post_json_body(
            &["v1", "teams", &team, "domains"],
            json!({ "domain": domain.trim(), "capture_mode": mode.trim() }),
        )?),
        [op, domain_id] if op == "domain-verify" => {
            let did = uuid::Uuid::parse_str(domain_id.trim())?.to_string();
            print_val(post_json_body(
                &["v1", "teams", &team, "domains", &did, "verify"],
                json!({}),
            )?)
        }
        [op, domain_id, proof] if op == "domain-verify" => {
            let did = uuid::Uuid::parse_str(domain_id.trim())?.to_string();
            print_val(post_json_body(
                &["v1", "teams", &team, "domains", &did, "verify"],
                json!({ "proof_token": proof.trim() }),
            )?)
        }
        [op, domain_id] if op == "domain-remove" => {
            let did = uuid::Uuid::parse_str(domain_id.trim())?.to_string();
            mutate_json(
                reqwest::Method::DELETE,
                &["v1", "teams", &team, "domains", &did],
                None,
            )?;
            Ok(())
        }
        [op] if op == "scim-list" => get(&["v1", "teams", &team, "scim-tokens"]),
        [op, label] if op == "scim-create" => {
            print_val(post_json_body_raw(
                &["v1", "teams", &team, "scim-tokens"],
                json!({ "label": label.trim() }),
            )?)
        }
        [op, token_id] if op == "scim-revoke" => {
            let tid = uuid::Uuid::parse_str(token_id.trim())?.to_string();
            mutate_json(
                reqwest::Method::DELETE,
                &["v1", "teams", &team, "scim-tokens", &tid],
                None,
            )?;
            Ok(())
        }
        [op] if op == "policy" => get(&["v1", "teams", &team, "policy"]),
        [op] if op == "policy-set" => {
            let body = read_json_stdin("Enterprise policy")?;
            print_val(mutate_json(
                reqwest::Method::PUT,
                &["v1", "teams", &team, "policy"],
                Some(body),
            )?)
        }
        [op] if op == "audit-prune" => {
            print_val(post_json(&["v1", "teams", &team, "audit-logs", "prune"])?)
        }
        _ => bail!("usage: xcast-desktop enterprise TEAM_UUID sso|sso-set|sso-import-metadata|saml-metadata|domains|domain-add|domain-verify|domain-remove|scim-list|scim-create|scim-revoke|policy|policy-set|audit-prune"),
    }
}

#[cfg(test)]
mod tests {
    use super::{read_bounded_line, redact_sensitive, stream_sse};
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn redacts_nested_session_credentials_without_touching_normal_data() {
        let mut value = json!({
            "token": "secret",
            "profile": {"name": "Ada", "access_token": "secret-2"},
            "items": [{"refresh-token": "secret-3", "title": "Keep"}]
        });
        redact_sensitive(&mut value);
        assert_eq!(value["token"], "[REDACTED]");
        assert_eq!(value["profile"]["access_token"], "[REDACTED]");
        assert_eq!(value["items"][0]["refresh-token"], "[REDACTED]");
        assert_eq!(value["profile"]["name"], "Ada");
        assert!(!serde_json::to_string(&value).unwrap().contains("secret"));
    }

    #[test]
    fn sse_forwards_deltas_and_stops_at_done() {
        let input = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hel\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n",
            "data: [DONE]\n\n",
            "data: {not-read}\n\n"
        );
        let mut output = String::new();
        stream_sse(Cursor::new(input), |chunk| {
            output.push_str(chunk);
            Ok(())
        })
        .unwrap();
        assert_eq!(output, "hello");
    }

    #[test]
    fn sse_reports_provider_errors_and_accepts_final_event() {
        let error = stream_sse(Cursor::new("data: {\"error\":\"quota\"}\n\n"), |_| Ok(()))
            .unwrap_err()
            .to_string();
        assert!(error.contains("quota"));
        let mut output = String::new();
        stream_sse(
            Cursor::new("data: {\"choices\":[{\"delta\":{\"content\":\"tail\"}}]}\n"),
            |chunk| {
                output.push_str(chunk);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(output, "tail");
    }

    #[test]
    fn sse_rejects_oversized_lines_and_events() {
        let mut line = String::new();
        assert!(read_bounded_line(&mut Cursor::new(vec![b'a'; 262_145]), &mut line).is_err());
        let chunk = "a".repeat(262_000);
        let input = (0..9)
            .map(|_| format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{chunk}\"}}}}]}}\n"))
            .collect::<String>();
        assert!(stream_sse(Cursor::new(input), |_| Ok(())).is_err());
    }

    #[test]
    fn login_sends_trimmed_totp_and_caches_managed_policy() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join("enterprise-policy-cache.json");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let mut login_body = serde_json::Value::Null;
            let mut policy_auth = String::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0usize;
                let mut auth = String::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    } else if lower.starts_with("authorization:") {
                        auth = line.split_once(':').unwrap().1.trim().to_owned();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let resp = if first.starts_with("POST /v1/login ") {
                    login_body = serde_json::from_slice(&req_body).unwrap();
                    json!({"token": "issued-session-token"})
                } else if first.starts_with("GET /v1/enterprise/policy ") {
                    policy_auth = auth;
                    json!({
                        "managed": true,
                        "policy": {
                            "schema_version": 1,
                            "org_id": "team-1",
                            "sync_allowed": false,
                            "ai_allowed": false
                        }
                    })
                } else {
                    panic!("unexpected request: {first}");
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.len(),
                    resp
                )
                .unwrap();
            }
            (login_body, policy_auth)
        });

        let mut stored_token = String::new();
        super::login_with_base_and_store(
            &base,
            "user@example.test",
            "s3cr3t-password",
            Some("  654321 \n"),
            &cache_path,
            |_, tok| {
                stored_token = tok.to_owned();
                Ok(())
            },
        )
        .unwrap();
        let (login_body, policy_auth) = server.join().unwrap();

        assert_eq!(stored_token, "issued-session-token");
        assert_eq!(login_body["email"], "user@example.test");
        assert_eq!(login_body["password"], "s3cr3t-password");
        assert_eq!(login_body["totp_code"], "654321");
        assert_eq!(policy_auth, "Bearer issued-session-token");

        let raw_cache = std::fs::read_to_string(&cache_path).unwrap();
        assert!(!raw_cache.contains("654321"), "TOTP code must never be persisted");
        assert!(!raw_cache.contains("s3cr3t-password"));
        let loaded = xcast_core::enterprise_policy::load_managed_policy_from(
            &dir.path().join("no-mdm.json"),
            &cache_path,
        )
        .unwrap()
        .expect("enterprise policy should be cached");
        assert!(!loaded.policy.sync_allowed);
        assert!(!loaded.policy.ai_allowed);
        assert_eq!(loaded.policy.org_id, "team-1");
    }

    #[test]
    fn login_omits_blank_totp_and_clears_stale_policy_when_unmanaged() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join("enterprise-policy-cache.json");
        xcast_core::enterprise_policy::save_cached_policy_at(
            &cache_path,
            &xcast_core::enterprise_policy::EnterprisePolicy {
                sync_allowed: false,
                ..Default::default()
            },
            xcast_core::enterprise_policy::unix_now(),
        )
        .unwrap();
        assert!(cache_path.exists());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let mut login_body = serde_json::Value::Null;
            for _ in 0..2 {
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
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                let resp = if first.starts_with("POST /v1/login ") {
                    login_body = serde_json::from_slice(&req_body).unwrap();
                    json!({"token": "unmanaged-token"})
                } else {
                    json!({"managed": false, "policy": null})
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.len(),
                    resp
                )
                .unwrap();
            }
            login_body
        });

        super::login_with_base_and_store(
            &base,
            "personal@example.test",
            "password-123",
            Some("   \n"),
            &cache_path,
            |_, _| Ok(()),
        )
        .unwrap();
        let login_body = server.join().unwrap();

        assert!(login_body.get("totp_code").is_none());
        assert!(
            !cache_path.exists(),
            "stale enterprise policy cache must be cleared for unmanaged accounts"
        );
    }

    #[test]
    fn failed_login_does_not_store_session_and_logout_clears_policy_cache() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            path::Path,
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join("enterprise-policy-cache.json");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: 27\r\nConnection: close\r\n\r\n{{\"error\":\"totp required\"}}"
            )
            .unwrap();
        });

        let mut stored = false;
        assert!(super::login_with_base_and_store(
            &base,
            "user@example.test",
            "password-123",
            None,
            &cache_path,
            |_, _| {
                stored = true;
                Ok(())
            },
        )
        .is_err());
        server.join().unwrap();
        assert!(!stored);
        assert!(!cache_path.exists());

        // Logout clears cached enterprise policy and disables sync even if remote revoke fails.
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        for remote_ok in [true, false] {
            store.set_sync_enabled(true).unwrap();
            xcast_core::enterprise_policy::save_cached_policy_at(
                &cache_path,
                &xcast_core::enterprise_policy::EnterprisePolicy {
                    sync_allowed: false,
                    ..Default::default()
                },
                xcast_core::enterprise_policy::unix_now(),
            )
            .unwrap();
            assert!(cache_path.exists());
            let mut cleared = false;
            let res = super::logout_with_handlers(
                &store,
                &cache_path,
                || {
                    if remote_ok {
                        Ok(json!({}))
                    } else {
                        anyhow::bail!("network down")
                    }
                },
                || {
                    cleared = true;
                    Ok(())
                },
            );
            assert_eq!(res.is_ok(), remote_ok);
            assert!(cleared);
            assert!(!store.sync_enabled().unwrap());
            assert!(!cache_path.exists());
        }
    }

    #[test]
    fn login_fails_closed_when_enterprise_policy_check_fails_or_is_invalid() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
        };

        let cases: &[(&str, &str)] = &[
            ("403 Forbidden", r#"{"error":"ip blocked"}"#),
            ("500 Internal Server Error", r#"{"error":"db down"}"#),
            ("200 OK", r#"{"policy":null}"#),
            ("200 OK", r#"{"managed":true}"#),
            (
                "200 OK",
                r#"{"managed":true,"policy":{"schema_version":99,"sync_allowed":false}}"#,
            ),
        ];

        for (status, body) in cases {
            let dir = tempfile::tempdir().unwrap();
            let cache_path = dir.path().join("enterprise-policy-cache.json");
            let existing = xcast_core::enterprise_policy::EnterprisePolicy {
                org_id: "existing-org".into(),
                sync_allowed: false,
                ..Default::default()
            };
            xcast_core::enterprise_policy::save_cached_policy_at(
                &cache_path,
                &existing,
                xcast_core::enterprise_policy::unix_now(),
            )
            .unwrap();
            let before_cache = std::fs::read_to_string(&cache_path).unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base =
                reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
            let status_owned = (*status).to_owned();
            let body_owned = (*body).to_owned();
            let server = thread::spawn(move || {
                let mut revoked_auth = None;
                for _ in 0..3 {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    reader.read_line(&mut first).unwrap();
                    let mut length = 0usize;
                    let mut auth = String::new();
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" || line.is_empty() {
                            break;
                        }
                        let lower = line.to_ascii_lowercase();
                        if let Some(v) = lower.strip_prefix("content-length:") {
                            length = v.trim().parse().unwrap();
                        } else if lower.starts_with("authorization:") {
                            auth = line.split_once(':').unwrap().1.trim().to_owned();
                        }
                    }
                    let mut req_body = vec![0; length];
                    if length > 0 {
                        reader.read_exact(&mut req_body).unwrap();
                    }
                    if first.starts_with("POST /v1/login ") {
                        let resp = json!({"token": "ephemeral-token"}).to_string();
                        write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            resp.len(),
                            resp
                        )
                        .unwrap();
                    } else if first.starts_with("GET /v1/enterprise/policy ") {
                        write!(
                            stream,
                            "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            status_owned,
                            body_owned.len(),
                            body_owned
                        )
                        .unwrap();
                    } else if first.starts_with("DELETE /v1/tokens/current ") {
                        revoked_auth = Some(auth);
                        write!(
                            stream,
                            "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                        .unwrap();
                    } else {
                        panic!("unexpected request: {first}");
                    }
                }
                revoked_auth
            });

            let mut stored = false;
            assert!(
                super::login_with_base_and_store(
                    &base,
                    "user@example.test",
                    "password-123",
                    None,
                    &cache_path,
                    |_, _| {
                        stored = true;
                        Ok(())
                    },
                )
                .is_err(),
                "expected fail-closed login for status={status} body={body}"
            );
            let revoked_auth = server.join().unwrap();
            assert!(!stored, "session must not be stored when policy check fails");
            assert_eq!(revoked_auth.as_deref(), Some("Bearer ephemeral-token"));
            assert_eq!(
                std::fs::read_to_string(&cache_path).unwrap(),
                before_cache,
                "existing policy cache must not be modified on failed login"
            );
        }

        // Also fail closed when persisting a valid managed policy fails (cache path is a directory).
        let dir = tempfile::tempdir().unwrap();
        let unwritable_cache_path = dir.path().join("policy-dir");
        std::fs::create_dir(&unwritable_cache_path).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base =
            reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let mut revoked = false;
            for _ in 0..3 {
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
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                if first.starts_with("POST /v1/login ") {
                    let resp = json!({"token": "ephemeral-token"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with("GET /v1/enterprise/policy ") {
                    let resp = json!({
                        "managed": true,
                        "policy": {"schema_version": 1, "sync_allowed": false}
                    })
                    .to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with("DELETE /v1/tokens/current ") {
                    revoked = true;
                    write!(
                        stream,
                        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                }
            }
            revoked
        });
        let mut stored = false;
        assert!(super::login_with_base_and_store(
            &base,
            "user@example.test",
            "password-123",
            None,
            &unwritable_cache_path,
            |_, _| {
                stored = true;
                Ok(())
            },
        )
        .is_err());
        assert!(server.join().unwrap());
        assert!(!stored);
    }

    #[test]
    fn login_tolerates_404_policy_endpoint_without_clearing_existing_cache() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
        };
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join("enterprise-policy-cache.json");
        xcast_core::enterprise_policy::save_cached_policy_at(
            &cache_path,
            &xcast_core::enterprise_policy::EnterprisePolicy {
                org_id: "kept-org".into(),
                sync_allowed: false,
                ..Default::default()
            },
            xcast_core::enterprise_policy::unix_now(),
        )
        .unwrap();
        let before_cache = std::fs::read_to_string(&cache_path).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base =
            reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            for _ in 0..2 {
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
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                if first.starts_with("POST /v1/login ") {
                    let resp = json!({"token": "compat-token"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with("GET /v1/enterprise/policy ") {
                    let resp = json!({"error": "not found"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else {
                    panic!("unexpected request: {first}");
                }
            }
        });

        let mut stored_token = String::new();
        super::login_with_base_and_store(
            &base,
            "user@example.test",
            "password-123",
            None,
            &cache_path,
            |_, tok| {
                stored_token = tok.to_owned();
                Ok(())
            },
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(stored_token, "compat-token");
        assert_eq!(
            std::fs::read_to_string(&cache_path).unwrap(),
            before_cache,
            "404 policy endpoint must not clear existing policy cache"
        );
    }

    #[test]
    fn oidc_login_stores_session_and_caches_managed_policy_or_revokes_on_403() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
        };
        let team_id = "11111111-2222-3333-4444-555555555555";
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join("enterprise-policy-cache.json");

        // Reject invalid UUID before hitting network
        assert!(super::login_with_oidc_using(
            &reqwest::Url::parse("http://127.0.0.1:9/").unwrap(),
            "not-a-uuid",
            None,
            &cache_path,
            |_, _| panic!("must not call authorize on bad team id"),
            |_, _| panic!("must not store session on bad team id"),
        )
        .is_err());

        // 1. Success flow: start -> authorize_fn -> callback -> /v1/enterprise/policy -> stored + cached
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base =
            reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            for _ in 0..3 {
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
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                if first.starts_with(&format!("POST /v1/sso/{team_id}/oidc/start ")) {
                    let resp = json!({
                        "authorization_url": "https://idp.example/auth?state=state1234567890abcdef",
                        "state": "state1234567890abcdef",
                    })
                    .to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with(&format!("POST /v1/sso/{team_id}/oidc/callback ")) {
                    let body: serde_json::Value = serde_json::from_slice(&req_body).unwrap();
                    assert_eq!(body["code"], "code-xyz");
                    assert_eq!(body["state"], "state1234567890abcdef");
                    let resp = json!({"token": "oidc-session-token"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with("GET /v1/enterprise/policy ") {
                    let resp = json!({
                        "managed": true,
                        "policy": {"schema_version": 1, "org_id": "acme-oidc", "require_sso": true}
                    })
                    .to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else {
                    panic!("unexpected request: {first}");
                }
            }
        });
        let mut stored_token = String::new();
        super::login_with_oidc_using(
            &base,
            team_id,
            Some("http://127.0.0.1:18443/callback"),
            &cache_path,
            |auth_url, state| {
                assert!(auth_url.contains("state=state1234567890abcdef"));
                assert_eq!(state, "state1234567890abcdef");
                Ok("code-xyz".to_owned())
            },
            |_, tok| {
                stored_token = tok.to_owned();
                Ok(())
            },
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(stored_token, "oidc-session-token");
        let cached = xcast_core::enterprise_policy::load_managed_policy_from(
            &dir.path().join("missing-mdm.json"),
            &cache_path,
        )
        .unwrap()
        .unwrap();
        assert_eq!(cached.policy.org_id, "acme-oidc");
        assert!(cached.policy.require_sso);

        // 2. Policy 403 fail-closed rollback calls DELETE /v1/tokens/current and skips session store.
        let cache_path_2 = dir.path().join("policy-denied.json");
        let listener2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let base2 =
            reqwest::Url::parse(&format!("http://{}/", listener2.local_addr().unwrap())).unwrap();
        let server2 = thread::spawn(move || {
            let mut revoked = false;
            for _ in 0..4 {
                let (mut stream, _) = listener2.accept().unwrap();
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
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                if first.starts_with(&format!("POST /v1/sso/{team_id}/oidc/start ")) {
                    let resp = json!({
                        "authorization_url": "https://idp.example/auth?state=state2234567890abcdef",
                        "state": "state2234567890abcdef",
                    })
                    .to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with(&format!("POST /v1/sso/{team_id}/oidc/callback ")) {
                    let resp = json!({"token": "revoked-oidc-token"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with("GET /v1/enterprise/policy ") {
                    let resp = json!({"error": "IP blocked"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with("DELETE /v1/tokens/current ") {
                    revoked = true;
                    write!(
                        stream,
                        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                }
            }
            revoked
        });
        let mut stored_on_fail = false;
        assert!(super::login_with_oidc_using(
            &base2,
            team_id,
            None,
            &cache_path_2,
            |_, _| Ok("code-403".to_owned()),
            |_, _| {
                stored_on_fail = true;
                Ok(())
            },
        )
        .is_err());
        assert!(server2.join().unwrap());
        assert!(!stored_on_fail);
        assert!(!cache_path_2.exists());
    }

    #[test]
    fn saml_login_stores_session_and_caches_managed_policy_or_revokes_on_403() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            thread,
        };
        let team_id = "11111111-2222-3333-4444-555555555555";
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join("enterprise-policy-cache.json");

        assert!(super::login_with_saml_using(
            &reqwest::Url::parse("http://127.0.0.1:9/").unwrap(),
            "not-a-uuid",
            Some("http://127.0.0.1:18443/callback"),
            &cache_path,
            |_, _, _, _| panic!("must not authorize bad team id"),
            |_, _| panic!("must not store session on bad team id"),
        )
        .is_err());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base =
            reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            for _ in 0..3 {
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
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut req_body = vec![0; length];
                if length > 0 {
                    reader.read_exact(&mut req_body).unwrap();
                }
                if first.starts_with(&format!("POST /v1/sso/{team_id}/saml/start ")) {
                    let body: serde_json::Value = serde_json::from_slice(&req_body).unwrap();
                    let redir = body["redirect_uri"].as_str().unwrap();
                    assert!(redir.starts_with("http://127.0.0.1:") && redir.ends_with("/callback"));
                    let resp = json!({
                        "authorization_url": "https://idp.example/saml?SAMLRequest=abc&RelayState=samlstate1234567890",
                        "state": "samlstate1234567890",
                    })
                    .to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with(&format!("POST /v1/sso/{team_id}/saml/exchange ")) {
                    let body: serde_json::Value = serde_json::from_slice(&req_body).unwrap();
                    assert_eq!(body["code"], "saml-code-xyz");
                    assert_eq!(body["state"], "samlstate1234567890");
                    let resp = json!({"token": "saml-session-token"}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if first.starts_with("GET /v1/enterprise/policy ") {
                    let resp = json!({
                        "managed": true,
                        "policy": {"schema_version": 1, "org_id": "acme-saml", "require_sso": true}
                    })
                    .to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else {
                    panic!("unexpected request: {first}");
                }
            }
        });
        let mut stored_token = String::new();
        super::login_with_saml_using(
            &base,
            team_id,
            None,
            &cache_path,
            |auth_url, redirect, state, reserved| {
                assert!(reserved.is_some());
                assert!(redirect.starts_with("http://127.0.0.1:"));
                assert!(auth_url.contains("RelayState=samlstate1234567890"));
                assert_eq!(state, "samlstate1234567890");
                Ok("saml-code-xyz".to_owned())
            },
            |_, tok| {
                stored_token = tok.to_owned();
                Ok(())
            },
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(stored_token, "saml-session-token");
        let cached = xcast_core::enterprise_policy::load_managed_policy_from(
            &dir.path().join("missing-mdm.json"),
            &cache_path,
        )
        .unwrap()
        .unwrap();
        assert_eq!(cached.policy.org_id, "acme-saml");
    }
}
