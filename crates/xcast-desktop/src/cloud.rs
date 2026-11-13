//! Non-secret connection settings. Tokens stay in the existing Keychain session.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
pub struct Settings {
    pub url: String,
    pub store_public_key: String,
}

fn path() -> std::path::PathBuf {
    xcast_core::default_db_path().with_file_name("cloud.json")
}

pub fn load() -> Settings {
    std::fs::read(path()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub fn setting(name: &str) -> Result<String> {
    if let Ok(value) = std::env::var(name) { return Ok(value); }
    let config = load();
    let value = match name {
        "XCAST_SYNC_URL" | "XCAST_STORE_URL" => config.url,
        "XCAST_STORE_PUBLIC_KEY" => config.store_public_key,
        _ => anyhow::bail!("unknown cloud setting"),
    };
    ensure!(!value.is_empty(), "{name} is not configured; open Cloud Services in Settings");
    Ok(value)
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        if self.url.is_empty() {
            ensure!(self.store_public_key.is_empty(), "a signing key requires a cloud URL");
            return Ok(());
        }
        let url = reqwest::Url::parse(&self.url).context("invalid cloud URL")?;
        let local = url.host_str().is_some_and(|host| host == "localhost" || host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()));
        ensure!(url.host_str().is_some() && url.username().is_empty() && url.password().is_none()
            && url.path() == "/" && url.query().is_none() && url.fragment().is_none()
            && (url.scheme() == "https" || (url.scheme() == "http" && local)), "cloud URL requires an HTTPS origin or loopback HTTP");
        ensure!(self.store_public_key.is_empty() || (self.store_public_key.len() == 64
            && self.store_public_key.bytes().all(|b| b.is_ascii_hexdigit())), "catalog public key must contain 64 hex characters");
        Ok(())
    }
    pub fn save(&self) -> Result<()> {
        self.validate()?;
        let path = path();
        std::fs::create_dir_all(path.parent().context("cloud settings directory")?)?;
        let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connection_boundary() {
        for url in ["http://127.0.0.1:8787", "http://[::1]:8787", "https://cloud.example"] {
            Settings {url:url.into(), store_public_key:"ab".repeat(32)}.validate().unwrap();
        }
        for url in ["http://remote.example", "https://a:b@cloud.example", "https://cloud.example/path", "https://cloud.example/?token=secret"] {
            assert!(Settings {url:url.into(), store_public_key:String::new()}.validate().is_err());
        }
        assert!(Settings {url:"https://cloud.example".into(),store_public_key:"bad-key".into()}.validate().is_err());
    }
}
