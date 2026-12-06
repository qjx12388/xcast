use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const MAX_MEASURE_DEPTH: usize = 24;
const MAX_MEASURE_ENTRIES: usize = 50_000;

const HELPER_TOKENS: &[&str] = &[
    "shipit",
    "helper",
    "renderer",
    "gpu",
    "plugin",
    "updater",
    "autoupdate",
    "agent",
    "daemon",
    "launcher",
    "loginitem",
    "private",
    "lssharedfilelist",
    "service",
    "worker",
    "extension",
    "widget",
    "finder",
    "share",
    "quicklook",
    "crashpad",
    "metrics",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeletionMode {
    MoveToTrash,
    PermanentDelete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtifactKind {
    ApplicationBundle,
    ApplicationSupport,
    Caches,
    Preferences,
    PreferencesByHost,
    SavedState,
    Logs,
    Containers,
    GroupContainers,
    HttpStorages,
    WebKit,
    ApplicationScripts,
    Cookies,
    LaunchAgents,
    AutosaveInformation,
    CrashReports,
}

impl ArtifactKind {
    /// Human-readable category label for review rows and localization.
    pub fn label(self) -> &'static str {
        match self {
            Self::ApplicationBundle => "Application Bundle",
            Self::ApplicationSupport => "Application Support",
            Self::Caches => "Caches",
            Self::Preferences => "Preferences",
            Self::PreferencesByHost => "Host Preferences",
            Self::SavedState => "Saved Application State",
            Self::Logs => "Logs",
            Self::Containers => "Containers",
            Self::GroupContainers => "Group Containers",
            Self::HttpStorages => "HTTP Storage",
            Self::WebKit => "WebKit Data",
            Self::ApplicationScripts => "Application Scripts",
            Self::Cookies => "Cookies",
            Self::LaunchAgents => "Launch Agents",
            Self::AutosaveInformation => "Autosave Information",
            Self::CrashReports => "Crash Reports",
        }
    }

    fn library_subdir(self) -> Option<&'static str> {
        match self {
            Self::ApplicationBundle => None,
            Self::ApplicationSupport => Some("Application Support"),
            Self::Caches => Some("Caches"),
            Self::Preferences => Some("Preferences"),
            Self::PreferencesByHost => Some("Preferences/ByHost"),
            Self::SavedState => Some("Saved Application State"),
            Self::Logs => Some("Logs"),
            Self::Containers => Some("Containers"),
            Self::GroupContainers => Some("Group Containers"),
            Self::HttpStorages => Some("HTTPStorages"),
            Self::WebKit => Some("WebKit"),
            Self::ApplicationScripts => Some("Application Scripts"),
            Self::Cookies => Some("Cookies"),
            Self::LaunchAgents => Some("LaunchAgents"),
            Self::AutosaveInformation => Some("Autosave Information"),
            Self::CrashReports => Some("Application Support/CrashReporter"),
        }
    }
}

const RELATED_KINDS: [ArtifactKind; 15] = [
    ArtifactKind::ApplicationSupport,
    ArtifactKind::Caches,
    ArtifactKind::Preferences,
    ArtifactKind::PreferencesByHost,
    ArtifactKind::SavedState,
    ArtifactKind::Logs,
    ArtifactKind::Containers,
    ArtifactKind::GroupContainers,
    ArtifactKind::HttpStorages,
    ArtifactKind::WebKit,
    ArtifactKind::ApplicationScripts,
    ArtifactKind::Cookies,
    ArtifactKind::LaunchAgents,
    ArtifactKind::AutosaveInformation,
    ArtifactKind::CrashReports,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallArtifact {
    pub path: PathBuf,
    pub kind: ArtifactKind,
    pub size_bytes: u64,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallPlan {
    pub app_name: String,
    pub bundle_path: PathBuf,
    pub bundle_id: Option<String>,
    pub version: Option<String>,
    pub artifacts: Vec<UninstallArtifact>,
}

impl UninstallPlan {
    pub fn selected_count(&self) -> usize {
        self.artifacts.iter().filter(|a| a.selected).count()
    }

    pub fn selected_bytes(&self) -> u64 {
        self.artifacts
            .iter()
            .filter(|a| a.selected)
            .map(|a| a.size_bytes)
            .sum()
    }

    pub fn total_bytes(&self) -> u64 {
        self.artifacts.iter().map(|a| a.size_bytes).sum()
    }

    pub fn toggle_at(&mut self, index: usize) -> bool {
        let Some(item) = self.artifacts.get_mut(index) else {
            return false;
        };
        item.selected = !item.selected;
        true
    }

    pub fn set_all_selected(&mut self, selected: bool) {
        for item in &mut self.artifacts {
            item.selected = selected;
        }
    }

    pub fn select_bundle_only(&mut self) {
        for item in &mut self.artifacts {
            item.selected = item.kind == ArtifactKind::ApplicationBundle;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UninstallResult {
    pub removed: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
    pub freed_bytes: u64,
}

#[derive(Clone, Debug, Default)]
struct BundleMetadata {
    bundle_id: Option<String>,
    version: Option<String>,
    bundle_names: Vec<String>,
    vendor_product_pairs: Vec<(String, String)>,
    related_bundle_ids: Vec<String>,
}

pub fn default_allowed_app_roots(home: &Path) -> Vec<PathBuf> {
    vec![PathBuf::from("/Applications"), home.join("Applications")]
}

pub fn is_protected_bundle_id(bundle_id: &str) -> bool {
    let trimmed = bundle_id.trim();
    trimmed.eq_ignore_ascii_case("dev.xcast.xcast")
        || trimmed.eq_ignore_ascii_case("cc.corrin.xcast.desktop")
        || trimmed.eq_ignore_ascii_case("com.apple.finder")
        || trimmed.eq_ignore_ascii_case("com.apple.dock")
        || trimmed.eq_ignore_ascii_case("com.apple.systempreferences")
}

fn is_system_protected_path(path: &Path) -> bool {
    const SYSTEM_ROOTS: [&str; 5] = ["/System", "/Library/Apple", "/usr", "/bin", "/sbin"];
    SYSTEM_ROOTS.iter().any(|root| path.starts_with(root))
}

fn is_xcast_app_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("XCast.app"))
}

fn is_app_bundle_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
}

fn is_strict_child_of_any(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root) && path != root.as_path())
}

