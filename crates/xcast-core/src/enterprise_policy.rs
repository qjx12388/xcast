//! Enterprise role-based permissions, CIDR IP matching, allow-lists, OS MDM policy
//! precedence, and offline stale-cache boundaries (`TEAM-02`). Unmanaged devices stay
//! completely unrestricted (`Ok(None)`).
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{focus::write_json_atomic, sync_config, SyncCategory, SyncCategorySettings};

const MAX_POLICY_FILE_BYTES: usize = 256 * 1024;
const MAX_LIST_ENTRIES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrgRole {
    Owner,
    Admin,
    SecurityAdmin,
    Member,
    Auditor,
}

impl OrgRole {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "owner" => Some(Self::Owner),
            "admin" => Some(Self::Admin),
            "security_admin" => Some(Self::SecurityAdmin),
            "member" => Some(Self::Member),
            "auditor" => Some(Self::Auditor),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::SecurityAdmin => "security_admin",
            Self::Member => "member",
            Self::Auditor => "auditor",
        }
    }

    pub fn can_manage_policy(self) -> bool {
        matches!(self, Self::Owner | Self::Admin | Self::SecurityAdmin)
    }

    pub fn can_read_audit(self) -> bool {
        matches!(
            self,
            Self::Owner | Self::Admin | Self::SecurityAdmin | Self::Auditor
        )
    }

    pub fn can_manage_members(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpCidr {
    V4 { network: u32, prefix: u8 },
    V6 { network: u128, prefix: u8 },
}

impl IpCidr {
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        ensure!(!trimmed.is_empty(), "IP/CIDR entry cannot be empty");
        if let Some((addr_str, prefix_str)) = trimmed.split_once('/') {
            let addr: IpAddr = addr_str.trim().parse().context("invalid CIDR IP address")?;
            let prefix: u8 = prefix_str.trim().parse().context("invalid CIDR prefix length")?;
            match addr {
                IpAddr::V4(v4) => {
                    ensure!(prefix <= 32, "IPv4 CIDR prefix must be 0..=32");
                    let mask = v4_mask(prefix);
                    Ok(Self::V4 {
                        network: u32::from(v4) & mask,
                        prefix,
                    })
                }
                IpAddr::V6(v6) => {
                    ensure!(prefix <= 128, "IPv6 CIDR prefix must be 0..=128");
                    let mask = v6_mask(prefix);
                    Ok(Self::V6 {
                        network: u128::from(v6) & mask,
                        prefix,
                    })
                }
            }
        } else {
            let addr: IpAddr = trimmed.parse().context("invalid IP address")?;
            match addr {
                IpAddr::V4(v4) => Ok(Self::V4 {
                    network: u32::from(v4),
                    prefix: 32,
                }),
                IpAddr::V6(v6) => Ok(Self::V6 {
                    network: u128::from(v6),
                    prefix: 128,
                }),
            }
        }
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match (*self, ip) {
            (Self::V4 { network, prefix }, IpAddr::V4(v4)) => {
                (u32::from(v4) & v4_mask(prefix)) == network
            }
            (Self::V6 { network, prefix }, IpAddr::V6(v6)) => {
                (u128::from(v6) & v6_mask(prefix)) == network
            }
            (Self::V6 { .. }, IpAddr::V4(v4)) => {
                let mapped = v4.to_ipv6_mapped();
                self.contains(IpAddr::V6(mapped))
            }
            (Self::V4 { .. }, IpAddr::V6(v6)) => v6
                .to_ipv4_mapped()
                .is_some_and(|v4| self.contains(IpAddr::V4(v4))),
        }
    }
}

fn v4_mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        !0u32 << (32 - prefix)
    }
}

fn v6_mask(prefix: u8) -> u128 {
    if prefix == 0 {
        0
    } else {
        !0u128 << (128 - prefix)
    }
}

fn default_one() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

fn default_audit_retention() -> u32 {
    365
}

