//! Signed execution restrictions for store installations. Local tools do not need a store.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use xcast_core::{ContainerPackageManifest, StorePackageManifest, StoreSafety};

const MAX_AGE: u64 = 24 * 60 * 60;
const REFRESH: Duration = Duration::from_secs(60);
static CACHE: LazyLock<Mutex<HashMap<String, Cached>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Source {
    url: String,
    key: String,
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    data: String,
    signature: String,
}
struct Cached {
    attempt: Instant,
    safety: Option<StoreSafety>,
}
#[derive(Serialize, Deserialize)]
struct ContainerReceipt {
    source: Source,
    packages: Vec<ContainerPackageManifest>,
}

fn root() -> Result<PathBuf> {
    Ok(xcast_core::default_db_path()
        .parent()
        .context("data directory")?
        .join("store/safety"))
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn lock(path: &Path) -> Result<fs::File> {
    fs::create_dir_all(path.parent().context("safety directory")?)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    ensure!(
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0,
        "cannot lock store safety state"
    );
    Ok(file)
}
fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&serde_json::to_vec(value)?)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        fs::File::open(path.parent().context("safety directory")?)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
impl Source {
    fn current() -> Result<Self> {
        let key = crate::cloud::setting("XCAST_STORE_PUBLIC_KEY")?;
        let (_, url, _) = crate::extension_store::connection(
            &crate::cloud::setting("XCAST_STORE_URL")?,
            &key,
            Duration::from_secs(3),
        )?;
        Ok(Self {
            url: url.to_string(),
            key: key.to_ascii_lowercase(),
        })
    }
    fn id(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(format!("{}\n{}", self.url, self.key))
        )
    }
    fn decode(&self, snapshot: &Snapshot) -> Result<StoreSafety> {
        let key = crate::extension_store::decode_hex(&self.key)?;
        let signature = crate::extension_store::decode_hex(&snapshot.signature)?;
        ensure!(
            xcast_core::verify_store_index(snapshot.data.as_bytes(), &signature, &key),
            "invalid store safety signature"
        );
        let safety: StoreSafety = serde_json::from_str(&snapshot.data)?;
        ensure!(
            safety.generated_at <= now().saturating_add(300),
            "store safety timestamp is from the future"
        );
        Ok(safety)
    }
    fn safety(&self) -> Result<StoreSafety> {
        let id = self.id();
        let mut cache = CACHE
            .lock()
            .map_err(|_| anyhow::anyhow!("store safety lock poisoned"))?;
        if let Some(cached) = cache.get(&id) {
            if cached.attempt.elapsed() < REFRESH {
                return cached
                    .safety
                    .clone()
                    .context("store safety unavailable; connect to the trusted store");
            }
        }
        let dir = root()?.join("snapshots");
        let _lock = lock(&dir.join(format!("{id}.lock")))?;
        let path = dir.join(format!("{id}.json"));
        let previous = match fs::read(&path) {
            Ok(bytes) => Some(self.decode(&serde_json::from_slice::<Snapshot>(&bytes)?)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let fetched = (|| -> Result<StoreSafety> {
            let (client, url, _) =
                crate::extension_store::connection(&self.url, &self.key, Duration::from_secs(3))?;
            let response = client.get(url.join("v1/store/safety")?).send()?;
            let signature = response
                .headers()
                .get("X-XCast-Signature")
                .context("missing store safety signature")?
                .to_str()?
                .to_owned();
            let data =
                String::from_utf8(crate::extension_store::bounded(response, 4 * 1024 * 1024)?)?;
            let snapshot = Snapshot { data, signature };
            let safety = self.decode(&snapshot)?;
            validate_update(previous.as_ref(), &safety, now())?;
            write(&path, &snapshot)?;
            Ok(safety)
        })();
        let safety = fetched.ok().or(previous);
        cache.insert(
            id,
            Cached {
                attempt: Instant::now(),
                safety: safety.clone(),
            },
        );
        safety.context("store safety unavailable; connect to the trusted store")
    }
    fn check(&self, kind: &str, name: &str, publisher: uuid::Uuid, version: &str) -> Result<()> {
        let safety = self.safety()?;
        check(&safety, kind, name, publisher, version, now())
    }
}
fn validate_update(previous: Option<&StoreSafety>, next: &StoreSafety, now: u64) -> Result<()> {
    ensure!(
        next.generated_at <= now.saturating_add(300)
            && now.saturating_sub(next.generated_at) <= MAX_AGE,
        "store safety expired or from the future"
    );
    if let Some(previous) = previous {
        ensure!(
            next.revision >= previous.revision && next.generated_at >= previous.generated_at,
            "store safety rollback rejected"
        );
        ensure!(
            next.revision != previous.revision || next.restrictions == previous.restrictions,
            "store safety changed without revision"
        );
    }
    Ok(())
}
fn check(
    safety: &StoreSafety,
    kind: &str,
    name: &str,
    publisher: uuid::Uuid,
    version: &str,
    now: u64,
) -> Result<()> {
    ensure!(
        safety.generated_at <= now.saturating_add(300)
            && now.saturating_sub(safety.generated_at) <= MAX_AGE,
        "store safety expired after 24 hours; connect to the trusted store"
    );
    for rule in &safety.restrictions {
        if rule.kind == kind
            && rule.name == name
            && rule.publisher_account_id == publisher
            && rule
                .version
                .as_ref()
                .is_none_or(|v| v.to_string() == version)
        {
            anyhow::bail!("Store extension disabled: {}", rule.reason);
        }
    }
    Ok(())
}
fn archive_path(name: &str) -> Result<PathBuf> {
    Ok(root()?.join("archives").join(format!("{name}.json")))
}
pub(crate) fn bind_archive(package: &StorePackageManifest) -> Result<()> {
    package.validate()?;
    let source = Source::current()?;
    let path = archive_path(&package.name)?;
    let _lock = lock(&path.with_extension("lock"))?;
    if path.exists() {
        ensure!(
            serde_json::from_slice::<Source>(&fs::read(&path)?)? == source,
            "store source changed; remove the old installation first"
        );
    }
    source.check(
        "extensions",
        &package.name,
        package.publisher_account_id,
        &package.version.to_string(),
    )?;
    write(&path, &source)
}
pub(crate) fn check_archive(directory: &Path) -> Result<()> {
    let managed = xcast_core::default_db_path().with_file_name("store/extensions");
    if !managed.exists()
        || directory.parent().and_then(|p| p.canonicalize().ok()) != Some(managed.canonicalize()?)
    {
        return Ok(());
    }
    let name = directory
        .file_name()
        .and_then(|s| s.to_str())
        .context("store extension name")?;
    let raw = managed
        .parent()
        .context("store directory")?
        .join("receipts")
        .join(format!("{name}.json"));
    let package: StorePackageManifest = serde_json::from_slice(&fs::read(raw)?)?;
    package.validate()?;
    ensure!(package.name == name, "store receipt identity mismatch");
    let path = archive_path(name)?;
    if !path.exists() {
        bind_archive(&package)?;
    }
    let source: Source = serde_json::from_slice(&fs::read(path)?)?;
    source.check(
        "extensions",
        name,
        package.publisher_account_id,
        &package.version.to_string(),
    )
}
fn container_path(id: &str) -> Result<PathBuf> {
    ensure!(
        uuid::Uuid::parse_str(id)?.to_string() == id,
        "invalid runtime ID"
    );
    Ok(root()?.join("containers").join(format!("{id}.json")))
}
pub(crate) fn bind_container(package: &ContainerPackageManifest) -> Result<()> {
    package.validate()?;
    let catalog = crate::extension_store::catalog()?;
    ensure!(
        catalog.containers.iter().any(|p| p == package),
        "package is not in the signed catalog"
    );
    let source = Source::current()?;
    source.check(
        "containers",
        &package.name,
        package.publisher_account_id,
        &package.version.to_string(),
    )?;
    save_container(source, package.clone())
}
fn save_container(source: Source, package: ContainerPackageManifest) -> Result<()> {
    let path = container_path(&crate::remote_extensions::Runtime::catalog_id(&package))?;
    let _lock = lock(&path.with_extension("lock"))?;
    let mut receipt = if path.exists() {
        serde_json::from_slice::<ContainerReceipt>(&fs::read(&path)?)?
    } else {
        ContainerReceipt {
            source: source.clone(),
            packages: Vec::new(),
        }
    };
    ensure!(
        receipt.source == source,
        "store source changed; remove the old installation first"
    );
    ensure!(
        !receipt
            .packages
            .iter()
            .any(|p| p.image == package.image && p.version != package.version),
        "store image was reused for another version"
    );
    if !receipt.packages.contains(&package) {
        receipt.packages.push(package);
    }
    write(&path, &receipt)
}
pub(crate) fn check_runtime_image(id: &str, image: &str) -> Result<()> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Ok(());
    }
    let path = container_path(id)?;
    if !path.exists() {
        migrate_runtime(id, image)?;
    }
    if !path.exists() {
        return Ok(());
    }
    let receipt: ContainerReceipt = serde_json::from_slice(&fs::read(path)?)?;
    let package = receipt
        .packages
        .iter()
        .find(|p| p.image == image)
        .context("store image has no trusted version receipt; reinstall from the store")?;
    ensure!(
        crate::remote_extensions::Runtime::catalog_id(package) == id,
        "store runtime receipt mismatch"
    );
    receipt.source.check(
        "containers",
        &package.name,
        package.publisher_account_id,
        &package.version.to_string(),
    )
}
fn is_store_registry_image(image: &str) -> bool {
    image.contains("/publishers/")
        || image.starts_with("localhost:5002/")
        || image.starts_with("127.0.0.1:5002/")
}