/// Fast, zero-disk-walk check for search lists and root action menus.
pub fn is_uninstallable_path(path: &Path) -> bool {
    let home = env::var_os("HOME").map(PathBuf::from);
    let self_exe = env::current_exe().ok();
    is_uninstallable_path_with(path, home.as_deref(), self_exe.as_deref())
}

fn is_uninstallable_path_with(
    path: &Path,
    home: Option<&Path>,
    self_exe: Option<&Path>,
) -> bool {
    if !path.is_absolute()
        || !is_app_bundle_extension(path)
        || is_system_protected_path(path)
        || is_xcast_app_name(path)
    {
        return false;
    }
    let mut allowed = vec![PathBuf::from("/Applications")];
    if let Some(h) = home {
        allowed.push(h.join("Applications"));
    }
    if !is_strict_child_of_any(path, &allowed) {
        return false;
    }
    if let Some(exe) = self_exe {
        if exe.starts_with(path) {
            return false;
        }
    }
    true
}

/// Validates that `bundle_path` points to a real, non-symlink, non-protected `.app` inside `allowed_roots`.
pub fn validate_uninstallable_bundle(
    bundle_path: &Path,
    allowed_roots: &[PathBuf],
    self_exe: Option<&Path>,
) -> Result<PathBuf> {
    ensure!(
        bundle_path.is_absolute() && is_app_bundle_extension(bundle_path),
        "Select a valid .app application bundle to uninstall"
    );
    ensure!(
        !is_system_protected_path(bundle_path),
        "macOS system applications cannot be uninstalled"
    );
    ensure!(
        !is_xcast_app_name(bundle_path),
        "XCast cannot uninstall itself"
    );
    let meta = fs::symlink_metadata(bundle_path)
        .with_context(|| format!("Application is unavailable: {}", bundle_path.display()))?;
    ensure!(
        !meta.file_type().is_symlink(),
        "Refusing symlinked application bundle"
    );

    let canonical = bundle_path
        .canonicalize()
        .with_context(|| format!("Application is unavailable: {}", bundle_path.display()))?;
    ensure!(
        is_app_bundle_extension(&canonical),
        "Select a valid .app application bundle to uninstall"
    );
    ensure!(
        !is_system_protected_path(&canonical),
        "macOS system applications cannot be uninstalled"
    );
    ensure!(
        !is_xcast_app_name(&canonical),
        "XCast cannot uninstall itself"
    );

    let canonical_roots: Vec<PathBuf> = allowed_roots
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .collect();
    ensure!(
        is_strict_child_of_any(&canonical, &canonical_roots),
        "Only applications in Applications folders can be uninstalled"
    );

    if let Some(exe) = self_exe {
        if exe.starts_with(bundle_path)
            || exe
                .canonicalize()
                .is_ok_and(|canon_exe| canon_exe.starts_with(&canonical))
        {
            bail!("XCast cannot uninstall itself");
        }
    }

    let (bundle_id, _) = read_bundle_metadata(&canonical);
    if let Some(id) = bundle_id.as_deref() {
        ensure!(
            !is_protected_bundle_id(id),
            "This protected application cannot be uninstalled"
        );
    }

    Ok(canonical)
}

fn read_plist_string(plist: &Path, key: &str) -> Option<String> {
    let output = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(plist)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let val = String::from_utf8(output.stdout).ok()?;
    let trimmed = val.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Reads `CFBundleIdentifier` and `CFBundleShortVersionString` from `Contents/Info.plist`.
pub fn read_bundle_metadata(bundle_path: &Path) -> (Option<String>, Option<String>) {
    let plist = bundle_path.join("Contents/Info.plist");
    if !plist.is_file() {
        return (None, None);
    }
    let bundle_id = crate::app_actions::bundle_identifier(bundle_path)
        .ok()
        .or_else(|| read_plist_string(&plist, "CFBundleIdentifier"));
    let version = read_plist_string(&plist, "CFBundleShortVersionString");
    (bundle_id, version)
}

fn push_unique_icase(out: &mut Vec<String>, candidate: &str) {
    let trimmed = candidate.trim();
    if trimmed.is_empty()
        || out
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(trimmed))
    {
        return;
    }
    out.push(trimmed.to_owned());
}