fn default_stale_hours() -> u32 {
    168
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnterprisePolicy {
    #[serde(default = "default_one")]
    pub schema_version: u32,
    #[serde(default)]
    pub org_id: String,
    #[serde(default = "default_true")]
    pub sync_allowed: bool,
    #[serde(default)]
    pub sync_require_e2ee: bool,
    #[serde(default)]
    pub allowed_sync_categories: Vec<String>,
    #[serde(default = "default_true")]
    pub ai_allowed: bool,
    #[serde(default)]
    pub allowed_ai_providers: Vec<String>,
    #[serde(default)]
    pub allowed_ai_models: Vec<String>,
    #[serde(default)]
    pub allowed_extensions: Vec<String>,
    #[serde(default)]
    pub block_unlisted_extensions: bool,
    #[serde(default)]
    pub require_2fa: bool,
    #[serde(default)]
    pub require_sso: bool,
    #[serde(default)]
    pub ip_allowlist: Vec<String>,
    #[serde(default)]
    pub blocked_websites: Vec<String>,
    #[serde(default = "default_audit_retention")]
    pub audit_retention_days: u32,
    #[serde(default = "default_stale_hours")]
    pub policy_max_stale_hours: u32,
}

impl Default for EnterprisePolicy {
    fn default() -> Self {
        Self {
            schema_version: default_one(),
            org_id: String::new(),
            sync_allowed: true,
            sync_require_e2ee: false,
            allowed_sync_categories: Vec::new(),
            ai_allowed: true,
            allowed_ai_providers: Vec::new(),
            allowed_ai_models: Vec::new(),
            allowed_extensions: Vec::new(),
            block_unlisted_extensions: false,
            require_2fa: false,
            require_sso: false,
            ip_allowlist: Vec::new(),
            blocked_websites: Vec::new(),
            audit_retention_days: default_audit_retention(),
            policy_max_stale_hours: default_stale_hours(),
        }
    }
}

fn validate_string_list(items: &[String], label: &str) -> Result<()> {
    ensure!(
        items.len() <= MAX_LIST_ENTRIES,
        "{label} exceeds {MAX_LIST_ENTRIES} entries"
    );
    for entry in items {
        let trimmed = entry.trim();
        ensure!(
            !trimmed.is_empty() && trimmed.len() <= 256 && !trimmed.chars().any(char::is_control),
            "invalid {label} entry"
        );
    }
    Ok(())
}

/// Normalize and validate a single `blocked_websites` domain rule.
/// Accepts bare domains (`bank.com`), wildcard subdomain prefixes (`*.bank.com`, `.bank.com`),
/// or `http(s)://` URLs and normalizes them to a canonical lowercase hostname.
pub fn normalize_blocked_website(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.len() <= 256 && !trimmed.chars().any(char::is_control),
        "invalid blocked_websites entry"
    );
    let mut value = trimmed.to_ascii_lowercase();
    if let Some(scheme_idx) = value.find("://") {
        let scheme = &value[..scheme_idx];
        ensure!(
            scheme == "http" || scheme == "https",
            "blocked_websites URL must use http:// or https://"
        );
        value = value[scheme_idx + 3..].to_owned();
    }
    if let Some(cut) = value.find(['/', '?', '#']) {
        value.truncate(cut);
    }
    ensure!(
        !value.is_empty()
            && !value.contains('@')
            && !value.contains('\\')
            && !value.chars().any(char::is_whitespace),
        "invalid blocked_websites host"
    );

    if let Some(after_open) = value.strip_prefix('[') {
        let end = after_open
            .find(']')
            .context("malformed IPv6 host in blocked_websites")?;
        let inner = &after_open[..end];
        let tail = &after_open[end + 1..];
        if let Some(port_str) = tail.strip_prefix(':') {
            port_str
                .parse::<u16>()
                .context("invalid port in blocked_websites")?;
        } else {
            ensure!(tail.is_empty(), "invalid IPv6 host in blocked_websites");
        }
        let addr: Ipv6Addr = inner
            .parse()
            .context("invalid IPv6 address in blocked_websites")?;
        return Ok(addr.to_string());
    }

    if let Some((host_part, port_part)) = value.rsplit_once(':') {
        ensure!(
            !port_part.is_empty() && port_part.bytes().all(|b| b.is_ascii_digit()),
            "invalid port in blocked_websites"
        );
        port_part
            .parse::<u16>()
            .context("invalid port in blocked_websites")?;
        value = host_part.to_owned();
    }

    if let Some(rest) = value.strip_prefix("*.") {
        ensure!(
            !rest.starts_with('.'),
            "invalid wildcard domain in blocked_websites"
        );
        value = rest.to_owned();
    } else if let Some(rest) = value.strip_prefix('.') {
        ensure!(
            !rest.starts_with('.'),
            "invalid leading dot in blocked_websites"
        );
        value = rest.to_owned();
    }
    if let Some(stripped) = value.strip_suffix('.') {
        ensure!(
            !stripped.ends_with('.'),
            "invalid trailing dot in blocked_websites"
        );
        value = stripped.to_owned();
    }

    ensure!(
        !value.is_empty() && value.len() <= 253 && !value.contains('*') && !value.contains(".."),
        "invalid domain in blocked_websites"
    );
    if let Ok(ip) = value.parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    ensure!(
        value == "localhost" || value.contains('.'),
        "blocked_websites entry must be a valid domain"
    );
    for label in value.split('.') {
        ensure!(
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "invalid domain label in blocked_websites"
        );
    }
    Ok(value)
}