fn migrate_runtime(id: &str, image: &str) -> Result<()> {
    // Manual runtimes keep working offline. Pre-gateway store images need reinstalling when
    // their origin cannot be reconstructed from the signed catalog.
    if !is_store_registry_image(image) {
        return Ok(());
    }
    // Older store runtimes had no source receipt. Match their deterministic identity before use.
    let source = Source::current().context("store image requires a trusted store configuration")?;
    if let Ok(catalog) = crate::extension_store::catalog() {
        for package in catalog.containers {
            if crate::remote_extensions::Runtime::catalog_id(&package) == id {
                save_container(source.clone(), package)?;
                return Ok(());
            }
        }
    }
    if let Ok(safety) = source.safety() {
        for rule in safety
            .restrictions
            .iter()
            .filter(|r| r.kind == "containers")
        {
            let package = ContainerPackageManifest {
                name: rule.name.clone(),
                publisher_account_id: rule.publisher_account_id,
                version: "0.0.0".parse()?,
                min_xcast_version: "0.0.0".parse()?,
                image: image.to_owned(),
            };
            if crate::remote_extensions::Runtime::catalog_id(&package) == id {
                // Unknown legacy versions must be rebound through an approved store installation.
                let path = container_path(id)?;
                let _lock = lock(&path.with_extension("lock"))?;
                write(
                    &path,
                    &ContainerReceipt {
                        source,
                        packages: Vec::new(),
                    },
                )?;
                return Ok(());
            }
        }
    }
    anyhow::bail!("store image requires a trusted safety receipt; reinstall from the store");
}
pub(crate) fn runtime_image(id: &str) -> Result<Option<String>> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Ok(None);
    }
    let known = container_path(id)?.exists();
    let status = crate::container_runtime::status(id);
    let instance = if known {
        status?
    } else {
        status.ok().flatten()
    };
    if let Some(instance) = instance {
        if let Err(error) = check_runtime_image(id, &instance.image) {
            crate::container_runtime::safety_stop(id)
                .context("failed to stop restricted store runtime")?;
            return Err(error);
        }
        return Ok(Some(instance.image));
    }
    ensure!(!known, "store runtime is unavailable");
    Ok(None)
}
pub(crate) fn check_runtime(id: &str) -> Result<()> {
    runtime_image(id).map(|_| ())
}
const MONITOR_INTERVAL: Duration = Duration::from_secs(30);
const NON_STORE_RECHECK_TICKS: u32 = 10;