fn collect_subbundle_ids(bundle_path: &Path, out: &mut Vec<String>) {
    const SUBBUNDLE_DIRS: [&str; 5] = [
        "Contents/PlugIns",
        "Contents/Library/LoginItems",
        "Contents/XPCServices",
        "Contents/Library/QuickLook",
        "Contents/Library/Spotlight",
    ];
    for rel in SUBBUNDLE_DIRS {
        let dir = bundle_path.join(rel);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let child = entry.path();
            if fs::symlink_metadata(&child).is_ok_and(|m| m.file_type().is_symlink()) {
                continue;
            }
            let info_plist = child.join("Contents/Info.plist");
            if !info_plist.is_file() {
                continue;
            }
            if let Some(bid) = read_plist_string(&info_plist, "CFBundleIdentifier") {
                let lower = bid.to_ascii_lowercase();
                if !is_protected_bundle_id(&bid) && !lower.starts_with("com.apple.") {
                    push_unique_icase(out, &bid);
                }
            }
        }
    }
}

fn inspect_bundle_metadata(bundle_path: &Path, fallback_stem: &str) -> BundleMetadata {
    let (bundle_id, version) = read_bundle_metadata(bundle_path);
    let plist = bundle_path.join("Contents/Info.plist");
    let raw_names = [
        Some(fallback_stem.to_owned()),
        read_plist_string(&plist, "CFBundleName"),
        read_plist_string(&plist, "CFBundleDisplayName"),
        read_plist_string(&plist, "CFBundleExecutable"),
    ];

    let mut bundle_names = Vec::new();
    let mut vendor_product_pairs: Vec<(String, String)> = Vec::new();
    for name in raw_names.into_iter().flatten() {
        if is_safe_app_name(&name) {
            push_unique_icase(&mut bundle_names, &name);
            let trimmed = name.trim();
            if let Some((vendor, product)) = trimmed.split_once(' ') {
                let v = vendor.trim();
                let p = product.trim();
                if !p.contains(' ')
                    && v.len() >= 3
                    && !v.contains('/')
                    && !v.contains('\\')
                    && is_safe_app_name(p)
                    && !vendor_product_pairs
                        .iter()
                        .any(|(ev, ep)| ev.eq_ignore_ascii_case(v) && ep.eq_ignore_ascii_case(p))
                {
                    vendor_product_pairs.push((v.to_owned(), p.to_owned()));
                }
            }
        }
    }

    let mut related_bundle_ids = Vec::new();
    if let Some(bid) = bundle_id.as_deref() {
        push_unique_icase(&mut related_bundle_ids, bid);
    }
    collect_subbundle_ids(bundle_path, &mut related_bundle_ids);

    BundleMetadata {
        bundle_id,
        version,
        bundle_names,
        vendor_product_pairs,
        related_bundle_ids,
    }
}

fn is_safe_app_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.len() < 3 || trimmed.contains('/') || trimmed.contains('\\') {
        return false;
    }
    !matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "app"
            | "apps"
            | "core"
            | "data"
            | "logs"
            | "mail"
            | "notes"
            | "home"
            | "system"
            | "apple"
            | "library"
            | "desktop"
            | "documents"
            | "downloads"
            | "utilities"
    )
}

fn strip_suffix_ascii_icase<'a>(value: &'a str, suffix: &str) -> Option<&'a str> {
    if value.len() < suffix.len() {
        return None;
    }
    let split = value.len() - suffix.len();
    value
        .get(split..)
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
        .then(|| &value[..split])
}

fn matches_bundle_or_helper(candidate: &str, bundle_ids: &[String]) -> bool {
    let cand = candidate.trim();
    if cand.is_empty() {
        return false;
    }
    for bid in bundle_ids {
        let bid = bid.trim();
        if bid.is_empty() || cand.len() < bid.len() {
            continue;
        }
        if cand.eq_ignore_ascii_case(bid) {
            return true;
        }
        if cand.len() > bid.len() + 1
            && cand
                .get(..bid.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(bid))
            && cand.as_bytes().get(bid.len()) == Some(&b'.')
        {
            let rest = &cand[bid.len() + 1..];
            let first_tok = rest.split('.').next().unwrap_or("").to_ascii_lowercase();
            if HELPER_TOKENS.contains(&first_tok.as_str()) {
                return true;
            }
        }
    }
    false
}

fn matches_name(candidate: &str, bundle_names: &[String]) -> bool {
    bundle_names
        .iter()
        .any(|name| candidate.eq_ignore_ascii_case(name.trim()))
}

fn matches_group_container(dir_name: &str, bundle_ids: &[String]) -> bool {
    for bid in bundle_ids {
        let bid = bid.trim();
        if bid.is_empty() {
            continue;
        }
        let single = [bid.to_owned()];
        let group_bid = [format!("group.{bid}")];
        if matches_bundle_or_helper(dir_name, &single)
            || matches_bundle_or_helper(dir_name, &group_bid)
        {
            return true;
        }
        if let Some((team, rest)) = dir_name.split_once('.') {
            if (1..=16).contains(&team.len())
                && team.chars().all(|c| c.is_ascii_alphanumeric())
                && (matches_bundle_or_helper(rest, &single)
                    || matches_bundle_or_helper(rest, &group_bid))
            {
                return true;
            }
        }
    }
    false
}

