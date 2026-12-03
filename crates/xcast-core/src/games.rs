//! Account-free cross-platform game library discovery and validated URI launching (`CORE-18`).
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

const MAX_VDF_BYTES: usize = 2 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 512 * 1024;
const MAX_LUTRIS_YAML_BYTES: usize = 128 * 1024;
const MAX_DISCOVERED_GAMES: usize = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameLauncher {
    Steam,
    Epic,
    HeroicLegendary,
    HeroicGog,
    Lutris,
}

impl GameLauncher {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Epic => "epic",
            Self::HeroicLegendary => "heroic_legendary",
            Self::HeroicGog => "heroic_gog",
            Self::Lutris => "lutris",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Epic => "Epic Games",
            Self::HeroicLegendary => "Heroic (Epic)",
            Self::HeroicGog => "Heroic (GOG)",
            Self::Lutris => "Lutris",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameEntry {
    pub id: String,
    pub title: String,
    pub launcher: GameLauncher,
    pub app_id: String,
    pub install_dir: Option<PathBuf>,
    pub launch_uri: String,
    pub available: bool,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnavailableLibrary {
    pub launcher: GameLauncher,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameCatalog {
    pub games: Vec<GameEntry>,
    pub unavailable_libraries: Vec<UnavailableLibrary>,
}

#[derive(Debug, Clone, Default)]
pub struct GameDiscoveryRoots {
    pub steam_roots: Vec<PathBuf>,
    pub epic_manifests_dirs: Vec<PathBuf>,
    pub heroic_config_dirs: Vec<PathBuf>,
    pub lutris_games_dirs: Vec<PathBuf>,
}

impl GameDiscoveryRoots {
    pub fn default_platform_roots() -> Self {
        let mut roots = Self::default();
        let home = home_dir();
        #[cfg(target_os = "macos")]
        if let Some(h) = home.as_ref() {
            let app_support = h.join("Library/Application Support");
            roots.steam_roots.push(app_support.join("Steam"));
            roots
                .epic_manifests_dirs
                .push(app_support.join("Epic/EpicGamesLauncher/Data/Manifests"));
            roots
                .epic_manifests_dirs
                .push(PathBuf::from("/Users/Shared/Epic Games/Manifests"));
            roots.heroic_config_dirs.push(app_support.join("heroic"));
        }
        #[cfg(target_os = "linux")]
        if let Some(h) = home.as_ref() {
            roots.steam_roots.extend([
                h.join(".local/share/Steam"),
                h.join(".steam/steam"),
                h.join(".steam/debian-installation"),
                h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            ]);
            roots.heroic_config_dirs.extend([
                h.join(".config/heroic"),
                h.join(".var/app/com.heroicgameslauncher.hgl/config/heroic"),
            ]);
            roots.lutris_games_dirs.extend([
                h.join(".config/lutris/games"),
                h.join(".local/share/lutris/games"),
                h.join(".var/app/net.lutris.Lutris/config/lutris/games"),
            ]);
        }
        #[cfg(target_os = "windows")]
        {
            let _ = home;
            for var in ["ProgramFiles(x86)", "ProgramFiles"] {
                if let Some(dir) = std::env::var_os(var) {
                    roots.steam_roots.push(PathBuf::from(dir).join("Steam"));
                }
            }
            roots
                .steam_roots
                .push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
            if let Some(program_data) = std::env::var_os("ProgramData") {
                roots
                    .epic_manifests_dirs
                    .push(PathBuf::from(program_data).join(r"Epic\EpicGamesLauncher\Data\Manifests"));
            } else {
                roots
                    .epic_manifests_dirs
                    .push(PathBuf::from(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests"));
            }
            if let Some(appdata) = std::env::var_os("APPDATA") {
                roots
                    .heroic_config_dirs
                    .push(PathBuf::from(appdata).join("heroic"));
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        let _ = home;
        roots
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn read_bounded_utf8(path: &Path, max_bytes: usize) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(meta.len().min(max_bytes as u64) as usize);
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

fn is_safe_app_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
}

fn is_safe_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 128
        && !slug.contains("..")
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn is_safe_relative_subpath(rel: &str) -> bool {
    if rel.trim().is_empty() || rel.contains('\0') {
        return false;
    }
    let mut saw_normal = false;
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(_) => saw_normal = true,
            _ => return false,
        }
    }
    saw_normal
}

pub fn validate_game_launch_uri(uri: &str) -> Result<()> {
    ensure!(
        !uri.is_empty()
            && uri.len() <= 512
            && !uri.chars().any(|c| c.is_whitespace() || c.is_control()),
        "Invalid game launch URI"
    );
    if let Some(rest) = uri.strip_prefix("steam://rungameid/") {
        ensure!(
            !rest.is_empty() && rest.len() <= 20 && rest.chars().all(|c| c.is_ascii_digit()),
            "Invalid Steam game ID"
        );
        return Ok(());
    }
    if let Some(rest) = uri.strip_prefix("com.epicgames.launcher://apps/") {
        let Some(app_id) = rest.strip_suffix("?action=launch&silent=true") else {
            bail!("Unsupported Epic launch query");
        };
        ensure!(is_safe_app_id(app_id), "Invalid Epic AppName");
        return Ok(());
    }
    if let Some(rest) = uri.strip_prefix("heroic://launch/legendary/") {
        ensure!(is_safe_app_id(rest), "Invalid Heroic Legendary app ID");
        return Ok(());
    }
    if let Some(rest) = uri.strip_prefix("heroic://launch/gog/") {
        ensure!(is_safe_app_id(rest), "Invalid Heroic GOG app ID");
        return Ok(());
    }
    if let Some(rest) = uri.strip_prefix("lutris:rungame/") {
        ensure!(is_safe_slug(rest), "Invalid Lutris game slug");
        return Ok(());
    }
    bail!("Unsupported game launch URI scheme")
}

#[derive(Debug, PartialEq, Eq)]
enum VdfTok {
    LBrace,
    RBrace,
    Str(String),
}

fn tokenize_vdf(input: &str) -> Vec<VdfTok> {
    let mut out = Vec::new();
    let mut chars = input.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        match ch {
            '{' => out.push(VdfTok::LBrace),
            '}' => out.push(VdfTok::RBrace),
            '/' if chars.peek().is_some_and(|(_, next)| *next == '/') => {
                for (_, c) in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut s = String::new();
                while let Some((_, c)) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => {
                            if let Some((_, esc)) = chars.next() {
                                match esc {
                                    'n' => s.push('\n'),
                                    't' => s.push('\t'),
                                    other => s.push(other),
                                }
                            }
                        }
                        other => s.push(other),
                    }
                }
                out.push(VdfTok::Str(s));
            }
            _ => {}
        }
    }
    out
}

fn parse_steam_library_paths(vdf_text: &str) -> Vec<PathBuf> {
    let tokens = tokenize_vdf(vdf_text);
    let mut paths = Vec::new();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        match &tokens[i] {
            VdfTok::LBrace => {
                depth += 1;
                i += 1;
            }
            VdfTok::RBrace => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            VdfTok::Str(k) => {
                if let Some(VdfTok::Str(v)) = tokens.get(i + 1) {
                    let is_modern = depth == 2 && k.eq_ignore_ascii_case("path");
                    let is_legacy =
                        depth == 1 && !k.is_empty() && k.chars().all(|c| c.is_ascii_digit());
                    if (is_modern || is_legacy) && !v.trim().is_empty() {
                        paths.push(PathBuf::from(v.trim()));
                    }
                    i += 2;
                } else {
                    i += 1;
                }
            }
        }
    }
    paths
}

fn parse_steam_acf(acf_text: &str) -> HashMap<String, String> {
    let tokens = tokenize_vdf(acf_text);
    let mut map = HashMap::new();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < tokens.len() {
        match &tokens[i] {
            VdfTok::LBrace => {
                depth += 1;
                i += 1;
            }
            VdfTok::RBrace => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            VdfTok::Str(k) => {
                if let Some(VdfTok::Str(v)) = tokens.get(i + 1) {
                    if depth == 1 {
                        map.insert(k.to_ascii_lowercase(), v.clone());
                    }
                    i += 2;
                } else {
                    i += 1;
                }
            }
        }
    }
    map
}

fn is_steam_runtime_entry(app_id: &str, name: &str) -> bool {
    app_id == "228980"
        || name.eq_ignore_ascii_case("Steamworks Common Redistributables")
        || name.starts_with("Proton ")
        || name.starts_with("Steam Linux Runtime")
}

fn discover_steam_in_root(
    steam_root: &Path,
    seen_libs: &mut HashSet<PathBuf>,
    games: &mut Vec<GameEntry>,
    unavailable: &mut Vec<UnavailableLibrary>,
) {
    if !steam_root.is_dir() {
        return;
    }
    let mut library_roots = vec![steam_root.to_path_buf()];
    let vdf_path = steam_root.join("steamapps/libraryfolders.vdf");
    if let Some(vdf) = read_bounded_utf8(&vdf_path, MAX_VDF_BYTES) {
        library_roots.extend(parse_steam_library_paths(&vdf));
    }
    for lib in library_roots {
        let dedup_key = fs::canonicalize(&lib).unwrap_or_else(|_| lib.clone());
        if !seen_libs.insert(dedup_key) {
            continue;
        }
        let steamapps = lib.join("steamapps");
        if !lib.is_dir() || !steamapps.is_dir() {
            unavailable.push(UnavailableLibrary {
                launcher: GameLauncher::Steam,
                path: lib,
            });
            continue;
        }
        let Ok(entries) = fs::read_dir(&steamapps) else {
            unavailable.push(UnavailableLibrary {
                launcher: GameLauncher::Steam,
                path: lib,
            });
            continue;
        };
        for entry in entries.flatten() {
            if games.len() >= MAX_DISCOVERED_GAMES {
                break;
            }
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|v| v.to_str()) else {
                continue;
            };
            if !fname.starts_with("appmanifest_") || !fname.ends_with(".acf") {
                continue;
            }
            let Some(acf) = read_bounded_utf8(&path, MAX_MANIFEST_BYTES) else {
                continue;
            };
            let kv = parse_steam_acf(&acf);
            let Some(app_id) = kv.get("appid").map(|s| s.trim()).filter(|s| {
                !s.is_empty() && s.len() <= 20 && s.chars().all(|c| c.is_ascii_digit())
            }) else {
                continue;
            };
            let title = kv
                .get("name")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(app_id)
                .to_owned();
            if is_steam_runtime_entry(app_id, &title) {
                continue;
            }
            let install_rel = kv.get("installdir").map(|s| s.trim()).unwrap_or("");
            let install_dir = is_safe_relative_subpath(install_rel)
                .then(|| steamapps.join("common").join(install_rel));
            let available = install_dir.as_ref().is_some_and(|p| p.is_dir());
            let unavailable_reason = (!available).then(|| match &install_dir {
                Some(p) => format!("Install folder unavailable ({})", p.display()),
                None => format!("Library drive unavailable ({})", lib.display()),
            });
            let launch_uri = format!("steam://rungameid/{app_id}");
            if validate_game_launch_uri(&launch_uri).is_ok() {
                games.push(GameEntry {
                    id: format!("game:steam:{app_id}"),
                    title,
                    launcher: GameLauncher::Steam,
                    app_id: app_id.to_owned(),
                    install_dir,
                    launch_uri,
                    available,
                    unavailable_reason,
                });
            }
        }
    }
}

fn discover_epic_dir(manifests_dir: &Path, games: &mut Vec<GameEntry>) {
    if !manifests_dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(manifests_dir) else {
        return;
    };
    for entry in entries.flatten() {
        if games.len() >= MAX_DISCOVERED_GAMES {
            break;
        }
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("item") {
            continue;
        }
        let Some(raw) = read_bounded_utf8(&path, MAX_MANIFEST_BYTES) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if val["bIsIncompleteInstall"].as_bool() == Some(true) {
            continue;
        }
        let Some(app_id) = val["AppName"].as_str().map(str::trim).filter(|s| is_safe_app_id(s))
        else {
            continue;
        };
        let title = val["DisplayName"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(app_id)
            .to_owned();
        let install_dir = val["InstallLocation"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains('\0'))
            .map(PathBuf::from);
        let available = install_dir.as_ref().is_some_and(|p| p.is_dir());
        let unavailable_reason = (!available).then(|| match &install_dir {
            Some(p) => format!("Install drive or folder unavailable ({})", p.display()),
            None => "Install folder not configured".into(),
        });
        let launch_uri = format!("com.epicgames.launcher://apps/{app_id}?action=launch&silent=true");
        if validate_game_launch_uri(&launch_uri).is_ok() {
            games.push(GameEntry {
                id: format!("game:epic:{app_id}"),
                title,
                launcher: GameLauncher::Epic,
                app_id: app_id.to_owned(),
                install_dir,
                launch_uri,
                available,
                unavailable_reason,
            });
        }
    }
}

fn push_heroic_item(
    launcher: GameLauncher,
    app_id: &str,
    obj: &Value,
    games: &mut Vec<GameEntry>,
) {
    if !is_safe_app_id(app_id) || games.len() >= MAX_DISCOVERED_GAMES {
        return;
    }
    if obj["is_dlc"].as_bool() == Some(true) {
        return;
    }
    let title = obj["title"]
        .as_str()
        .or_else(|| obj["app_name"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(app_id)
        .to_owned();
    let install_dir = obj["install_path"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('\0'))
        .map(PathBuf::from);
    let available = install_dir.as_ref().is_some_and(|p| p.is_dir());
    let unavailable_reason = (!available).then(|| match &install_dir {
        Some(p) => format!("Install drive or folder unavailable ({})", p.display()),
        None => "Install folder not configured".into(),
    });
    let launch_uri = match launcher {
        GameLauncher::HeroicLegendary => format!("heroic://launch/legendary/{app_id}"),
        GameLauncher::HeroicGog => format!("heroic://launch/gog/{app_id}"),
        _ => return,
    };
    if validate_game_launch_uri(&launch_uri).is_ok() {
        games.push(GameEntry {
            id: format!("game:{}:{app_id}", launcher.id()),
            title,
            launcher,
            app_id: app_id.to_owned(),
            install_dir,
            launch_uri,
            available,
            unavailable_reason,
        });
    }
}

fn discover_heroic_dir(heroic_dir: &Path, games: &mut Vec<GameEntry>) {
    if !heroic_dir.is_dir() {
        return;
    }
    let legendary = heroic_dir.join("legendaryConfig/legendary/installed.json");
    if let Some(raw) = read_bounded_utf8(&legendary, MAX_VDF_BYTES) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(map) = val.as_object() {
                for (app_id, entry) in map {
                    push_heroic_item(GameLauncher::HeroicLegendary, app_id, entry, games);
                }
            }
        }
    }
    let gog = heroic_dir.join("gog_store/installed.json");
    if let Some(raw) = read_bounded_utf8(&gog, MAX_VDF_BYTES) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            let arr = val["installed"]
                .as_array()
                .or_else(|| val["games"].as_array())
                .or_else(|| val.as_array());
            if let Some(items) = arr {
                for entry in items {
                    if let Some(app_id) = entry["appName"]
                        .as_str()
                        .or_else(|| entry["app_id"].as_str())
                        .or_else(|| entry["id"].as_str())
                    {
                        push_heroic_item(GameLauncher::HeroicGog, app_id.trim(), entry, games);
                    }
                }
            } else if let Some(map) = val.as_object() {
                for (app_id, entry) in map {
                    push_heroic_item(GameLauncher::HeroicGog, app_id, entry, games);
                }
            }
        }
    }
}