pub fn normalize_blocked_websites(items: &[String]) -> Result<Vec<String>> {
    ensure!(
        items.len() <= MAX_LIST_ENTRIES,
        "blocked_websites exceeds {MAX_LIST_ENTRIES} entries"
    );
    let mut out = Vec::with_capacity(items.len());
    for entry in items {
        let norm = normalize_blocked_website(entry)?;
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    Ok(out)
}

/// Extract a canonical lowercase hostname from a browser URL (pure std, no network).
pub fn extract_url_host(raw_url: &str) -> Option<String> {
    let mut s = raw_url.trim();
    if s.is_empty() || s.chars().any(char::is_control) {
        return None;
    }
    loop {
        let lower_prefix = s.get(..12).map(|p| p.to_ascii_lowercase());
        if lower_prefix.as_deref() == Some("view-source:") {
            s = s[12..].trim_start();
        } else {
            break;
        }
    }
    let scheme_end = s.find("://")?;
    let scheme = &s[..scheme_end];
    if scheme.is_empty()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let rest = &s[scheme_end + 3..];
    let authority = match rest.find(['/', '?', '#']) {
        Some(idx) => &rest[..idx],
        None => rest,
    };
    let hostport = match authority.rfind('@') {
        Some(idx) => &authority[idx + 1..],
        None => authority,
    };
    if hostport.is_empty() {
        return None;
    }
    let host = if let Some(after_open) = hostport.strip_prefix('[') {
        let end = after_open.find(']')?;
        let inner = &after_open[..end];
        if let Ok(v6) = inner.parse::<Ipv6Addr>() {
            v6.to_string()
        } else {
            inner.to_ascii_lowercase()
        }
    } else if let Some((h, port)) = hostport.rsplit_once(':') {
        if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            h.to_ascii_lowercase()
        } else {
            hostport.to_ascii_lowercase()
        }
    } else {
        hostport.to_ascii_lowercase()
    };
    let cleaned = host.trim_end_matches('.').to_owned();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Match a host against a blocked domain rule (exact domain OR any subdomain).
pub fn host_matches_blocked_domain(host: &str, blocked_pattern: &str) -> bool {
    let Ok(domain) = normalize_blocked_website(blocked_pattern) else {
        return false;
    };
    let raw_host = host.trim().trim_start_matches('[').trim_end_matches(']');
    let norm_host = if let Ok(ip) = raw_host.parse::<IpAddr>() {
        ip.to_string()
    } else {
        raw_host.trim_end_matches('.').to_ascii_lowercase()
    };
    if norm_host.is_empty() {
        return false;
    }
    if norm_host == domain {
        return true;
    }
    if domain.parse::<IpAddr>().is_ok() {
        return false;
    }
    norm_host.len() > domain.len() + 1
        && norm_host.ends_with(&domain)
        && norm_host.as_bytes()[norm_host.len() - domain.len() - 1] == b'.'
}

/// Check whether a URL matches any entry in `blocked_websites` (domain or subdomain).
pub fn url_matches_blocked_websites(raw_url: &str, blocked_websites: &[String]) -> bool {
    if blocked_websites.is_empty() {
        return false;
    }
    let Some(host) = extract_url_host(raw_url) else {
        return false;
    };
    blocked_websites
        .iter()
        .any(|entry| host_matches_blocked_domain(&host, entry))
}

fn pattern_matches(pattern: &str, value: &str) -> bool {
    let pat = pattern.trim().to_ascii_lowercase();
    let val = value.trim().to_ascii_lowercase();
    if let Some(prefix) = pat.strip_suffix('*') {
        val.starts_with(prefix)
    } else {
        val == pat
    }
}

fn parse_http_url(raw_url: &str) -> Result<(String, String, u16, String)> {
    let trimmed = raw_url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (scheme, rest) = if lower.starts_with("https://") {
        ("https".to_owned(), &trimmed[8..])
    } else if lower.starts_with("http://") {
        ("http".to_owned(), &trimmed[7..])
    } else {
        bail!("AI endpoint must use http:// or https://");
    };
    let (authority_raw, path_raw) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    ensure!(
        !authority_raw.is_empty() && !authority_raw.contains('@'),
        "AI endpoint must not embed credentials or lack a host"
    );
    let authority_no_q = authority_raw.split(['?', '#']).next().unwrap_or("");
    let default_port = if scheme == "https" { 443 } else { 80 };
    let (host, port) = if let Some(after_open) = authority_no_q.strip_prefix('[') {
        let end = after_open
            .find(']')
            .context("malformed IPv6 host in AI URL")?;
        let host = after_open[..end].to_ascii_lowercase();
        let tail = &after_open[end + 1..];
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().context("invalid port in AI URL")?
        } else {
            ensure!(tail.is_empty(), "invalid IPv6 authority in AI URL");
            default_port
        };
        (host, port)
    } else if let Some((h, p)) = authority_no_q.rsplit_once(':') {
        let port = p.parse::<u16>().context("invalid port in AI URL")?;
        (h.to_ascii_lowercase(), port)
    } else {
        (authority_no_q.to_ascii_lowercase(), default_port)
    };
    ensure!(!host.is_empty(), "AI endpoint host cannot be empty");
    let clean_path = path_raw
        .split(['?', '#'])
        .next()
        .unwrap_or("/")
        .to_ascii_lowercase();
    Ok((scheme, host, port, clean_path))
}

fn url_path_matches(req_path: &str, allowed_path: &str) -> bool {
    let ap = allowed_path.trim_end_matches('/');
    if ap.is_empty() {
        return true;
    }
    let rp = req_path.trim_end_matches('/');
    rp == ap || rp.starts_with(&format!("{ap}/"))
}

fn cidr_is_subset(inner: IpCidr, outer: IpCidr) -> bool {
    match (inner, outer) {
        (
            IpCidr::V4 {
                network: in_net,
                prefix: in_pref,
            },
            IpCidr::V4 { .. },
        ) if in_pref >= match outer { IpCidr::V4 { prefix, .. } => prefix, _ => 255 } => {
            outer.contains(IpAddr::V4(Ipv4Addr::from(in_net)))
        }
        (
            IpCidr::V6 {
                network: in_net,
                prefix: in_pref,
            },
            IpCidr::V6 { .. },
        ) if in_pref >= match outer { IpCidr::V6 { prefix, .. } => prefix, _ => 255 } => {
            outer.contains(IpAddr::V6(Ipv6Addr::from(in_net)))
        }
        _ => false,
    }
}

fn intersect_string_allowlists(lists: Vec<&Vec<String>>) -> (Vec<String>, bool) {
    let restricted: Vec<&Vec<String>> = lists.into_iter().filter(|l| !l.is_empty()).collect();
    if restricted.is_empty() {
        return (Vec::new(), false);
    }
    let mut out = Vec::new();
    for item in restricted[0] {
        let norm = item.trim().to_ascii_lowercase();
        if restricted[1..]
            .iter()
            .all(|other| other.iter().any(|o| o.trim().to_ascii_lowercase() == norm))
            && !out
                .iter()
                .any(|existing: &String| existing.trim().to_ascii_lowercase() == norm)
        {
            out.push(item.trim().to_owned());
        }
    }
    let empty_disjoint = out.is_empty();
    (out, empty_disjoint)
}

