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

/// Signed catalog. Signatures cover the exact serialized response bytes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoreIndex {
    pub generated_at: u64,
    pub packages: Vec<StorePackageManifest>,
    #[serde(default)]
    pub containers: Vec<ContainerPackageManifest>,
}

/// Signed safety state is independent of discovery: ordinary withdrawal does not revoke execution.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoreSafety {
    pub generated_at: u64,
    pub revision: u64,
    pub restrictions: Vec<StoreRestriction>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoreRestriction {
    pub kind: String,
    pub name: String,
    pub publisher_account_id: Uuid,
    /// None suspends every version, including future submissions.
    pub version: Option<Version>,
    pub reason: String,
}

/// Signed, immutable OCI reference. The registry signs metadata, not code safety.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContainerPackageManifest {
    pub name: String,
    pub publisher_account_id: Uuid,
    pub version: Version,
    pub min_xcast_version: Version,
    pub image: String,
}

impl ContainerPackageManifest {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.name.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && self.name.len() <= 128
            && self.name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "invalid container slug");
        ensure!(self.image.len() <= 512, "image reference too long");
        let (repository, digest) = self.image.split_once("@sha256:").ok_or_else(|| anyhow::anyhow!("image must pin a sha256 digest"))?;
        ensure!(!repository.is_empty() && !repository.starts_with(['-', '/', '.']) && !repository.ends_with(['/', ':', '.', '-'])
            && repository.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"/._-:".contains(&b))
            && !repository.contains("..") && !repository.contains("//"), "invalid image repository");
        ensure!(digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "invalid image digest");
        Ok(())
    }
}

pub const MAX_STORE_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 256 * 1024 * 1024;
// Include tar headers, padding, and metadata consumed internally by the tar parser.
const MAX_DECOMPRESSED_BYTES: u64 = MAX_UNPACKED_BYTES + 8 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 4096;

/// Extract a built package into a fresh, empty directory. Never follows archive links.
pub fn extract_store_package(
    bytes: &[u8],
    destination: &std::path::Path,
    expected_name: &str,
) -> Result<()> {
    extract_store_package_with_limit(bytes, destination, expected_name, MAX_DECOMPRESSED_BYTES)
}

