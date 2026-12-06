use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use xcast_core::{
    default_db_path, extract_store_package, verify_store_index, Store, StoreIndex,
    StorePackageManifest, MAX_STORE_ARCHIVE_BYTES,
};

static MUTATION: Mutex<()> = Mutex::new(());
const MAX_INDEX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_INDEX_AGE: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct InstalledPackage {
    pub manifest: StorePackageManifest,
    pub directory: PathBuf,
}

fn root() -> Result<PathBuf> {
    Ok(default_db_path()
        .parent()
        .context("data directory")?
        .join("store"))
}

pub(crate) struct PackageLock(fs::File);

impl Drop for PackageLock {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        // Explicitly unlock: a forked child may temporarily retain the file
        // descriptor until exec closes it, even after this File is dropped.
        while unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) } != 0 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                break;
            }
        }
    }
}

fn package_lock(directory: &Path, exclusive: bool) -> Result<PackageLock> {
    package_lock_at(&root()?, directory, exclusive)
}

fn package_lock_at(root: &Path, directory: &Path, exclusive: bool) -> Result<PackageLock> {
    use std::os::fd::AsRawFd;
    let parent = directory
        .parent()
        .context("extension directory parent")?
        .canonicalize()?;
    let canonical = parent.join(directory.file_name().context("extension directory name")?);
    let locks = root.join("locks");
    fs::create_dir_all(&locks)?;
    let name = format!(
        "{:x}",
        Sha256::digest(canonical.to_string_lossy().as_bytes())
    );
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(locks.join(name))?;
    let operation = if exclusive {
        libc::LOCK_EX
    } else {
        libc::LOCK_SH
    } | libc::LOCK_NB;
    ensure!(
        unsafe { libc::flock(file.as_raw_fd(), operation) } == 0,
        "extension is in use; close its commands and retry"
    );
    Ok(PackageLock(file))
}

/// Hold this for the entire lifetime of a managed extension worker.
pub(crate) fn worker_lock(directory: &Path) -> Result<Option<PackageLock>> {
    let managed = root()?.join("extensions");
    let Ok(managed) = managed.canonicalize() else {
        return Ok(None);
    };
    let Some(parent) = directory.parent() else {
        return Ok(None);
    };
    if parent.canonicalize().ok().as_deref() != Some(managed.as_path()) {
        return Ok(None);
    }
    let lock = package_lock(directory, false)?;
    let name = directory
        .file_name()
        .and_then(|name| name.to_str())
        .context("invalid managed extension name")?;
    ensure!(
        !journal_path(&root()?, name).exists(),
        "extension recovery required before running commands"
    );
    Ok(Some(lock))
}

pub(crate) fn decode_hex(value: &str) -> Result<Vec<u8>> {
    ensure!(
        value.len().is_multiple_of(2) && value.is_ascii(),
        "invalid hexadecimal value"
    );
    (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16).context("invalid hexadecimal value"))
        .collect()
}

fn registry() -> Result<(reqwest::blocking::Client, reqwest::Url, Vec<u8>)> {
    connection(&crate::cloud::setting("XCAST_STORE_URL")?, &crate::cloud::setting("XCAST_STORE_PUBLIC_KEY")?, Duration::from_secs(30))
}

pub(crate) fn connection(url: &str, key: &str, timeout: Duration) -> Result<(reqwest::blocking::Client, reqwest::Url, Vec<u8>)> {
    let mut url = reqwest::Url::parse(url).context("invalid store URL")?;
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "invalid store URL"
    );
    let loopback = url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && loopback),
        "store URL requires HTTPS or loopback HTTP"
    );
    url.set_path("/");
    let key = decode_hex(key)?;
    ensure!(key.len() == 32, "store public key must be 32 bytes");
    let builder = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout);
    let client = if loopback {
        builder.no_proxy()
    } else {
        builder
    }
    .build()?;
    Ok((client, url, key))
}

pub(crate) fn bounded(mut response: reqwest::blocking::Response, max: u64) -> Result<Vec<u8>> {
    response.error_for_status_ref()?;
    ensure!(
        response.content_length().is_none_or(|size| size <= max),
        "store response too large"
    );
    let mut data = Vec::new();
    response.by_ref().take(max + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= max, "store response too large");
    Ok(data)
}

