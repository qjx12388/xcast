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
        fs::{OpenOptionsExt, PermissionsExt},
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
    if url.scheme() == "http" && (url.host_str() != Some("127.0.0.1")
        || url.port().is_none_or(|port| port == 0) || url.path() != "/callback" || url.query().is_some()) {
        bail!("OAuth loopback redirect must use http://127.0.0.1:<port>/callback");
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

fn validate_state(state: &str) -> Result<()> {
    anyhow::ensure!((16..=256).contains(&state.len()) && state.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)), "invalid OAuth state");
    Ok(())
}

/// Owned by one extension session; reservations cannot be consumed by another extension.
#[derive(Default)]
pub struct LoopbackReservations(HashMap<String, (TcpListener, Instant)>);
impl LoopbackReservations {
    pub fn prune(&mut self) { self.0.retain(|_, (_, until)| Instant::now() < *until); }

    pub fn prepare(&mut self, payload: &Value) -> Result<Value> {
        self.prune();
        let state = payload["state"].as_str().context("OAuth state required")?;
        validate_state(state)?;
        anyhow::ensure!(!self.0.contains_key(state), "OAuth state already reserved");
        anyhow::ensure!(self.0.len() < 8, "Too many pending OAuth requests");
        let port = if let Some(uri) = payload["redirectURI"].as_str() {
            let url = redirect(uri)?;
            anyhow::ensure!(url.scheme() == "http", "OAuth reservation requires a loopback redirect");
            url.port().context("OAuth callback port required")?
        } else { 0 };
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
            .with_context(|| format!("OAuth callback port {port} unavailable; close the conflicting service or configure another registered redirect"))?;
        let uri = format!("http://{}/callback", listener.local_addr()?);
        self.0.insert(state.to_owned(), (listener, Instant::now() + Duration::from_secs(120)));
        Ok(json!({"redirectURI":uri}))
    }

    pub fn take(&mut self, payload: &Value) -> Result<Option<TcpListener>> {
        self.prune();
        let state = payload["state"].as_str().context("OAuth state required")?;
        if let Some((listener, _)) = self.0.remove(state) {
            anyhow::ensure!(payload["redirectURI"].as_str() == Some(format!("http://{}/callback", listener.local_addr()?).as_str()), "OAuth reserved redirect mismatch");
            Ok(Some(listener))
        } else {
            anyhow::ensure!(payload["loopbackPrepared"] != true, "OAuth callback reservation expired; start authorization again");
            Ok(None)
        }
    }
}

struct Registration {
    state: String,
    receiver: mpsc::Receiver<Reply>,
}
impl Registration {
    fn new(state: &str, redirect: Url) -> Result<Self> {
        validate_state(state)?;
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
    authorize_reserved(payload, cancelled, None)
}

pub fn authorize_reserved(payload: &Value, cancelled: &AtomicBool, reserved: Option<TcpListener>) -> Result<Value> {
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
    let listener = if redirect.scheme() == "http" {
        let listener = if let Some(listener) = reserved { listener } else {
            TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, redirect.port().context("OAuth callback port required")?))
                .context("OAuth callback port unavailable; choose another registered redirect")?
        };
        anyhow::ensure!(redirect.as_str() == format!("http://{}/callback", listener.local_addr()?), "OAuth listener redirect mismatch");
        Some(listener)
    } else { anyhow::ensure!(reserved.is_none(), "Unexpected OAuth callback reservation"); None };
    if std::env::var("XCAST_OAUTH_TEST_NO_BROWSER").as_deref() != Ok("1") {
        Command::new("/usr/bin/open")
            .arg(url.as_str())
            .spawn()
            .context("open OAuth provider")?;
    }
    wait_for_callback(registration, listener, cancelled)
}

fn write_private_auth_url(path: &Path, url: &str) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    file.write_all(url.as_bytes())?;
    file.sync_all()?;
    drop(file);
    if let Ok(meta) = fs::symlink_metadata(path) {
        anyhow::ensure!(
            !meta.file_type().is_symlink(),
            "refusing to overwrite symlinked OIDC auth URL file"
        );
    }
    fs::rename(temp, path)?;
    Ok(())
}