fn can_cache_runtime_as_non_store(known_receipt: bool, docker_image: Option<&str>) -> bool {
    !known_receipt && docker_image.is_none_or(|image| !is_store_registry_image(image))
}

fn monitor_runtime(id: &str, verified_non_store: &mut HashSet<String>) -> Result<()> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Ok(());
    }
    let known = container_path(id)?.exists();
    if known {
        verified_non_store.remove(id);
        return check_runtime(id);
    }
    if verified_non_store.contains(id) {
        return Ok(());
    }
    // Unreceipted UUID runtime: inspect Docker so pre-gateway store containers or
    // deleted receipt files still go through migrate_runtime() and safety_stop().
    match crate::container_runtime::status(id) {
        Ok(Some(instance)) => {
            if let Err(error) = check_runtime_image(id, &instance.image) {
                crate::container_runtime::safety_stop(id)
                    .context("failed to stop restricted store runtime")?;
                return Err(error);
            }
            let now_known = container_path(id)?.exists();
            if can_cache_runtime_as_non_store(now_known, Some(&instance.image)) {
                verified_non_store.insert(id.to_owned());
            }
            Ok(())
        }
        Ok(None) => {
            if can_cache_runtime_as_non_store(false, None) {
                verified_non_store.insert(id.to_owned());
            }
            Ok(())
        }
        // Docker unavailable: do not cache as non-store so it is rechecked once Docker starts.
        Err(_) => Ok(()),
    }
}

