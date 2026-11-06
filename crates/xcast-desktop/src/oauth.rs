//! Host-owned Authorization Code + PKCE callback delivery, using XCast's identity.
use anyhow::{bail, Context, Result};
use reqwest::Url;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

pub const LOOPBACK: &str = "http://127.0.0.1:18443/callback";
const MAX_CALLBACK: u64 = 16_384;
type Reply = std::result::Result<String, String>;
struct Entry {
    redirect: Url,
    sender: Option<mpsc::Sender<Reply>>,
}
static PENDING: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
fn pending() -> &'static Mutex<HashMap<String, Entry>> {
    PENDING.get_or_init(Default::default)
}

pub fn endpoint(value: &str) -> Result<Url> {
    let url = Url::parse(value)?;
    if !(url.scheme() == "https"
        || (url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        bail!("OAuth endpoint must use HTTPS or loopback without credentials or fragment");
    }
    Ok(url)
}

fn app_callback(url: &Url) -> bool {
    url.scheme() == "xcast"
        && url.host_str() == Some("oauth")
        && url.port().is_none()
        && url.path().is_empty()
        || url.scheme() == "dev.xcast.xcast" && url.host_str().is_none() && url.path() == "/oauth"
}

pub fn redirect(value: &str) -> Result<Url> {
    let url = Url::parse(value)?;
    for key in ["state", "code", "error", "packageName", "package_name"] {
        let value = one(&url, key)?;
        if !key.starts_with("package") && value.is_some() {
            bail!("invalid OAuth redirect parameter: {key}");
        }
    }
    if app_callback(&url)
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
    {
        return Ok(url);
    }
    let url = endpoint(value)?;
    if url.scheme() == "http" && value != LOOPBACK {
        bail!("OAuth loopback redirect must be {LOOPBACK}");
    }
    Ok(url)
}

fn one(url: &Url, key: &str) -> Result<Option<String>> {
    let values: Vec<_> = url
        .query_pairs()
        .filter(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .collect();
    if values.len() > 1 {
        bail!("duplicate OAuth {key}");
    }
    Ok(values.into_iter().next())
}

struct Registration {
    state: String,
    receiver: mpsc::Receiver<Reply>,
}
impl Registration {
    fn new(state: &str, redirect: Url) -> Result<Self> {
        if !(16..=256).contains(&state.len())
            || !state
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            bail!("invalid OAuth state");
        }
        let (sender, receiver) = mpsc::channel();
        let mut map = pending().lock().unwrap();
        if map.contains_key(state) {
            bail!("OAuth request already in progress");
        }
        map.insert(
            state.to_owned(),
            Entry {
                redirect,
                sender: Some(sender),
            },
        );
        Ok(Self {
            state: state.to_owned(),
            receiver,
        })
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        pending().lock().unwrap().remove(&self.state);
    }
}

/// Returns only delivery status, never a code or token, to URL/CLI callers.
pub fn deliver(value: &str) -> Result<()> {
    if value.len() as u64 > MAX_CALLBACK {
        bail!("OAuth callback too large");
    }
    let callback = Url::parse(value)?;
    if !callback.username().is_empty()
        || callback.password().is_some()
        || callback.fragment().is_some()
    {
        bail!("invalid OAuth callback");
    }
    let state = one(&callback, "state")?.context("OAuth callback state required")?;
    let code = one(&callback, "code")?;
    let error = one(&callback, "error")?;
    if code.is_some() == error.is_some()
        || code
            .as_ref()
            .is_some_and(|v| v.is_empty() || v.len() > 8192)
        || error.as_ref().is_some_and(|v| {
            v.is_empty()
                || v.len() > 256
                || !v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    {
        bail!("invalid OAuth callback result");
    }
    let mut map = pending().lock().unwrap();
    let entry = map
        .get_mut(&state)
        .context("no pending OAuth request matches this callback")?;
    let same_route = callback.scheme() == entry.redirect.scheme()
        && callback.host_str() == entry.redirect.host_str()
        && callback.port_or_known_default() == entry.redirect.port_or_known_default()
        && callback.path() == entry.redirect.path();
    // A configured HTTPS relay forwards to an XCast app URI. The opaque state
    // still selects the original session; neither tokens nor codes are logged.
    let forwarded = entry.redirect.scheme() == "https" && app_callback(&callback);
    if !same_route && !forwarded {
        bail!("OAuth callback route mismatch");
    }
    let expected_package =
        one(&entry.redirect, "packageName")?.or(one(&entry.redirect, "package_name")?);
    if let Some(expected) = expected_package {
        let callback_package = one(&callback, "packageName")?
            .or(one(&callback, "package_name")?)
            .context("OAuth callback package required")?;
        if callback_package != expected {
            bail!("OAuth callback package mismatch");
        }
    }
    let result = match code {
        Some(code) => Ok(code),
        None => Err(format!(
            "OAuth provider denied authorization: {}",
            error.unwrap()
        )),
    };
    entry
        .sender
        .take()
        .context("OAuth callback was already delivered")?
        .send(result)
        .context("OAuth extension session closed")?;
    Ok(())
}

pub fn authorize(payload: &Value) -> Result<Value> {
    authorize_with_cancel(payload, &AtomicBool::new(false))
}

pub fn authorize_with_cancel(payload: &Value, cancelled: &AtomicBool) -> Result<Value> {
    let url = endpoint(payload["url"].as_str().context("OAuth URL required")?)?;
    let redirect = redirect(
        payload["redirectURI"]
            .as_str()
            .context("OAuth redirect URI required")?,
    )?;
    let state = payload["state"].as_str().context("OAuth state required")?;
    let client = payload["clientId"]
        .as_str()
        .context("OAuth client ID required")?;
    let challenge = payload["codeChallenge"]
        .as_str()
        .context("OAuth code challenge required")?;
    if client.is_empty()
        || client.len() > 2048
        || challenge.len() != 43
        || !challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        bail!("invalid OAuth PKCE request");
    }
    for (key, expected) in [
        ("redirect_uri", redirect.as_str()),
        ("state", state),
        ("client_id", client),
        ("response_type", "code"),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ] {
        if one(&url, key)?.as_deref() != Some(expected) {
            bail!("OAuth {key} mismatch");
        }
    }
    let registration = Registration::new(state, redirect.clone())?;
    let listener = if redirect.as_str() == LOOPBACK {
        let listener = TcpListener::bind("127.0.0.1:18443")
            .context("OAuth callback port 18443 unavailable")?;
        listener.set_nonblocking(true)?;
        Some(listener)
    } else {
        None
    };
    if std::env::var("XCAST_OAUTH_TEST_NO_BROWSER").as_deref() != Ok("1") {
        Command::new("/usr/bin/open")
            .arg(url.as_str())
            .spawn()
            .context("open OAuth provider")?;
    }
    let until = Instant::now() + Duration::from_secs(120);
    while Instant::now() < until {
        if cancelled.load(Ordering::Acquire) {
            bail!("OAuth extension session closed");
        }
        if let Some(listener) = &listener {
            match listener.accept() {
                Ok((mut stream, address)) if address.ip().is_loopback() => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut first = String::new();
                    let read = BufReader::new(&stream)
                        .take(MAX_CALLBACK + 1)
                        .read_line(&mut first);
                    let accepted = if read.is_ok() && first.len() as u64 <= MAX_CALLBACK {
                        match first.split_whitespace().collect::<Vec<_>>().as_slice() {
                            ["GET", path, "HTTP/1.1" | "HTTP/1.0"]
                                if path.starts_with("/callback?") =>
                            {
                                deliver(&format!("http://127.0.0.1:18443{path}")).is_ok()
                            }
                            _ => false,
                        }
                    } else {
                        false
                    };
                    let (status, body) = if accepted {
                        ("200 OK", "Authorization received. Return to XCast.")
                    } else {
                        ("400 Bad Request", "Authorization callback rejected.")
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error).context("OAuth callback failed"),
            }
        }
        match registration
            .receiver
            .recv_timeout(Duration::from_millis(25))
        {
            Ok(Ok(code)) => return Ok(json!({"authorizationCode":code})),
            Ok(Err(error)) => bail!("{error}"),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => return Err(error).context("OAuth callback receiver closed"),
        }
    }
    bail!(
        "OAuth authorization timed out; check the provider redirect registration and XCast callback handler"
    )
}

/// A per-data-directory socket permits explicit forwarding from another process.
pub fn start(data: &Path) -> Result<()> {
    let path = data.join("oauth.sock");
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            bail!("another XCast launcher is using this data directory");
        }
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path).context("bind OAuth callback socket")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let mut value = String::new();
                let result = (|| -> Result<()> {
                    BufReader::new(&stream)
                        .take(MAX_CALLBACK + 2)
                        .read_line(&mut value)?;
                    if !value.ends_with('\n') {
                        bail!("invalid OAuth callback input");
                    }
                    deliver(value.trim_end_matches('\n'))
                })();
                let response = match result {
                    Ok(()) => json!({"ok":true}),
                    Err(error) => json!({"ok":false,"error":error.to_string()}),
                };
                let _ = writeln!(stream, "{response}");
            });
        }
    });
    Ok(())
}

