//! Zero-rate-limit local Steam integration: Valve KeyValues (VDF/ACF) parser,
//! library folder discovery, installed game detection, active download/update monitor,
//! disk free space queries, recent screenshots scanner, and random installed game picker.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::models::OwnedGameSummary;

/// Base offset converting 64-bit Individual SteamID64 to 32-bit Steam account ID (`userdata/<id>`).
pub(crate) const STEAM_ID64_ACCOUNT_BASE: u64 = 76_561_197_960_265_728;

/// Steam `StateFlags` bitmask values indicating an active download, update, or verification.
const FLAG_UPDATE_REQUIRED: u32 = 2;
const FLAG_UPDATE_RUNNING: u32 = 1024;
const FLAG_UPDATE_PAUSED: u32 = 2048;
const FLAG_FILES_CORRUPT: u32 = 65_536;
const FLAG_UPDATE_QUEUED: u32 = 131_072;

const ACTIVE_DOWNLOAD_MASK: u32 = FLAG_UPDATE_REQUIRED
    | FLAG_UPDATE_RUNNING
    | FLAG_UPDATE_PAUSED
    | FLAG_FILES_CORRUPT
    | FLAG_UPDATE_QUEUED;

/// Default maximum screenshot thumbnails scanned per tick.
pub const DEFAULT_SCREENSHOT_LIMIT: usize = 8;

/// Metadata for a locally installed Steam game parsed from `appmanifest_<appid>.acf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledGame {
    pub app_id: u32,
    pub name: String,
    pub install_dir: PathBuf,
    pub size_on_disk_bytes: u64,
    pub last_updated_utc: i64,
    pub state_flags: u32,
}

/// Active or queued Steam download/update parsed from `appmanifest_<appid>.acf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveSteamDownload {
    pub app_id: u32,
    pub name: String,
    pub bytes_downloaded: u64,
    pub bytes_to_download: u64,
    pub bytes_staged: u64,
    pub bytes_to_stage: u64,
    pub state_flags: u32,
    pub paused: bool,
}

impl ActiveSteamDownload {
    /// Returns overall download or staging progress in `0.0..=1.0`.
    #[must_use]
    pub fn progress_ratio(&self) -> f32 {
        if self.bytes_to_download > 0 && self.bytes_downloaded < self.bytes_to_download {
            (self.bytes_downloaded as f64 / self.bytes_to_download as f64).clamp(0.0, 1.0) as f32
        } else if self.bytes_to_stage > 0 {
            (self.bytes_staged as f64 / self.bytes_to_stage as f64).clamp(0.0, 1.0) as f32
        } else if self.bytes_to_download > 0 {
            (self.bytes_downloaded as f64 / self.bytes_to_download as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }

    /// Remaining bytes to download (or stage when download phase completed).
    #[must_use]
    pub fn remaining_bytes(&self) -> u64 {
        if self.bytes_to_download > self.bytes_downloaded {
            self.bytes_to_download - self.bytes_downloaded
        } else {
            self.bytes_to_stage.saturating_sub(self.bytes_staged)
        }
    }

    /// Returns `true` when downloading is complete and Steam is staging/patching files.
    #[must_use]
    pub const fn is_staging(&self) -> bool {
        self.bytes_to_stage > 0
            && self.bytes_staged < self.bytes_to_stage
            && self.bytes_downloaded >= self.bytes_to_download
    }
}

/// Free/total disk capacity for a volume containing one or more Steam library folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskSpaceInfo {
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

/// Locally saved Steam screenshot entry (excluding `thumbnails/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamScreenshot {
    pub app_id: u32,
    pub path: PathBuf,
    pub modified_utc: i64,
}

/// Complete snapshot returned by [`scan_local_steam`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalSteamState {
    pub steam_root: Option<PathBuf>,
    pub library_roots: Vec<PathBuf>,
    pub installed_games: HashMap<u32, InstalledGame>,
    pub active_downloads: Vec<ActiveSteamDownload>,
    pub disks: Vec<DiskSpaceInfo>,
    pub recent_screenshots: Vec<SteamScreenshot>,
    pub screenshots_dir: Option<PathBuf>,
    pub running_app_id: Option<u32>,
}

/// Case-insensitive Valve KeyValues (VDF/ACF) node.
#[derive(Debug, Clone, PartialEq, Eq)]
enum KvNode {
    Value(String),
    Object(Vec<(String, KvNode)>),
}