pub(crate) fn start_monitor() {
    std::thread::spawn(|| {
        let mut verified_non_store: HashSet<String> = HashSet::new();
        let mut tick: u32 = 0;
        loop {
            tick = tick.wrapping_add(1);
            if tick.is_multiple_of(NON_STORE_RECHECK_TICKS) {
                verified_non_store.clear();
            }
            if let Ok(runtimes) = crate::remote_extensions::runtimes() {
                if runtimes.is_empty() {
                    verified_non_store.clear();
                } else {
                    for runtime in runtimes {
                        if let Err(error) = monitor_runtime(&runtime.id, &mut verified_non_store) {
                            eprintln!("Store safety: {error}");
                        }
                    }
                }
            }
            std::thread::sleep(MONITOR_INTERVAL);
        }
    });
}

pub(crate) fn remove_archive(name: &str) -> Result<()> {
    let path = archive_path(name)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signatures_and_persisted_high_water_mark() {
        use ed25519_dalek::{Signer, SigningKey};
        let key = SigningKey::from_bytes(&[42; 32]);
        let source = Source {
            url: "http://127.0.0.1:1/".into(),
            key: key
                .verifying_key()
                .to_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        };
        let old = StoreSafety {
            generated_at: now(),
            revision: 12,
            restrictions: vec![],
        };
        let signed = |data: &StoreSafety| {
            let data = serde_json::to_string(data).unwrap();
            let signature = key
                .sign(data.as_bytes())
                .to_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            Snapshot { data, signature }
        };
        let snapshot = signed(&old);
        assert_eq!(source.decode(&snapshot).unwrap().revision, 12);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snapshot.json");
        write(&path, &snapshot).unwrap();
        let previous = source
            .decode(&serde_json::from_slice(&fs::read(&path).unwrap()).unwrap())
            .unwrap();
        let mut replay = old.clone();
        replay.revision = 11;
        assert!(validate_update(Some(&previous), &replay, now()).is_err());
        replay.revision = 13;
        replay.generated_at = now() - MAX_AGE - 1;
        assert!(validate_update(Some(&previous), &replay, now()).is_err());
        let mut corrupt = signed(&old);
        corrupt.data.push(' ');
        assert!(source.decode(&corrupt).is_err());
        let wrong = Source {
            key: "00".repeat(32),
            ..source
        };
        assert!(wrong.decode(&snapshot).is_err());
    }
    #[test]
    fn restrictions_expiry_and_rollback() {
        let publisher = uuid::Uuid::new_v4();
        let mut safety = StoreSafety {
            generated_at: 1000,
            revision: 2,
            restrictions: vec![xcast_core::StoreRestriction {
                kind: "extensions".into(),
                name: "demo".into(),
                publisher_account_id: publisher,
                version: Some("1.0.0".parse().unwrap()),
                reason: "malware".into(),
            }],
        };
        assert!(check(&safety, "extensions", "demo", publisher, "1.0.0", 1001).is_err());
        assert!(check(&safety, "extensions", "demo", publisher, "2.0.0", 1001).is_ok());
        assert!(check(
            &safety,
            "extensions",
            "demo",
            uuid::Uuid::new_v4(),
            "1.0.0",
            1001
        )
        .is_ok());
        assert!(check(
            &safety,
            "extensions",
            "demo",
            publisher,
            "2.0.0",
            1001 + MAX_AGE
        )
        .is_err());
        safety.restrictions[0].version = None;
        assert!(check(&safety, "extensions", "demo", publisher, "99.0.0", 1001).is_err());
        let mut next = safety.clone();
        next.revision = 1;
        next.generated_at += 1;
        assert!(validate_update(Some(&safety), &next, 1001).is_err());
        next.revision = 2;
        next.restrictions.clear();
        assert!(validate_update(Some(&safety), &next, 1001).is_err());
        next.revision = 3;
        assert!(validate_update(Some(&safety), &next, 1001).is_ok());
        assert!(check(&next, "extensions", "demo", publisher, "1.0.0", 1001).is_ok());
    }

    #[test]
    fn non_store_cache_policy_never_skips_receipted_or_store_registry_runtimes() {
        assert!(can_cache_runtime_as_non_store(false, None));
        assert!(can_cache_runtime_as_non_store(false, Some("ghcr.io/user/custom:latest")));
        assert!(!can_cache_runtime_as_non_store(true, None));
        assert!(!can_cache_runtime_as_non_store(true, Some("ghcr.io/user/custom:latest")));
        assert!(!can_cache_runtime_as_non_store(
            false,
            Some("registry.example/publishers/acme/demo:1.0.0")
        ));
        assert!(!can_cache_runtime_as_non_store(
            false,
            Some("127.0.0.1:5002/demo:1.0.0")
        ));
        assert!(!can_cache_runtime_as_non_store(
            false,
            Some("localhost:5002/demo:1.0.0")
        ));
    }
}