fn parse_index(bytes: &[u8], signature: &[u8], key: &[u8], now: u64) -> Result<StoreIndex> {
    ensure!(
        verify_store_index(bytes, signature, key),
        "invalid store index signature"
    );
    let index: StoreIndex = serde_json::from_slice(bytes)?;
    ensure!(
        index.generated_at <= now.saturating_add(300)
            && now.saturating_sub(index.generated_at) <= MAX_INDEX_AGE,
        "store index is stale or from the future"
    );
    let mut names = std::collections::HashSet::new();
    for package in &index.packages {
        package.validate()?;
        ensure!(
            package.size_bytes <= MAX_STORE_ARCHIVE_BYTES,
            "store archive too large"
        );
        ensure!(names.insert(&package.name), "duplicate catalog package");
    }
    let mut container_names = std::collections::HashSet::new();
    for package in &index.containers {
        package.validate()?;
        ensure!(container_names.insert(&package.name), "duplicate container package");
    }
    Ok(index)
}

pub(crate) fn catalog() -> Result<StoreIndex> {
    let (client, url, key) = registry()?;
    let response = client.get(url.join("/v1/store/index")?).send()?;
    let signature = decode_hex(
        response
            .headers()
            .get("X-XCast-Signature")
            .context("missing store index signature")?
            .to_str()?,
    )?;
    let data = bounded(response, MAX_INDEX_BYTES)?;
    parse_index(
        &data,
        &signature,
        &key,
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
    )
}

pub(crate) fn installed() -> Result<Vec<InstalledPackage>> {
    let root = root()?;
    let receipts = root.join("receipts");
    if !receipts.exists() {
        return Ok(Vec::new());
    }
    let mut packages = Vec::new();
    for entry in fs::read_dir(receipts)? {
        let path = entry?.path();
        if path
            .file_name()
            .and_then(|v| v.to_str())
            .is_some_and(|v| v.starts_with('.'))
            || path.extension().and_then(|v| v.to_str()) != Some("json")
        {
            continue;
        }
        let manifest: StorePackageManifest = serde_json::from_slice(&fs::read(&path)?)?;
        manifest.validate()?;
        ensure!(
            path.file_stem().and_then(|s| s.to_str()) == Some(&manifest.name),
            "invalid store receipt"
        );
        let directory = root.join("extensions").join(&manifest.name);
        if directory.is_dir() {
            packages.push(InstalledPackage {
                manifest,
                directory,
            });
        }
    }
    packages.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    Ok(packages)
}

pub(crate) fn installed_manifest_for(directory: &Path) -> Option<StorePackageManifest> {
    let root = root().ok()?;
    let managed = root.join("extensions").canonicalize().ok()?;
    let canonical = directory.canonicalize().ok()?;
    if canonical.parent()? != managed.as_path() {
        return None;
    }
    let name = canonical.file_name()?.to_str()?;
    let receipt = root.join("receipts").join(format!("{name}.json"));
    let manifest: StorePackageManifest = serde_json::from_slice(&fs::read(receipt).ok()?).ok()?;
    manifest.validate().ok()?;
    (manifest.name == name).then_some(manifest)
}