fn unquote_yaml_value(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) {
        s[1..s.len() - 1].trim().to_owned()
    } else {
        s.to_owned()
    }
}

fn discover_lutris_dir(games_dir: &Path, games: &mut Vec<GameEntry>) {
    if !games_dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(games_dir) else {
        return;
    };
    for entry in entries.flatten() {
        if games.len() >= MAX_DISCOVERED_GAMES {
            break;
        }
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext != "yml" && ext != "yaml" {
            continue;
        }
        let Some(raw) = read_bounded_utf8(&path, MAX_LUTRIS_YAML_BYTES) else {
            continue;
        };
        let mut slug = String::new();
        let mut name = String::new();
        let mut dir = String::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("slug:") {
                slug = unquote_yaml_value(rest);
            } else if let Some(rest) = line.strip_prefix("name:") {
                name = unquote_yaml_value(rest);
            } else if let Some(rest) = trimmed.strip_prefix("dir:") {
                dir = unquote_yaml_value(rest);
            } else if let Some(rest) = trimmed.strip_prefix("directory:") {
                dir = unquote_yaml_value(rest);
            }
        }
        if slug.is_empty() {
            if let Some(stem) = path.file_stem().and_then(|v| v.to_str()) {
                slug = stem.to_owned();
            }
        }
        if !is_safe_slug(&slug) {
            continue;
        }
        if name.is_empty() {
            name = slug.clone();
        }
        let install_dir = (!dir.is_empty() && !dir.contains('\0')).then(|| PathBuf::from(&dir));
        let available = install_dir.as_ref().is_none_or(|p| p.is_dir());
        let unavailable_reason = (!available).then(|| match &install_dir {
            Some(p) => format!("Install drive or folder unavailable ({})", p.display()),
            None => "Install folder unavailable".into(),
        });
        let launch_uri = format!("lutris:rungame/{slug}");
        if validate_game_launch_uri(&launch_uri).is_ok() {
            games.push(GameEntry {
                id: format!("game:lutris:{slug}"),
                title: name,
                launcher: GameLauncher::Lutris,
                app_id: slug,
                install_dir,
                launch_uri,
                available,
                unavailable_reason,
            });
        }
    }
}

