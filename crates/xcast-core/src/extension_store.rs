use anyhow::{ensure, Result};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Registry metadata wrapping an existing built extension directory.
/// Call `validate` after deserialization; this does not validate its package.json.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorePackageManifest {
    pub name: String,
    pub publisher_account_id: Uuid,
    pub version: Version,
    pub sha256: String,
    pub size_bytes: u64,
    pub min_xcast_version: Version,
    pub tarball_path: String,
}

impl StorePackageManifest {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.name
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                && self.name.bytes().all(|b| b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'-' | b'_')),
            "store name must be a lowercase ASCII slug beginning with a letter or digit"
        );
        ensure!(
            self.sha256.len() == 64
                && self
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
            "store sha256 must be 64 lowercase hexadecimal characters"
        );
        ensure!(self.size_bytes > 0, "store tarball must not be empty");
        // Keep downloads on the configured registry; exclude URL escapes and dot segments.
        ensure!(
            self.tarball_path.strip_prefix('/').is_some_and(|path| {
                path.split('/').all(|part| {
                    !part.is_empty()
                        && !matches!(part, "." | "..")
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-._~+".contains(&b))
                })
            }),
            "store tarball_path must be a root-relative ASCII path without escapes or dot segments"
        );
        Ok(())
    }
}

/// Verify the exact index response bytes before parsing or trusting any metadata.
/// The caller supplies a trusted raw 32-byte public key and raw 64-byte signature.
/// This authenticates bytes only; it does not enforce freshness or validate JSON.
pub fn verify_store_index(index: &[u8], signature: &[u8], public_key: &[u8]) -> bool {
    let Ok(key_bytes) = <&[u8; 32]>::try_from(public_key) else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_bytes(key_bytes) else {
        return false;
    };
    let Ok(signature) = Signature::try_from(signature) else {
        return false;
    };
    key.verify_strict(index, &signature).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;

    fn manifest_json() -> serde_json::Value {
        json!({
            "name": "demo-extension",
            "publisher_account_id": "d26da655-e370-4a6b-bae1-f31b90a7b6cc",
            "version": "1.2.3-beta.1+build.7",
            "sha256": "0123456789abcdef".repeat(4),
            "size_bytes": 1024,
            "min_xcast_version": "0.1.0",
            "tarball_path": "/v1/store/extensions/demo-extension/versions/1.2.3-beta.1+build.7/tarball"
        })
    }

    #[test]
    fn wrapper_manifest_round_trip() {
        let value = manifest_json();
        let manifest: StorePackageManifest = serde_json::from_value(value.clone()).unwrap();
        manifest.validate().unwrap();
        assert_eq!(manifest.version.pre.as_str(), "beta.1");
        assert_eq!(serde_json::to_value(manifest).unwrap(), value);
    }

    #[test]
    fn required_fields_and_typed_values() {
        let value = manifest_json();
        for field in value.as_object().unwrap().keys() {
            let mut missing = value.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<StorePackageManifest>(missing).is_err(),
                "{field}"
            );
        }
        for (field, invalid) in [
            ("version", json!("latest")),
            ("version", json!("1.2")),
            ("min_xcast_version", json!(">=0.1.0")),
            ("publisher_account_id", json!("someone")),
            ("size_bytes", json!(-1)),
            ("size_bytes", json!(1.5)),
        ] {
            let mut value = manifest_json();
            value[field] = invalid;
            assert!(
                serde_json::from_value::<StorePackageManifest>(value).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn rejects_invalid_manifest_metadata() {
        for (field, invalid) in [
            ("name", json!("")),
            ("name", json!("../demo")),
            ("name", json!("Demo")),
            ("name", json!("demo extension")),
            ("name", json!("-demo")),
            ("sha256", json!("00")),
            ("sha256", json!("G".repeat(64))),
            ("sha256", json!("A".repeat(64))),
            ("size_bytes", json!(0)),
        ] {
            let mut value = manifest_json();
            value[field] = invalid;
            let manifest: StorePackageManifest = serde_json::from_value(value).unwrap();
            assert!(manifest.validate().is_err(), "{field}");
        }
    }

    #[test]
    fn rejects_ambiguous_or_external_tarball_paths() {
        for path in [
            "",
            "/",
            "relative.tar.gz",
            "https://evil.test/a",
            "//evil.test/a",
            "/a/../b",
            "/a/./b",
            "/a//b",
            "/a/",
            "/a/%2e%2e/b",
            "/a/%2fb",
            "/a\\b",
            "/a?url=b",
            "/a#fragment",
            "/a\n",
            "/你好",
        ] {
            let mut value = manifest_json();
            value["tarball_path"] = json!(path);
            let manifest: StorePackageManifest = serde_json::from_value(value).unwrap();
            assert!(manifest.validate().is_err(), "{path:?}");
        }
    }

    #[test]
    fn verifies_exact_bytes_and_rejects_tampering_and_wrong_key() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let index = serde_json::to_vec(&vec![manifest_json()]).unwrap();
        let signature = key.sign(&index).to_bytes();
        let public_key = key.verifying_key().to_bytes();
        assert!(verify_store_index(&index, &signature, &public_key));
        let mut tampered = index.clone();
        tampered[0] ^= 1;
        assert!(!verify_store_index(&tampered, &signature, &public_key));
        let pretty = serde_json::to_vec_pretty(&vec![manifest_json()]).unwrap();
        assert!(!verify_store_index(&pretty, &signature, &public_key));
        let wrong_key = SigningKey::from_bytes(&[8; 32]).verifying_key().to_bytes();
        assert!(!verify_store_index(&index, &signature, &wrong_key));
        let mut wrong_signature = signature;
        wrong_signature[0] ^= 1;
        assert!(!verify_store_index(&index, &wrong_signature, &public_key));
    }

    #[test]
    fn accepts_rfc8032_empty_message_vector() {
        fn hex_bytes(hex: &str) -> Vec<u8> {
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect()
        }
        let public_key =
            hex_bytes("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        let signature = hex_bytes(concat!(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
            "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        ));
        assert!(verify_store_index(b"", &signature, &public_key));
    }

    #[test]
    fn rejects_malformed_crypto_inputs_without_panicking() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let signature = key.sign(b"[]").to_bytes();
        let public_key = key.verifying_key().to_bytes();
        for len in [0, 31, 33] {
            assert!(!verify_store_index(b"[]", &signature, &vec![0; len]));
        }
        for len in [0, 63, 65] {
            assert!(!verify_store_index(b"[]", &vec![0; len], &public_key));
        }
        assert!(!verify_store_index(b"[]", &[255; 64], &public_key));
        assert!(!verify_store_index(b"[]", &signature, &[255; 32]));
    }

    #[test]
    fn rejects_weak_identity_key_forgery() {
        let mut identity_key = [0; 32];
        identity_key[0] = 1;
        let mut forged_signature = [0; 64];
        forged_signature[0] = 1;
        assert!(VerifyingKey::from_bytes(&identity_key).unwrap().is_weak());
        assert!(!verify_store_index(b"[]", &forged_signature, &identity_key));
    }
}