impl KvNode {
    fn as_object(&self) -> Option<&[(String, KvNode)]> {
        match self {
            Self::Object(entries) => Some(entries),
            Self::Value(_) => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Value(s) => Some(s.as_str()),
            Self::Object(_) => None,
        }
    }

    fn get_ci(&self, key: &str) -> Option<&KvNode> {
        self.as_object()?
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    fn get_str_ci(&self, key: &str) -> Option<&str> {
        self.get_ci(key)?.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum KvToken {
    Str(String),
    LBrace,
    RBrace,
}

fn tokenize_vdf(input: &str) -> Vec<KvToken> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        match ch {
            '{' => {
                tokens.push(KvToken::LBrace);
                i += 1;
            }
            '}' => {
                tokens.push(KvToken::RBrace);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                        match chars[i] {
                            '\\' => s.push('\\'),
                            '"' => s.push('"'),
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            other => s.push(other),
                        }
                    } else {
                        s.push(chars[i]);
                    }
                    i += 1;
                }
                if i < chars.len() && chars[i] == '"' {
                    i += 1;
                }
                tokens.push(KvToken::Str(s));
            }
            _ => {
                let mut s = String::new();
                while i < chars.len()
                    && !chars[i].is_whitespace()
                    && !matches!(chars[i], '{' | '}' | '"')
                {
                    s.push(chars[i]);
                    i += 1;
                }
                if !s.is_empty() {
                    tokens.push(KvToken::Str(s));
                }
            }
        }
    }

    tokens
}

fn parse_vdf_object(tokens: &[KvToken], pos: &mut usize, depth: usize) -> Vec<(String, KvNode)> {
    const MAX_DEPTH: usize = 16;
    if depth > MAX_DEPTH {
        return Vec::new();
    }

    let mut entries = Vec::new();
    while *pos < tokens.len() {
        match &tokens[*pos] {
            KvToken::RBrace => {
                *pos += 1;
                break;
            }
            KvToken::LBrace => {
                *pos += 1;
                let _ = parse_vdf_object(tokens, pos, depth + 1);
            }
            KvToken::Str(key) => {
                let key = key.clone();
                *pos += 1;
                if *pos >= tokens.len() {
                    break;
                }
                match &tokens[*pos] {
                    KvToken::Str(val) => {
                        entries.push((key, KvNode::Value(val.clone())));
                        *pos += 1;
                    }
                    KvToken::LBrace => {
                        *pos += 1;
                        let nested = parse_vdf_object(tokens, pos, depth + 1);
                        entries.push((key, KvNode::Object(nested)));
                    }
                    KvToken::RBrace => {}
                }
            }
        }
    }
    entries
}

fn parse_vdf(input: &str) -> KvNode {
    let tokens = tokenize_vdf(input);
    let mut pos = 0;
    KvNode::Object(parse_vdf_object(&tokens, &mut pos, 0))
}

/// Parses `steamapps/libraryfolders.vdf` and returns deduplicated library root paths
/// (always including `default_root` first).
#[must_use]
pub fn parse_library_folders_vdf(raw: &str, default_root: &Path) -> Vec<PathBuf> {
    let mut roots = vec![default_root.to_path_buf()];
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(normalize_path_key(default_root));

    let root = parse_vdf(raw);
    let section = root
        .get_ci("libraryfolders")
        .or_else(|| root.get_ci("LibraryFolders"))
        .and_then(KvNode::as_object);

    if let Some(entries) = section {
        for (key, val) in entries {
            // New VDF format: "0" { "path" "D:\\SteamLibrary" ... }
            // Legacy VDF format: "1" "D:\\SteamLibrary"
            let path_opt = match val {
                KvNode::Object(_) => val.get_str_ci("path"),
                KvNode::Value(s) if key.chars().all(|c| c.is_ascii_digit()) => Some(s.as_str()),
                KvNode::Value(_) => None,
            };
            if let Some(p_str) = path_opt {
                let trimmed = p_str.trim();
                if !trimmed.is_empty() {
                    let pb = PathBuf::from(trimmed);
                    let norm = normalize_path_key(&pb);
                    if seen.insert(norm) {
                        roots.push(pb);
                    }
                }
            }
        }
    }

    roots
}