#[derive(Serialize, Deserialize)]
struct Journal {
    name: String,
    old: Option<StorePackageManifest>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn journal_path(root: &Path, name: &str) -> PathBuf {
    root.join("receipts").join(format!(".journal-{name}.json"))
}
fn backup_path(root: &Path, name: &str) -> PathBuf {
    root.join("extensions").join(format!(".backup-{name}"))
}

fn write_journal(root: &Path, journal: &Journal) -> Result<()> {
    // shortcut: journal recovery covers process interruption; add fsyncs for power-loss durability.
    let path = journal_path(root, &journal.name);
    ensure!(!path.exists(), "pending store recovery required");
    let backup = backup_path(root, &journal.name);
    if backup.exists() {
        fs::remove_dir_all(backup)?;
    }
    let temp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
    fs::write(&temp, serde_json::to_vec(journal)?)?;
    fs::rename(temp, path)?;
    Ok(())
}

fn recover_one(store: &Store, root: &Path, journal: &Journal) -> Result<()> {
    if let Some(old) = &journal.old {
        old.validate()?;
        ensure!(old.name == journal.name, "invalid store journal");
    } else {
        ensure!(valid_name(&journal.name), "invalid store journal");
    }
    let destination = root.join("extensions").join(&journal.name);
    let backup = backup_path(root, &journal.name);
    let receipt = root.join("receipts").join(format!("{}.json", journal.name));
    if let Some(old) = &journal.old {
        if backup.exists() {
            if destination.exists() {
                fs::remove_dir_all(&destination)?;
            }
            fs::rename(&backup, &destination)?;
        }
        ensure!(
            destination.is_dir(),
            "cannot restore previous store extension"
        );
        crate::extension::register(store, &destination)?;
        fs::write(receipt, serde_json::to_vec(old)?)?;
    } else {
        if destination.exists() {
            fs::remove_dir_all(&destination)?;
        }
        let canonical = destination
            .parent()
            .context("extension parent")?
            .canonicalize()?
            .join(&journal.name);
        let prefix = format!(
            "extension:{:x}:",
            Sha256::digest(canonical.to_string_lossy().as_bytes())
        );
        store.replace_extension_entries(&prefix, &[])?;
        if receipt.exists() {
            fs::remove_file(receipt)?;
        }
    }
    fs::remove_file(journal_path(root, &journal.name))?;
    Ok(())
}

/// Recover interrupted operations before launching managed workers.
pub(crate) fn recover(store: &Store) -> Result<()> {
    let _guard = MUTATION
        .lock()
        .map_err(|_| anyhow::anyhow!("store lock poisoned"))?;
    let root = root()?;
    let receipts = root.join("receipts");
    if !receipts.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(&receipts)? {
        let path = entry?.path();
        let Some(filename) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(name) = filename
            .strip_prefix(".journal-")
            .and_then(|s| s.strip_suffix(".json"))
        else {
            continue;
        };
        let journal: Journal = serde_json::from_slice(&fs::read(&path)?)?;
        ensure!(
            journal.name == name && valid_name(name),
            "invalid store journal filename"
        );
        let _lock = package_lock(&root.join("extensions").join(name), true)?;
        recover_one(store, &root, &journal)?;
    }
    Ok(())
}

fn install_bytes(
    store: &Store,
    package: &StorePackageManifest,
    bytes: &[u8],
    root: &Path,
) -> Result<usize> {
    package.validate()?;
    ensure!(
        bytes.len() as u64 == package.size_bytes
            && format!("{:x}", Sha256::digest(bytes)) == package.sha256,
        "store archive hash or size mismatch"
    );
    let extensions = root.join("extensions");
    let receipts = root.join("receipts");
    fs::create_dir_all(&extensions)?;
    fs::create_dir_all(&receipts)?;
    let id = uuid::Uuid::new_v4();
    let staging = extensions.join(format!(".staging-{id}"));
    let backup = backup_path(root, &package.name);
    fs::create_dir(&staging)?;
    let result = (|| {
        extract_store_package(bytes, &staging, &package.name)?;
        let destination = extensions.join(&package.name);
        let receipt = receipts.join(format!("{}.json", package.name));
        let old = if destination.exists() {
            ensure!(
                receipt.is_file(),
                "refusing to replace an unmanaged directory"
            );
            let old: StorePackageManifest = serde_json::from_slice(&fs::read(&receipt)?)?;
            old.validate()?;
            ensure!(
                old.name == package.name
                    && old.publisher_account_id == package.publisher_account_id,
                "existing package has a different publisher"
            );
            ensure!(
                package.version.cmp_precedence(&old.version) != std::cmp::Ordering::Less,
                "refusing to downgrade a managed extension"
            );
            ensure!(
                !fs::symlink_metadata(&destination)?.file_type().is_symlink(),
                "invalid managed directory"
            );
            Some(old)
        } else {
            ensure!(!receipt.exists(), "receipt has no managed directory");
            None
        };
        let journal = Journal {
            name: package.name.clone(),
            old,
        };
        write_journal(root, &journal)?;
        let result = (|| {
            if journal.old.is_some() {
                fs::rename(&destination, &backup)?;
            }
            fs::rename(&staging, &destination)?;
            let count = crate::extension::register(store, &destination)?;
            let temporary = receipts.join(format!(".receipt-{id}"));
            fs::write(&temporary, serde_json::to_vec(package)?)?;
            fs::rename(temporary, &receipt)?;
            fs::remove_file(journal_path(root, &package.name))?;
            Ok(count)
        })();
        if result.is_err() {
            recover_one(store, root, &journal).context("recover interrupted installation")?;
        } else if backup.exists() {
            fs::remove_dir_all(&backup)?;
        }
        result
    })();
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

pub(crate) fn install(store: &Store, package: &StorePackageManifest) -> Result<usize> {
    let _guard = MUTATION
        .lock()
        .map_err(|_| anyhow::anyhow!("store lock poisoned"))?;
    let index = catalog()?;
    ensure!(
        index.packages.iter().any(|item| item == package),
        "package is not in the signed catalog"
    );
    let current = env!("CARGO_PKG_VERSION")
        .parse()
        .context("invalid XCast version")?;
    ensure!(
        package.min_xcast_version.cmp_precedence(&current) != std::cmp::Ordering::Greater,
        "package requires a newer XCast version"
    );
    let (client, url, _) = registry()?;
    let bytes = bounded(
        client.get(url.join(&package.tarball_path)?).send()?,
        MAX_STORE_ARCHIVE_BYTES,
    )?;
    let root = root()?;
    fs::create_dir_all(root.join("extensions"))?;
    let _worker_lock = package_lock(&root.join("extensions").join(&package.name), true)?;
    crate::extension_safety::bind_archive(package)?;
    install_bytes(store, package, &bytes, &root)
}

fn purge_extension_storage_at(data_dir: &Path, canonical_extension_dir: &Path) -> Result<()> {
    let id = format!(
        "{:x}",
        Sha256::digest(canonical_extension_dir.to_string_lossy().as_bytes())
    );
    let extensions_root = data_dir.join("extensions");
    let storage = extensions_root.join(id);
    match fs::symlink_metadata(&storage) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(err).with_context(|| format!("inspect extension storage: {}", storage.display()));
        }
        Ok(meta) => ensure!(
            !meta.file_type().is_symlink(),
            "refusing to delete symlinked extension storage"
        ),
    }
    let canon_root = extensions_root
        .canonicalize()
        .context("canonicalize extension storage root")?;
    let canon_storage = storage
        .canonicalize()
        .context("canonicalize extension storage")?;
    ensure!(
        canon_storage.parent() == Some(canon_root.as_path()),
        "extension storage outside data directory"
    );
    fs::remove_dir_all(&canon_storage)
        .with_context(|| format!("delete extension storage: {}", canon_storage.display()))?;
    Ok(())
}