fn entry_matches_kind(
    kind: ArtifactKind,
    file_name: &str,
    bundle_names: &[String],
    bundle_ids: &[String],
) -> bool {
    match kind {
        ArtifactKind::ApplicationBundle => false,
        ArtifactKind::ApplicationSupport | ArtifactKind::Logs | ArtifactKind::Caches => {
            matches_bundle_or_helper(file_name, bundle_ids) || matches_name(file_name, bundle_names)
        }
        ArtifactKind::Preferences => {
            let Some(stem) = strip_suffix_ascii_icase(file_name, ".plist") else {
                return false;
            };
            matches_bundle_or_helper(stem, bundle_ids) || matches_name(stem, bundle_names)
        }
        ArtifactKind::PreferencesByHost => {
            let Some(stem) = strip_suffix_ascii_icase(file_name, ".plist") else {
                return false;
            };
            let Some((base, host)) = stem.rsplit_once('.') else {
                return false;
            };
            host.len() >= 8
                && host.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
                && matches_bundle_or_helper(base, bundle_ids)
        }
        ArtifactKind::LaunchAgents => {
            let Some(stem) = strip_suffix_ascii_icase(file_name, ".plist") else {
                return false;
            };
            matches_bundle_or_helper(stem, bundle_ids) || matches_group_container(stem, bundle_ids)
        }
        ArtifactKind::SavedState => {
            let Some(stem) = strip_suffix_ascii_icase(file_name, ".savedState") else {
                return false;
            };
            matches_bundle_or_helper(stem, bundle_ids)
        }
        ArtifactKind::Containers | ArtifactKind::WebKit => {
            matches_bundle_or_helper(file_name, bundle_ids)
        }
        ArtifactKind::GroupContainers | ArtifactKind::ApplicationScripts => {
            matches_bundle_or_helper(file_name, bundle_ids)
                || matches_group_container(file_name, bundle_ids)
        }
        ArtifactKind::HttpStorages => {
            let base = strip_suffix_ascii_icase(file_name, ".binarycookies").unwrap_or(file_name);
            matches_bundle_or_helper(base, bundle_ids)
        }
        ArtifactKind::Cookies => {
            let Some(stem) = strip_suffix_ascii_icase(file_name, ".binarycookies") else {
                return false;
            };
            matches_bundle_or_helper(stem, bundle_ids)
        }
        ArtifactKind::AutosaveInformation => {
            matches_bundle_or_helper(file_name, bundle_ids)
                || bundle_ids.iter().any(|bid| {
                    file_name.len() > bid.len() + 1
                        && file_name
                            .get(..bid.len())
                            .is_some_and(|p| p.eq_ignore_ascii_case(bid))
                        && file_name.as_bytes().get(bid.len()) == Some(&b'.')
                })
        }
        ArtifactKind::CrashReports => {
            strip_suffix_ascii_icase(file_name, ".plist").is_some()
                && bundle_names.iter().any(|name| {
                    file_name.len() > name.len() + 7
                        && file_name
                            .get(..name.len())
                            .is_some_and(|p| p.eq_ignore_ascii_case(name))
                        && file_name.as_bytes().get(name.len()) == Some(&b'_')
                })
        }
    }
}

/// Measures size of a file or directory without following symlinks, bounded in depth and entry count.
pub fn measure_path_size(path: &Path) -> u64 {
    let mut visited = 0usize;
    measure_inner(path, 0, &mut visited)
}

