use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{
    blocking::Client,
    header::{HeaderMap, AUTHORIZATION, CONTENT_TYPE, COOKIE, LOCATION, PROXY_AUTHORIZATION},
    redirect::Policy,
    Method, Url,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Read,
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RedirectMode {
    Manual,
    Error,
    Follow,
}

#[derive(Default)]
pub struct Requests(HashMap<String, Arc<State>>);
#[derive(Default)]
struct State {
    cancelled: AtomicBool,
    finished: AtomicBool,
}

pub struct Request {
    payload: Value,
    state: Arc<State>,
    allow_private_network: bool,
    #[cfg(test)]
    skip_initial_ssrf_check: bool,
}

/// Host-level explicit opt-in for local development workflows that intentionally
/// target localhost or private-network endpoints. Untrusted extensions can never
/// set host environment variables.
pub fn env_allows_private_network() -> bool {
    std::env::var("XCAST_EXTENSION_ALLOW_PRIVATE_NETWORK")
        .ok()
        .as_deref()
        == Some("1")
}

impl Requests {
    #[allow(dead_code)]
    pub fn start(&mut self, payload: &Value) -> Result<Request> {
        self.start_with_private_network(payload, false)
    }

    pub fn start_with_private_network(
        &mut self,
        payload: &Value,
        allow_private_network: bool,
    ) -> Result<Request> {
        self.0
            .retain(|_, state| !state.finished.load(Ordering::Acquire));
        let id = payload["requestId"]
            .as_str()
            .context("HTTP request id required")?;
        if id.is_empty() || id.len() > 128 || self.0.contains_key(id) {
            bail!("invalid HTTP request id");
        }
        if self.0.len() >= 4 {
            bail!("at most four HTTP requests may run per extension session");
        }
        let state = Arc::new(State::default());
        self.0.insert(id.to_owned(), state.clone());
        Ok(Request {
            payload: payload.clone(),
            state,
            allow_private_network,
            #[cfg(test)]
            skip_initial_ssrf_check: false,
        })
    }

    pub fn cancel(&mut self, payload: &Value) -> Result<Value> {
        let id = payload["requestId"]
            .as_str()
            .context("HTTP request id required")?;
        if let Some(state) = self.0.get(id) {
            state.cancelled.store(true, Ordering::Release);
        }
        Ok(Value::Null)
    }
}

impl Drop for Requests {
    fn drop(&mut self) {
        for state in self.0.values() {
            state.cancelled.store(true, Ordering::Release);
        }
    }
}

impl Request {
    #[allow(dead_code)]
    pub fn allow_private_network(mut self, allow: bool) -> Self {
        self.allow_private_network = allow;
        self
    }

    #[cfg(test)]
    fn skip_initial_ssrf_for_redirect_test(mut self) -> Self {
        self.skip_initial_ssrf_check = true;
        self
    }

    pub fn run(self) -> Result<Value> {
        let result = self.execute_inner(None);
        self.state.finished.store(true, Ordering::Release);
        result
    }

    /// Execute while forwarding response headers and body chunks to the bridge.
    /// The final value is retained for callers that need a normal host result.
    pub fn run_stream<F>(self, mut callback: F) -> Result<Value>
    where
        F: FnMut(Value) -> Result<()>,
    {
        let result = self.execute_inner(Some(&mut callback));
        self.state.finished.store(true, Ordering::Release);
        result
    }

    fn check_cancelled(&self) -> Result<()> {
        if self.state.cancelled.load(Ordering::Acquire) {
            bail!("HTTP request aborted");
        }
        Ok(())
    }

    fn execute_inner(
        &self,
        mut stream: Option<&mut dyn FnMut(Value) -> Result<()>>,
    ) -> Result<Value> {
        self.check_cancelled()?;
        let payload = &self.payload;
        let raw_url = payload["url"].as_str().context("HTTP URL required")?;
        if raw_url.len() > 16 * 1024 {
            bail!("HTTP URL exceeds 16 KiB");
        }
        let initial_url = Url::parse(raw_url)?;
        if !basic_http_url(&initial_url) {
            bail!("HTTP(S) URL without credentials required");
        }
        let initial_bypass = self.allow_private_network || {
            #[cfg(test)]
            {
                self.skip_initial_ssrf_check
            }
            #[cfg(not(test))]
            {
                false
            }
        };
        if !valid_url_with_policy(&initial_url, initial_bypass) {
            bail!("HTTP request to private, loopback, or local network address is blocked");
        }
        let mut method = Method::from_bytes(
            payload["method"]
                .as_str()
                .context("HTTP method required")?
                .as_bytes(),
        )?;
        if matches!(method, Method::CONNECT | Method::TRACE) || method.as_str() == "TRACK" {
            bail!("HTTP method is unavailable");
        }
        let values = payload["headers"]
            .as_array()
            .context("HTTP headers required")?;
        if values.len() > 128 || payload["headers"].to_string().len() > 64 * 1024 {
            bail!("HTTP headers exceed limit");
        }
        let mut headers = HeaderMap::new();
        for pair in values {
            let pair = pair
                .as_array()
                .filter(|pair| pair.len() == 2)
                .context("invalid HTTP header")?;
            let name = reqwest::header::HeaderName::from_bytes(
                pair[0]
                    .as_str()
                    .context("invalid HTTP header name")?
                    .as_bytes(),
            )?;
            if matches!(
                name.as_str(),
                "host"
                    | "content-length"
                    | "transfer-encoding"
                    | "connection"
                    | "upgrade"
                    | "proxy-authorization"
                    | "proxy-connection"
            ) {
                bail!("HTTP transport header cannot be overridden");
            }
            headers.append(
                name,
                pair[1]
                    .as_str()
                    .context("invalid HTTP header value")?
                    .parse()?,
            );
        }
        let mut body = if let Some(body) = payload.get("body") {
            let body = body.as_str().context("invalid HTTP body")?;
            if body.len() > 350_000 {
                bail!("HTTP request body exceeds 256 KiB");
            }
            let bytes = STANDARD.decode(body)?;
            if bytes.len() > 256 * 1024 {
                bail!("HTTP request body exceeds 256 KiB");
            }
            if matches!(method, Method::GET | Method::HEAD) {
                bail!("GET/HEAD requests cannot have a body");
            }
            Some(bytes)
        } else {
            None
        };
        let redirect_mode = match payload["redirect"].as_str() {
            Some("manual") => RedirectMode::Manual,
            Some("error") => RedirectMode::Error,
            Some("follow") => RedirectMode::Follow,
            _ => bail!("invalid HTTP redirect mode"),
        };

        let mut current_url = initial_url;
        let mut hops = 0usize;
        let mut response = loop {
            self.check_cancelled()?;
            let bypass_ssrf = self.allow_private_network || {
                #[cfg(test)]
                {
                    self.skip_initial_ssrf_check && hops == 0
                }
                #[cfg(not(test))]
                {
                    false
                }
            };
            let pinned = resolve_and_validate_url(&current_url, bypass_ssrf)?;
            let mut builder = Client::builder()
                .timeout(Duration::from_secs(15))
                .connect_timeout(Duration::from_secs(5))
                .redirect(Policy::none());
            if !bypass_ssrf {
                // Prevent environment proxies from bypassing SSRF DNS/IP pinning.
                builder = builder.no_proxy();
            }
            if let Some((ref domain, ref addrs)) = pinned {
                builder = builder.resolve_to_addrs(domain, addrs);
            }
            let client = builder.build()?;
            let mut request = client
                .request(method.clone(), current_url.clone())
                .headers(headers.clone());
            if let Some(ref body_bytes) = body {
                request = request.body(body_bytes.clone());
            }
            let response = request.send().context("HTTP request failed")?;
            self.check_cancelled()?;
            let status_code = response.status().as_u16();
            let is_redirect = matches!(status_code, 301 | 302 | 303 | 307 | 308)
                && response.headers().contains_key(LOCATION);
            if !is_redirect {
                break response;
            }
            match redirect_mode {
                RedirectMode::Manual => break response,
                RedirectMode::Error => bail!("HTTP redirect is disabled"),
                RedirectMode::Follow => {
                    if hops >= MAX_REDIRECTS {
                        bail!("HTTP redirect exceeds limit");
                    }
                    let location = response
                        .headers()
                        .get(LOCATION)
                        .context("HTTP redirect missing Location header")?
                        .to_str()
                        .context("invalid HTTP redirect Location header")?;
                    let next_url = current_url
                        .join(location)
                        .context("invalid HTTP redirect URL")?;
                    if !basic_http_url(&next_url) {
                        bail!("HTTP redirect target has an invalid URL");
                    }
                    if !valid_url_with_policy(&next_url, self.allow_private_network) {
                        bail!("HTTP redirect to private, loopback, or local network address is blocked");
                    }
                    let same_origin = current_url.scheme() == next_url.scheme()
                        && current_url.host_str() == next_url.host_str()
                        && current_url.port_or_known_default() == next_url.port_or_known_default();
                    if !same_origin {
                        headers.remove(AUTHORIZATION);
                        headers.remove(COOKIE);
                        headers.remove(PROXY_AUTHORIZATION);
                    }
                    if status_code == 303 && !matches!(method, Method::GET | Method::HEAD)
                        || matches!(status_code, 301 | 302) && method == Method::POST
                    {
                        method = Method::GET;
                        body = None;
                        headers.remove(CONTENT_TYPE);
                    }
                    current_url = next_url;
                    hops += 1;
                }
            }
        };

        if response
            .content_length()
            .is_some_and(|size| size > MAX_BODY as u64)
        {
            bail!("HTTP response exceeds 2 MiB");
        }
        let status = response.status();
        let url = response.url().to_string();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| Ok(json!([name.as_str(), value.to_str()?])))
            .collect::<Result<Vec<Value>>>()?;
        if serde_json::to_vec(&headers)?.len() > 64 * 1024 {
            bail!("HTTP response headers exceed 64 KiB");
        }
        if let Some(callback) = stream.as_mut() {
            callback(json!({"kind":"headers", "status":status.as_u16(),
                "statusText":status.canonical_reason().unwrap_or(""), "url":url,
                "headers":headers}))?;
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            self.check_cancelled()?;
            let count = response.read(&mut chunk)?;
            if count == 0 {
                break;
            }
            if body.len() + count > MAX_BODY {
                bail!("HTTP response exceeds 2 MiB");
            }
            body.extend_from_slice(&chunk[..count]);
            if let Some(callback) = stream.as_mut() {
                callback(json!({"kind":"data", "body":STANDARD.encode(&chunk[..count])}))?;
            }
        }
        self.check_cancelled()?;
        if let Some(callback) = stream.as_mut() {
            callback(json!({"kind":"end"}))?;
        }
        Ok(
            json!({"status":status.as_u16(), "statusText":status.canonical_reason().unwrap_or(""),
            "url":url, "headers":headers, "body":STANDARD.encode(body)}),
        )
    }
}