impl EnterprisePolicy {
    pub fn merge_all(policies: &[EnterprisePolicy]) -> EnterprisePolicy {
        if policies.is_empty() {
            return EnterprisePolicy::default();
        }
        let mut org_ids = Vec::new();
        for p in policies {
            let trimmed = p.org_id.trim();
            if !trimmed.is_empty() && !org_ids.iter().any(|x| x == trimmed) {
                org_ids.push(trimmed.to_owned());
            }
        }
        let merged_org_id: String = org_ids.join(",").chars().take(128).collect();
        let (sync_cats, sync_disjoint) =
            intersect_string_allowlists(policies.iter().map(|p| &p.allowed_sync_categories).collect());
        let (ai_providers, prov_disjoint) =
            intersect_string_allowlists(policies.iter().map(|p| &p.allowed_ai_providers).collect());
        let (ai_models, model_disjoint) =
            intersect_string_allowlists(policies.iter().map(|p| &p.allowed_ai_models).collect());

        let block_unlisted = policies.iter().any(|p| p.block_unlisted_extensions);
        let allowed_extensions = if block_unlisted {
            let restrictive: Vec<&Vec<String>> = policies
                .iter()
                .filter(|p| p.block_unlisted_extensions)
                .map(|p| &p.allowed_extensions)
                .collect();
            if restrictive.iter().any(|l| l.is_empty()) {
                Vec::new()
            } else {
                intersect_string_allowlists(restrictive).0
            }
        } else {
            Vec::new()
        };

        let non_empty_ips: Vec<Vec<IpCidr>> = policies
            .iter()
            .filter(|p| !p.ip_allowlist.is_empty())
            .map(|p| {
                p.ip_allowlist
                    .iter()
                    .filter_map(|s| IpCidr::parse(s).ok())
                    .collect()
            })
            .collect();
        let ip_allowlist = if non_empty_ips.is_empty() {
            Vec::new()
        } else {
            let mut intersected = Vec::new();
            for list in &non_empty_ips {
                for &cand in list {
                    if non_empty_ips
                        .iter()
                        .all(|other| other.iter().any(|&o| cidr_is_subset(cand, o)))
                    {
                        let s = match cand {
                            IpCidr::V4 { network, prefix } => {
                                format!("{}/{prefix}", Ipv4Addr::from(network))
                            }
                            IpCidr::V6 { network, prefix } => {
                                format!("{}/{prefix}", Ipv6Addr::from(network))
                            }
                        };
                        if !intersected.contains(&s) {
                            intersected.push(s);
                        }
                    }
                }
            }
            if intersected.is_empty() {
                // Disjoint org IP allowlists satisfy neither org -> unroutable placeholder deny-all.
                vec!["240.0.0.1/32".to_owned()]
            } else {
                intersected
            }
        };

        let mut blocked_websites = Vec::new();
        for p in policies {
            for site in &p.blocked_websites {
                let norm = normalize_blocked_website(site)
                    .unwrap_or_else(|_| site.trim().to_ascii_lowercase());
                if !norm.is_empty() && !blocked_websites.contains(&norm) {
                    blocked_websites.push(norm);
                }
            }
        }

        let policy_max_stale_hours = policies
            .iter()
            .map(|p| p.policy_max_stale_hours)
            .min()
            .unwrap_or_else(default_stale_hours);
        let audit_retention_days = policies
            .iter()
            .map(|p| p.audit_retention_days)
            .max()
            .unwrap_or_else(default_audit_retention);

        EnterprisePolicy {
            schema_version: 1,
            org_id: merged_org_id,
            sync_allowed: !sync_disjoint && policies.iter().all(|p| p.sync_allowed),
            sync_require_e2ee: policies.iter().any(|p| p.sync_require_e2ee),
            allowed_sync_categories: sync_cats,
            ai_allowed: !prov_disjoint && !model_disjoint && policies.iter().all(|p| p.ai_allowed),
            allowed_ai_providers: ai_providers,
            allowed_ai_models: ai_models,
            allowed_extensions,
            block_unlisted_extensions: block_unlisted,
            require_2fa: policies.iter().any(|p| p.require_2fa),
            require_sso: policies.iter().any(|p| p.require_sso),
            ip_allowlist,
            blocked_websites,
            audit_retention_days,
            policy_max_stale_hours,
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version == 1,
            "unsupported enterprise policy schema_version {}",
            self.schema_version
        );
        ensure!(
            self.org_id.len() <= 128 && !self.org_id.chars().any(char::is_control),
            "invalid enterprise org_id"
        );
        ensure!(
            (30..=3650).contains(&self.audit_retention_days),
            "audit_retention_days must be between 30 and 3650"
        );
        ensure!(
            self.policy_max_stale_hours <= 8760,
            "policy_max_stale_hours must be at most 8760"
        );
        validate_string_list(&self.allowed_sync_categories, "allowed_sync_categories")?;
        for col in &self.allowed_sync_categories {
            ensure!(
                sync_config::is_valid_sync_collection(col.trim()),
                "unknown sync category in policy: {col}"
            );
        }
        validate_string_list(&self.allowed_ai_providers, "allowed_ai_providers")?;
        validate_string_list(&self.allowed_ai_models, "allowed_ai_models")?;
        validate_string_list(&self.allowed_extensions, "allowed_extensions")?;
        validate_string_list(&self.ip_allowlist, "ip_allowlist")?;
        for cidr in &self.ip_allowlist {
            IpCidr::parse(cidr)?;
        }
        validate_string_list(&self.blocked_websites, "blocked_websites")?;
        for site in &self.blocked_websites {
            normalize_blocked_website(site)?;
        }
        Ok(())
    }

    pub fn is_website_blocked(&self, raw_url: &str) -> bool {
        url_matches_blocked_websites(raw_url, &self.blocked_websites)
    }

    pub fn check_website_allowed(&self, raw_url: &str) -> Result<()> {
        ensure!(
            !self.is_website_blocked(raw_url),
            "website is blocked by organization enterprise policy"
        );
        Ok(())
    }

    pub fn check_ip(&self, ip: IpAddr) -> Result<()> {
        if self.ip_allowlist.is_empty() {
            return Ok(());
        }
        for raw in &self.ip_allowlist {
            if let Ok(cidr) = IpCidr::parse(raw) {
                if cidr.contains(ip) {
                    return Ok(());
                }
            }
        }
        bail!("client IP {ip} is outside organization ip_allowlist")
    }

