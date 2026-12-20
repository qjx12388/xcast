//! Dynamic system proxy and bounded safe PAC resolution for trusted AI provider calls.
//! Untrusted extension HTTP and SSRF-pinned fetchers must NOT use this module.
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyRoute {
    Direct,
    Proxy(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemProxySnapshot {
    pub http_proxy: Option<String>,
    pub https_proxy: Option<String>,
    pub all_proxy: Option<String>,
    pub pac_url: Option<String>,
    pub no_proxy: Vec<String>,
}

fn validate_proxy_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
        return None;
    }
    let normalized = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    let parsed = reqwest::Url::parse(&normalized).ok()?;
    if !matches!(
        parsed.scheme(),
        "http" | "https" | "socks5" | "socks5h" | "socks"
    ) {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_empty() {
        return None;
    }
    if let Some(port) = parsed.port() {
        if port == 0 {
            return None;
        }
    }
    Some(normalized)
}

fn parse_host_port(host: Option<String>, port: Option<String>) -> Option<String> {
    let h = host?.trim().to_owned();
    if h.is_empty() || h.chars().any(char::is_control) {
        return None;
    }
    match port.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => {
            let num: u16 = p.parse().ok()?;
            if num == 0 {
                return None;
            }
            validate_proxy_url(&format!("http://{h}:{num}"))
        }
        None => validate_proxy_url(&format!("http://{h}")),
    }
}

pub fn parse_scutil_proxy_output(output: &str) -> SystemProxySnapshot {
    let mut http_enable = false;
    let mut http_host = None;
    let mut http_port = None;
    let mut https_enable = false;
    let mut https_host = None;
    let mut https_port = None;
    let mut pac_enable = false;
    let mut pac_url = None;
    let mut no_proxy = Vec::new();
    let mut in_exceptions = false;

    for raw_line in output.lines() {
        let line = raw_line.trim();
        if in_exceptions {
            if line == "}" {
                in_exceptions = false;
                continue;
            }
            if let Some((_, val)) = line.split_once(':') {
                let pat = val.trim();
                if !pat.is_empty() {
                    no_proxy.push(pat.to_owned());
                }
            }
            continue;
        }
        if line.starts_with("ExceptionsList") && line.contains('<') {
            in_exceptions = true;
            continue;
        }
        let Some((key, val)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "HTTPEnable" => http_enable = val == "1",
            "HTTPProxy" => http_host = Some(val.to_owned()),
            "HTTPPort" => http_port = Some(val.to_owned()),
            "HTTPSEnable" => https_enable = val == "1",
            "HTTPSProxy" => https_host = Some(val.to_owned()),
            "HTTPSPort" => https_port = Some(val.to_owned()),
            "ProxyAutoConfigEnable" => pac_enable = val == "1",
            "ProxyAutoConfigURLString"
                if !val.is_empty() && !val.chars().any(char::is_control) =>
            {
                pac_url = Some(val.to_owned());
            }
            _ => {}
        }
    }

    SystemProxySnapshot {
        http_proxy: if http_enable {
            parse_host_port(http_host, http_port)
        } else {
            None
        },
        https_proxy: if https_enable {
            parse_host_port(https_host, https_port)
        } else {
            None
        },
        all_proxy: None,
        pac_url: if pac_enable { pac_url } else { None },
        no_proxy,
    }
}

pub fn read_env_proxy_snapshot() -> SystemProxySnapshot {
    let get = |upper: &str, lower: &str| {
        std::env::var(upper)
            .ok()
            .or_else(|| std::env::var(lower).ok())
            .and_then(|v| validate_proxy_url(&v))
    };
    let no_proxy = std::env::var("NO_PROXY")
        .ok()
        .or_else(|| std::env::var("no_proxy").ok())
        .map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    SystemProxySnapshot {
        http_proxy: get("HTTP_PROXY", "http_proxy"),
        https_proxy: get("HTTPS_PROXY", "https_proxy"),
        all_proxy: get("ALL_PROXY", "all_proxy"),
        pac_url: None,
        no_proxy,
    }
}

