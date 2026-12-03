//! Private-sync wire encryption; local SQLite and team sharing are outside this boundary.
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    aead, digest, hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub struct Key([u8; 32]);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    v: u8,
    key_id: String,
    nonce: String,
    ciphertext: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Key {
    pub fn generate() -> Result<Self> {
        let mut bytes = [0; 32];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| anyhow::anyhow!("secure random unavailable"))?;
        Ok(Self(bytes))
    }
    pub fn parse(encoded: &str) -> Result<Self> {
        let bytes = STANDARD
            .decode(encoded.trim())
            .context("invalid recovery key encoding")?;
        Ok(Self(bytes.try_into().map_err(|_| {
            anyhow::anyhow!("recovery key must contain 32 bytes")
        })?))
    }
    pub fn export(&self) -> String {
        STANDARD.encode(self.0)
    }
    pub fn id(&self) -> String {
        hex(digest::digest(&digest::SHA256, &self.0).as_ref())
    }
    fn derived(&self, domain: &[u8]) -> hmac::Tag {
        hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &self.0), domain)
    }
    pub fn remote_id(&self, account: &str, collection: &str, local_id: &str) -> String {
        let secret = self.derived(b"xcast-sync-id-v1");
        let context =
            serde_json::to_vec(&(account, collection, local_id)).expect("strings serialize");
        format!(
            "enc:{}",
            hex(hmac::sign(
                &hmac::Key::new(hmac::HMAC_SHA256, secret.as_ref()),
                &context
            )
            .as_ref())
        )
    }
    fn cipher(&self) -> Result<aead::LessSafeKey> {
        let secret = self.derived(b"xcast-sync-content-v1");
        let key = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, secret.as_ref())
            .map_err(|_| anyhow::anyhow!("invalid encryption key"))?;
        Ok(aead::LessSafeKey::new(key))
    }
    pub fn seal(
        &self,
        account: &str,
        collection: &str,
        id: &str,
        deleted: bool,
        value: &Value,
    ) -> Result<Value> {
        let mut nonce = [0; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| anyhow::anyhow!("secure random unavailable"))?;
        let context = serde_json::to_vec(&("xcast-sync-v1", account, collection, id, deleted))?;
        let mut ciphertext = serde_json::to_vec(value)?;
        self.cipher()?
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(context),
                &mut ciphertext,
            )
            .map_err(|_| anyhow::anyhow!("encryption failed"))?;
        Ok(serde_json::to_value(Envelope {
            v: 1,
            key_id: self.id(),
            nonce: STANDARD.encode(nonce),
            ciphertext: STANDARD.encode(ciphertext),
        })?)
    }
    pub fn open(
        &self,
        account: &str,
        collection: &str,
        id: &str,
        deleted: bool,
        value: &Value,
    ) -> Result<Value> {
        let envelope: Envelope =
            serde_json::from_value(value.clone()).context("encrypted payload required")?;
        if envelope.v != 1 || envelope.key_id != self.id() {
            bail!("encryption key or version mismatch");
        }
        let nonce: [u8; 12] = STANDARD
            .decode(envelope.nonce)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid encryption nonce"))?;
        let mut ciphertext = STANDARD.decode(envelope.ciphertext)?;
        let context = serde_json::to_vec(&("xcast-sync-v1", account, collection, id, deleted))?;
        let plaintext = self
            .cipher()?
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(context),
                &mut ciphertext,
            )
            .map_err(|_| {
                anyhow::anyhow!("encrypted payload authentication failed; local data retained")
            })?;
        Ok(serde_json::from_slice(plaintext)?)
    }
    pub fn verifier(&self, account: &str) -> Result<Value> {
        self.seal(
            account,
            "key-check",
            "check",
            false,
            &json!("xcast-private-sync-key-v1"),
        )
    }
    pub fn verify(&self, account: &str, value: &Value) -> Result<()> {
        if self.open(account, "key-check", "check", false, value)?
            != json!("xcast-private-sync-key-v1")
        {
            bail!("invalid recovery key verifier");
        }
        Ok(())
    }
    pub fn local_history(scope: &str, create: bool) -> Result<xcast_core::ai_key::Key> {
        use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
        let path = std::path::Path::new(scope).with_extension("key-lock");
        std::fs::create_dir_all(path.parent().context("AI history directory unavailable")?)?;
        let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(path)?;
        anyhow::ensure!(unsafe { libc::flock(lock.as_raw_fd(),libc::LOCK_EX) } == 0,"AI history key lock failed");
        let account = format!("ai-history-key:{}", hex(digest::digest(&digest::SHA256, scope.as_bytes()).as_ref()));
        match security_framework::passwords::get_generic_password(&crate::session::service(), &account) {
            Ok(bytes) => Ok(xcast_core::ai_key::Key::parse(&STANDARD.encode(bytes))?),
            Err(error) if error.code() == -25300 && create => {
                let key = xcast_core::ai_key::Key::generate()?;
                let bytes = STANDARD.decode(key.export())?;
                security_framework::passwords::set_generic_password(&crate::session::service(), &account, &bytes)
                    .context("AI history key storage failed; history was not written")?;
                Ok(key)
            },
            Err(_) => bail!("AI history Keychain key unavailable; unlock Keychain and restart XCast"),
        }
    }
    fn keychain_account(scope: &str) -> String {
        format!(
            "private-sync-key:{}",
            hex(digest::digest(&digest::SHA256, scope.as_bytes()).as_ref())
        )
    }
    pub fn store(&self, scope: &str) -> Result<()> {
        security_framework::passwords::set_generic_password(
            &crate::session::service(),
            &Self::keychain_account(scope),
            &self.0,
        )
        .context("private sync key Keychain storage failed")
    }
    pub fn load(scope: &str) -> Result<Self> {
        let bytes = security_framework::passwords::get_generic_password(
            &crate::session::service(),
            &Self::keychain_account(scope),
        )
        .context("private sync recovery key required; import it on this device")?;
        Ok(Self(bytes.try_into().map_err(|_| {
            anyhow::anyhow!("invalid Keychain recovery key")
        })?))
    }
    pub fn delete(scope: &str) -> Result<()> {
        match security_framework::passwords::delete_generic_password(
            &crate::session::service(),
            &Self::keychain_account(scope),
        ) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == -25300 => Ok(()),
            Err(error) => Err(error).context("private sync key Keychain removal failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authenticated_encryption_binds_identity_account_and_tombstones() {
        let key = Key::generate().unwrap();
        assert_eq!(Key::parse(&key.export()).unwrap().id(), key.id());
        assert!(Key::parse("invalid").is_err());
        let payload = json!({"id":"snippet:secret title", "payload":"secret body"});
        let id = key.remote_id("account", "snippets", "snippet:secret title");
        let encrypted = key
            .seal("account", "snippets", &id, false, &payload)
            .unwrap();
        assert!(!encrypted.to_string().contains("secret"));
        assert!(!id.contains("secret"));
        assert_ne!(
            id,
            key.remote_id("other", "snippets", "snippet:secret title")
        );
        assert_eq!(
            key.open("account", "snippets", &id, false, &encrypted)
                .unwrap(),
            payload
        );
        assert_ne!(
            encrypted,
            key.seal("account", "snippets", &id, false, &payload)
                .unwrap()
        );
        for (account, collection, item, deleted) in [
            ("other", "snippets", id.as_str(), false),
            ("account", "notes", id.as_str(), false),
            ("account", "snippets", "wrong", false),
            ("account", "snippets", id.as_str(), true),
        ] {
            assert!(key
                .open(account, collection, item, deleted, &encrypted)
                .is_err());
        }
        assert!(Key::generate()
            .unwrap()
            .open("account", "snippets", &id, false, &encrypted)
            .is_err());
        let mut tampered = encrypted.clone();
        tampered["ciphertext"] = json!(STANDARD.encode([0; 32]));
        assert!(key
            .open("account", "snippets", &id, false, &tampered)
            .is_err());
        key.verify("account", &key.verifier("account").unwrap())
            .unwrap();
    }

    #[test]
    fn cross_platform_ios_crypto_vector_matches_spec() {
        let key = Key([0x42u8; 32]);
        assert_eq!(
            key.id(),
            "425ed4e4a36b30ea21b90e21c712c649e8214c29b7eaf68089d1039c6e55384c"
        );
        assert_eq!(
            key.remote_id("acct-1", "notes", "note:hello/world"),
            "enc:7aa1109e93a67e466709ee16193fd7a563b94f5afeff070538758baa1018e672"
        );
    }
}