fn basic_http_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
}

pub(crate) fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            a == 0
                || a == 10
                || a == 127
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192
                    && (b == 168
                        || (b == 0 && (c == 0 || c == 2))
                        || (b == 88 && c == 99)))
                || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113)
        }
        IpAddr::V6(v6) => {
            // Block all IPv4-mapped IPv6 addresses (::ffff:0:0/96) and non-global ranges.
            if v6.to_ipv4_mapped().is_some()
                || v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
            {
                return true;
            }
            let s = v6.segments();
            !(0x2000..0x4000).contains(&s[0])
                || s[0] == 0x2002
                || (s[0] == 0x2001
                    && (s[1] == 0x0000
                        || (s[1] == 0x0002 && s[2] == 0x0000)
                        || (s[1] & 0xfff0) == 0x0010
                        || (s[1] & 0xfff0) == 0x0020
                        || s[1] == 0x0db8))
                || (s[0] == 0x3fff && (s[1] & 0xf000) == 0x0000)
        }
    }
}

fn parse_ip_host(url: &Url) -> Option<IpAddr> {
    if url.domain().is_some() {
        return None;
    }
    let raw = url.host_str()?;
    raw.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .ok()
}

fn is_forbidden_local_domain(domain: &str) -> bool {
    let lower = domain.trim_end_matches('.').to_ascii_lowercase();
    lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".home.arpa")
        || !lower.contains('.')
}

