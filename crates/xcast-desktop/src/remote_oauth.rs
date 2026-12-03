//! Docker OAuth policy and per-session PKCE state. Tokens are scoped to connection + manifest.
use anyhow::{Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Provider {
    pub id: String,
    pub client_id: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub revocation_endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub api: Vec<ApiRule>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApiRule { pub origin: String, pub path_prefix: String, pub methods: Vec<String> }
fn safe_path(path: &str) -> bool {
    path.starts_with('/') && !path.contains(['%', '\\', '?', '#']) && !path.split('/').any(|part| part == "." || part == "..")
}
fn scopes_valid(scopes: &[String]) -> bool {
    scopes.len() <= 32 && scopes.iter().all(|scope| !scope.is_empty() && scope.len() <= 256 && scope.bytes().all(|b| (0x21..=0x7e).contains(&b) && b != b'"' && b != b'\\'))
}

pub fn validate(providers: &[Provider]) -> Result<()> {
    anyhow::ensure!(providers.len() <= 8, "Too many OAuth providers");
    let mut ids = HashSet::new();
    for provider in providers {
        anyhow::ensure!(!provider.id.is_empty() && provider.id.len() <= 128 && !provider.id.chars().any(char::is_control)
            && ids.insert(&provider.id) && !provider.client_id.is_empty() && provider.client_id.len() <= 2048 && !provider.client_id.chars().any(char::is_control),
            "Invalid OAuth provider identity");
        anyhow::ensure!(scopes_valid(&provider.scopes) && provider.api.len() <= 16, "Invalid OAuth scopes or API rules");
        for rule in &provider.api {
            let url = crate::oauth::endpoint(&rule.origin)?;
            anyhow::ensure!(url.origin().ascii_serialization() == rule.origin && rule.origin.len() <= 2048
                && safe_path(&rule.path_prefix) && rule.path_prefix.len() <= 2048 && !rule.methods.is_empty() && rule.methods.len() <= 7
                && rule.methods.iter().all(|m| matches!(m.as_str(), "GET"|"POST"|"PUT"|"PATCH"|"DELETE"|"HEAD"|"OPTIONS")), "Invalid OAuth API rule");
        }
        for value in [&provider.authorization_endpoint, &provider.token_endpoint].into_iter().chain(provider.revocation_endpoint.iter()) {
            let url = crate::oauth::endpoint(value)?;
            anyhow::ensure!(value.len() <= 2048 && url.query().is_none(), "OAuth declaration endpoints cannot contain query parameters");
        }
    }
    Ok(())
}

impl Provider {
    pub fn check(&self, method: &str, payload: &Value) -> Result<()> {
        if let Some(client) = payload.get("clientId") {
            anyhow::ensure!(client.as_str() == Some(&self.client_id), "OAuth client ID is not declared");
        }
        match method {
            "oauth_prepare_loopback" | "oauth_get_tokens" | "oauth_remove_tokens" | "oauth_status" | "oauth_connect" => {},
            "oauth_request" => { self.api_url(payload)?; },
            "oauth_authorize" => {
                anyhow::ensure!(payload["clientId"] == self.client_id && payload["loopbackPrepared"] == true,
                    "Docker OAuth requires a prepared loopback callback");
                let mut url = crate::oauth::endpoint(payload["url"].as_str().context("OAuth URL required")?)?;
                let scopes = url.query_pairs().filter(|(key,_)| key == "scope").collect::<Vec<_>>();
                anyhow::ensure!(scopes.len() <= 1 && scopes.iter().all(|(_,value)| value.split_whitespace().all(|scope| self.scopes.iter().any(|allowed|allowed == scope))), "OAuth scope is not declared");
                url.set_query(None);
                anyhow::ensure!(url == crate::oauth::endpoint(&self.authorization_endpoint)?, "OAuth authorization endpoint is not declared");
            },
            "oauth_exchange_code" | "oauth_refresh_tokens" => {
                anyhow::ensure!(payload["clientId"] == self.client_id
                    && crate::oauth::endpoint(payload["endpoint"].as_str().context("OAuth endpoint required")?)? == crate::oauth::endpoint(&self.token_endpoint)?,
                    "OAuth token endpoint or client ID is not declared");
            },
            "oauth_set_tokens" => {
                if let Some(endpoint) = payload["revocationEndpoint"].as_str() {
                    anyhow::ensure!(Some(endpoint) == self.revocation_endpoint.as_deref(), "OAuth revocation endpoint is not declared");
                }
                anyhow::ensure!(serde_json::to_vec(&payload["tokens"])?.len() <= 65_536, "OAuth tokens too large");
            },
            _ => anyhow::bail!("Unsupported Docker OAuth operation"),
        }
        Ok(())
    }

    pub fn api_url(&self, payload: &Value) -> Result<reqwest::Url> {
        let target = payload["url"].as_str().context("OAuth API URL required")?;
        anyhow::ensure!(target.len() <= 8192 && !target.contains('\\'), "Invalid OAuth API URL");
        // Reject ambiguous paths before URL normalization as well as afterwards.
        let raw_path = target.split_once("://").and_then(|(_,tail)|tail.find('/').map(|i| &tail[i..])).unwrap_or("/").split('?').next().unwrap_or("/");
        let url = crate::oauth::endpoint(target)?;
        anyhow::ensure!(payload.get("method").is_none() || payload["method"].is_string(), "OAuth API method must be a string");
        let method = payload["method"].as_str().unwrap_or("GET");
        anyhow::ensure!(safe_path(raw_path) && safe_path(url.path()) && self.api.iter().any(|rule|
            rule.origin == url.origin().ascii_serialization() && rule.methods.iter().any(|m|m == method)
            && (url.path() == rule.path_prefix || url.path().strip_prefix(rule.path_prefix.trim_end_matches('/')).is_some_and(|tail|tail.starts_with('/')))), "OAuth API origin, path or method is not approved");
        Ok(url)
    }
    pub fn namespace(&self, identity: &str, extension: &str) -> PathBuf {
        let bytes = serde_json::to_vec(&(identity, extension, self)).expect("serializable OAuth policy");
        PathBuf::from(format!("/__xcast_remote_oauth__/{:x}", Sha256::digest(bytes)))
    }

    pub fn token_payload(&self, payload: &Value) -> Value {
        let mut value = payload.clone();
        value["providerName"] = json!(self.id);
        value["providerId"] = json!(self.id);
        value["clientId"] = json!(self.client_id);
        value["revocationEndpoint"] = json!(self.revocation_endpoint);
        value
    }
}

struct Code {
    provider: String,
    code: String,
    challenge: String,
    redirect: String,
    expires: std::time::Instant,
}

#[derive(Default)]
pub struct Session {
    pub reservations: crate::oauth::LoopbackReservations,
    pub approved: HashSet<String>,
    code: Option<Code>,
}
impl Session {
    pub fn authorized(&mut self, provider: &str, request: &Value, reply: &Value) -> Result<()> {
        self.code = Some(Code {
            provider: provider.into(),
            code: reply["authorizationCode"].as_str().context("OAuth code missing")?.into(),
            challenge: request["codeChallenge"].as_str().context("OAuth challenge missing")?.into(),
            redirect: request["redirectURI"].as_str().context("OAuth redirect missing")?.into(),
            expires: std::time::Instant::now() + std::time::Duration::from_secs(120),
        });
        Ok(())
    }
    pub fn exchange(&mut self, provider: &str, payload: &Value) -> Result<()> {
        let code = self.code.take().context("Authorize before exchanging a code")?;
        let verifier = payload["codeVerifier"].as_str().context("OAuth verifier required")?;
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier));
        anyhow::ensure!(code.provider == provider && payload["authorizationCode"] == code.code
            && payload["redirectURI"] == code.redirect && challenge == code.challenge && std::time::Instant::now() < code.expires,
            "OAuth code, redirect or PKCE verifier mismatch; authorize again");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn provider() -> Provider { serde_json::from_value(json!({"id":"example", "clientId":"client",
        "authorizationEndpoint":"https://example.com/auth", "tokenEndpoint":"https://example.com/token", "scopes":["read"]})).unwrap() }
    #[test]
    fn policy_restricts_transport_and_keychain_identity() {
        let p = provider(); validate(std::slice::from_ref(&p)).unwrap();
        assert!(validate(&[p.clone(),p.clone()]).is_err());
        assert!(p.check("oauth_exchange_code", &json!({"clientId":"client","endpoint":"https://evil.example/token"})).is_err());
        assert!(p.check("oauth_authorize", &json!({"clientId":"client","url":"https://example.com/auth?scope=read","loopbackPrepared":true})).is_ok());
        assert!(p.check("oauth_authorize", &json!({"clientId":"client","url":"https://example.com/other","loopbackPrepared":true})).is_err());
        assert!(p.check("oauth_set_tokens", &json!({"revocationEndpoint":"https://evil.example/revoke"})).is_err());
        assert_ne!(p.namespace("runtime-a","demo"),p.namespace("runtime-b","demo"));
        assert_ne!(p.namespace("runtime-a","demo"),p.namespace("runtime-a","other"));
        let mut changed=p.clone();changed.client_id="different".into();
        assert_ne!(p.namespace("runtime-a","demo"),changed.namespace("runtime-a","demo"));
    }
    #[test]
    fn exchange_is_bound_to_code_provider_redirect_and_pkce_and_consumed_once() {
        let mut session=Session::default();
        let verifier="v".repeat(43);
        let request=json!({"redirectURI":"http://127.0.0.1:12345/callback", "codeChallenge":base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier))});
        let reply=json!({"authorizationCode":"code"});
        let payload=json!({"redirectURI":request["redirectURI"],"authorizationCode":"code","codeVerifier":verifier});
        session.authorized("example",&request,&reply).unwrap();
        assert!(session.exchange("other",&payload).is_err());
        assert!(session.exchange("example",&payload).is_err());
        session.authorized("example",&request,&reply).unwrap();
        let mut bad=payload.clone();bad["codeVerifier"]=json!("x".repeat(43));
        assert!(session.exchange("example",&bad).is_err());
        session.authorized("example",&request,&reply).unwrap();
        session.exchange("example",&payload).unwrap();
        assert!(session.exchange("example",&payload).is_err());
    }
}
