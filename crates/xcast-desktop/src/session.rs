use anyhow::{bail, Context, Result};
use std::env;
use serde::{Deserialize, Serialize};
use reqwest::Url;

#[cfg(not(test))]
const SERVICE: &str = "dev.xcast.xcast.saas";
const ACCOUNT: &str = "session";

// Tests and isolated acceptance harnesses may use a separate Keychain item.
// Production keeps the stable service name for existing sessions.
pub(crate) fn service() -> String {
    env::var("XCAST_SAAS_KEYCHAIN_SERVICE").unwrap_or_else(|_| {
        #[cfg(test)]
        {
            // Rebuilt test binaries must never request access to production credentials.
            static SERVICE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            SERVICE.get_or_init(|| format!("dev.xcast.test.{}", uuid::Uuid::new_v4())).clone()
        }
        #[cfg(not(test))]
        { SERVICE.to_owned() }
    })
}

fn validate_token(token: &str) -> Result<()> {
    if token.is_empty() || token.len() > 16 * 1024 || token.chars().any(char::is_control) {
        bail!("invalid SaaS session token");
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Session {
    server: String,
    token: String,
}

fn decode(bytes: &[u8], base: &Url) -> Result<String> {
    // Legacy unbound credentials require a fresh login; their original server is unknowable.
    let session: Session = serde_json::from_slice(bytes)
        .map_err(|_| anyhow::anyhow!("SaaS session requires a fresh login"))?;
    anyhow::ensure!(session.server == base.as_str(), "SaaS session belongs to another server; log in to this server");
    validate_token(&session.token)?;
    Ok(session.token)
}

pub fn store(base: &Url, token: &str) -> Result<()> {
    validate_token(token)?;
    let bytes = serde_json::to_vec(&Session { server: base.to_string(), token: token.into() })?;
    security_framework::passwords::set_generic_password(&service(), ACCOUNT, &bytes)
        .context("SaaS session Keychain storage failed")
}

pub fn load(base: &Url) -> Result<String> {
    let bytes = security_framework::passwords::get_generic_password(&service(), ACCOUNT)
        .context("SaaS session Keychain lookup failed")?;
    decode(&bytes, base)
}

/// Returns true only when the Keychain item is absent. Other failures (for
/// example a locked or unavailable Keychain) must not silently fall back to a
/// weaker credential source.
pub fn is_not_found(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<security_framework::base::Error>()
            .is_some_and(|status| status.code() == -25300)
    })
}

pub fn clear() -> Result<()> {
    let service = service();
    match security_framework::passwords::delete_generic_password(&service, ACCOUNT) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == -25300 => Ok(()),
        Err(error) => Err(error).context("SaaS session Keychain removal failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_bound_to_the_original_server() {
        let base = Url::parse("https://cloud.example").unwrap();
        let bytes = serde_json::to_vec(&Session { server: base.to_string(), token: "owned-token".into() }).unwrap();
        assert_eq!(decode(&bytes, &base).unwrap(), "owned-token");
        for other in ["https://other.example", "http://cloud.example", "https://cloud.example:8443", "https://cloud.example/other"] {
            assert!(decode(&bytes, &Url::parse(other).unwrap()).is_err());
        }
        assert!(decode(b"legacy-token", &base).is_err());
        assert!(decode(b"", &base).is_err());
    }

    #[test]
    fn token_validation_rejects_empty_control_and_oversized_values() {
        assert!(validate_token("").is_err());
        assert!(validate_token("token\nvalue").is_err());
        assert!(validate_token(&"x".repeat(16 * 1024 + 1)).is_err());
        assert!(validate_token("opaque-token").is_ok());
    }

    #[test]
    fn keychain_errors_never_fall_back_to_environment() -> Result<()> {
        // A child isolates environment settings and creates its own Keychain records.
        if env::var("XCAST_SESSION_TEST_CHILD").is_err() {
            let output = std::process::Command::new(env::current_exe()?)
                .args(["--exact", "session::tests::keychain_errors_never_fall_back_to_environment", "--nocapture"])
                .env("XCAST_SESSION_TEST_CHILD", "1")
                .env("XCAST_SAAS_KEYCHAIN_SERVICE", format!("dev.xcast.acceptance.session.{}", uuid::Uuid::new_v4()))
                .env("XCAST_SYNC_TOKEN", "fixture-environment-token")
                .output()?;
            anyhow::ensure!(output.status.success(), "isolated Keychain test failed: {}{}",
                String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            return Ok(());
        }
        anyhow::ensure!(service().starts_with("dev.xcast.acceptance.session."), "isolated service required");
        struct Cleanup;
        impl Drop for Cleanup {
            fn drop(&mut self) { let _ = clear(); }
        }
        let _cleanup = Cleanup;
        let base = Url::parse("https://cloud.example")?;
        clear()?;
        assert_eq!(crate::saas::token(&base)?, "fixture-environment-token");
        for (bytes, expected) in [
            (b"".as_slice(), "requires a fresh login"),
            (br#"{"server":"https://cloud.example/","token":""}"#.as_slice(), "invalid SaaS session token"),
        ] {
            security_framework::passwords::set_generic_password(&service(), ACCOUNT, bytes)?;
            assert!(crate::saas::token(&base).unwrap_err().to_string().contains(expected));
        }
        store(&base, "fixture-keychain-token")?;
        assert_eq!(crate::saas::token(&base)?, "fixture-keychain-token");
        let other = Url::parse("https://other.example")?;
        assert!(crate::saas::token(&other).unwrap_err().to_string().contains("another server"));
        clear()?;
        assert!(is_not_found(&load(&base).unwrap_err()));
        Ok(())
    }
}
