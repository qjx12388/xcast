//! Host credential inventory and durable, locally disabled revocation retries.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Mutex, time::Duration};

static LOCK: Mutex<()> = Mutex::new(());
fn lock() -> Result<(std::sync::MutexGuard<'static, ()>, std::fs::File)> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    let guard = LOCK.lock().map_err(|_| anyhow::anyhow!("OAuth credential lock unavailable"))?;
    let path = std::env::temp_dir().join(format!("xcast-oauth-{:x}.lock", Sha256::digest(crate::session::service())));
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(path)?;
    anyhow::ensure!(unsafe { libc::flock(file.as_raw_fd(),libc::LOCK_EX) } == 0,"OAuth credential lock failed");
    Ok((guard,file))
}
const INDEX: &str = "oauth-authorization-index-v1";
#[derive(Clone, Serialize, Deserialize)]
struct Account { directory: String, provider: String, label: String }
fn service(directory: &Path) -> String { format!("xcast.oauth.{:x}", Sha256::digest(directory.to_string_lossy().as_bytes())) }
fn read(service: &str, account: &str) -> Result<Value> {
    match security_framework::passwords::get_generic_password(service, account) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("Invalid OAuth Keychain record"),
        Err(e) if e.code() == -25300 => Ok(Value::Null),
        Err(_) => anyhow::bail!("OAuth Keychain unavailable"),
    }
}
fn write(service: &str, account: &str, value: &Value) -> Result<()> {
    security_framework::passwords::set_generic_password(service, account, &serde_json::to_vec(value)?)
        .context("OAuth Keychain storage failed")
}
fn index() -> Result<Vec<Account>> {
    let value = read(&crate::session::service(), INDEX)?;
    if value.is_null() { Ok(vec![]) } else { Ok(serde_json::from_value(value)?) }
}
fn register(directory: &Path, provider: &str, label: &str) -> Result<()> {
    let mut items = index()?;
    let directory = directory.to_string_lossy().to_string();
    if let Some(item) = items.iter_mut().find(|i| i.directory == directory && i.provider == provider) {
        if item.label == label { return Ok(()); }
        item.label = label.to_owned();
    } else {
        if items.len() >= 1024 {
            items.retain(|item| read(&service(Path::new(&item.directory)), &item.provider)
                .map(|record| !record.is_null() && record["disconnected"] != true).unwrap_or(true));
        }
        anyhow::ensure!(items.len() < 1024, "OAuth authorization inventory full");
        items.push(Account {directory,provider:provider.into(),label:label.into()});
    }
    write(&crate::session::service(), INDEX, &serde_json::to_value(items)?)
}
pub fn tokens(method: &str, payload: &Value, directory: &Path) -> Result<Value> {
    if method == "oauth_remove_tokens" { return remove(payload,directory); }
    let _guard = lock()?;
    tokens_locked(method,payload,directory)
}
pub fn replace(payload: &Value, directory: &Path) -> Result<()> {
    let _guard = lock()?;
    let record = read(&service(directory), payload["providerId"].as_str().context("Provider ID required")?)?;
    anyhow::ensure!(generation(&record) == payload["expectedGeneration"], "OAuth authorization changed during request; reconnect");
    tokens_locked("oauth_set_tokens",payload,directory)?;
    Ok(())
}
fn generation(record: &Value) -> String { format!("{:x}",Sha256::digest(record.to_string().as_bytes())) }
pub fn snapshot(directory: &Path, provider: &str) -> Result<Value> {
    let _guard = lock()?;
    let record = read(&service(directory),provider)?;
    anyhow::ensure!(record["pendingRevocation"] != true,"OAuth authorization is locally disconnected; retry revocation in Extension Authorizations");
    let mut tokens = record["tokens"].as_object().cloned().unwrap_or_default();
    tokens.insert("__generation".into(),json!(generation(&record)));
    Ok(Value::Object(tokens))
}
fn tokens_locked(method: &str, payload: &Value, directory: &Path) -> Result<Value> {
    let provider = payload["providerId"].as_str().or_else(|| payload["providerName"].as_str()).context("OAuth provider required")?;
    anyhow::ensure!(!provider.is_empty() && provider.len() <= 128, "Invalid OAuth provider");
    let service = service(directory);
    let mut record = read(&service, provider)?;
    if !record.is_null() || method == "oauth_set_tokens" {
        let label = payload["authorizationLabel"].as_str().unwrap_or(provider);
        register(directory, provider, label)?;
    }
    match method {
        "oauth_get_tokens" => Ok(if record["pendingRevocation"] == true { Value::Null } else { record["tokens"].clone() }),
        "oauth_set_tokens" => {
            anyhow::ensure!(record["pendingRevocation"] != true, "Complete pending provider revocation before reconnecting");
            let access = payload["tokens"]["accessToken"].as_str().context("OAuth access token required")?;
            anyhow::ensure!(!access.is_empty() && access.len() <= 16384 && serde_json::to_vec(&payload["tokens"])?.len() <= 65536, "Invalid OAuth tokens");
            let revocation = payload["revocationEndpoint"].as_str().or_else(|| record["revocationEndpoint"].as_str());
            if let Some(endpoint) = revocation { crate::oauth::endpoint(endpoint)?; }
            let mut tokens = payload["tokens"].clone();
            tokens["updatedAt"] = json!(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis());
            write(&service,provider,&json!({"tokens":tokens,"clientId":payload["clientId"].as_str().or_else(||record["clientId"].as_str()),"revocationEndpoint":revocation}))?;
            Ok(Value::Null)
        },
        _ => anyhow::bail!("Unsupported OAuth storage operation"),
    }
}
fn remove(payload: &Value, directory: &Path) -> Result<Value> {
    let provider = payload["providerId"].as_str().or_else(||payload["providerName"].as_str()).context("OAuth provider required")?;
    let service = service(directory);
    let record = {
        let _guard = lock()?;
        let mut record = read(&service,provider)?;
        if record.is_null() || record["disconnected"] == true || record["manualRevocation"] == true { return Ok(Value::Null); }
        register(directory,provider,payload["authorizationLabel"].as_str().unwrap_or(provider))?;
        record["pendingRevocation"] = json!(true);
        // Block use durably before networking, without holding the inventory lock over HTTP.
        write(&service,provider,&record)?;
        if record["revocationEndpoint"].is_null() {
            write(&service,provider,&json!({"manualRevocation":true,"generation":uuid::Uuid::new_v4().to_string()}))?;
            return Ok(json!({"disconnected":true,"manualRevocationRequired":true}));
        }
        record
    };
    revoke(&record).context("Disconnected locally; provider revocation failed. Retry in Extension Authorizations.")?;
    let _guard = lock()?;
    anyhow::ensure!(generation(&read(&service,provider)?) == generation(&record),"OAuth authorization changed during revocation; retry");
    write(&service,provider,&json!({"disconnected":true,"generation":uuid::Uuid::new_v4().to_string()}))?;
    Ok(Value::Null)
}
fn revoke(record: &Value) -> Result<()> {
    let endpoint = crate::oauth::endpoint(record["revocationEndpoint"].as_str().context("Revocation endpoint unavailable")?)?;
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(10)).redirect(reqwest::redirect::Policy::none()).build()?;
    let client_id = record["clientId"].as_str().context("Client ID unavailable")?;
    for (key,hint) in [("refreshToken","refresh_token"),("accessToken","access_token")] {
        if let Some(token) = record["tokens"][key].as_str() {
            let response = client.post(endpoint.clone()).form(&[("token",token),("client_id",client_id),("token_type_hint",hint)]).send()
                .map_err(|_| anyhow::anyhow!("Provider revocation transport failed"))?;
            anyhow::ensure!(response.status().is_success(), "Provider rejected revocation");
        }
    }
    Ok(())
}
fn id(item: &Account) -> String { format!("{:x}", Sha256::digest(format!("{}\n{}", item.directory,item.provider))) }
pub fn view() -> Result<Value> {
    let _guard = lock()?;
    let mut items = vec![];
    for item in index()? {
        let record = read(&service(Path::new(&item.directory)), &item.provider)?;
        if record.is_null() || record["disconnected"] == true { continue; }
        let status = if record["manualRevocation"] == true { "Revoke access on the provider website" }
            else if record["pendingRevocation"] == true { "Disconnected locally · revocation pending" } else { "Connected" };
        items.push(json!({"id":id(&item),"title":item.label,"subtitle":crate::i18n::text(status),
            "actions": if record["manualRevocation"] == true { json!([]) } else { json!([{"id":"disconnect-oauth","title":crate::i18n::text(if record["pendingRevocation"] == true { "Retry Provider Revocation" } else { "Disconnect Authorization" })}]) }}));
    }
    Ok(json!({"kind":"list","xcastOAuthAccounts":true,"items":items,"empty":crate::i18n::text("No extension authorizations")}))
}
pub fn disconnect(account_id: &str) -> Result<()> {
    let item = {
        let _guard = lock()?;
        index()?.into_iter().find(|item| id(item) == account_id).context("Authorization no longer available")?
    };
    tokens("oauth_remove_tokens",&json!({"providerId":item.provider,"authorizationLabel":item.label}),Path::new(&item.directory))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disconnect_blocks_pending_use_and_stale_refresh() -> Result<()> {
        let directory = std::env::temp_dir().join(format!("xcast-oauth-cas-{}",uuid::Uuid::new_v4()));
        let credential_service = service(&directory);
        let provider = "cas-test";
        let result = (|| -> Result<()> {
            write(&credential_service,provider,&json!({"tokens":{"accessToken":"owned-token"}}))?;
            let before = snapshot(&directory,provider)?;
            let payload = json!({"providerId":provider,"tokens":{"accessToken":"late-refresh"},"expectedGeneration":before["__generation"]});
            tokens("oauth_remove_tokens",&json!({"providerId":provider}),&directory)?;
            assert!(replace(&payload,&directory).is_err());
            assert!(snapshot(&directory,provider)?["accessToken"].is_null());
            write(&credential_service,provider,&json!({"pendingRevocation":true,"tokens":{"accessToken":"owned-token"}}))?;
            assert!(snapshot(&directory,provider).is_err());
            assert!(tokens("oauth_get_tokens",&json!({"providerId":provider}),&directory)?.is_null());
            assert!(tokens("oauth_set_tokens",&payload,&directory).is_err());
            Ok(())
        })();
        let _guard = lock()?;
        let _ = security_framework::passwords::delete_generic_password(&credential_service,provider);
        let mut items = index()?; items.retain(|item|item.directory != directory.to_string_lossy());
        write(&crate::session::service(),INDEX,&serde_json::to_value(items)?)?;
        result
    }
}