    pub fn check_extension(&self, name: &str, sha256: Option<&str>) -> Result<()> {
        self.check_extension_with_version(name, None, sha256)
    }

    pub fn check_extension_with_version(
        &self,
        name: &str,
        version: Option<&str>,
        sha256: Option<&str>,
    ) -> Result<()> {
        if !self.block_unlisted_extensions {
            return Ok(());
        }
        let name_norm = name.trim().to_ascii_lowercase();
        let ver_norm = version.map(|v| v.trim().to_ascii_lowercase());
        let sha_tag = sha256.map(|s| format!("sha256:{}", s.trim().to_ascii_lowercase()));
        let allowed = self.allowed_extensions.iter().any(|entry| {
            let e = entry.trim().to_ascii_lowercase();
            if e.starts_with("sha256:") {
                sha_tag.as_ref().is_some_and(|tag| tag == &e)
            } else if let Some((req_name, req_ver)) = e.split_once('@') {
                !name_norm.starts_with("sha256:")
                    && req_name == name_norm
                    && ver_norm.as_deref() == Some(req_ver)
            } else {
                !name_norm.starts_with("sha256:") && e == name_norm
            }
        });
        ensure!(
            allowed,
            "extension '{name}' is blocked by organization enterprise policy"
        );
        Ok(())
    }

    pub fn check_ai_request(&self, protocol: &str, base_url: &str, model: &str) -> Result<()> {
        ensure!(
            self.ai_allowed,
            "AI features are disabled by organization enterprise policy"
        );
        let proto_norm = protocol.trim().to_ascii_lowercase();
        let url_trimmed = base_url.trim().to_ascii_lowercase();
        let is_cli = matches!(proto_norm.as_str(), "claude-cli" | "codex-cli");
        if is_cli {
            let expected = if proto_norm == "claude-cli" {
                "cli://claude"
            } else {
                "cli://codex"
            };
            ensure!(
                url_trimmed == expected,
                "CLI provider '{protocol}' requires '{expected}'"
            );
        }
        if !self.allowed_ai_providers.is_empty() {
            let matched = if is_cli {
                self.allowed_ai_providers.iter().any(|allowed| {
                    let a = allowed.trim().to_ascii_lowercase();
                    a == proto_norm || a == url_trimmed
                })
            } else {
                let (req_scheme, req_host, req_port, req_path) = parse_http_url(base_url)?;
                let official_host = match proto_norm.as_str() {
                    "openai" => Some("api.openai.com"),
                    "anthropic" => Some("api.anthropic.com"),
                    _ => None,
                };
                self.allowed_ai_providers.iter().any(|allowed| {
                    let a = allowed.trim().to_ascii_lowercase();
                    if official_host
                        .is_some_and(|h| a == proto_norm && req_scheme == "https" && req_host == h && req_port == 443)
                    {
                        return true;
                    }
                    if a.starts_with("https://") || a.starts_with("http://") {
                        return parse_http_url(&a).is_ok_and(|(as_scheme, as_host, as_port, as_path)| {
                            as_scheme == req_scheme
                                && as_host == req_host
                                && as_port == req_port
                                && url_path_matches(&req_path, &as_path)
                        });
                    }
                    !a.is_empty() && !a.contains('/') && !a.contains('*') && a == req_host
                })
            };
            ensure!(
                matched,
                "AI provider '{protocol}' ({base_url}) is not in organization allowed_ai_providers"
            );
        }
        if !self.allowed_ai_models.is_empty() {
            let matched = self
                .allowed_ai_models
                .iter()
                .any(|allowed| pattern_matches(allowed, model));
            ensure!(
                matched,
                "AI model '{model}' is not in organization allowed_ai_models"
            );
        }
        Ok(())
    }