pub fn discover_games_with_roots(roots: &GameDiscoveryRoots) -> GameCatalog {
    let mut catalog = GameCatalog::default();
    let mut seen_steam_libs = HashSet::new();
    for root in &roots.steam_roots {
        discover_steam_in_root(
            root,
            &mut seen_steam_libs,
            &mut catalog.games,
            &mut catalog.unavailable_libraries,
        );
    }
    for dir in &roots.epic_manifests_dirs {
        discover_epic_dir(dir, &mut catalog.games);
    }
    for dir in &roots.heroic_config_dirs {
        discover_heroic_dir(dir, &mut catalog.games);
    }
    for dir in &roots.lutris_games_dirs {
        discover_lutris_dir(dir, &mut catalog.games);
    }
    let mut seen_ids = HashSet::new();
    catalog.games.retain(|g| seen_ids.insert(g.id.clone()));
    catalog.games.sort_by(|a, b| {
        b.available
            .cmp(&a.available)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.launcher.cmp(&b.launcher))
    });
    catalog
}

pub fn discover_games() -> GameCatalog {
    discover_games_with_roots(&GameDiscoveryRoots::default_platform_roots())
}

pub fn filter_games<'a>(catalog: &'a GameCatalog, query: &str) -> Vec<&'a GameEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return catalog.games.iter().collect();
    }
    catalog
        .games
        .iter()
        .filter(|g| {
            let hay = format!(
                "{} {} {}",
                g.title.to_lowercase(),
                g.launcher.label().to_lowercase(),
                g.app_id.to_lowercase()
            );
            q.split_whitespace().all(|word| hay.contains(word))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_discovers_installed_games_skips_runtime_and_reports_unavailable_drive() {
        let dir = tempfile::tempdir().unwrap();
        let steam_root = dir.path().join("Steam");
        let steamapps = steam_root.join("steamapps");
        let game_dir = steamapps.join("common/Hades");
        fs::create_dir_all(&game_dir).unwrap();

        let missing_drive = dir.path().join("UnmountedDrive/SteamLibrary");
        let missing_escaped = missing_drive.to_string_lossy().replace('\\', "\\\\");
        fs::write(
            steamapps.join("libraryfolders.vdf"),
            format!(
                r#""libraryfolders"
{{
    "0"
    {{
        "path" "{}"
    }}
    "1"
    {{
        "path" "{missing_escaped}"
    }}
}}"#,
                steam_root.to_string_lossy().replace('\\', "\\\\")
            ),
        )
        .unwrap();

        fs::write(
            steamapps.join("appmanifest_1145360.acf"),
            r#""AppState"
{
    "appid" "1145360"
    "name" "Hades"
    "installdir" "Hades"
}"#,
        )
        .unwrap();
        fs::write(
            steamapps.join("appmanifest_228980.acf"),
            r#""AppState"
{
    "appid" "228980"
    "name" "Steamworks Common Redistributables"
    "installdir" "Steamworks Shared"
}"#,
        )
        .unwrap();
        fs::write(
            steamapps.join("appmanifest_999999.acf"),
            r#""AppState"
{
    "appid" "999999"
    "name" "Missing Folder Game"
    "installdir" "DoesNotExist"
}"#,
        )
        .unwrap();
        // Path traversal attempt in installdir must not resolve outside steamapps/common
        fs::write(
            steamapps.join("appmanifest_888888.acf"),
            r#""AppState"
{
    "appid" "888888"
    "name" "Traversal Attempt"
    "installdir" "../../../etc"
}"#,
        )
        .unwrap();

        let roots = GameDiscoveryRoots {
            steam_roots: vec![steam_root],
            ..Default::default()
        };
        let catalog = discover_games_with_roots(&roots);
        assert_eq!(catalog.unavailable_libraries.len(), 1);
        assert_eq!(catalog.unavailable_libraries[0].path, missing_drive);
        assert_eq!(catalog.games.len(), 3);

        let hades = catalog.games.iter().find(|g| g.app_id == "1145360").unwrap();
        assert!(hades.available);
        assert_eq!(hades.title, "Hades");
        assert_eq!(hades.launch_uri, "steam://rungameid/1145360");

        let missing_game = catalog.games.iter().find(|g| g.app_id == "999999").unwrap();
        assert!(!missing_game.available);
        assert!(missing_game.unavailable_reason.is_some());

        let traversal = catalog.games.iter().find(|g| g.app_id == "888888").unwrap();
        assert!(!traversal.available);
        assert!(traversal.install_dir.is_none());
    }

    #[test]
    fn epic_heroic_and_lutris_discover_games_and_handle_missing_install_dirs() {
        let dir = tempfile::tempdir().unwrap();

        // Epic
        let epic_dir = dir.path().join("EpicManifests");
        let epic_install = dir.path().join("Games/Celeste");
        fs::create_dir_all(&epic_dir).unwrap();
        fs::create_dir_all(&epic_install).unwrap();
        fs::write(
            epic_dir.join("celeste.item"),
            serde_json::json!({
                "AppName": "CelesteApp",
                "DisplayName": "Celeste",
                "InstallLocation": epic_install,
                "bIsIncompleteInstall": false
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            epic_dir.join("incomplete.item"),
            serde_json::json!({
                "AppName": "HalfDownloaded",
                "DisplayName": "Incomplete Game",
                "InstallLocation": dir.path().join("Missing"),
                "bIsIncompleteInstall": true
            })
            .to_string(),
        )
        .unwrap();

        // Heroic
        let heroic_dir = dir.path().join("heroic");
        let leg_dir = heroic_dir.join("legendaryConfig/legendary");
        let gog_dir = heroic_dir.join("gog_store");
        let gog_install = dir.path().join("Games/Witcher3");
        fs::create_dir_all(&leg_dir).unwrap();
        fs::create_dir_all(&gog_dir).unwrap();
        fs::create_dir_all(&gog_install).unwrap();
        fs::write(
            leg_dir.join("installed.json"),
            serde_json::json!({
                "SugarGame": {
                    "title": "Control",
                    "install_path": dir.path().join("ExternalDrive/Control"),
                    "is_dlc": false
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            gog_dir.join("installed.json"),
            serde_json::json!({
                "installed": [
                    {
                        "appName": "1207664643",
                        "title": "The Witcher 3",
                        "install_path": gog_install
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();

        // Lutris
        let lutris_dir = dir.path().join("lutris/games");
        fs::create_dir_all(&lutris_dir).unwrap();
        fs::write(
            lutris_dir.join("hollow-knight-1.yml"),
            format!(
                "slug: hollow-knight\nname: \"Hollow Knight\"\ngame:\n  dir: \"{}\"\n",
                epic_install.display()
            ),
        )
        .unwrap();

        let catalog = discover_games_with_roots(&GameDiscoveryRoots {
            steam_roots: vec![],
            epic_manifests_dirs: vec![epic_dir],
            heroic_config_dirs: vec![heroic_dir],
            lutris_games_dirs: vec![lutris_dir],
        });

        assert_eq!(catalog.games.len(), 4);
        let control = catalog.games.iter().find(|g| g.title == "Control").unwrap();
        assert!(!control.available);
        assert_eq!(control.launch_uri, "heroic://launch/legendary/SugarGame");

        let witcher = catalog
            .games
            .iter()
            .find(|g| g.title == "The Witcher 3")
            .unwrap();
        assert!(witcher.available);
        assert_eq!(witcher.launch_uri, "heroic://launch/gog/1207664643");

        let filtered = filter_games(&catalog, "epic celeste");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].app_id, "CelesteApp");
    }

    #[test]
    fn launch_uri_validator_enforces_strict_allowlist() {
        assert!(validate_game_launch_uri("steam://rungameid/1145360").is_ok());
        assert!(validate_game_launch_uri(
            "com.epicgames.launcher://apps/CelesteApp?action=launch&silent=true"
        )
        .is_ok());
        assert!(validate_game_launch_uri("heroic://launch/legendary/SugarGame").is_ok());
        assert!(validate_game_launch_uri("heroic://launch/gog/1207664643").is_ok());
        assert!(validate_game_launch_uri("lutris:rungame/hollow-knight").is_ok());

        for bad in [
            "steam://rungameid/123;rm -rf /",
            "steam://run/123",
            "javascript:alert(1)",
            "file:///Applications/Calculator.app",
            "https://example.com",
            "lutris:rungame/../bad",
            "com.epicgames.launcher://apps/foo?other=1",
            "heroic://launch/legendary/a b",
        ] {
            assert!(validate_game_launch_uri(bad).is_err(), "accepted bad URI: {bad}");
        }
    }
}
