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
            .or_else(|_| Err(error)),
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

pub fn login(email: &str) -> Result<()> {
    let base = base_url()?;
    let mut password = String::new();
    std::io::stdin().read_to_string(&mut password)?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.is_empty() {
        bail!("password must be supplied on stdin");
    }
    let response = client()?
        .post(endpoint(&base, &["v1", "login"])?)
        .json(&json!({"email": email, "password": password}))
        .send()?
        .error_for_status()
        .context("login failed")?;
    let value: Value = response.json()?;
    let issued = value["token"]
        .as_str()
        .context("login response has no token")?;
    session::store(&base, issued)?;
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
    if email.trim().is_empty() || password.is_empty() {
        bail!("email and password are required");
    }
    let mut payload = json!({"email":email,"password":password});
    if let Some(code) = totp_code.map(str::trim).filter(|s| !s.is_empty()) {
        payload["totp_code"] = Value::String(code.to_owned());
    }
    let value: Value = client()?
        .post(endpoint(&base, &["v1", "login"])?)
        .json(&payload)
        .send()?
        .error_for_status()?
        .json()?;
    session::store(
        &base,
        value["token"]
            .as_str()
            .context("login response has no token")?,
    )?;
    if let Ok(effective) = get_json(&["v1", "enterprise", "policy"]) {
        if effective["managed"].as_bool() == Some(true) {
            if let Ok(policy) = serde_json::from_value::<xcast_core::enterprise_policy::EnterprisePolicy>(
                effective["policy"].clone(),
            ) {
                let _ = xcast_core::enterprise_policy::save_cached_policy_at(
                    &xcast_core::enterprise_policy::default_policy_cache_path(),
                    &policy,
                    xcast_core::enterprise_policy::unix_now(),
                );
            }
        } else if effective["managed"].as_bool() == Some(false) {
            let _ = std::fs::remove_file(xcast_core::enterprise_policy::default_policy_cache_path());
        }
    }
    Ok(())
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

pub fn logout(store: &xcast_core::Store) -> Result<()> {
    store.set_sync_enabled(false)?;
    let remote = mutate_json(reqwest::Method::DELETE, &["v1", "tokens", "current"], None);
    session::clear()?;
    let _ = std::fs::remove_file(xcast_core::enterprise_policy::default_policy_cache_path());
    if remote.is_err() {
        bail!("Logged out locally; remote session revocation failed. Revoke it from another signed-in device. Environment tokens must also be unset.");
    }
    println!("Logged out; current server session revoked. Unset XCAST_SYNC_TOKEN if configured.");
    Ok(())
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
}
