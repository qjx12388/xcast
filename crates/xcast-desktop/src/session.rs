use anyhow::{bail, Context, Result};
use std::env;

const SERVICE: &str = "dev.xcast.xcast.saas";
const ACCOUNT: &str = "session";

// Tests and isolated acceptance harnesses may use a separate Keychain item.
// Production keeps the stable service name for existing sessions.
pub(crate) fn service() -> String {
    env::var("XCAST_SAAS_KEYCHAIN_SERVICE").unwrap_or_else(|_| SERVICE.to_owned())
}

fn validate_token(token: &str) -> Result<()> {
    if token.is_empty() || token.len() > 16 * 1024 || token.chars().any(char::is_control) {
        bail!("invalid SaaS session token");
    }
    Ok(())
}

pub fn store(token: &str) -> Result<()> {
    validate_token(token)?;
    let service = service();
    security_framework::passwords::set_generic_password(&service, ACCOUNT, token.as_bytes())
        .context("SaaS session Keychain storage failed")
}

pub fn load() -> Result<String> {
    let service = service();
    let bytes = security_framework::passwords::get_generic_password(&service, ACCOUNT)
        .context("SaaS session Keychain lookup failed")?;
    let token = String::from_utf8(bytes).context("SaaS session Keychain value is not UTF-8")?;
    validate_token(&token)?;
    Ok(token)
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
    use super::validate_token;

    #[test]
    fn token_validation_rejects_empty_control_and_oversized_values() {
        assert!(validate_token("").is_err());
        assert!(validate_token("token\nvalue").is_err());
        assert!(validate_token(&"x".repeat(16 * 1024 + 1)).is_err());
        assert!(validate_token("opaque-token").is_ok());
    }
}