fn measure_inner(path: &Path, depth: usize, visited: &mut usize) -> u64 {
    if depth > MAX_MEASURE_DEPTH || *visited >= MAX_MEASURE_ENTRIES {
        return 0;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    *visited += 1;
    let ft = meta.file_type();
    if ft.is_symlink() || ft.is_file() {
        return meta.len();
    }
    if !ft.is_dir() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for item in entries.flatten() {
        if *visited >= MAX_MEASURE_ENTRIES {
            break;
        }
        total = total.saturating_add(measure_inner(&item.path(), depth + 1, visited));
    }
    total
}

fn discover_vendor_product_children(
    kind: ArtifactKind,
    canon_subdir: &Path,
    vendor_product_pairs: &[(String, String)],
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<UninstallArtifact>,
) {
    if vendor_product_pairs.is_empty() {
        return;
    }
    let Ok(vendor_entries) = fs::read_dir(canon_subdir) else {
        return;
    };
    for vendor_item in vendor_entries.flatten() {
        let vendor_path = vendor_item.path();
        let Some(vendor_name) = vendor_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let matching_products: Vec<&str> = vendor_product_pairs
            .iter()
            .filter(|(v, _)| v.eq_ignore_ascii_case(vendor_name))
            .map(|(_, p)| p.as_str())
            .collect();
        if matching_products.is_empty() {
            continue;
        }
        if fs::symlink_metadata(&vendor_path).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        let Ok(canon_vendor) = vendor_path.canonicalize() else {
            continue;
        };
        if canon_vendor.parent() != Some(canon_subdir) {
            continue;
        }
        let Ok(prod_entries) = fs::read_dir(&canon_vendor) else {
            continue;
        };
        for prod_item in prod_entries.flatten() {
            let prod_path = prod_item.path();
            let Some(prod_name) = prod_path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !matching_products
                .iter()
                .any(|p| p.eq_ignore_ascii_case(prod_name))
            {
                continue;
            }
            if fs::symlink_metadata(&prod_path).is_ok_and(|m| m.file_type().is_symlink()) {
                continue;
            }
            let Ok(canon_prod) = prod_path.canonicalize() else {
                continue;
            };
            if canon_prod.parent() != Some(canon_vendor.as_path()) {
                continue;
            }
            if !seen.insert(canon_prod.clone()) {
                continue;
            }
            out.push(UninstallArtifact {
                size_bytes: measure_path_size(&canon_prod),
                path: canon_prod,
                kind,
                selected: true,
            });
        }
    }
}

fn discover_related_with_metadata(
    meta: &BundleMetadata,
    home: &Path,
) -> Vec<UninstallArtifact> {
    let library = home.join("Library");
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for kind in RELATED_KINDS {
        let Some(subdir_name) = kind.library_subdir() else {
            continue;
        };
        let Ok(canon_subdir) = library.join(subdir_name).canonicalize() else {
            continue;
        };
        let Ok(entries) = fs::read_dir(&canon_subdir) else {
            continue;
        };
        for item in entries.flatten() {
            let child = item.path();
            if fs::symlink_metadata(&child).is_ok_and(|m| m.file_type().is_symlink()) {
                continue;
            }
            let Some(file_name) = child.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !entry_matches_kind(
                kind,
                file_name,
                &meta.bundle_names,
                &meta.related_bundle_ids,
            ) {
                continue;
            }
            let Ok(canon_child) = child.canonicalize() else {
                continue;
            };
            if canon_child.parent() != Some(canon_subdir.as_path()) {
                continue;
            }
            if !seen.insert(canon_child.clone()) {
                continue;
            }
            out.push(UninstallArtifact {
                size_bytes: measure_path_size(&canon_child),
                path: canon_child,
                kind,
                selected: true,
            });
        }
        if matches!(
            kind,
            ArtifactKind::ApplicationSupport | ArtifactKind::Caches
        ) {
            discover_vendor_product_children(
                kind,
                &canon_subdir,
                &meta.vendor_product_pairs,
                &mut seen,
                &mut out,
            );
        }
    }
    out.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    out
}

/// Discovers user-scoped related files across the 15 standard `~/Library/*` directories.
#[allow(dead_code)]
pub fn discover_related_artifacts(
    app_name: &str,
    bundle_id: Option<&str>,
    home: &Path,
) -> Vec<UninstallArtifact> {
    let mut bundle_names = Vec::new();
    if is_safe_app_name(app_name) {
        bundle_names.push(app_name.trim().to_owned());
    }
    let related_bundle_ids = bundle_id
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(|b| vec![b.to_owned()])
        .unwrap_or_default();
    let meta = BundleMetadata {
        bundle_id: bundle_id.map(str::to_owned),
        version: None,
        bundle_names,
        vendor_product_pairs: Vec::new(),
        related_bundle_ids,
    };
    discover_related_with_metadata(&meta, home)
}

/// Scans an application bundle and related user files to produce a reviewable uninstall plan.
pub fn scan_application(bundle_path: &Path) -> Result<UninstallPlan> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .context("Home directory unavailable")?;
    let allowed = default_allowed_app_roots(&home);
    let self_exe = env::current_exe().ok();
    scan_application_in(bundle_path, &home, &allowed, self_exe.as_deref())
}

pub fn scan_application_in(
    bundle_path: &Path,
    home: &Path,
    allowed_roots: &[PathBuf],
    self_exe: Option<&Path>,
) -> Result<UninstallPlan> {
    let canonical_bundle = validate_uninstallable_bundle(bundle_path, allowed_roots, self_exe)?;
    let app_name = canonical_bundle
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Application")
        .to_owned();
    let meta = inspect_bundle_metadata(&canonical_bundle, &app_name);
    let bundle_size = measure_path_size(&canonical_bundle);

    let mut artifacts = vec![UninstallArtifact {
        path: canonical_bundle.clone(),
        kind: ArtifactKind::ApplicationBundle,
        size_bytes: bundle_size,
        selected: true,
    }];
    artifacts.extend(discover_related_with_metadata(&meta, home));

    Ok(UninstallPlan {
        app_name,
        bundle_path: canonical_bundle,
        bundle_id: meta.bundle_id,
        version: meta.version,
        artifacts,
    })
}

fn validate_related_artifact_path(kind: ArtifactKind, path: &Path, home: &Path) -> Result<()> {
    let Some(subdir) = kind.library_subdir() else {
        bail!("Invalid related artifact category");
    };
    let meta = fs::symlink_metadata(path)
        .with_context(|| format!("Artifact unavailable: {}", path.display()))?;
    ensure!(
        !meta.file_type().is_symlink(),
        "Refusing symlinked artifact"
    );
    let canon_subdir = home
        .join("Library")
        .join(subdir)
        .canonicalize()
        .with_context(|| format!("Library subdirectory unavailable: {subdir}"))?;
    let canon_item = path
        .canonicalize()
        .with_context(|| format!("Artifact unavailable: {}", path.display()))?;
    if canon_item.parent() == Some(canon_subdir.as_path()) {
        return Ok(());
    }
    if matches!(
        kind,
        ArtifactKind::ApplicationSupport | ArtifactKind::Caches
    ) {
        if let Some(vendor_dir) = path.parent() {
            let vendor_ok = fs::symlink_metadata(vendor_dir)
                .is_ok_and(|m| !m.file_type().is_symlink());
            if vendor_ok {
                if let Ok(canon_vendor) = vendor_dir.canonicalize() {
                    if canon_item.parent() == Some(canon_vendor.as_path())
                        && canon_vendor.parent() == Some(canon_subdir.as_path())
                    {
                        return Ok(());
                    }
                }
            }
        }
    }
    bail!("Refusing to remove path outside ~/Library/{subdir}");
}