pub fn forward(data: &Path, callback: &str) -> Result<()> {
    if callback.len() as u64 > MAX_CALLBACK || callback.contains(['\n', '\r']) {
        bail!("invalid OAuth callback input");
    }
    let mut stream = UnixStream::connect(data.join("oauth.sock"))
        .context("start XCast with the pending OAuth request first")?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    writeln!(stream, "{callback}")?;
    let mut response = String::new();
    BufReader::new(stream)
        .take(MAX_CALLBACK)
        .read_line(&mut response)?;
    let response: Value = serde_json::from_str(&response)?;
    if response["ok"] != true {
        bail!(
            "{}",
            response["error"]
                .as_str()
                .unwrap_or("OAuth callback rejected")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> String {
        uuid::Uuid::new_v4().simple().to_string()
    }

    #[test]
    fn callback_is_session_scoped_and_single_use() -> Result<()> {
        let first = state();
        let second = state();
        let a = Registration::new(&first, redirect("xcast://oauth?package_name=Extension")?)?;
        let b = Registration::new(
            &second,
            redirect("dev.xcast.xcast:/oauth?package_name=Extension")?,
        )?;
        assert!(deliver(&format!("xcast://oauth?state={second}&code=wrong-route")).is_err());
        assert!(deliver("xcast://oauth?state=unknown&code=wrong-state").is_err());
        deliver(&format!(
            "dev.xcast.xcast:/oauth?package_name=Extension&state={second}&code=second-code"
        ))?;
        assert_eq!(b.receiver.recv()?, Ok("second-code".to_owned()));
        assert!(a.receiver.try_recv().is_err());
        assert!(deliver(&format!(
            "dev.xcast.xcast:/oauth?state={second}&code=replay"
        ))
        .is_err());
        deliver(&format!(
            "xcast://oauth?package_name=Extension&state={first}&code=first-code"
        ))?;
        assert_eq!(a.receiver.recv()?, Ok("first-code".to_owned()));
        Ok(())
    }

    #[test]
    fn malformed_callbacks_do_not_consume_the_pending_request() -> Result<()> {
        let state = state();
        let registration =
            Registration::new(&state, redirect("xcast://oauth?package_name=Fixture")?)?;
        for query in [
            format!("state={state}&state={state}&code=bad"),
            format!("state={state}&code=one&code=two"),
            format!("state={state}&code="),
            format!("state={state}&code=one&error=access_denied"),
            format!("state={state}&package_name=Other&code=bad"),
            format!("state={state}&error=invalid%0Aerror"),
        ] {
            assert!(deliver(&format!("xcast://oauth?{query}")).is_err());
        }
        for uri in [
            "raycast://oauth",
            "com.raycast:/oauth",
            "xcast://other",
            "xcast://user@oauth",
            "xcast://oauth#fragment",
        ] {
            assert!(deliver(&format!("{uri}?state={state}&code=bad")).is_err());
        }
        deliver(&format!(
            "xcast://oauth?package_name=Fixture&state={state}&code=valid"
        ))?;
        assert_eq!(registration.receiver.recv()?, Ok("valid".to_owned()));
        Ok(())
    }

    #[test]
    fn provider_denial_and_session_cleanup() -> Result<()> {
        let state = state();
        let registration = Registration::new(&state, redirect("dev.xcast.xcast:/oauth")?)?;
        assert!(Registration::new(&state, redirect("xcast://oauth")?).is_err());
        deliver(&format!(
            "dev.xcast.xcast:/oauth?state={state}&error=access_denied"
        ))?;
        assert_eq!(
            registration.receiver.recv()?,
            Err("OAuth provider denied authorization: access_denied".to_owned())
        );
        drop(registration);
        assert!(!pending().lock().unwrap().contains_key(&state));
        assert!(deliver(&format!("dev.xcast.xcast:/oauth?state={state}&code=late")).is_err());
        Ok(())
    }

    #[test]
    fn owned_https_relay_can_forward_to_native_app() -> Result<()> {
        let state = state();
        let registration = Registration::new(
            &state,
            redirect("https://auth.xcast.example/redirect/extension")?,
        )?;
        assert!(deliver(&format!(
            "https://evil.example/redirect/extension?state={state}&code=bad"
        ))
        .is_err());
        assert!(deliver(&format!("raycast://oauth?state={state}&code=bad")).is_err());
        deliver(&format!("xcast://oauth?state={state}&code=relayed"))?;
        assert_eq!(registration.receiver.recv()?, Ok("relayed".to_owned()));
        Ok(())
    }

    #[test]
    fn callback_checks_the_registered_extension_name() -> Result<()> {
        let state = state();
        let registration =
            Registration::new(&state, redirect("xcast://oauth?package_name=my-extension")?)?;
        assert!(deliver(&format!("xcast://oauth?state={state}&code=missing-package")).is_err());
        assert!(deliver(&format!(
            "xcast://oauth?package_name=Extension&state={state}&code=bad"
        ))
        .is_err());
        deliver(&format!(
            "xcast://oauth?package_name=my-extension&state={state}&code=accepted"
        ))?;
        assert_eq!(registration.receiver.recv()?, Ok("accepted".to_owned()));
        for uri in [
            "xcast://oauth:123",
            "xcast://oauth?state=static",
            "xcast://oauth?code=static",
            "xcast://oauth?error=static",
            "xcast://oauth?package_name=one&package_name=two",
        ] {
            assert!(redirect(uri).is_err());
        }
        Ok(())
    }

    #[test]
    fn callback_socket_forwards_to_the_active_session() -> Result<()> {
        // Darwin's per-user TMPDIR plus a UUID exceeds sockaddr_un.sun_path.
        let data = std::path::PathBuf::from("/tmp").join(format!("xcast-oauth-{}", state()));
        fs::create_dir(&data)?;
        fs::set_permissions(&data, fs::Permissions::from_mode(0o700))?;
        start(&data)?;
        let state = state();
        let registration = Registration::new(&state, redirect("xcast://oauth")?)?;
        forward(
            &data,
            &format!("xcast://oauth?state={state}&code=forwarded"),
        )?;
        assert_eq!(registration.receiver.recv()?, Ok("forwarded".to_owned()));
        assert!(forward(&data, &format!("xcast://oauth?state={state}&code=replay")).is_err());
        assert!(forward(&data, "xcast://oauth?code=bad\nsecond-request").is_err());
        assert_eq!(
            fs::metadata(data.join("oauth.sock"))?.permissions().mode() & 0o777,
            0o600
        );
        fs::remove_dir_all(data)?;
        Ok(())
    }

    #[test]
    fn authorization_rejects_duplicate_or_mismatched_pkce_before_opening_browser() -> Result<()> {
        let redirect = "xcast://oauth?package_name=Extension";
        let state = state();
        let challenge = "a".repeat(43);
        let mut url = Url::parse("https://provider.example/authorize")?;
        for (key, value) in [
            ("redirect_uri", redirect),
            ("state", state.as_str()),
            ("client_id", "client"),
            ("response_type", "code"),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ] {
            url.query_pairs_mut().append_pair(key, value);
        }
        for key in [
            "state",
            "client_id",
            "redirect_uri",
            "response_type",
            "code_challenge",
            "code_challenge_method",
        ] {
            let mut changed = url.clone();
            changed.query_pairs_mut().append_pair(key, "duplicate");
            assert!(authorize(&json!({"url":changed.as_str(),"state":state,"redirectURI":redirect,"clientId":"client","codeChallenge":challenge})).is_err());
        }
        for uri in [
            "raycast://oauth",
            "com.raycast:/oauth",
            "http://public.example/callback",
            "https://user:pass@auth.example/callback",
            "https://auth.example/callback#fragment",
        ] {
            assert!(super::redirect(uri).is_err());
        }
        Ok(())
    }
}