pub(crate) fn valid_url_with_policy(url: &Url, allow_private_network: bool) -> bool {
    if !basic_http_url(url) {
        return false;
    }
    if allow_private_network {
        return true;
    }
    if let Some(domain) = url.domain() {
        return !is_forbidden_local_domain(domain);
    }
    parse_ip_host(url).is_some_and(|ip| !is_blocked_ip(ip))
}

#[allow(dead_code)]
fn valid_url(url: &Url) -> bool {
    valid_url_with_policy(url, false)
}

fn resolve_and_validate_url(
    url: &Url,
    allow_private_network: bool,
) -> Result<Option<(String, Vec<SocketAddr>)>> {
    resolve_and_validate_url_with(url, allow_private_network, |domain, port| {
        Ok((domain, port).to_socket_addrs()?.collect())
    })
}

fn resolve_and_validate_url_with<F>(
    url: &Url,
    allow_private_network: bool,
    resolve: F,
) -> Result<Option<(String, Vec<SocketAddr>)>>
where
    F: FnOnce(&str, u16) -> Result<Vec<SocketAddr>>,
{
    if !basic_http_url(url) {
        bail!("HTTP(S) URL without credentials required");
    }
    if allow_private_network {
        return Ok(None);
    }
    if !valid_url_with_policy(url, false) {
        bail!("HTTP request to private, loopback, or local network address is blocked");
    }
    if let Some(domain) = url.domain() {
        let port = url
            .port_or_known_default()
            .context("HTTP URL port required")?;
        let addrs = resolve(domain, port).context("HTTP host DNS lookup failed")?;
        if addrs.is_empty() {
            bail!("HTTP host resolved to no addresses");
        }
        if addrs.iter().any(|addr| is_blocked_ip(addr.ip())) {
            bail!("HTTP host resolved to a blocked private, loopback, or link-local IP address");
        }
        return Ok(Some((domain.to_owned(), addrs)));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    fn payload(url: &str) -> Value {
        json!({"url":url,"requestId":"test","method":"GET","headers":[],"redirect":"follow"})
    }

    #[test]
    fn validates_requests_before_network_and_bounds_concurrency() {
        let mut requests = Requests::default();
        for url in [
            "file:///etc/passwd",
            "ftp://example.com",
            "http://user:pass@example.com",
        ] {
            assert!(requests.start(&payload(url)).unwrap().run().is_err());
        }
        let mut value = payload("https://example.com/resource");
        value["headers"] = json!([["Host", "example.com"]]);
        assert!(requests
            .start(&value)
            .unwrap()
            .run()
            .unwrap_err()
            .to_string()
            .contains("transport header"));
        let mut jobs = Vec::new();
        for id in 0..4 {
            value["requestId"] = json!(id.to_string());
            jobs.push(requests.start(&value).unwrap());
        }
        value["requestId"] = json!("overflow");
        assert!(requests.start(&value).is_err());
        requests.cancel(&json!({"requestId":"0"})).unwrap();
        assert!(jobs
            .remove(0)
            .run()
            .unwrap_err()
            .to_string()
            .contains("aborted"));
        assert!(requests.start(&value).is_ok());
    }

    #[test]
    fn ssrf_guard_blocks_private_loopback_metadata_and_dns_by_default() {
        for blocked in [
            "http://127.0.0.1/",
            "http://127.1.2.3:8080/api",
            "http://[::1]:8267/mcp",
            "http://localhost:8267/mcp",
            "http://sub.localhost/test",
            "http://printer.local/",
            "http://metadata.google.internal/",
            "http://10.0.0.1/",
            "http://172.16.0.1/",
            "http://172.31.255.254/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[fe80::1]/",
            "http://100.64.0.1/",
            "http://100.127.255.254/",
            "http://[fc00::1]/",
            "http://[fd12:3456::1]/",
            "http://0.0.0.0/",
            "http://[::]/",
            "http://224.0.0.1/",
            "http://255.255.255.255/",
            "http://[ff02::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:10.0.0.1]/",
            "http://[::ffff:169.254.169.254]/",
            "http://[::ffff:8.8.8.8]/",
            "http://2130706433/", // decimal 127.0.0.1 normalized by URL parser
        ] {
            let parsed = Url::parse(blocked).unwrap();
            assert!(!valid_url(&parsed), "expected blocked by default: {blocked}");
            assert!(
                valid_url_with_policy(&parsed, true),
                "expected allowed with explicit private-network opt-in: {blocked}"
            );
        }

        // Public boundary IPs and public domains are allowed statically.
        for allowed in [
            "https://1.1.1.1/",
            "https://93.184.216.34/",
            "https://172.15.255.255/",
            "https://172.32.0.1/",
            "https://100.63.255.255/",
            "https://100.128.0.1/",
            "https://[2606:4700:4700::1111]/",
            "https://api.github.com/repos",
        ] {
            let parsed = Url::parse(allowed).unwrap();
            assert!(valid_url(&parsed), "expected public allowed: {allowed}");
        }

        // Default Requests::start denies real 127.0.0.1 listener without connecting.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut requests = Requests::default();
        let err = requests
            .start(&payload(&format!("http://{address}/secret")))
            .unwrap()
            .run()
            .unwrap_err()
            .to_string();
        assert!(err.contains("blocked"), "unexpected error: {err}");
        assert!(
            listener.accept().is_err(),
            "SSRF guard must block before opening any TCP connection"
        );

        // Resolved DNS IP validation blocks private/loopback/mixed DNS answers and pins public IPs.
        let domain_url = Url::parse("https://api.example.com/v1").unwrap();
        for bad_addrs in [
            vec!["127.0.0.1:443".parse().unwrap()],
            vec!["10.0.0.5:443".parse().unwrap()],
            vec!["169.254.169.254:443".parse().unwrap()],
            vec!["[::1]:443".parse().unwrap()],
            vec!["[::ffff:127.0.0.1]:443".parse().unwrap()],
            vec!["[fe80::1]:443".parse().unwrap()],
            vec!["[fc00::1]:443".parse().unwrap()],
            vec![
                "93.184.216.34:443".parse().unwrap(),
                "127.0.0.1:443".parse().unwrap(),
            ],
        ] {
            let err = resolve_and_validate_url_with(&domain_url, false, |_, _| Ok(bad_addrs))
                .unwrap_err()
                .to_string();
            assert!(err.contains("blocked"), "unexpected DNS error: {err}");
        }
        let pinned = resolve_and_validate_url_with(&domain_url, false, |_, _| {
            Ok(vec!["93.184.216.34:443".parse().unwrap()])
        })
        .unwrap()
        .unwrap();
        assert_eq!(pinned.0, "api.example.com");
        assert_eq!(pinned.1, vec!["93.184.216.34:443".parse::<SocketAddr>().unwrap()]);
    }

    #[test]
    fn ssrf_guard_blocks_redirect_to_localhost_and_allows_explicit_opt_in() {
        let secret_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let secret_addr = secret_listener.local_addr().unwrap();
        secret_listener.set_nonblocking(true).unwrap();

        let redirect_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let redirect_addr = redirect_listener.local_addr().unwrap();
        let target_url = format!("http://{secret_addr}/internal-secret");
        let redirect_server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = redirect_listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 302 Found\r\nLocation: {target_url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });

        // 1. Default policy (allow_private_network=false): even if hop 0 were public,
        // redirect target http://127.0.0.1:<secret>/internal-secret MUST be blocked.
        let mut requests = Requests::default();
        let err = requests
            .start(&payload(&format!("http://{redirect_addr}/start")))
            .unwrap()
            .skip_initial_ssrf_for_redirect_test()
            .run()
            .unwrap_err()
            .to_string();
        assert!(err.contains("blocked"), "redirect must be blocked: {err}");
        assert!(
            secret_listener.accept().is_err(),
            "blocked redirect target must never be contacted"
        );

        // 2. Explicit opt-in (allow_private_network=true): redirect to localhost succeeds.
        secret_listener.set_nonblocking(false).unwrap();
        let secret_server = thread::spawn(move || {
            let (mut stream, _) = secret_listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
        });
        let result = requests
            .start_with_private_network(&payload(&format!("http://{redirect_addr}/start")), true)
            .unwrap()
            .run()
            .unwrap();
        assert_eq!(result["status"], 200);
        assert_eq!(result["body"], STANDARD.encode(b"ok"));

        redirect_server.join().unwrap();
        secret_server.join().unwrap();
    }

    #[test]
    fn returns_http_errors_and_binary_responses_and_limits_response_size() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for response in [
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 3\r\nContent-Type: application/octet-stream\r\n\r\n\0\x01\xff".as_slice(),
                b"HTTP/1.1 200 OK\r\nContent-Length: 2097153\r\n\r\n".as_slice(),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop { let mut line = String::new(); reader.read_line(&mut line).unwrap(); if line == "\r\n" { break; } }
                stream.write_all(response).unwrap();
            }
        });
        let mut requests = Requests::default();
        let value = payload(&format!("http://{address}/test"));
        let result = requests
            .start_with_private_network(&value, true)
            .unwrap()
            .run()
            .unwrap();
        assert_eq!(result["status"], 503);
        assert_eq!(result["body"], STANDARD.encode([0, 1, 255]));
        assert!(requests
            .start_with_private_network(&value, true)
            .unwrap()
            .run()
            .unwrap_err()
            .to_string()
            .contains("2 MiB"));
        server.join().unwrap();
    }

    #[test]
    fn stream_forwards_headers_before_response_eof() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (data_seen_tx, data_seen_rx) = std::sync::mpsc::channel::<()>();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
                .unwrap();
            stream.flush().unwrap();
            stream.write_all(b"1\r\nx\r\n").unwrap();
            stream.flush().unwrap();
            data_seen_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("host forwarded data before EOF");
            stream.write_all(b"0\r\n\r\n").unwrap();
        });
        let mut requests = Requests::default();
        let request = requests
            .start_with_private_network(&payload(&format!("http://{address}/stream")), true)
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (result_tx, result_rx) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let result = request.run_stream(|chunk| {
                tx.send(chunk).unwrap();
                Ok(())
            });
            result_tx.send(result).unwrap();
        });
        let first = rx
            .recv_timeout(Duration::from_millis(100))
            .unwrap_or_else(|error| {
                panic!(
                    "headers before body EOF: {error}; worker={:?}",
                    result_rx.try_recv()
                )
            });
        assert_eq!(first["kind"], "headers");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap()["kind"],
            "data"
        );
        data_seen_tx.send(()).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap()["kind"],
            "end"
        );
        assert!(result_rx
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .is_ok());
        worker.join().unwrap();
        server.join().unwrap();
    }
}