fn normalize_path_key(p: &Path) -> String {
    p.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// Parses a single `steamapps/appmanifest_<appid>.acf` file into an [`InstalledGame`]
/// and an optional [`ActiveSteamDownload`] when an update/download/staging operation is active.
#[must_use]
pub fn parse_app_manifest_acf(
    raw: &str,
    library_root: &Path,
) -> Option<(InstalledGame, Option<ActiveSteamDownload>)> {
    let root = parse_vdf(raw);
    let app_state = root.get_ci("AppState")?;

    let app_id = app_state.get_str_ci("appid")?.trim().parse::<u32>().ok()?;
    if app_id == 0 {
        return None;
    }

    let name = app_state
        .get_str_ci("name")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("App {app_id}"), str::to_owned);

    let install_dir_name = app_state
        .get_str_ci("installdir")
        .map(str::trim)
        .unwrap_or_default();
    let install_dir = if install_dir_name.is_empty() {
        library_root.join("steamapps").join("common")
    } else {
        library_root
            .join("steamapps")
            .join("common")
            .join(install_dir_name)
    };

    let size_on_disk_bytes = app_state
        .get_str_ci("SizeOnDisk")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let last_updated_utc = app_state
        .get_str_ci("LastUpdated")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let state_flags = app_state
        .get_str_ci("StateFlags")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);

    let bytes_to_download = app_state
        .get_str_ci("BytesToDownload")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let bytes_downloaded = app_state
        .get_str_ci("BytesDownloaded")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let bytes_to_stage = app_state
        .get_str_ci("BytesToStage")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let bytes_staged = app_state
        .get_str_ci("BytesStaged")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);

    let has_pending_dl = bytes_to_download > 0 && bytes_downloaded < bytes_to_download;
    let has_pending_stage = bytes_to_stage > 0 && bytes_staged < bytes_to_stage;
    let is_active_dl = (state_flags & ACTIVE_DOWNLOAD_MASK) != 0
        && (has_pending_dl || has_pending_stage || (state_flags & FLAG_UPDATE_RUNNING) != 0)
        || has_pending_dl
        || has_pending_stage;

    let download = if is_active_dl {
        Some(ActiveSteamDownload {
            app_id,
            name: name.clone(),
            bytes_downloaded,
            bytes_to_download,
            bytes_staged,
            bytes_to_stage,
            state_flags,
            paused: (state_flags & FLAG_UPDATE_PAUSED) != 0,
        })
    } else {
        None
    };

    Some((
        InstalledGame {
            app_id,
            name,
            install_dir,
            size_on_disk_bytes,
            last_updated_utc,
            state_flags,
        },
        download,
    ))
}