fn bootout_launch_agent(plist_path: &Path) {
    let uid = unsafe { libc::getuid() };
    let target = format!("gui/{uid}");
    let _ = Command::new("/bin/launchctl")
        .args(["bootout", &target])
        .arg(plist_path)
        .output();
}

/// Permanently deletes a verified file or directory without following a top-level symlink.
pub fn permanently_delete_path(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)
        .with_context(|| format!("Path unavailable for deletion: {}", path.display()))?;
    let ft = meta.file_type();
    if ft.is_dir() && !ft.is_symlink() {
        fs::remove_dir_all(path)
            .with_context(|| format!("Failed to delete directory: {}", path.display()))?;
    } else {
        fs::remove_file(path)
            .with_context(|| format!("Failed to delete item: {}", path.display()))?;
    }
    Ok(())
}

/// Removes all selected items in `plan` using `mode`, re-validating every path beforehand.
pub fn execute_uninstall_mode(plan: &UninstallPlan, mode: DeletionMode) -> UninstallResult {
    let Some(home) = env::var_os("HOME").map(PathBuf::from) else {
        return UninstallResult {
            removed: Vec::new(),
            failed: vec![(plan.bundle_path.clone(), "Home directory unavailable".into())],
            freed_bytes: 0,
        };
    };
    let allowed = default_allowed_app_roots(&home);
    let self_exe = env::current_exe().ok();
    let cleaner: fn(&Path) -> Result<()> = match mode {
        DeletionMode::MoveToTrash => crate::extension::trash_item,
        DeletionMode::PermanentDelete => permanently_delete_path,
    };
    execute_uninstall_with(plan, &home, &allowed, self_exe.as_deref(), true, cleaner)
}

/// Moves all selected items in `plan` to the macOS Trash, re-validating every path beforehand.
#[allow(dead_code)]
pub fn execute_uninstall(plan: &UninstallPlan) -> UninstallResult {
    execute_uninstall_mode(plan, DeletionMode::MoveToTrash)
}

pub fn execute_uninstall_with<F>(
    plan: &UninstallPlan,
    home: &Path,
    allowed_roots: &[PathBuf],
    self_exe: Option<&Path>,
    unload_launch_agents: bool,
    mut remove_fn: F,
) -> UninstallResult
where
    F: FnMut(&Path) -> Result<()>,
{
    let mut result = UninstallResult::default();
    for artifact in plan.artifacts.iter().filter(|a| a.selected) {
        let validation = if artifact.kind == ArtifactKind::ApplicationBundle {
            validate_uninstallable_bundle(&artifact.path, allowed_roots, self_exe).map(|_| ())
        } else {
            validate_related_artifact_path(artifact.kind, &artifact.path, home)
        };
        if let Err(error) = validation {
            result.failed.push((artifact.path.clone(), error.to_string()));
            continue;
        }
        if unload_launch_agents && artifact.kind == ArtifactKind::LaunchAgents {
            bootout_launch_agent(&artifact.path);
        }
        match remove_fn(&artifact.path) {
            Ok(()) => {
                result.removed.push(artifact.path.clone());
                result.freed_bytes = result.freed_bytes.saturating_add(artifact.size_bytes);
            }
            Err(error) => {
                result.failed.push((artifact.path.clone(), error.to_string()));
            }
        }
    }
    result
}