fn open_sso_browser_or_test_file(url: &Url) -> Result<()> {
    if std::env::var("XCAST_OAUTH_TEST_NO_BROWSER").as_deref() == Ok("1") {
        if let Some(path) = std::env::var_os("XCAST_SSO_AUTH_URL_FILE").filter(|v| !v.is_empty())
        {
            write_private_auth_url(Path::new(&path), url.as_str())?;
        }
    } else {
        Command::new("/usr/bin/open")
            .arg(url.as_str())
            .spawn()
            .context("open OAuth provider")?;
    }
    Ok(())
}

fn finish_sso_callback_with(
    url: &Url,
    redirect_uri: &str,
    expected_state: &str,
    reserved: Option<TcpListener>,
    cancelled: &AtomicBool,
    label: &str,
    open_url: impl FnOnce(&Url) -> Result<()>,
) -> Result<String> {
    let redirect = redirect(redirect_uri)?;
    let registration = Registration::new(expected_state, redirect.clone())?;
    let listener = if redirect.scheme() == "http" {
        let listener = match reserved {
            Some(listener) => listener,
            None => {
                let port = redirect.port().context("OAuth callback port required")?;
                TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).context(
                    "OAuth callback port unavailable; close the conflicting service or configure another registered redirect",
                )?
            }
        };
        anyhow::ensure!(
            redirect.as_str() == format!("http://{}/callback", listener.local_addr()?),
            "OAuth listener redirect mismatch"
        );
        Some(listener)
    } else {
        anyhow::ensure!(reserved.is_none(), "Unexpected SSO callback reservation");
        None
    };
    open_url(url)?;
    let result = wait_for_callback(registration, listener, cancelled)?;
    result["authorizationCode"]
        .as_str()
        .map(str::to_owned)
        .with_context(|| format!("{label} callback missing authorization code"))
}

pub fn authorize_server_oidc(
    authorization_url: &str,
    expected_state: &str,
    cancelled: &AtomicBool,
) -> Result<String> {
    authorize_server_oidc_with(
        authorization_url,
        expected_state,
        cancelled,
        open_sso_browser_or_test_file,
    )
}

fn authorize_server_oidc_with(
    authorization_url: &str,
    expected_state: &str,
    cancelled: &AtomicBool,
    open_url: impl FnOnce(&Url) -> Result<()>,
) -> Result<String> {
    let url = endpoint(authorization_url)?;
    validate_state(expected_state)?;
    anyhow::ensure!(
        one(&url, "state")?.as_deref() == Some(expected_state),
        "OIDC state mismatch"
    );
    anyhow::ensure!(
        one(&url, "response_type")?.as_deref() == Some("code"),
        "OIDC response_type mismatch"
    );
    anyhow::ensure!(
        one(&url, "code_challenge_method")?.as_deref() == Some("S256"),
        "OIDC code_challenge_method mismatch"
    );
    let challenge = one(&url, "code_challenge")?.context("OIDC code_challenge required")?;
    anyhow::ensure!(
        challenge.len() == 43
            && challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "invalid OIDC PKCE challenge"
    );
    let redirect_uri = one(&url, "redirect_uri")?.context("OIDC redirect_uri required")?;
    finish_sso_callback_with(
        &url,
        &redirect_uri,
        expected_state,
        None,
        cancelled,
        "OIDC",
        open_url,
    )
}

pub fn authorize_server_saml(
    authorization_url: &str,
    redirect_uri: &str,
    expected_state: &str,
    reserved: Option<TcpListener>,
    cancelled: &AtomicBool,
) -> Result<String> {
    authorize_server_saml_with(
        authorization_url,
        redirect_uri,
        expected_state,
        reserved,
        cancelled,
        open_sso_browser_or_test_file,
    )
}

fn authorize_server_saml_with(
    authorization_url: &str,
    redirect_uri: &str,
    expected_state: &str,
    reserved: Option<TcpListener>,
    cancelled: &AtomicBool,
    open_url: impl FnOnce(&Url) -> Result<()>,
) -> Result<String> {
    let url = endpoint(authorization_url)?;
    validate_state(expected_state)?;
    anyhow::ensure!(
        one(&url, "RelayState")?.as_deref() == Some(expected_state),
        "SAML RelayState mismatch"
    );
    anyhow::ensure!(
        one(&url, "SAMLRequest")?
            .as_deref()
            .is_some_and(|s| !s.is_empty()),
        "SAML SAMLRequest required"
    );
    finish_sso_callback_with(
        &url,
        redirect_uri,
        expected_state,
        reserved,
        cancelled,
        "SAML",
        open_url,
    )
}