/// Detects the local Steam root directory from manual override, Windows registry, or standard OS paths.
#[must_use]
pub fn detect_steam_root(override_path: &str) -> Option<PathBuf> {
    let trimmed = override_path.trim();
    if !trimmed.is_empty() {
        let pb = PathBuf::from(trimmed);
        if pb.is_dir() {
            return Some(pb);
        }
    }

    #[cfg(target_os = "windows")]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam")
            && let Ok(val) = key.get_value::<String, _>("SteamPath")
        {
            let pb = PathBuf::from(val.replace('/', r"\"));
            if pb.is_dir() {
                return Some(pb);
            }
        }
        if let Ok(key) =
            RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\WOW6432Node\Valve\Steam")
            && let Ok(val) = key.get_value::<String, _>("InstallPath")
        {
            let pb = PathBuf::from(val);
            if pb.is_dir() {
                return Some(pb);
            }
        }
        let fallback = PathBuf::from(r"C:\Program Files (x86)\Steam");
        if fallback.is_dir() {
            return Some(fallback);
        }
        None
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = dirs::home_dir() {
            for rel in [".local/share/Steam", ".steam/steam"] {
                let candidate = home.join(rel);
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

/// Reads the currently running Steam AppID from `HKCU\Software\Valve\Steam\RunningAppID` on Windows.
#[must_use]
pub fn detect_running_app_id() -> Option<u32> {
    #[cfg(target_os = "windows")]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;

        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Valve\Steam")
            .ok()?;
        let val: u32 = key.get_value("RunningAppID").ok()?;
        (val > 0).then_some(val)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Queries free/total capacity for each unique volume backing `roots`.
#[must_use]
pub fn query_library_disks(roots: &[PathBuf]) -> Vec<DiskSpaceInfo> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

        let mut disks = Vec::new();
        let mut seen_labels = HashSet::new();

        for root in roots {
            let s = root.to_string_lossy();
            let Some(drive_prefix) = extract_windows_drive_root(&s) else {
                continue;
            };
            let label = drive_prefix.trim_end_matches('\\').to_owned();
            if !seen_labels.insert(label.to_ascii_uppercase()) {
                continue;
            }
            let wide: Vec<u16> = drive_prefix
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut free_avail = 0u64;
            let mut total_bytes = 0u64;
            let mut total_free = 0u64;
            // SAFETY: wide is a valid null-terminated UTF-16 drive root string and all output pointers are valid.
            let ok = unsafe {
                GetDiskFreeSpaceExW(
                    wide.as_ptr(),
                    &mut free_avail,
                    &mut total_bytes,
                    &mut total_free,
                )
            };
            if ok != 0 && total_bytes > 0 {
                disks.push(DiskSpaceInfo {
                    label,
                    free_bytes: free_avail,
                    total_bytes,
                });
            }
        }
        disks
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = roots;
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn extract_windows_drive_root(path_str: &str) -> Option<String> {
    let normalized = path_str.replace('/', r"\");
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let letter = (bytes[0] as char).to_ascii_uppercase();
        Some(format!(r"{letter}:\"))
    } else {
        None
    }
}

/// Scans `userdata/<account32>/760/remote/*/screenshots/` (skipping `thumbnails/`)
/// sorted newest-first by modification time.
#[must_use]
pub fn scan_recent_screenshots(
    steam_root: &Path,
    steam_id64: Option<u64>,
    limit: usize,
) -> (Vec<SteamScreenshot>, Option<PathBuf>) {
    let userdata = steam_root.join("userdata");
    if !userdata.is_dir() || limit == 0 {
        return (Vec::new(), None);
    }

    // Never fall back to another account's screenshots.
    let Some(account) = steam_id64.and_then(|id| id.checked_sub(STEAM_ID64_ACCOUNT_BASE)) else {
        return (Vec::new(), None);
    };
    let account_dirs = [userdata.join(account.to_string())];

    let mut primary_dir: Option<PathBuf> = None;
    let mut shots = Vec::new();

    for acct in account_dirs {
        let remote_dir = acct.join("760").join("remote");
        if !remote_dir.is_dir() {
            continue;
        }
        if primary_dir.is_none() {
            primary_dir = Some(remote_dir.clone());
        }
        for app_dir in list_subdirectories(&remote_dir) {
            let Some(app_id) = app_dir
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|&id| id > 0)
            else {
                continue;
            };
            let shots_dir = app_dir.join("screenshots");
            if !shots_dir.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&shots_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                    continue;
                }
                let modified_utc = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                shots.push(SteamScreenshot {
                    app_id,
                    path,
                    modified_utc,
                });
            }
        }
    }

    shots.sort_by(|a, b| {
        b.modified_utc
            .cmp(&a.modified_utc)
            .then_with(|| b.path.cmp(&a.path))
    });
    shots.truncate(limit);
    shots.shrink_to_fit();
    (shots, primary_dir)
}

fn list_subdirectories(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// Scans the local Steam installation, all library folders, active downloads, disk capacities,
/// recent screenshots, and currently running AppID without failing on missing files.
#[must_use]
pub fn scan_local_steam(override_path: &str, steam_id64: Option<u64>) -> LocalSteamState {
    scan_with_options(
        override_path,
        steam_id64,
        true,
        &mut ManifestCache::default(),
    )
}
pub(crate) type ManifestCache = HashMap<
    PathBuf,
    (
        std::time::SystemTime,
        InstalledGame,
        Option<ActiveSteamDownload>,
    ),
>;

pub(crate) fn scan_with_options(
    override_path: &str,
    steam_id64: Option<u64>,
    screenshots: bool,
    cache: &mut ManifestCache,
) -> LocalSteamState {
    let running_app_id = detect_running_app_id();
    let Some(steam_root) = detect_steam_root(override_path) else {
        return LocalSteamState {
            running_app_id,
            ..Default::default()
        };
    };

    let vdf_path = steam_root.join("steamapps").join("libraryfolders.vdf");
    let library_roots = fs::read_to_string(&vdf_path).map_or_else(
        |_| vec![steam_root.clone()],
        |raw| parse_library_folders_vdf(&raw, &steam_root),
    );

    let mut previous = std::mem::take(cache);
    let mut installed_games: HashMap<u32, InstalledGame> = HashMap::new();
    let mut active_downloads: Vec<ActiveSteamDownload> = Vec::new();

    for lib in &library_roots {
        let steamapps = lib.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !file_name.starts_with("appmanifest_") || !file_name.ends_with(".acf") {
                continue;
            }
            let modified = entry.metadata().and_then(|m| m.modified()).ok();
            if let Some((stamp, game, dl)) = previous.remove(&path)
                && Some(stamp) == modified
            {
                installed_games.insert(game.app_id, game.clone());
                active_downloads.extend(dl.clone());
                cache.insert(path, (stamp, game, dl));
                continue;
            }
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            if let Some((game, maybe_dl)) = parse_app_manifest_acf(&raw, lib) {
                if let Some(stamp) = modified {
                    cache.insert(path, (stamp, game.clone(), maybe_dl.clone()));
                }
                if let Some(dl) = maybe_dl {
                    active_downloads.push(dl);
                }
                installed_games.insert(game.app_id, game);
            }
        }
    }

    active_downloads.sort_by(|a, b| {
        a.paused
            .cmp(&b.paused)
            .then_with(|| {
                b.progress_ratio()
                    .partial_cmp(&a.progress_ratio())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.app_id.cmp(&b.app_id))
    });

    let disks = query_library_disks(&library_roots);
    let (recent_screenshots, screenshots_dir) = if screenshots {
        scan_recent_screenshots(&steam_root, steam_id64, DEFAULT_SCREENSHOT_LIMIT)
    } else {
        (Vec::new(), None)
    };

    LocalSteamState {
        steam_root: Some(steam_root),
        library_roots,
        installed_games,
        active_downloads,
        disks,
        recent_screenshots,
        screenshots_dir,
        running_app_id,
    }
}

/// Deterministically selects a random game from locally installed games (falling back to
/// `owned` library games when no local installation is detected, e.g., Demo Mode / Linux).
#[must_use]
pub fn pick_random_installed_game(
    installed: &HashMap<u32, InstalledGame>,
    owned: &[OwnedGameSummary],
    exclude_app_id: Option<u32>,
    seed: u64,
) -> Option<(u32, String)> {
    let mut candidates: Vec<(u32, String)> = if !installed.is_empty() {
        installed
            .values()
            .map(|g| (g.app_id, g.name.clone()))
            .collect()
    } else {
        owned.iter().map(|g| (g.app_id, g.name.clone())).collect()
    };

    if candidates.is_empty() {
        return None;
    }

    candidates.sort_by_key(|(id, _)| *id);
    if candidates.len() > 1
        && let Some(excluded) = exclude_app_id
    {
        candidates.retain(|(id, _)| *id != excluded);
    }

    // Simple SplitMix64 mixing so sequential ticks produce well-distributed picks.
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let idx = (z as usize) % candidates.len();
    candidates.into_iter().nth(idx)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn parses_modern_and_legacy_library_folders_vdf() {
        let modern = r#"
        "libraryfolders"
        {
            "0"
            {
                "path"      "C:\\Program Files (x86)\\Steam"
                "label"     ""
            }
            "1"
            {
                "path"      "D:\\SteamLibrary"
                "totalsize" "1000000"
            }
            // comment line
            "2" "E:\\Games\\Steam"
        }
        "#;

        let default_root = Path::new(r"C:\Program Files (x86)\Steam");
        let roots = parse_library_folders_vdf(modern, default_root);
        assert_eq!(roots.len(), 3);
        assert_eq!(roots[0], PathBuf::from(r"C:\Program Files (x86)\Steam"));
        assert_eq!(roots[1], PathBuf::from(r"D:\SteamLibrary"));
        assert_eq!(roots[2], PathBuf::from(r"E:\Games\Steam"));
    }

    #[test]
    fn parses_installed_game_and_active_download_from_acf() {
        let active_acf = r#"
        "AppState"
        {
            "appid"             "1145350"
            "name"              "Hades II"
            "StateFlags"        "1026"
            "installdir"        "Hades II"
            "LastUpdated"       "1798000000"
            "SizeOnDisk"        "10737418240"
            "BytesToDownload"   "4000000000"
            "BytesDownloaded"   "1000000000"
            "BytesToStage"      "8000000000"
            "BytesStaged"       "0"
        }
        "#;

        let (game, dl) = parse_app_manifest_acf(active_acf, Path::new("/steam")).unwrap();
        assert_eq!(game.app_id, 1_145_350);
        assert_eq!(game.name, "Hades II");
        assert_eq!(game.size_on_disk_bytes, 10_737_418_240);

        let dl = dl.expect("should detect active download");
        assert!((dl.progress_ratio() - 0.25).abs() < 1e-5);
        assert_eq!(dl.remaining_bytes(), 3_000_000_000);
        assert!(!dl.is_staging());
        assert!(!dl.paused);

        let fully_installed_acf = r#"
        "AppState"
        {
            "appid"             "730"
            "name"              "Counter-Strike 2"
            "StateFlags"        "4"
            "installdir"        "Counter-Strike Global Offensive"
            "SizeOnDisk"        "38000000000"
            "BytesToDownload"   "0"
            "BytesDownloaded"   "0"
        }
        "#;
        let (cs2, cs2_dl) =
            parse_app_manifest_acf(fully_installed_acf, Path::new("/steam")).unwrap();
        assert_eq!(cs2.app_id, 730);
        assert!(cs2_dl.is_none());
    }

    #[test]
    fn scans_local_steam_manifests_and_screenshots_skipping_thumbnails() {
        let dir = TempDir::new().unwrap();
        let steam_root = dir.path();
        let steamapps = steam_root.join("steamapps");
        fs::create_dir_all(&steamapps).unwrap();
        fs::write(
            steamapps.join("appmanifest_1145350.acf"),
            r#"
            "AppState" {
                "appid" "1145350"
                "name" "Hades II"
                "StateFlags" "4"
                "installdir" "Hades II"
            }
            "#,
        )
        .unwrap();

        let sid = STEAM_ID64_ACCOUNT_BASE + 12345;
        let shots_dir = steam_root.join("userdata/12345/760/remote/1145350/screenshots");
        let thumbs_dir = shots_dir.join("thumbnails");
        fs::create_dir_all(&thumbs_dir).unwrap();
        fs::write(shots_dir.join("20261230_1.png"), b"png1").unwrap();
        fs::write(shots_dir.join("20261230_2.jpg"), b"jpg2").unwrap();
        fs::write(thumbs_dir.join("20261230_1.png"), b"thumb").unwrap();

        let state = scan_local_steam(&steam_root.to_string_lossy(), Some(sid));
        assert_eq!(state.installed_games.len(), 1);
        assert!(state.installed_games.contains_key(&1_145_350));
        assert_eq!(state.recent_screenshots.len(), 2);
        assert!(
            scan_recent_screenshots(steam_root, Some(sid + 1), 4)
                .0
                .is_empty()
        );
        assert!(scan_recent_screenshots(steam_root, None, 4).0.is_empty());
        assert!(
            scan_with_options(
                &steam_root.to_string_lossy(),
                Some(sid),
                false,
                &mut ManifestCache::default()
            )
            .recent_screenshots
            .is_empty()
        );
        assert!(
            state
                .recent_screenshots
                .iter()
                .all(|s| !s.path.to_string_lossy().contains("thumbnails"))
        );
        assert!(state.screenshots_dir.is_some());
    }

    #[test]
    fn random_game_picker_respects_installed_and_exclude() {
        let mut installed = HashMap::new();
        installed.insert(
            730,
            InstalledGame {
                app_id: 730,
                name: "CS2".to_owned(),
                install_dir: PathBuf::new(),
                size_on_disk_bytes: 0,
                last_updated_utc: 0,
                state_flags: 4,
            },
        );
        installed.insert(
            1_145_350,
            InstalledGame {
                app_id: 1_145_350,
                name: "Hades II".to_owned(),
                install_dir: PathBuf::new(),
                size_on_disk_bytes: 0,
                last_updated_utc: 0,
                state_flags: 4,
            },
        );

        let pick = pick_random_installed_game(&installed, &[], Some(730), 42).unwrap();
        assert_eq!(pick.0, 1_145_350);

        let owned = vec![OwnedGameSummary {
            app_id: 620,
            name: "Portal 2".to_owned(),
            playtime_forever_mins: 100,
            playtime_2weeks_mins: 0,
        }];
        let fallback = pick_random_installed_game(&HashMap::new(), &owned, None, 7).unwrap();
        assert_eq!(fallback, (620, "Portal 2".to_owned()));
    }
}