/// Formats byte counts compactly (`B`, `KB`, `MB`, `GB`).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut idx = 0usize;
    while value >= 1000.0 && idx + 1 < UNITS.len() {
        value /= 1000.0;
        idx += 1;
    }
    format!("{value:.1} {}", UNITS[idx])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_bundle_with_meta(
        dir: &Path,
        file_stem: &str,
        bundle_id: &str,
        bundle_name: Option<&str>,
        payload: &[u8],
    ) -> PathBuf {
        let app = dir.join(format!("{file_stem}.app"));
        let contents = app.join("Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        let bn_xml = bundle_name
            .map(|n| format!("<key>CFBundleName</key><string>{n}</string>"))
            .unwrap_or_default();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{bundle_id}</string>
<key>CFBundleShortVersionString</key><string>2.1.0</string>
<key>CFBundleExecutable</key><string>{file_stem}</string>
{bn_xml}
</dict></plist>"#
        );
        fs::write(contents.join("Info.plist"), plist).unwrap();
        fs::write(contents.join("MacOS").join(file_stem), payload).unwrap();
        app
    }

    fn create_bundle(dir: &Path, name: &str, bundle_id: &str, payload: &[u8]) -> PathBuf {
        create_bundle_with_meta(dir, name, bundle_id, None, payload)
    }

    #[test]
    fn protected_and_out_of_scope_bundles_are_rejected_fail_closed() {
        let temp = tempfile::tempdir().unwrap();
        let apps = temp.path().join("Applications");
        let sys_apps = temp.path().join("Other/Applications");
        fs::create_dir_all(&apps).unwrap();
        fs::create_dir_all(&sys_apps).unwrap();

        assert!(!is_uninstallable_path_with(
            Path::new("/System/Applications/Safari.app"),
            Some(temp.path()),
            None,
        ));
        assert!(!is_uninstallable_path_with(
            Path::new("/Applications/XCast.app"),
            Some(temp.path()),
            None,
        ));
        assert!(!is_uninstallable_path_with(
            Path::new("/Applications/MyCustom.app"),
            Some(temp.path()),
            Some(Path::new("/Applications/MyCustom.app/Contents/MacOS/bin")),
        ));
        assert!(is_uninstallable_path_with(
            Path::new("/Applications/Demo.app"),
            Some(temp.path()),
            Some(Path::new("/Applications/XCast.app/Contents/MacOS/xcast-desktop")),
        ));

        let xcast_bundle = create_bundle(&apps, "XCast", "dev.xcast.XCast", b"bin");
        assert!(
            validate_uninstallable_bundle(&xcast_bundle, std::slice::from_ref(&apps), None).is_err()
        );

        let demo_bundle = create_bundle(&apps, "SelfApp", "com.example.self", b"bin");
        let self_exe = demo_bundle.join("Contents/MacOS/SelfApp");
        assert!(
            validate_uninstallable_bundle(&demo_bundle, std::slice::from_ref(&apps), Some(&self_exe))
                .is_err()
        );

        let protected_id_bundle =
            create_bundle(&apps, "AliasFinder", "com.apple.finder", b"bin");
        assert!(
            validate_uninstallable_bundle(&protected_id_bundle, std::slice::from_ref(&apps), None)
                .is_err()
        );

        let outside = create_bundle(&sys_apps, "Outside", "com.example.outside", b"bin");
        let escape_link = apps.join("Escape.app");
        std::os::unix::fs::symlink(&outside, &escape_link).unwrap();
        assert!(
            validate_uninstallable_bundle(&escape_link, std::slice::from_ref(&apps), None).is_err()
        );
    }

    #[test]
    fn discovers_strictly_matched_library_artifacts_and_trashes_only_selected() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let apps = home.join("Applications");
        let lib = home.join("Library");
        fs::create_dir_all(&apps).unwrap();

        let bundle = create_bundle(&apps, "AcmeNote", "com.acme.note", &[b'x'; 200]);

        // Matching items across supported categories
        fs::create_dir_all(lib.join("Application Support/AcmeNote")).unwrap();
        fs::write(lib.join("Application Support/AcmeNote/data.db"), [1u8; 400]).unwrap();
        fs::create_dir_all(lib.join("Caches/com.acme.note.updater")).unwrap();
        fs::write(lib.join("Caches/com.acme.note.updater/cache.bin"), [2u8; 300]).unwrap();
        fs::create_dir_all(lib.join("Preferences")).unwrap();
        fs::write(lib.join("Preferences/com.acme.note.plist"), b"pref").unwrap();
        fs::write(lib.join("Preferences/com.acme.note.helper.plist"), b"helper").unwrap();
        fs::create_dir_all(lib.join("Preferences/ByHost")).unwrap();
        fs::write(
            lib.join("Preferences/ByHost/com.acme.note.ShipIt.A1B92470-01EC-5C4C-8047-5F3BEF1B9836.plist"),
            b"byhost",
        )
        .unwrap();
        fs::create_dir_all(lib.join("Group Containers/ABC1234567.com.acme.note")).unwrap();
        fs::write(
            lib.join("Group Containers/ABC1234567.com.acme.note/shared"),
            [3u8; 50],
        )
        .unwrap();
        fs::create_dir_all(lib.join("LaunchAgents")).unwrap();
        fs::write(lib.join("LaunchAgents/com.acme.note.agent.plist"), b"plist").unwrap();

        // Non-matching sibling / false-prefix / generic items that MUST stay untouched
        fs::write(lib.join("Preferences/com.acme.notebook.plist"), b"sibling").unwrap();
        fs::write(lib.join("Preferences/com.acme.note.for.testing.plist"), b"other-product").unwrap();
        fs::create_dir_all(lib.join("Caches/com.acme.notebook")).unwrap();
        fs::create_dir_all(lib.join("Group Containers/ABC1234567.com.acme.notebook")).unwrap();

        let mut plan =
            scan_application_in(&bundle, home, std::slice::from_ref(&apps), None).unwrap();
        assert_eq!(plan.app_name, "AcmeNote");
        assert_eq!(plan.bundle_id.as_deref(), Some("com.acme.note"));
        assert_eq!(plan.version.as_deref(), Some("2.1.0"));
        assert_eq!(plan.artifacts[0].kind, ArtifactKind::ApplicationBundle);

        let discovered_names: Vec<String> = plan
            .artifacts
            .iter()
            .skip(1)
            .filter_map(|a| a.path.file_name().and_then(|n| n.to_str()).map(str::to_owned))
            .collect();
        assert!(discovered_names.contains(&"AcmeNote".to_owned()));
        assert!(discovered_names.contains(&"com.acme.note.updater".to_owned()));
        assert!(discovered_names.contains(&"com.acme.note.plist".to_owned()));
        assert!(discovered_names.contains(&"com.acme.note.helper.plist".to_owned()));
        assert!(discovered_names.contains(
            &"com.acme.note.ShipIt.A1B92470-01EC-5C4C-8047-5F3BEF1B9836.plist".to_owned()
        ));
        assert!(discovered_names.contains(&"ABC1234567.com.acme.note".to_owned()));
        assert!(discovered_names.contains(&"com.acme.note.agent.plist".to_owned()));
        assert!(!discovered_names.iter().any(|n| n.contains("notebook")));
        assert!(!discovered_names.iter().any(|n| n.contains("for.testing")));

        // Deselect preferences plist so user settings stay if requested
        let pref_idx = plan
            .artifacts
            .iter()
            .position(|a| {
                a.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    == Some("com.acme.note.plist")
            })
            .unwrap();
        assert!(plan.toggle_at(pref_idx));
        let expected_count = plan.selected_count();
        let expected_bytes = plan.selected_bytes();

        // Inject a tampered out-of-bounds selected artifact to verify re-validation blocks it
        let outside_file = home.join("keep-me.txt");
        fs::write(&outside_file, b"important").unwrap();
        plan.artifacts.push(UninstallArtifact {
            path: outside_file.clone(),
            kind: ArtifactKind::Preferences,
            size_bytes: 9,
            selected: true,
        });

        let trash_dir = home.join(".Trash");
        fs::create_dir_all(&trash_dir).unwrap();
        let res = execute_uninstall_with(
            &plan,
            home,
            std::slice::from_ref(&apps),
            None,
            false,
            |path| {
                let name = path.file_name().unwrap();
                fs::rename(
                    path,
                    trash_dir.join(format!("{}-{}", uuid::Uuid::new_v4(), name.to_string_lossy())),
                )?;
                Ok(())
            },
        );
        assert_eq!(res.removed.len(), expected_count);
        assert_eq!(res.freed_bytes, expected_bytes);
        assert_eq!(res.failed.len(), 1);
        assert!(outside_file.exists());
        assert!(!bundle.exists());
        assert!(lib.join("Preferences/com.acme.note.plist").exists());
        assert!(lib.join("Preferences/com.acme.notebook.plist").exists());
    }

    #[test]
    fn discovers_bundle_name_plugins_vendor_subdir_and_permanently_deletes() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let apps = home.join("Applications");
        let lib = home.join("Library");
        fs::create_dir_all(&apps).unwrap();

        let bundle = create_bundle_with_meta(
            &apps,
            "Acme Studio",
            "com.acme.studio",
            Some("AcmeStudio2"),
            &[b'y'; 128],
        );
        // Embedded Finder extension plugin inside Contents/PlugIns
        let plugin_contents = bundle.join("Contents/PlugIns/Ext.appex/Contents");
        fs::create_dir_all(&plugin_contents).unwrap();
        fs::write(
            plugin_contents.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.acme.studio.FinderExt</string>
</dict></plist>"#,
        )
        .unwrap();

        // CFBundleName folder
        let support_name_dir = lib.join("Application Support/AcmeStudio2");
        fs::create_dir_all(&support_name_dir).unwrap();
        fs::write(support_name_dir.join("prefs.json"), b"{}").unwrap();

        // Nested Vendor/Product folder vs unrelated sibling under same Vendor
        let vendor_prod = lib.join("Application Support/Acme/Studio");
        let vendor_sibling = lib.join("Application Support/Acme/Studio Beta");
        fs::create_dir_all(&vendor_prod).unwrap();
        fs::create_dir_all(&vendor_sibling).unwrap();
        fs::write(vendor_prod.join("profile.db"), [9u8; 64]).unwrap();
        fs::write(vendor_sibling.join("beta.db"), [8u8; 64]).unwrap();

        // Embedded plugin Containers + Application Scripts + group script
        let plugin_container = lib.join("Containers/com.acme.studio.FinderExt");
        let plugin_scripts = lib.join("Application Scripts/com.acme.studio.FinderExt");
        let group_scripts = lib.join("Application Scripts/ABC1234567.group.com.acme.studio");
        fs::create_dir_all(&plugin_container).unwrap();
        fs::create_dir_all(&plugin_scripts).unwrap();
        fs::create_dir_all(&group_scripts).unwrap();

        let mut plan =
            scan_application_in(&bundle, home, std::slice::from_ref(&apps), None).unwrap();
        let paths: Vec<&Path> = plan.artifacts.iter().map(|a| a.path.as_path()).collect();
        assert!(paths.contains(&support_name_dir.canonicalize().unwrap().as_path()));
        assert!(paths.contains(&vendor_prod.canonicalize().unwrap().as_path()));
        assert!(!paths.contains(&vendor_sibling.canonicalize().unwrap().as_path()));
        assert!(paths.contains(&plugin_container.canonicalize().unwrap().as_path()));
        assert!(paths.contains(&plugin_scripts.canonicalize().unwrap().as_path()));
        assert!(paths.contains(&group_scripts.canonicalize().unwrap().as_path()));

        // Symlinked artifact inside Library must be rejected fail-closed during deletion
        let secret_target = home.join("do-not-delete.txt");
        fs::write(&secret_target, b"keep").unwrap();
        let symlink_artifact = lib.join("Preferences/com.acme.studio.plist");
        fs::create_dir_all(symlink_artifact.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&secret_target, &symlink_artifact).unwrap();
        plan.artifacts.push(UninstallArtifact {
            path: symlink_artifact.clone(),
            kind: ArtifactKind::Preferences,
            size_bytes: 4,
            selected: true,
        });

        let expected_removed = plan.selected_count() - 1;
        let res = execute_uninstall_with(
            &plan,
            home,
            std::slice::from_ref(&apps),
            None,
            false,
            permanently_delete_path,
        );
        assert_eq!(res.removed.len(), expected_removed);
        assert_eq!(res.failed.len(), 1);
        assert!(!bundle.exists());
        assert!(!support_name_dir.exists());
        assert!(!vendor_prod.exists());
        assert!(!plugin_container.exists());
        assert!(!plugin_scripts.exists());
        assert!(!group_scripts.exists());
        assert!(vendor_sibling.exists());
        assert!(secret_target.exists());
    }
}