fn wait_for_callback(
    registration: Registration,
    listener: Option<TcpListener>,
    cancelled: &AtomicBool,
) -> Result<Value> {
    if let Some(listener) = &listener {
        listener.set_nonblocking(true)?;
    }
    let until = Instant::now() + Duration::from_secs(120);
    while Instant::now() < until {
        if cancelled.load(Ordering::Acquire) {
            bail!("OAuth extension session closed");
        }
        if let Some(listener) = &listener {
            match listener.accept() {
                Ok((mut stream, address)) if address.ip().is_loopback() => {
                    // Accepted sockets inherit O_NONBLOCK on macOS.
                    stream.set_nonblocking(false)?;
                    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                    let mut first = String::new();
                    // Drain bounded headers before replying; unread bytes can reset the connection.
                    let read = (|| -> std::io::Result<bool> {
                        let mut reader = BufReader::new(&stream).take(MAX_CALLBACK + 1);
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
                    let accepted = if read.unwrap_or(false) {
                        match first.split_whitespace().collect::<Vec<_>>().as_slice() {
                            ["GET", path, "HTTP/1.1" | "HTTP/1.0"]
                                if path.starts_with("/callback?") =>
                            {
                                deliver(&format!("http://{}{path}", listener.local_addr()?)).is_ok()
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
    fn reservations_avoid_conflicts_are_session_scoped_and_expire() -> Result<()> {
        let mut a = LoopbackReservations::default();
        let mut b = LoopbackReservations::default();
        let first = state(); let second = state();
        let one = a.prepare(&json!({"state":first}))?;
        let two = b.prepare(&json!({"state":second}))?;
        assert_ne!(one, two);
        assert!(b.prepare(&json!({"state":state(), "redirectURI":one["redirectURI"]})).is_err());
        let payload = json!({"state":first,"redirectURI":one["redirectURI"],"loopbackPrepared":true});
        assert!(b.take(&payload).is_err());
        let listener = a.take(&payload)?.unwrap();
        assert!(a.0.is_empty());
        assert!(a.take(&payload).is_err());
        drop(listener);
        b.0.get_mut(&second).unwrap().1 = Instant::now(); b.prune();
        assert!(b.0.is_empty());
        assert!(b.take(&json!({"state":second,"redirectURI":two["redirectURI"],"loopbackPrepared":true})).is_err());
        for uri in ["http://localhost:123/callback","http://127.0.0.1:1/other","http://127.0.0.1:1/callback?extra=1"] {
            assert!(a.prepare(&json!({"state":state(),"redirectURI":uri})).is_err());
        }
        Ok(())
    }

    #[test]
    fn oauth_callback_checks_state_and_returns_code() -> Result<()> {
        let state = state();
        let mut reservations = LoopbackReservations::default();
        let prepared = reservations.prepare(&json!({"state":state}))?;
        let listener = reservations.take(&json!({"state":state,"redirectURI":prepared["redirectURI"],"loopbackPrepared":true}))?.unwrap();
        let address = listener.local_addr()?;
        let registration = Registration::new(
            &state,
            Url::parse(prepared["redirectURI"].as_str().unwrap())?,
        )?;
        let cancelled = std::sync::Arc::new(AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        let worker = thread::spawn(move || {
            wait_for_callback(registration, Some(listener), &worker_cancelled)
        });
        let result = (|| -> Result<()> {
            for (query, expected) in [
                ("state=unknown&code=bad".to_owned(), "400 Bad Request"),
                (format!("state={state}&code=test-code"), "200 OK"),
            ] {
                let mut stream = std::net::TcpStream::connect(address)?;
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                stream.set_write_timeout(Some(Duration::from_secs(5)))?;
                // Let accept run before sending the HTTP request (Darwin inheritance regression).
                thread::sleep(Duration::from_millis(100));
                write!(stream, "GET /callback?{query} HTTP/1.1\r\n")?;
                stream.set_read_timeout(Some(Duration::from_millis(100)))?;
                let mut byte = [0];
                let early = stream.read(&mut byte);
                anyhow::ensure!(matches!(early, Err(ref error) if matches!(error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)),
                    "callback replied before complete HTTP headers: {early:?}");
                write!(stream, "Host: {address}\r\n\r\n")?;
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                let mut response = String::new();
                BufReader::new(stream).read_line(&mut response)?;
                anyhow::ensure!(response.starts_with(&format!("HTTP/1.1 {expected}")), "{response}");
            }
            Ok(())
        })();
        cancelled.store(true, Ordering::Release);
        let answer = worker.join().expect("OAuth callback thread");
        result?;
        assert_eq!(answer?["authorizationCode"], "test-code");
        Ok(())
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
            "http://127.0.0.1:0/callback",
            "http://127.0.0.1:18444/other",
            "https://user:pass@auth.example/callback",
            "https://auth.example/callback#fragment",
        ] {
            assert!(super::redirect(uri).is_err());
        }
        Ok(())
    }

    #[test]
    fn server_oidc_loopback_validates_state_and_delivers_code() -> Result<()> {
        let expected_state = state();
        let challenge = "b".repeat(43);
        let probe = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let port = probe.local_addr()?.port();
        drop(probe);
        let callback_uri = format!("http://127.0.0.1:{port}/callback");
        let mut auth_url = Url::parse("https://idp.example/authorize")?;
        for (k, v) in [
            ("response_type", "code"),
            ("client_id", "xcast-cli"),
            ("redirect_uri", callback_uri.as_str()),
            ("state", expected_state.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ] {
            auth_url.query_pairs_mut().append_pair(k, v);
        }

        // State mismatch rejected before binding or opening browser.
        assert!(authorize_server_oidc_with(
            auth_url.as_str(),
            &state(),
            &AtomicBool::new(false),
            |_| panic!("must not open browser on state mismatch"),
        )
        .is_err());

        let expected_url = auth_url.to_string();
        let state_for_req = expected_state.clone();
        let delivered = authorize_server_oidc_with(
            &expected_url,
            &expected_state,
            &AtomicBool::new(false),
            |opened| {
                assert_eq!(opened.as_str(), expected_url);
                thread::spawn(move || {
                    let client = reqwest::blocking::Client::new();
                    let wrong_path = client
                        .get(format!("http://127.0.0.1:{port}/other?state=x&code=y"))
                        .send()
                        .unwrap();
                    assert_eq!(wrong_path.status().as_u16(), 400);
                    let wrong_state = client
                        .get(format!(
                            "http://127.0.0.1:{port}/callback?state=wrong_state_value_12345&code=bad"
                        ))
                        .send()
                        .unwrap();
                    assert_eq!(wrong_state.status().as_u16(), 400);
                    let matched = client
                        .get(format!(
                            "http://127.0.0.1:{port}/callback?state={state_for_req}&code=oidc-auth-code-123"
                        ))
                        .send()
                        .unwrap();
                    assert_eq!(matched.status().as_u16(), 200);
                });
                Ok(())
            },
        )?;
        assert_eq!(delivered, "oidc-auth-code-123");
        Ok(())
    }

    #[test]
    fn server_saml_loopback_validates_params_and_delivers_code() -> Result<()> {
        let expected_state = state();
        let probe = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let port = probe.local_addr()?.port();
        drop(probe);
        let callback_uri = format!("http://127.0.0.1:{port}/callback");
        let mut auth_url = Url::parse("https://idp.example/saml")?;
        auth_url
            .query_pairs_mut()
            .append_pair("SAMLRequest", "fZJNT8MwDIbv")
            .append_pair("RelayState", expected_state.as_str());

        assert!(authorize_server_saml_with(
            auth_url.as_str(),
            &callback_uri,
            &state(),
            None,
            &AtomicBool::new(false),
            |_| panic!("must not open browser on RelayState mismatch"),
        )
        .is_err());

        let expected_url = auth_url.to_string();
        let state_for_req = expected_state.clone();
        let delivered = authorize_server_saml_with(
            &expected_url,
            &callback_uri,
            &expected_state,
            None,
            &AtomicBool::new(false),
            |opened| {
                assert_eq!(opened.as_str(), expected_url);
                thread::spawn(move || {
                    let client = reqwest::blocking::Client::new();
                    let matched = client
                        .get(format!(
                            "http://127.0.0.1:{port}/callback?state={state_for_req}&code=saml-code-123"
                        ))
                        .send()
                        .unwrap();
                    assert_eq!(matched.status().as_u16(), 200);
                });
                Ok(())
            },
        )?;
        assert_eq!(delivered, "saml-code-123");
        Ok(())
    }
}
