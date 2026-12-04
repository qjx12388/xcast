//! Private-sync wire encryption; local SQLite and team sharing are outside this boundary.
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    aead, digest, hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(any(target_os = "linux", windows))]
use std::path::Path;

#[derive(Clone)]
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
    pub fn verifier(&self, account: &str) -> Result<Value> {
        self.seal(
            account,
            "key-check",
            "check",
            false,
            &serde_json::json!("xcast-private-sync-key-v1"),
        )
    }
    pub fn verify(&self, account: &str, value: &Value) -> Result<()> {
        if self.open(account, "key-check", "check", false, value)?
            != serde_json::json!("xcast-private-sync-key-v1")
        {
            bail!("invalid recovery key verifier");
        }
        Ok(())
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
}

#[cfg(target_os = "linux")]
pub fn platform_history_key(scope: &str, create: bool) -> Result<Key> {
    use std::{io::{Read, Write}, os::unix::fs::{OpenOptionsExt, PermissionsExt}};
    let path = Path::new(scope).parent().context("AI history directory missing")?.join("ai-history.key");
    std::fs::create_dir_all(path.parent().unwrap())?;
    if path.exists() {
        let metadata = std::fs::symlink_metadata(&path)?;
        anyhow::ensure!(metadata.is_file() && metadata.permissions().mode() & 0o077 == 0, "AI history key must be a private regular file");
        let mut encoded = String::new();
        std::fs::File::open(path)?.read_to_string(&mut encoded)?;
        return Key::parse(&encoded);
    }
    anyhow::ensure!(create, "AI history key is unavailable");
    let key = Key::generate()?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(key.export().as_bytes())?;
    file.sync_all()?;
    Ok(key)
}

#[cfg(windows)]
fn crypt(data: &[u8], protect: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN}};
    anyhow::ensure!(data.len() <= 16 * 1024, "Windows DPAPI input exceeds size limit");
    let input = CRYPT_INTEGER_BLOB { cbData: u32::try_from(data.len())?, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let result = unsafe {
        if protect {
            CryptProtectData(&input, std::ptr::null(), std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        }
    };
    anyhow::ensure!(result != 0, "Windows DPAPI operation failed");
    let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe { LocalFree(output.pbData.cast()) };
    Ok(bytes)
}

#[cfg(windows)]
pub fn platform_history_key(scope: &str, create: bool) -> Result<Key> {
    use std::io::{Read, Write};
    let path = Path::new(scope).parent().context("AI history directory missing")?.join("ai-history.key");
    std::fs::create_dir_all(path.parent().unwrap())?;
    if path.exists() {
        anyhow::ensure!(std::fs::symlink_metadata(&path)?.is_file(), "AI history key must be a regular file");
        let mut bytes = Vec::new();
        std::fs::File::open(path)?.take(16 * 1024 + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() <= 16 * 1024, "AI history key exceeds size limit");
        let encoded = crypt(&bytes, false)?;
        return Key::parse(std::str::from_utf8(&encoded)?);
    }
    anyhow::ensure!(create, "AI history key is unavailable");
    let key = Key::generate()?;
    let protected = crypt(key.export().as_bytes(), true)?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    file.write_all(&protected)?;
    file.sync_all()?;
    crate::ai::secure_config(&path)?;
    Ok(key)
}

const MAX_PLATFORM_SECRET_BYTES: usize = 12 * 1024;
#[cfg(windows)]
const MAX_WINDOWS_DPAPI_FILE_BYTES: usize = 16 * 1024;

#[cfg(unix)]
pub fn save_platform_secret(path: &std::path::Path, secret: &[u8]) -> Result<()> {
    use std::{
        io::Write,
        os::unix::fs::OpenOptionsExt,
    };
    anyhow::ensure!(
        secret.len() <= MAX_PLATFORM_SECRET_BYTES,
        "platform secret exceeds size limit"
    );
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        anyhow::ensure!(
            !meta.file_type().is_symlink() && meta.is_file(),
            "platform secret path must be a regular non-symlink file"
        );
    }
    let temp = path.with_extension(format!("sec.{}.tmp", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    file.write_all(secret)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temp, path)?;
    Ok(())
}

#[cfg(unix)]
pub fn load_platform_secret(path: &std::path::Path) -> Result<Option<Vec<u8>>> {
    use std::{
        io::Read,
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
    };
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    anyhow::ensure!(
        !meta.file_type().is_symlink()
            && meta.is_file()
            && (meta.permissions().mode() & 0o077 == 0),
        "platform secret must be a private regular file"
    );
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_PLATFORM_SECRET_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() <= MAX_PLATFORM_SECRET_BYTES,
        "platform secret exceeds size limit"
    );
    Ok(Some(bytes))
}