pub fn detect_system_proxy() -> SystemProxySnapshot {
    #[cfg(target_os = "macos")]
    {
        let mut snap = read_env_proxy_snapshot();
        if snap.http_proxy.is_none() && snap.https_proxy.is_none() && snap.all_proxy.is_none() {
            if let Ok(output) = std::process::Command::new("/usr/sbin/scutil")
                .arg("--proxy")
                .output()
            {
                if output.status.success() {
                    let sys = parse_scutil_proxy_output(&String::from_utf8_lossy(&output.stdout));
                    if snap.http_proxy.is_none() {
                        snap.http_proxy = sys.http_proxy;
                    }
                    if snap.https_proxy.is_none() {
                        snap.https_proxy = sys.https_proxy;
                    }
                    if snap.pac_url.is_none() {
                        snap.pac_url = sys.pac_url;
                    }
                    for pat in sys.no_proxy {
                        if !snap.no_proxy.contains(&pat) {
                            snap.no_proxy.push(pat);
                        }
                    }
                }
            }
        }
        snap
    }
    #[cfg(not(target_os = "macos"))]
    {
        read_env_proxy_snapshot()
    }
}

pub fn is_local_bypass_host(host: &str) -> bool {
    let clean = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty()
        || clean == "localhost"
        || clean.ends_with(".localhost")
        || clean.ends_with(".local")
    {
        return true;
    }
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

pub fn host_matches_no_proxy(host: &str, patterns: &[String]) -> bool {
    let clean_host = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    for raw in patterns {
        let mut pat = raw.trim().to_ascii_lowercase();
        if pat.is_empty() {
            continue;
        }
        if pat == "*" {
            return true;
        }
        if let Some((h, port)) = pat.rsplit_once(':') {
            if port.bytes().all(|b| b.is_ascii_digit()) {
                pat = h.to_owned();
            }
        }
        let pat = pat
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.');
        if let Some(suffix) = pat.strip_prefix("*.") {
            if clean_host == suffix || clean_host.ends_with(&format!(".{suffix}")) {
                return true;
            }
        } else if let Some(suffix) = pat.strip_prefix('.') {
            if clean_host == suffix || clean_host.ends_with(&format!(".{suffix}")) {
                return true;
            }
        } else if clean_host == pat || clean_host.ends_with(&format!(".{pat}")) {
            return true;
        }
    }
    false
}

fn simple_wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut match_ti = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            match_ti = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn parse_pac_return(value: &str) -> ProxyRoute {
    for entry in value.split(';') {
        let trimmed = entry.trim();
        let upper = trimmed.to_ascii_uppercase();
        if upper == "DIRECT" {
            return ProxyRoute::Direct;
        }
        if let Some(rest) = trimmed
            .strip_prefix("PROXY ")
            .or_else(|| trimmed.strip_prefix("proxy "))
        {
            if let Some(url) = validate_proxy_url(&format!("http://{}", rest.trim())) {
                return ProxyRoute::Proxy(url);
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("HTTPS ")
            .or_else(|| trimmed.strip_prefix("https "))
        {
            if let Some(url) = validate_proxy_url(&format!("https://{}", rest.trim())) {
                return ProxyRoute::Proxy(url);
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("SOCKS5 ")
            .or_else(|| trimmed.strip_prefix("socks5 "))
            .or_else(|| trimmed.strip_prefix("SOCKS "))
            .or_else(|| trimmed.strip_prefix("socks "))
        {
            if let Some(url) = validate_proxy_url(&format!("socks5://{}", rest.trim())) {
                return ProxyRoute::Proxy(url);
            }
        }
    }
    ProxyRoute::Direct
}

fn extract_quoted_arg(raw: &str, func_name: &str) -> Option<String> {
    let idx = raw.find(func_name)?;
    let rest = &raw[idx + func_name.len()..];
    let after_comma = rest.split_once(',')?.1.trim_start();
    let quote = after_comma.chars().next()?;
    if !matches!(quote, '"' | '\'') {
        return None;
    }
    let inner = &after_comma[quote.len_utf8()..];
    let end = inner.find(quote)?;
    Some(inner[..end].to_owned())
}

/// Pure-Rust, bounded, no-eval PAC evaluator covering common corporate PAC rules.
pub fn evaluate_pac_script_for_url(pac_script: &str, url: &str) -> ProxyRoute {
    if pac_script.len() > 64 * 1024 {
        return ProxyRoute::Direct;
    }
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return ProxyRoute::Direct;
    };
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return ProxyRoute::Direct;
    };
    if is_local_bypass_host(&host) {
        return ProxyRoute::Direct;
    }

    for line in pac_script.lines().take(512) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        if let Some((_, ret_part)) = trimmed.split_once("return ") {
            let ret_val = ret_part
                .split([';', '}'])
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches(['"', '\'']);
            if trimmed.starts_with("if") {
                let matched = if trimmed.contains("isPlainHostName(") {
                    !host.contains('.')
                } else if let Some(domain) = extract_quoted_arg(trimmed, "dnsDomainIs(") {
                    let d = domain.trim_start_matches('.').to_ascii_lowercase();
                    host == d || host.ends_with(&format!(".{d}"))
                } else if let Some(pat) = extract_quoted_arg(trimmed, "shExpMatch(") {
                    simple_wildcard_match(&pat, &host)
                } else {
                    false
                };
                if matched {
                    return parse_pac_return(ret_val);
                }
            } else {
                return parse_pac_return(ret_val);
            }
        }
    }
    ProxyRoute::Direct
}

pub fn resolve_proxy_for_url(url: &str, snapshot: &SystemProxySnapshot) -> ProxyRoute {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return ProxyRoute::Direct;
    };
    let Some(host) = parsed.host_str() else {
        return ProxyRoute::Direct;
    };
    if is_local_bypass_host(host) || host_matches_no_proxy(host, &snapshot.no_proxy) {
        return ProxyRoute::Direct;
    }
    let chosen = match parsed.scheme() {
        "https" => snapshot.https_proxy.as_deref().or(snapshot.all_proxy.as_deref()),
        "http" => snapshot.http_proxy.as_deref().or(snapshot.all_proxy.as_deref()),
        _ => None,
    };
    match chosen.and_then(validate_proxy_url) {
        Some(proxy_url) => ProxyRoute::Proxy(proxy_url),
        None => ProxyRoute::Direct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_scutil_output_and_respects_local_and_no_proxy_bypasses() {
        let sample = r#"
<dictionary> {
  ExceptionsList : <array> {
    0 : *.local
    1 : 169.254/16
    2 : internal.corp
  }
  HTTPEnable : 1
  HTTPPort : 8080
  HTTPProxy : proxy.example.com
  HTTPSEnable : 1
  HTTPSPort : 8443
  HTTPSProxy : secure-proxy.example.com
  ProxyAutoConfigEnable : 1
  ProxyAutoConfigURLString : http://wpad.example.com/proxy.pac
}
"#;
        let snap = parse_scutil_proxy_output(sample);
        assert_eq!(
            snap.http_proxy.as_deref(),
            Some("http://proxy.example.com:8080")
        );
        assert_eq!(
            snap.https_proxy.as_deref(),
            Some("http://secure-proxy.example.com:8443")
        );
        assert_eq!(
            snap.pac_url.as_deref(),
            Some("http://wpad.example.com/proxy.pac")
        );
        assert_eq!(
            resolve_proxy_for_url("https://api.openai.com/v1/chat/completions", &snap),
            ProxyRoute::Proxy("http://secure-proxy.example.com:8443".into())
        );
        assert_eq!(
            resolve_proxy_for_url("http://127.0.0.1:11434/v1/models", &snap),
            ProxyRoute::Direct
        );
        assert_eq!(
            resolve_proxy_for_url("http://localhost:1234/v1/models", &snap),
            ProxyRoute::Direct
        );
        assert_eq!(
            resolve_proxy_for_url("https://llm.internal.corp/v1", &snap),
            ProxyRoute::Direct
        );
        assert!(validate_proxy_url("http://bad\nproxy:8080").is_none());
        assert!(validate_proxy_url("ftp://proxy.example.com:21").is_none());
        assert!(validate_proxy_url("http://proxy.example.com:0").is_none());
    }

    #[test]
    fn evaluates_bounded_pac_rules_safely() {
        let pac = r#"
function FindProxyForURL(url, host) {
  if (isPlainHostName(host)) return "DIRECT";
  if (dnsDomainIs(host, ".internal.example")) return "DIRECT";
  if (shExpMatch(host, "*.openai.com")) return "PROXY corp-proxy.example:3128; DIRECT";
  return "DIRECT";
}
"#;
        assert_eq!(
            evaluate_pac_script_for_url(pac, "http://ollama/v1/models"),
            ProxyRoute::Direct
        );
        assert_eq!(
            evaluate_pac_script_for_url(pac, "https://chat.internal.example/v1"),
            ProxyRoute::Direct
        );
        assert_eq!(
            evaluate_pac_script_for_url(pac, "https://api.openai.com/v1"),
            ProxyRoute::Proxy("http://corp-proxy.example:3128".into())
        );
        assert_eq!(
            evaluate_pac_script_for_url(pac, "https://127.0.0.1:8080/api"),
            ProxyRoute::Direct
        );
    }
}
