//! OAuth API transport: tokens stay in the host and requests use pinned approved destinations.
use crate::remote_oauth::Provider;
use anyhow::{Context, Result};
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{io::Read, net::{IpAddr, ToSocketAddrs}, path::Path, time::Duration};

pub fn connect(provider: &Provider, reservations: &mut crate::oauth::LoopbackReservations) -> Result<Value> {
    let verifier = crate::crypto::Key::generate()?.export().replace('+', "-").replace('/', "_").trim_end_matches('=').to_owned();
    let state = uuid::Uuid::new_v4().to_string();
    let prepared = reservations.prepare(&json!({"providerName":provider.id,"providerId":provider.id,"clientId":provider.client_id,"state":state}))?;
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    let mut url = crate::oauth::endpoint(&provider.authorization_endpoint)?;
    url.query_pairs_mut().extend_pairs([("client_id",provider.client_id.as_str()),("response_type","code"),
        ("state",state.as_str()),("redirect_uri",prepared["redirectURI"].as_str().context("Missing callback")?),
        ("code_challenge",challenge.as_str()),("code_challenge_method","S256"),("scope",provider.scopes.join(" ").as_str())]);
    Ok(json!({"providerName":provider.id,"providerId":provider.id,"clientId":provider.client_id,"state":state,
        "redirectURI":prepared["redirectURI"],"loopbackPrepared":true,"codeChallenge":challenge,"codeVerifier":verifier,"url":url.to_string()}))
}
pub fn store(provider: &Provider, directory: &Path, response: &Value, previous: &Value, label: &str) -> Result<()> {
    let access = response["access_token"].as_str().context("Invalid OAuth access token")?;
    anyhow::ensure!(!access.is_empty() && access.len() <= 16384 && response["token_type"].as_str().unwrap_or("Bearer").eq_ignore_ascii_case("Bearer"), "Unsupported OAuth token response");
    let scope = response["scope"].as_str().map(str::to_owned).or_else(|| previous["scope"].as_str().map(str::to_owned)).unwrap_or_else(||provider.scopes.join(" "));
    anyhow::ensure!(scope.split_whitespace().all(|s|provider.scopes.iter().any(|declared|declared == s)), "Provider returned undeclared scopes");
    let tokens = json!({"accessToken":access,"refreshToken":response["refresh_token"].as_str().or_else(||previous["refreshToken"].as_str()),
        "scope":scope,"expiresIn":response["expires_in"]});
    let mut payload = provider.token_payload(&json!({"tokens":tokens,"authorizationLabel":label}));
    payload["expectedGeneration"] = previous["__generation"].clone();
    crate::oauth_accounts::replace(&payload,directory)?;
    Ok(())
}
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => { let [a,b,c,_] = v.octets(); !(a == 0 || a == 10 || a == 127 || a >= 224 || (a == 100 && (64..128).contains(&b))
            || (a == 169 && b == 254) || (a == 172 && (16..32).contains(&b)) || (a == 192 && (b == 168 || (b == 0 && c == 0))) || (a == 198 && (b == 18 || b == 19))) },
        IpAddr::V6(v) => (0x2000..0x4000).contains(&v.segments()[0]) && !(v.segments()[0] == 0x2001 && v.segments()[1] == 0xdb8),
    }
}
fn transport(url: &reqwest::Url) -> Result<reqwest::blocking::Client> {
    let host = url.host_str().context("OAuth API host required")?;
    let port = url.port_or_known_default().context("OAuth API port required")?;
    let addresses = (host,port).to_socket_addrs().map_err(|_|anyhow::anyhow!("OAuth API DNS lookup failed"))?.collect::<Vec<_>>();
    let local = url.scheme() == "http" && matches!(host,"127.0.0.1"|"localhost");
    anyhow::ensure!(!addresses.is_empty() && addresses.iter().all(|addr| if local {addr.ip().is_loopback()} else { public(addr.ip()) }), "OAuth API destination is not a public address or declared HTTP loopback");
    Ok(reqwest::blocking::Client::builder().no_proxy().timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host,&addresses).build()?)
}
pub fn request(provider: &Provider, directory: &Path, payload: &Value, label: &str) -> Result<Value> {
    let url = provider.api_url(payload)?;
    anyhow::ensure!(payload.as_object().is_some_and(|p|p.keys().all(|k|["providerId","url","method","body"].contains(&k.as_str()))), "Unsupported OAuth API request option");
    let body = payload["body"].as_str().unwrap_or("");
    anyhow::ensure!(body.len() <= 1024 * 1024 && (payload["body"].is_null() || payload["body"].is_string()), "OAuth API body must be a string of at most 1 MiB");
    let method = reqwest::Method::from_bytes(payload["method"].as_str().unwrap_or("GET").as_bytes())?;
    let client = transport(&url)?;
    for attempt in 0..2 {
        let previous = crate::oauth_accounts::snapshot(directory,&provider.id)?;
        let token = previous["accessToken"].as_str().context("OAuth authorization disconnected; connect again")?;
        let mut response = client.request(method.clone(),url.clone()).bearer_auth(token).header("Accept","application/json")
            .header("Content-Type","application/json").body(body.to_owned()).send().map_err(|_|anyhow::anyhow!("OAuth API transport failed"))?;
        if response.status().as_u16() == 401 && attempt == 0 {
            let refresh = previous["refreshToken"].as_str().context("OAuth authorization expired; connect again")?;
            let fresh = crate::extension::oauth_token_request(&json!({"endpoint":provider.token_endpoint,"clientId":provider.client_id,"refreshToken":refresh}),true)?;
            store(provider,directory,&fresh,&previous,label)?;
            continue;
        }
        anyhow::ensure!(!response.status().is_redirection(), "OAuth API redirects are blocked");
        let status = response.status().as_u16();
        let mut bytes = vec![];
        (&mut response).take(1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|_|anyhow::anyhow!("OAuth API response failed"))?;
        anyhow::ensure!(bytes.len() <= 1024 * 1024, "OAuth API response exceeds 1 MiB");
        let body = String::from_utf8(bytes).context("OAuth API response must be UTF-8")?;
        let normalized = serde_json::from_str::<Value>(&body).map(|v|v.to_string()).unwrap_or_else(|_|body.clone());
        anyhow::ensure!(["accessToken","refreshToken","idToken"].iter().all(|k|previous[k].as_str().is_none_or(|t|!body.contains(t) && !normalized.contains(t))), "OAuth API response exposed a credential; response blocked");
        return Ok(json!({"status":status,"body":body}));
    }
    anyhow::bail!("OAuth authorization expired")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn api_rejects_private_destinations_and_ambiguous_paths() {
        for ip in ["127.0.0.1","10.1.2.3","100.64.0.1","169.254.169.254","192.168.1.1","::1","::ffff:127.0.0.1","fe80::1","fc00::1"] { assert!(!public(ip.parse().unwrap())); }
        assert!(public("1.1.1.1".parse().unwrap()));
        let p:Provider = serde_json::from_value(json!({"id":"p","clientId":"c","authorizationEndpoint":"https://example.com/auth","tokenEndpoint":"https://example.com/token","api":[{"origin":"https://example.com","pathPrefix":"/v1","methods":["GET"]}]})).unwrap();
        for url in ["https://evil.example/v1","https://example.com/v11","https://example.com/v1/../token","https://example.com/v1/%2e%2e/token","https://example.com/v1/%2Ftoken"] { assert!(p.api_url(&json!({"url":url})).is_err(),"{url}"); }
        assert!(p.api_url(&json!({"url":"https://example.com/v1/me?q=1"})).is_ok());
        for method in [json!("POST"), json!(null), json!(7)] { assert!(p.api_url(&json!({"url":"https://example.com/v1/me","method":method})).is_err()); }
    }
}