#[cfg(windows)]
pub fn save_platform_secret(path: &std::path::Path, secret: &[u8]) -> Result<()> {
    use std::io::Write;
    anyhow::ensure!(
        secret.len() <= MAX_PLATFORM_SECRET_BYTES,
        "platform secret exceeds size limit"
    );
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        anyhow::ensure!(
            !meta.file_type().is_symlink() && meta.is_file(),
            "platform secret path must be a regular non-symlink file"
        );
    }
    let protected = crypt(secret, true)?;
    let temp = path.with_extension(format!("sec.{}.tmp", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    file.write_all(&protected)?;
    file.sync_all()?;
    drop(file);
    crate::ai::secure_config(&temp)?;
    std::fs::rename(temp, path)?;
    Ok(())
}

#[cfg(windows)]
pub fn load_platform_secret(path: &std::path::Path) -> Result<Option<Vec<u8>>> {
    use std::io::Read;
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    anyhow::ensure!(
        !meta.file_type().is_symlink() && meta.is_file(),
        "platform secret must be a regular non-symlink file"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_WINDOWS_DPAPI_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() <= MAX_WINDOWS_DPAPI_FILE_BYTES,
        "platform secret exceeds size limit"
    );
    Ok(Some(crypt(&bytes, false)?))
}

pub fn delete_platform_secret(path: &std::path::Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const FIXTURE_KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    #[test]
    fn history_v1_known_answer_still_decrypts() {
        let fixture: Value = serde_json::from_str(include_str!("fixtures/ai-history-v1.json")).unwrap();
        let key = Key::parse(FIXTURE_KEY).unwrap();
        assert_eq!(key.open("local-ai", "history", "conversations", false, &fixture).unwrap(), json!({"conversations": []}));
    }

    #[test]
    fn encryption_authenticates_and_rejects_tampering() {
        let key = Key::parse(FIXTURE_KEY).unwrap();
        let value = json!({"private": "attachment"});
        let encrypted = key.seal("local-ai", "history", "conversations", false, &value).unwrap();
        assert!(!encrypted.to_string().contains("attachment"));
        let mut tampered = encrypted.clone();
        tampered["ciphertext"] = json!(STANDARD.encode([0; 32]));
        assert!(key.open("local-ai", "history", "conversations", false, &tampered).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_history_key_is_private_and_rejects_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let scope = dir.path().join("history.json");
        let key = platform_history_key(&scope.to_string_lossy(), true).unwrap();
        let path = dir.path().join("ai-history.key");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(platform_history_key(&scope.to_string_lossy(), true).unwrap().export(), key.export());
        let target = dir.path().join("key-target");
        std::fs::rename(&path, &target).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(platform_history_key(&scope.to_string_lossy(), true).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_history_key_uses_dpapi_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let scope = dir.path().join("history.json");
        let key = platform_history_key(&scope.to_string_lossy(), true).unwrap();
        assert_eq!(platform_history_key(&scope.to_string_lossy(), false).unwrap().export(), key.export());
    }

    #[test]
    fn sync_wire_helpers_match_xcast_desktop_protocol_and_secret_store_roundtrips() {
        let key = Key::parse(FIXTURE_KEY).unwrap();
        let rid = key.remote_id("acct-1", "quicklinks", "item-1");
        assert!(rid.starts_with("enc:") && rid.len() == 68);
        assert_eq!(rid, key.remote_id("acct-1", "quicklinks", "item-1"));
        assert_ne!(rid, key.remote_id("acct-1", "notes", "item-1"));
        let v = key.verifier("acct-1").unwrap();
        key.verify("acct-1", &v).unwrap();
        assert!(key.verify("acct-2", &v).is_err());

        let dir = tempfile::tempdir().unwrap();
        let sec = dir.path().join("session.sec");
        assert_eq!(load_platform_secret(&sec).unwrap(), None);
        save_platform_secret(&sec, br#"{"token":"ok"}"#).unwrap();
        assert_eq!(load_platform_secret(&sec).unwrap().unwrap(), br#"{"token":"ok"}"#);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&sec).unwrap().permissions().mode() & 0o777, 0o600);
            let target = dir.path().join("target.sec");
            std::fs::rename(&sec, &target).unwrap();
            std::os::unix::fs::symlink(&target, &sec).unwrap();
            assert!(load_platform_secret(&sec).is_err());
            assert!(save_platform_secret(&sec, b"overwrite").is_err());
            std::fs::remove_file(&sec).unwrap();
        }
        delete_platform_secret(&sec).unwrap();
        assert_eq!(load_platform_secret(&sec).unwrap(), None);
    }
}