    pub fn check_sync_allowed(
        &self,
        e2ee_enabled: bool,
        categories: &SyncCategorySettings,
    ) -> Result<()> {
        ensure!(
            self.sync_allowed,
            "Cloud Sync is disabled by organization enterprise policy"
        );
        if self.sync_require_e2ee {
            ensure!(
                e2ee_enabled,
                "Organization enterprise policy requires E2EE before syncing"
            );
        }
        if !self.allowed_sync_categories.is_empty() {
            for cat in SyncCategory::ALL {
                if categories.is_enabled(cat)
                    && !self
                        .allowed_sync_categories
                        .iter()
                        .any(|c| c.trim() == cat.collection_name())
                {
                    bail!(
                        "Sync category '{}' is disallowed by organization enterprise policy",
                        cat.collection_name()
                    );
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySource {
    Mdm,
    ServerCache,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedPolicyEnvelope {
    pub source: PolicySource,
    pub fetched_at_unix: i64,
    pub policy: EnterprisePolicy,
}

impl ManagedPolicyEnvelope {
    pub fn is_stale(&self, now_unix: i64) -> bool {
        if self.source == PolicySource::Mdm {
            return false;
        }
        if self.policy.policy_max_stale_hours == 0 || now_unix < self.fetched_at_unix {
            return true;
        }
        now_unix.saturating_sub(self.fetched_at_unix)
            > (self.policy.policy_max_stale_hours as i64) * 3600
    }

    pub fn enforce_ai_request(
        &self,
        protocol: &str,
        base_url: &str,
        model: &str,
        now_unix: i64,
    ) -> Result<()> {
        ensure!(
            !self.is_stale(now_unix),
            "cached organization policy expired; reconnect to refresh policy before using AI"
        );
        self.policy.check_ai_request(protocol, base_url, model)
    }

    pub fn enforce_extension(&self, name: &str, sha256: Option<&str>, now_unix: i64) -> Result<()> {
        self.enforce_extension_with_version(name, None, sha256, now_unix)
    }

    pub fn enforce_extension_with_version(
        &self,
        name: &str,
        version: Option<&str>,
        sha256: Option<&str>,
        now_unix: i64,
    ) -> Result<()> {
        ensure!(
            !self.is_stale(now_unix),
            "cached organization policy expired; reconnect to refresh policy before running extensions"
        );
        self.policy.check_extension_with_version(name, version, sha256)
    }

    pub fn enforce_sync(
        &self,
        e2ee_enabled: bool,
        categories: &SyncCategorySettings,
        now_unix: i64,
    ) -> Result<()> {
        ensure!(
            !self.is_stale(now_unix),
            "cached organization policy expired; refresh enterprise policy before syncing"
        );
        self.policy.check_sync_allowed(e2ee_enabled, categories)
    }

    pub fn enforce_website_allowed(&self, raw_url: &str, now_unix: i64) -> Result<()> {
        ensure!(
            !self.is_stale(now_unix),
            "cached organization policy expired; refresh enterprise policy before accessing browser data"
        );
        self.policy.check_website_allowed(raw_url)
    }
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn default_mdm_policy_path() -> PathBuf {
    #[cfg(test)]
    if let Some(custom) = std::env::var_os("XCAST_MANAGED_POLICY_FILE") {
        let p = PathBuf::from(custom);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    #[cfg(target_os = "macos")]
    {
        PathBuf::from("/Library/Managed Preferences/com.xcast.policy.json")
    }
    #[cfg(target_os = "windows")]
    {
        PathBuf::from(r"C:\ProgramData\XCast\policy.json")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        PathBuf::from("/etc/xcast/policy.json")
    }
}

pub fn default_policy_cache_path() -> PathBuf {
    crate::default_db_path().with_file_name("enterprise-policy-cache.json")
}

fn read_limited_json(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        !meta.file_type().is_symlink() && meta.is_file(),
        "policy path must be a regular non-symlink file"
    );
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(all(unix, feature = "ai"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts.open(path)?;
    let fmeta = file.metadata()?;
    ensure!(fmeta.is_file(), "policy path must be a regular file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            meta.dev() == fmeta.dev() && meta.ino() == fmeta.ino(),
            "policy file changed while opening"
        );
    }
    let mut bytes = Vec::new();
    file.take(MAX_POLICY_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_POLICY_FILE_BYTES,
        "enterprise policy file exceeds 256 KiB limit"
    );
    Ok(bytes)
}

fn policy_file_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(
                !meta.file_type().is_symlink() && meta.is_file(),
                "policy path must be a regular non-symlink file"
            );
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

pub fn load_managed_policy_from(
    mdm_path: &Path,
    cache_path: &Path,
) -> Result<Option<ManagedPolicyEnvelope>> {
    if policy_file_exists(mdm_path)? {
        let bytes = read_limited_json(mdm_path)?;
        let policy: EnterprisePolicy =
            serde_json::from_slice(&bytes).context("invalid MDM enterprise policy JSON")?;
        policy.validate()?;
        return Ok(Some(ManagedPolicyEnvelope {
            source: PolicySource::Mdm,
            fetched_at_unix: unix_now(),
            policy,
        }));
    }
    if policy_file_exists(cache_path)? {
        let bytes = read_limited_json(cache_path)?;
        let envelope: ManagedPolicyEnvelope =
            serde_json::from_slice(&bytes).context("invalid cached enterprise policy JSON")?;
        envelope.policy.validate()?;
        return Ok(Some(ManagedPolicyEnvelope {
            source: PolicySource::ServerCache,
            ..envelope
        }));
    }
    Ok(None)
}

pub fn load_effective_managed_policy() -> Result<Option<ManagedPolicyEnvelope>> {
    load_managed_policy_from(&default_mdm_policy_path(), &default_policy_cache_path())
}

pub fn save_cached_policy_at(
    path: &Path,
    policy: &EnterprisePolicy,
    fetched_at_unix: i64,
) -> Result<()> {
    policy.validate()?;
    let envelope = ManagedPolicyEnvelope {
        source: PolicySource::ServerCache,
        fetched_at_unix,
        policy: policy.clone(),
    };
    write_json_atomic(path, &envelope)
}

pub fn clear_cached_policy_at(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

pub fn effective_ipv4(ip: Ipv4Addr) -> IpAddr {
    IpAddr::V4(ip)
}

pub fn effective_ipv6(ip: Ipv6Addr) -> IpAddr {
    IpAddr::V6(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cidr_matching_covers_ipv4_ipv6_edge_prefixes_and_rejects_malformed() {
        let corp = IpCidr::parse("10.24.0.0/16").unwrap();
        assert!(corp.contains("10.24.5.9".parse().unwrap()));
        assert!(!corp.contains("10.25.0.1".parse().unwrap()));

        let all_v4 = IpCidr::parse("0.0.0.0/0").unwrap();
        assert!(all_v4.contains("192.0.2.44".parse().unwrap()));

        let single = IpCidr::parse("203.0.113.5").unwrap();
        assert!(single.contains("203.0.113.5".parse().unwrap()));
        assert!(!single.contains("203.0.113.6".parse().unwrap()));

        let v6 = IpCidr::parse("2001:db8:abcd::/48").unwrap();
        assert!(v6.contains("2001:db8:abcd::42".parse().unwrap()));
        assert!(!v6.contains("2001:db8:9999::1".parse().unwrap()));

        assert!(IpCidr::parse("10.0.0.1/33").is_err());
        assert!(IpCidr::parse("2001:db8::/129").is_err());
        assert!(IpCidr::parse("not-an-ip").is_err());
    }

    #[test]
    fn enterprise_policy_enforces_ai_sync_and_extension_allowlists() {
        let policy = EnterprisePolicy {
            org_id: "acme".into(),
            sync_allowed: true,
            sync_require_e2ee: true,
            allowed_sync_categories: vec!["quicklinks".into(), "snippets".into()],
            ai_allowed: true,
            allowed_ai_providers: vec!["openai".into()],
            allowed_ai_models: vec!["gpt-4o*".into()],
            allowed_extensions: vec!["github-search".into(), "sha256:abcd".into()],
            block_unlisted_extensions: true,
            ip_allowlist: vec!["198.51.100.0/24".into()],
            ..Default::default()
        };
        policy.validate().unwrap();

        assert!(policy
            .check_ai_request("openai", "https://api.openai.com/v1", "gpt-4o-mini")
            .is_ok());
        assert!(policy
            .check_ai_request("anthropic", "https://api.anthropic.com/v1", "claude-3")
            .is_err());
        assert!(policy
            .check_ai_request("openai", "https://api.openai.com/v1", "o1-preview")
            .is_err());

        assert!(policy.check_extension("github-search", None).is_ok());
        assert!(policy.check_extension("other-ext", Some("abcd")).is_ok());
        assert!(policy.check_extension("evil-ext", None).is_err());

        let mut cats = SyncCategorySettings::default();
        for cat in SyncCategory::ALL {
            cats.set_enabled(cat, false);
        }
        cats.set_enabled(SyncCategory::Quicklinks, true);
        assert!(policy.check_sync_allowed(false, &cats).is_err());
        assert!(policy.check_sync_allowed(true, &cats).is_ok());
        cats.set_enabled(SyncCategory::Notes, true);
        assert!(policy.check_sync_allowed(true, &cats).is_err());
    }

    #[test]
    fn mdm_policy_precedence_stale_cache_fail_closed_and_unmanaged_none() {
        let dir = tempfile::tempdir().unwrap();
        let mdm = dir.path().join("mdm.json");
        let cache = dir.path().join("cache.json");

        // Unmanaged device returns None.
        assert!(load_managed_policy_from(&mdm, &cache).unwrap().is_none());

        let cached_policy = EnterprisePolicy {
            policy_max_stale_hours: 1,
            ai_allowed: true,
            block_unlisted_extensions: true,
            allowed_extensions: vec!["safe-ext".into()],
            ..Default::default()
        };
        save_cached_policy_at(&cache, &cached_policy, 1000).unwrap();

        let loaded = load_managed_policy_from(&mdm, &cache).unwrap().unwrap();
        assert_eq!(loaded.source, PolicySource::ServerCache);
        assert!(!loaded.is_stale(2000));
        assert!(loaded.is_stale(5000));
        assert!(loaded
            .enforce_ai_request("openai", "https://api.openai.com", "gpt-4o", 5000)
            .is_err());
        assert!(loaded.enforce_extension("any", None, 5000).is_err());

        // MDM takes strict precedence over ServerCache and does not go stale offline.
        let mdm_policy = EnterprisePolicy {
            ai_allowed: false,
            ..Default::default()
        };
        write_json_atomic(&mdm, &mdm_policy).unwrap();
        let override_loaded = load_managed_policy_from(&mdm, &cache).unwrap().unwrap();
        assert_eq!(override_loaded.source, PolicySource::Mdm);
        assert!(!override_loaded.is_stale(999_999_999));
        assert!(override_loaded
            .enforce_ai_request("openai", "https://api.openai.com", "gpt-4o", 2000)
            .is_err());
    }

    #[test]
    fn hardened_policy_blocks_bypass_vectors_clock_rollback_and_symlinks() {
        let policy = EnterprisePolicy {
            ai_allowed: true,
            allowed_ai_providers: vec!["openai".into(), "https://llm.corp.internal:8443/v1".into()],
            allowed_extensions: vec!["pinned@1.2.3".into(), "sha256:deadbeef".into()],
            block_unlisted_extensions: true,
            policy_max_stale_hours: 1,
            ..Default::default()
        };

        // Bare "openai" alias only permits official https://api.openai.com (not evil hosts or cli spoofing)
        assert!(policy.check_ai_request("openai", "https://api.openai.com/v1", "gpt-4o").is_ok());
        assert!(policy.check_ai_request("openai", "https://evil.example/v1", "gpt-4o").is_err());
        assert!(policy.check_ai_request("claude-cli", "https://api.openai.com", "claude-sonnet-4").is_err());
        // Exact scheme/host/port/path boundary
        assert!(policy.check_ai_request("openai", "https://llm.corp.internal:8443/v1/chat", "gpt-4o").is_ok());
        assert!(policy.check_ai_request("openai", "https://llm.corp.internal:8443/v1evil", "gpt-4o").is_err());
        assert!(policy.check_ai_request("openai", "http://llm.corp.internal:8443/v1", "gpt-4o").is_err());

        // Version pinning and sha256 anti-spoofing
        assert!(policy.check_extension_with_version("pinned", Some("1.2.3"), None).is_ok());
        assert!(policy.check_extension_with_version("pinned", Some("9.9.9"), None).is_err());
        assert!(policy.check_extension_with_version("pinned", None, None).is_err());
        assert!(policy.check_extension_with_version("sha256:deadbeef", None, None).is_err());
        assert!(policy.check_extension_with_version("any", None, Some("deadbeef")).is_ok());

        // Stale cache fail-closed on clock rollback / 0 max_stale / enforce_extension even with block_unlisted=false
        let permissive_cached = ManagedPolicyEnvelope {
            source: PolicySource::ServerCache,
            fetched_at_unix: 10_000,
            policy: EnterprisePolicy {
                block_unlisted_extensions: false,
                policy_max_stale_hours: 1,
                ..Default::default()
            },
        };
        assert!(permissive_cached.is_stale(9_000));
        assert!(permissive_cached.enforce_extension("any", None, 20_000).is_err());

        let zero_stale = ManagedPolicyEnvelope {
            source: PolicySource::ServerCache,
            fetched_at_unix: 10_000,
            policy: EnterprisePolicy {
                policy_max_stale_hours: 0,
                ..Default::default()
            },
        };
        assert!(zero_stale.is_stale(10_001));

        // merge_all intersection enforces most restrictive settings
        let merged = EnterprisePolicy::merge_all(&[
            EnterprisePolicy {
                org_id: "strict".into(),
                ai_allowed: true,
                allowed_ai_providers: vec!["openai".into()],
                sync_require_e2ee: true,
                block_unlisted_extensions: true,
                allowed_extensions: vec!["ext-a".into()],
                ..Default::default()
            },
            EnterprisePolicy {
                org_id: "personal".into(),
                ai_allowed: true,
                allowed_ai_providers: vec![],
                sync_require_e2ee: false,
                block_unlisted_extensions: false,
                ..Default::default()
            },
        ]);
        assert!(merged.sync_require_e2ee);
        assert!(merged.block_unlisted_extensions);
        assert_eq!(merged.allowed_ai_providers, vec!["openai"]);
        assert_eq!(merged.allowed_extensions, vec!["ext-a"]);

        // Disjoint non-empty AI allowlists deny all rather than becoming unrestricted
        let disjoint = EnterprisePolicy::merge_all(&[
            EnterprisePolicy {
                ai_allowed: true,
                allowed_ai_providers: vec!["openai".into()],
                ..Default::default()
            },
            EnterprisePolicy {
                ai_allowed: true,
                allowed_ai_providers: vec!["anthropic".into()],
                ..Default::default()
            },
        ]);
        assert!(!disjoint.ai_allowed);

        // Broken symlink MDM file must fail closed rather than falling back to Ok(None)
        #[cfg(unix)]
        {
            let dir = tempfile::tempdir().unwrap();
            let mdm_link = dir.path().join("broken-mdm.json");
            let cache = dir.path().join("cache.json");
            std::os::unix::fs::symlink(dir.path().join("nonexistent.json"), &mdm_link).unwrap();
            assert!(load_managed_policy_from(&mdm_link, &cache).is_err());
        }
    }

    #[test]
    fn blocked_websites_matches_domains_subdomains_merges_union_and_validates() {
        assert_eq!(normalize_blocked_website("Bank.Example.COM.").unwrap(), "bank.example.com");
        assert_eq!(normalize_blocked_website("*.Chase.com").unwrap(), "chase.com");
        assert_eq!(normalize_blocked_website(".mail.google.com").unwrap(), "mail.google.com");
        assert_eq!(
            normalize_blocked_website("https://Portal.Bank.com:8443/login?a=1").unwrap(),
            "portal.bank.com"
        );
        for bad in [
            "",
            "   ",
            "*",
            "com",
            "foo..bar.com",
            "-bad.com",
            "bad-.com",
            "javascript:alert(1)",
            "ftp://bank.com",
            "user@bank.com",
            "bad host.com",
            "a*b.com",
        ] {
            assert!(normalize_blocked_website(bad).is_err(), "expected invalid: {bad}");
        }

        let policy = EnterprisePolicy {
            blocked_websites: vec!["bank.com".into(), "*.mail.google.com".into()],
            ..Default::default()
        };
        policy.validate().unwrap();
        assert!(policy.is_website_blocked("https://bank.com/"));
        assert!(policy.is_website_blocked("https://login.bank.com/auth"));
        assert!(policy.is_website_blocked("https://a.b.bank.com:8443/x"));
        assert!(policy.is_website_blocked("https://BANK.COM./account"));
        assert!(policy.is_website_blocked("view-source:https://sub.bank.com/secret"));
        assert!(policy.is_website_blocked("https://mail.google.com/mail/u/0/"));
        assert!(policy.is_website_blocked("https://clients.mail.google.com/"));

        assert!(!policy.is_website_blocked("https://notbank.com/"));
        assert!(!policy.is_website_blocked("https://bank.com.evil.org/"));
        assert!(!policy.is_website_blocked("https://google.com/"));
        assert!(!policy.is_website_blocked("https://docs.google.com/"));

        // Invalid blocked_websites fails policy.validate()
        let invalid = EnterprisePolicy {
            blocked_websites: vec!["*".into()],
            ..Default::default()
        };
        assert!(invalid.validate().is_err());

        // Legacy policy JSON without blocked_websites deserializes cleanly with empty Vec
        let legacy: EnterprisePolicy = serde_json::from_str(r#"{"org_id":"acme"}"#).unwrap();
        assert!(legacy.blocked_websites.is_empty());

        // merge_all unions blocked_websites across orgs (denylist = union)
        let merged = EnterprisePolicy::merge_all(&[
            EnterprisePolicy {
                org_id: "org-a".into(),
                blocked_websites: vec!["Bank.com".into(), "hr.corp.com".into()],
                ..Default::default()
            },
            EnterprisePolicy {
                org_id: "org-b".into(),
                blocked_websites: vec![],
                ..Default::default()
            },
            EnterprisePolicy {
                org_id: "org-c".into(),
                blocked_websites: vec!["*.bank.com".into(), "payroll.internal".into()],
                ..Default::default()
            },
        ]);
        assert_eq!(
            merged.blocked_websites,
            vec!["bank.com", "hr.corp.com", "payroll.internal"]
        );

        // Stale server-cached policy fails closed on enforce_website_allowed
        let envelope = ManagedPolicyEnvelope {
            source: PolicySource::ServerCache,
            fetched_at_unix: 1000,
            policy: EnterprisePolicy {
                policy_max_stale_hours: 1,
                blocked_websites: vec!["bank.com".into()],
                ..Default::default()
            },
        };
        assert!(envelope.enforce_website_allowed("https://example.com", 2000).is_ok());
        assert!(envelope.enforce_website_allowed("https://sub.bank.com", 2000).is_err());
        assert!(envelope.enforce_website_allowed("https://example.com", 10_000).is_err());
    }
}