fn unregister_local(store: &Store, directory: &Path, managed_root: &Path) -> Result<PathBuf> {
    let canonical = directory.canonicalize().context("extension directory")?;
    ensure!(canonical.is_dir(), "extension path is not a directory");
    if let Ok(managed) = managed_root.canonicalize() {
        let lexical_parent = directory
            .parent()
            .and_then(|parent| parent.canonicalize().ok());
        ensure!(
            !canonical.starts_with(&managed)
                && !lexical_parent.is_some_and(|parent| parent.starts_with(&managed)),
            "not a managed store extension"
        );
    }
    let prefix = format!(
        "extension:{:x}:",
        Sha256::digest(canonical.to_string_lossy().as_bytes())
    );
    ensure!(
        store
            .list()?
            .iter()
            .any(|entry| entry.id.starts_with(&prefix)),
        "extension is not registered"
    );
    store.replace_extension_entries(&prefix, &[])?;
    Ok(canonical)
}

pub(crate) fn remove(store: &Store, directory: &Path) -> Result<()> {
    remove_inner(store, directory, false)
}

pub(crate) fn remove_with_data(store: &Store, directory: &Path) -> Result<()> {
    remove_inner(store, directory, true)
}

fn remove_inner(store: &Store, directory: &Path, delete_storage: bool) -> Result<()> {
    let _guard = MUTATION
        .lock()
        .map_err(|_| anyhow::anyhow!("store lock poisoned"))?;
    let root = root()?;
    let data_dir = root.parent().context("data directory")?;
    let package = installed()?.into_iter().find(|p| p.directory == directory);
    let Some(package) = package else {
        let canonical = unregister_local(store, directory, &root.join("extensions"))?;
        if delete_storage {
            purge_extension_storage_at(data_dir, &canonical)?;
        }
        return Ok(());
    };
    let destination = package.directory.canonicalize()?;
    let _worker_lock = package_lock(&destination, true)?;
    ensure!(
        destination.parent() == Some(root.join("extensions").canonicalize()?.as_path()),
        "invalid managed extension directory"
    );
    let journal = Journal {
        name: package.manifest.name.clone(),
        old: Some(package.manifest),
    };
    write_journal(&root, &journal)?;
    let backup = backup_path(&root, &journal.name);
    let result = (|| {
        fs::rename(&destination, &backup)?;
        let prefix = format!(
            "extension:{:x}:",
            Sha256::digest(destination.to_string_lossy().as_bytes())
        );
        store.replace_extension_entries(&prefix, &[])?;
        fs::remove_file(root.join("receipts").join(format!("{}.json", journal.name)))?;
        fs::remove_file(journal_path(&root, &journal.name))?;
        Ok(())
    })();
    if result.is_err() {
        recover_one(store, &root, &journal).context("recover interrupted removal")?;
    } else {
        fs::remove_dir_all(backup)?;
        crate::extension_safety::remove_archive(&journal.name)?;
        if delete_storage {
            purge_extension_storage_at(data_dir, &destination)?;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn package(version: &str, bytes: &[u8]) -> StorePackageManifest {
        serde_json::from_value(serde_json::json!({
            "name":"demo", "publisher_account_id":"d26da655-e370-4a6b-bae1-f31b90a7b6cc",
            "version": version, "sha256":format!("{:x}", Sha256::digest(bytes)), "size_bytes":bytes.len(),
            "min_xcast_version":env!("CARGO_PKG_VERSION"), "tarball_path":"/v1/store/demo"
        })).unwrap()
    }
    fn archive(platform: &str) -> Vec<u8> {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut tar = tar::Builder::new(encoder);
        let manifest = format!(
            r#"{{"name":"demo","platforms":["{platform}"],"commands":[{{"name":"go","mode":"view"}}]}}"#
        );
        for (path, content) in [
            ("package.json", manifest.as_bytes()),
            ("dist/go.js", b"// built".as_slice()),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, path, content).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }
    #[test]
    fn signed_catalog_rejects_tampering_and_stale_time() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let bytes = serde_json::to_vec(&StoreIndex {
                containers: Vec::new(),
            generated_at: 100_000,
            packages: vec![],
        })
        .unwrap();
        let signature = key.sign(&bytes).to_bytes();
        let public = key.verifying_key().to_bytes();
        assert!(parse_index(&bytes, &signature, &public, 100_000).is_ok());
        assert!(parse_index(&bytes, &signature, &public, 200_000).is_err());
        assert!(parse_index(&bytes, &signature, &public, 99_699).is_err());
        let mut changed = bytes.clone();
        changed.push(b' ');
        assert!(parse_index(&changed, &signature, &public, 100_000).is_err());
    }
    #[test]
    fn update_failure_restores_previous_files_and_registration() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
        let root = tmp.path().join("store");
        let good = archive("macOS");
        let old = package("1.0.0", &good);
        install_bytes(&store, &old, &good, &root).unwrap();
        let before = store.list().unwrap();
        let original = fs::read(root.join("extensions/demo/package.json")).unwrap();
        let bad = archive("windows");
        let update = package("2.0.0", &bad);
        assert!(install_bytes(&store, &update, &bad, &root).is_err());
        assert_eq!(store.list().unwrap().len(), before.len());
        let receipt: StorePackageManifest =
            serde_json::from_slice(&fs::read(root.join("receipts/demo.json")).unwrap()).unwrap();
        assert_eq!(receipt, old);
        assert_eq!(
            fs::read(root.join("extensions/demo/package.json")).unwrap(),
            original
        );
        let mut corrupt = good.clone();
        corrupt[0] ^= 1;
        assert!(install_bytes(&store, &old, &corrupt, &root).is_err());
    }
    #[test]
    fn interrupted_update_recovers_original_package() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
        let root = tmp.path().join("store");
        let bytes = archive("macOS");
        let old = package("1.0.0", &bytes);
        install_bytes(&store, &old, &bytes, &root).unwrap();
        let destination = root.join("extensions/demo");
        let original = fs::read(destination.join("package.json")).unwrap();
        let journal = Journal {
            name: "demo".into(),
            old: Some(old.clone()),
        };
        write_journal(&root, &journal).unwrap();
        fs::rename(&destination, backup_path(&root, "demo")).unwrap();
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("package.json"), b"incomplete").unwrap();
        recover_one(&store, &root, &journal).unwrap();
        assert_eq!(
            fs::read(destination.join("package.json")).unwrap(),
            original
        );
        assert_eq!(store.list().unwrap().len(), 1);
        assert!(!journal_path(&root, "demo").exists());
    }
    #[test]
    fn worker_locks_exclude_mutations() {
        let temp = tempfile::tempdir().unwrap();
        let extensions = temp.path().join("extensions");
        fs::create_dir(&extensions).unwrap();
        let directory = extensions.join("demo");
        let shared = package_lock_at(temp.path(), &directory, false).unwrap();
        assert!(package_lock_at(temp.path(), &directory, true).is_err());
        let second_shared = package_lock_at(temp.path(), &directory, false).unwrap();
        drop(shared);
        drop(second_shared);
        let exclusive = package_lock_at(temp.path(), &directory, true).unwrap();
        assert!(package_lock_at(temp.path(), &directory, false).is_err());
        drop(exclusive);
        assert!(package_lock_at(temp.path(), &directory, false).is_ok());
    }
    #[test]
    fn dropped_worker_lock_is_released_even_if_fork_inherited_descriptor() {
        use std::os::fd::AsRawFd;

        let temp = tempfile::tempdir().unwrap();
        let extensions = temp.path().join("extensions");
        fs::create_dir(&extensions).unwrap();
        let directory = extensions.join("demo");
        let shared = package_lock_at(temp.path(), &directory, false).unwrap();
        assert_ne!(
            unsafe { libc::fcntl(shared.0.as_raw_fd(), libc::F_GETFD) } & libc::FD_CLOEXEC,
            0
        );
        let mut pipe = [0; 2];
        assert_eq!(unsafe { libc::pipe(pipe.as_mut_ptr()) }, 0);
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0);
        if pid == 0 {
            unsafe {
                libc::close(pipe[1]);
                let mut byte = 0u8;
                libc::read(pipe[0], (&mut byte as *mut u8).cast(), 1);
                libc::_exit(0);
            }
        }
        unsafe { libc::close(pipe[0]) };
        let other = package_lock_at(temp.path(), &directory, false).unwrap();
        drop(shared);
        let blocked_by_other = package_lock_at(temp.path(), &directory, true).is_err();
        drop(other);
        let released = package_lock_at(temp.path(), &directory, true).is_ok();
        unsafe {
            libc::close(pipe[1]);
            libc::waitpid(pid, std::ptr::null_mut(), 0);
        }
        assert!(blocked_by_other);
        assert!(released, "forked child retained the dropped lock");
    }
    #[test]
    fn unregister_local_keeps_source_and_rejects_managed_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
        let directory = tmp.path().join("local");
        fs::create_dir(&directory).unwrap();
        let bytes = archive("macOS");
        extract_store_package(&bytes, &directory, "demo").unwrap();
        crate::extension::register(&store, &directory).unwrap();
        let managed = tmp.path().join("managed");
        fs::create_dir(&managed).unwrap();
        assert!(unregister_local(&store, &directory, &directory).is_err());
        unregister_local(&store, &directory, &managed).unwrap();
        assert!(store.list().unwrap().is_empty());
        assert!(directory.join("package.json").is_file());
        assert!(directory.join("dist/go.js").is_file());
        assert!(unregister_local(&store, &directory, &managed).is_err());
    }

    #[test]
    fn purge_extension_storage_removes_only_target_extension_data() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let ext_a = tmp.path().join("ext-a");
        let ext_b = tmp.path().join("ext-b");
        fs::create_dir_all(&ext_a).unwrap();
        fs::create_dir_all(&ext_b).unwrap();
        let canon_a = ext_a.canonicalize().unwrap();
        let canon_b = ext_b.canonicalize().unwrap();

        let id_a = format!("{:x}", Sha256::digest(canon_a.to_string_lossy().as_bytes()));
        let id_b = format!("{:x}", Sha256::digest(canon_b.to_string_lossy().as_bytes()));
        let storage_a = data_dir.join("extensions").join(&id_a);
        let storage_b = data_dir.join("extensions").join(&id_b);
        fs::create_dir_all(&storage_a).unwrap();
        fs::create_dir_all(&storage_b).unwrap();
        fs::write(storage_a.join("local-storage.json"), b"{}").unwrap();
        fs::write(storage_b.join("local-storage.json"), b"{\"keep\":true}").unwrap();

        purge_extension_storage_at(&data_dir, &canon_a).unwrap();
        assert!(!storage_a.exists());
        assert!(storage_b.join("local-storage.json").is_file());

        // Missing storage directory is a no-op
        purge_extension_storage_at(&data_dir, &canon_a).unwrap();

        // Symlinked storage directory is rejected fail-closed without deleting target
        let victim = tmp.path().join("outside-target");
        fs::create_dir_all(&victim).unwrap();
        fs::write(victim.join("secret.txt"), b"keep").unwrap();
        std::os::unix::fs::symlink(&victim, &storage_a).unwrap();
        assert!(purge_extension_storage_at(&data_dir, &canon_a).is_err());
        assert!(victim.join("secret.txt").is_file());
    }
}