fn extract_store_package_with_limit(
    bytes: &[u8],
    destination: &std::path::Path,
    expected_name: &str,
    decompressed_limit: u64,
) -> Result<()> {
    use anyhow::Context;
    use std::{
        collections::HashSet,
        fs::{self, OpenOptions},
        io::{self, Read},
        path::Component,
    };
    ensure!(
        (bytes.len() as u64) <= MAX_STORE_ARCHIVE_BYTES,
        "archive too large"
    );
    ensure!(
        destination.is_dir() && fs::read_dir(destination)?.next().is_none(),
        "destination must be an empty directory"
    );
    let mut archive =
        tar::Archive::new(flate2::read::GzDecoder::new(bytes).take(decompressed_limit));
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for (index, entry) in archive.entries()?.enumerate() {
        ensure!(index < MAX_ARCHIVE_ENTRIES, "too many archive entries");
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        ensure!(
            !path.as_os_str().is_empty()
                && path.components().all(|c| matches!(c, Component::Normal(_))),
            "invalid archive path"
        );
        ensure!(seen.insert(path.clone()), "duplicate archive path");
        let kind = entry.header().entry_type();
        ensure!(
            kind.is_file() || kind.is_dir(),
            "archive contains a link or special file"
        );
        let size = entry.size();
        total = total.checked_add(size).context("archive size overflow")?;
        ensure!(total <= MAX_UNPACKED_BYTES, "archive contents too large");
        let target = destination.join(&path);
        if kind.is_dir() {
            ensure!(size == 0, "directory has data");
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)?;
            ensure!(
                io::copy(&mut entry, &mut file)? == size,
                "truncated archive entry"
            );
        }
    }
    ensure!(
        archive.into_inner().limit() > 0,
        "decompressed archive too large"
    );
    let package_path = destination.join("package.json");
    ensure!(
        fs::metadata(&package_path)?.len() <= 1024 * 1024,
        "package manifest too large"
    );
    let package: serde_json::Value = serde_json::from_slice(&fs::read(package_path)?)?;
    ensure!(
        package["name"].as_str() == Some(expected_name),
        "package name does not match catalog"
    );
    let commands = package["commands"]
        .as_array()
        .context("extension commands required")?;
    ensure!(!commands.is_empty(), "extension has no commands");
    let mut command_names = HashSet::new();
    for command in commands {
        let name = command["name"].as_str().context("command name required")?;
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "invalid command name"
        );
        ensure!(command_names.insert(name), "duplicate command name");
        ensure!(
            matches!(
                command["mode"].as_str(),
                Some("view" | "no-view" | "menu-bar")
            ),
            "invalid command mode"
        );
        ensure!(
            destination
                .join("dist")
                .join(format!("{name}.js"))
                .is_file(),
            "built command missing: {name}"
        );
    }
    Ok(())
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

    #[test]
    fn container_catalog_requires_a_slug_and_immutable_image() {
        let valid = ContainerPackageManifest { name: "demo-1".into(), publisher_account_id: Uuid::nil(),
            version: Version::new(1,0,0), min_xcast_version: Version::new(0,1,0),
            image: format!("localhost:5002/demo@sha256:{}", "ab".repeat(32)) };
        valid.validate().unwrap();
        for name in ["", "-demo", "Demo", "../demo", "demo/name"] {
            assert!(ContainerPackageManifest { name:name.into(), ..valid.clone() }.validate().is_err());
        }
        for image in ["demo:latest".into(), format!("demo/@sha256:{}", "ab".repeat(32)),
            format!("demo@sha256:{}", "AB".repeat(32)), format!("../demo@sha256:{}", "ab".repeat(32)),
            format!("demo@sha256:{}", "ab".repeat(31))] {
            assert!(ContainerPackageManifest { image, ..valid.clone() }.validate().is_err());
        }
        let old = json!({"generated_at":1,"packages":[]});
        assert!(serde_json::from_value::<StoreIndex>(old).unwrap().containers.is_empty());
    }

    fn archive(entries: &[(&str, &[u8], tar::EntryType)]) -> Vec<u8> {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut tar = tar::Builder::new(encoder);
        for (path, data, kind) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, path, *data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn extracts_built_package_and_rejects_links_duplicates_and_missing_code() {
        let package = br#"{"name":"demo","commands":[{"name":"go","mode":"view"}]}"#;
        let file = tar::EntryType::Regular;
        let good = archive(&[
            ("package.json", package, file),
            ("dist/go.js", b"// built", file),
        ]);
        let dest = tempfile::tempdir().unwrap();
        extract_store_package(&good, dest.path(), "demo").unwrap();
        assert_eq!(
            std::fs::read(dest.path().join("dist/go.js")).unwrap(),
            b"// built"
        );
        assert!(extract_store_package(&good, dest.path(), "demo").is_err());
        let missing = archive(&[("package.json", package, file)]);
        assert!(
            extract_store_package(&missing, tempfile::tempdir().unwrap().path(), "demo").is_err()
        );
        let duplicate = archive(&[
            ("package.json", package, file),
            ("package.json", package, file),
        ]);
        assert!(
            extract_store_package(&duplicate, tempfile::tempdir().unwrap().path(), "demo").is_err()
        );
        let link = archive(&[("a", b"", tar::EntryType::Symlink)]);
        assert!(extract_store_package(&link, tempfile::tempdir().unwrap().path(), "demo").is_err());
        assert!(
            extract_store_package(&good, tempfile::tempdir().unwrap().path(), "different").is_err()
        );
    }

    #[test]
    fn bounds_decompressed_pax_metadata_and_accepts_small_pax() {
        fn pax_archive(pax: &[u8]) -> Vec<u8> {
            let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            let mut tar = tar::Builder::new(encoder);
            let package = br#"{"name":"demo","commands":[{"name":"go","mode":"view"}]}"#;
            for (path, data, kind) in [
                ("PaxHeaders/demo", pax, tar::EntryType::XHeader),
                ("package.json", package.as_slice(), tar::EntryType::Regular),
                (
                    "dist/go.js",
                    b"// built".as_slice(),
                    tar::EntryType::Regular,
                ),
            ] {
                let mut header = tar::Header::new_gnu();
                header.set_entry_type(kind);
                header.set_size(data.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                tar.append_data(&mut header, path, data).unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap()
        }
        let small = pax_archive(b"13 comment=hi\n");
        extract_store_package_with_limit(&small, tempfile::tempdir().unwrap().path(), "demo", 8192)
            .unwrap();
        let value = "x".repeat(16384);
        let length = value.len() + " comment=\n".len() + 5;
        let record = format!("{length} comment={value}\n");
        assert_eq!(record.len(), length);
        let huge = pax_archive(record.as_bytes());
        extract_store_package_with_limit(&huge, tempfile::tempdir().unwrap().path(), "demo", 32768)
            .unwrap();
        assert!(extract_store_package_with_limit(
            &huge,
            tempfile::tempdir().unwrap().path(),
            "demo",
            8192
        )
        .is_err());
    }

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
