use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{copy, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tauri::AppHandle;
use zip::ZipArchive;

const DEFAULT_GAME_PATH: &str = r"X:\SteamLibrary\steamapps\common\SpiritVale";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub game_path: String,
    #[serde(default = "default_catalog_url")]
    pub catalog_url: String,
    #[serde(default)]
    pub library_path: String,
    #[serde(default)]
    pub onboarding_complete: bool,
    /// Stable id of the last announcement the user acknowledged.
    #[serde(default)]
    pub acknowledged_announcement_id: String,
    /// Preferred Npcap adapter label (description) or name; empty = auto.
    #[serde(default)]
    pub preferred_capture_device: String,
    /// Last known local character display name (C# registry LocalCharacterName).
    #[serde(default)]
    pub local_character_name: String,
    #[serde(default)]
    pub local_class_name: String,
    #[serde(default)]
    pub local_archetype_id: Option<i32>,
    /// Nearby/local players remembered across map changes and launches.
    #[serde(default)]
    pub known_actors: Vec<CachedActor>,
    #[serde(default)]
    pub hotkeys: crate::hotkeys::HotkeyBindings,
    /// Close / X minimizes the manager instead of quitting. Default on.
    #[serde(default = "default_close_to_taskbar")]
    pub close_to_taskbar: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CachedActor {
    #[serde(default)]
    pub actor_id: Option<i32>,
    pub name: String,
    #[serde(default)]
    pub class_name: Option<String>,
    #[serde(default)]
    pub archetype_id: Option<i32>,
}

pub fn default_catalog_url() -> String {
    "https://www.spiritvalemods.com".to_string()
}

fn default_close_to_taskbar() -> bool {
    true
}

pub fn catalog_website_url() -> String {
    "https://spiritvalemods.com".to_string()
}

fn normalize_catalog_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("https://spiritvale-mods.vercel.app")
        || trimmed.eq_ignore_ascii_case("https://spiritvalemods.com")
    {
        return default_catalog_url();
    }
    trimmed.to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_path: detect_game_path().unwrap_or_default(),
            catalog_url: default_catalog_url(),
            library_path: String::new(),
            onboarding_complete: false,
            acknowledged_announcement_id: String::new(),
            preferred_capture_device: String::new(),
            local_character_name: String::new(),
            local_class_name: String::new(),
            local_archetype_id: None,
            known_actors: Vec::new(),
            hotkeys: crate::hotkeys::HotkeyBindings::default(),
            close_to_taskbar: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRecord {
    pub id: String,
    pub name: String,
    pub zip_file: String,
    pub installed_at: DateTime<Utc>,
    pub installed_paths: Vec<String>,
    pub install_root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    pub mods: Vec<InstalledRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModInfo {
    pub id: String,
    pub name: String,
    pub zip_file: String,
    pub zip_path: String,
    pub size_bytes: u64,
    pub installed: bool,
    pub installed_at: Option<DateTime<Utc>>,
    pub installed_paths: Vec<String>,
    #[serde(default)]
    pub catalog_id: Option<String>,
    #[serde(default)]
    pub catalog_name: Option<String>,
    #[serde(default)]
    pub catalog_version: Option<String>,
    #[serde(default)]
    pub catalog_update_available: bool,
    #[serde(default)]
    pub nexus_linked: bool,
    #[serde(default)]
    pub nexus_mod_id: Option<u64>,
    #[serde(default)]
    pub nexus_url: Option<String>,
    #[serde(default)]
    pub nexus_name: Option<String>,
    #[serde(default)]
    pub nexus_version: Option<String>,
    #[serde(default)]
    pub nexus_update_available: bool,
    /// Overlay HUD hidden while the plugin stays enabled.
    #[serde(default)]
    pub hud_hidden: bool,
}

pub fn app_data_dir(_app: &AppHandle) -> Result<PathBuf, String> {
    if let Ok(override_path) = std::env::var("SPIRITVALE_PM_APPDATA") {
        let path = PathBuf::from(override_path);
        fs::create_dir_all(&path)
            .map_err(|e| format!("Failed to create SPIRITVALE_PM_APPDATA dir: {e}"))?;
        return Ok(path);
    }
    let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA is not set".to_string())?;
    let path = PathBuf::from(appdata).join("SpiritValePluginManager");
    fs::create_dir_all(&path).map_err(|e| format!("Failed to create app data dir: {e}"))?;
    Ok(path)
}

pub fn default_mods_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("library"))
}

pub fn plugins_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("plugins"))
}

pub fn logs_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("logs"))
}

pub fn mods_dir(app: &AppHandle) -> Result<PathBuf, String> {
    resolved_mods_dir(app, &load_settings(app)?)
}

fn resolved_mods_dir(app: &AppHandle, settings: &Settings) -> Result<PathBuf, String> {
    let custom = settings.library_path.trim();
    if custom.is_empty() {
        default_mods_dir(app)
    } else {
        Ok(PathBuf::from(custom))
    }
}

fn dirs_equal(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(left), Ok(right)) => left == right,
        _ => a == b,
    }
}

fn invalid_library_nest(old: &Path, new: &Path) -> bool {
    let Ok(old_c) = fs::canonicalize(old) else {
        return false;
    };
    let Ok(new_c) = fs::canonicalize(new) else {
        return false;
    };
    if old_c == new_c {
        return false;
    }
    new_c.starts_with(&old_c) || old_c.starts_with(&new_c)
}

fn is_zip_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("zip"))
        .unwrap_or(false)
}

pub fn set_library_path(
    app: &AppHandle,
    path: String,
    move_files: bool,
) -> Result<Settings, String> {
    let mut settings = load_settings(app)?;
    let old_dir = resolved_mods_dir(app, &settings)?;
    let default_dir = default_mods_dir(app)?;
    let trimmed = path.trim();
    let new_dir = if trimmed.is_empty() {
        default_dir.clone()
    } else {
        PathBuf::from(trimmed)
    };

    fs::create_dir_all(&new_dir).map_err(|e| format!("Could not create library folder: {e}"))?;

    if invalid_library_nest(&old_dir, &new_dir) {
        return Err(
            "The new library folder cannot be inside the current one, or the other way around."
                .into(),
        );
    }

    if move_files && old_dir.exists() && !dirs_equal(&old_dir, &new_dir) {
        for entry in fs::read_dir(&old_dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let source = entry.path();
            if !is_zip_file(&source) {
                continue;
            }
            let dest = new_dir.join(entry.file_name());
            if !dest.exists() {
                fs::copy(&source, &dest)
                    .map_err(|e| format!("Failed to copy {}: {e}", source.display()))?;
            }
            fs::remove_file(&source)
                .map_err(|e| format!("Failed to remove {}: {e}", source.display()))?;
        }
    }

    settings.library_path = if dirs_equal(&new_dir, &default_dir) {
        String::new()
    } else {
        new_dir.to_string_lossy().into_owned()
    };
    save_settings(app, settings)
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("settings.json"))
}

fn overlay_layouts_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("overlay-layouts.json"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayLayout {
    pub x: f64,
    pub y: f64,
}

fn load_overlay_layouts(app: &AppHandle) -> HashMap<String, OverlayLayout> {
    let Ok(path) = overlay_layouts_path(app) else {
        return HashMap::new();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn load_overlay_layout(app: &AppHandle, plugin_id: &str) -> Option<OverlayLayout> {
    load_overlay_layouts(app).remove(plugin_id)
}

pub fn save_overlay_layout(app: &AppHandle, plugin_id: &str, layout: OverlayLayout) {
    let Ok(path) = overlay_layouts_path(app) else {
        return;
    };
    let mut layouts = load_overlay_layouts(app);
    layouts.insert(plugin_id.to_string(), layout);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&layouts) {
        let _ = fs::write(path, text);
    }
}

pub fn clear_overlay_layouts(app: &AppHandle) {
    let Ok(path) = overlay_layouts_path(app) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, "{}");
}

fn overlay_hidden_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("overlay-hidden.json"))
}

static HIDDEN_HUDS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn hidden_hud_set() -> std::sync::MutexGuard<'static, Option<HashSet<String>>> {
    let mut guard = HIDDEN_HUDS.lock().expect("hidden huds");
    if guard.is_none() {
        *guard = Some(HashSet::new());
    }
    guard
}

pub fn hydrate_hidden_huds(app: &AppHandle) {
    let set = load_hidden_huds_disk(app);
    *hidden_hud_set() = Some(set);
}

fn load_hidden_huds_disk(app: &AppHandle) -> HashSet<String> {
    let Ok(path) = overlay_hidden_path(app) else {
        return HashSet::new();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return HashSet::new();
    };
    serde_json::from_str::<Vec<String>>(&text)
        .unwrap_or_default()
        .into_iter()
        .filter(|id| !id.trim().is_empty())
        .collect()
}

fn persist_hidden_huds(app: &AppHandle) {
    let Ok(path) = overlay_hidden_path(app) else {
        return;
    };
    let ids: Vec<String> = hidden_hud_set()
        .as_ref()
        .map(|s| {
            let mut v: Vec<String> = s.iter().cloned().collect();
            v.sort();
            v
        })
        .unwrap_or_default();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&ids) {
        let _ = fs::write(path, text);
    }
}

pub fn hud_is_hidden(id: &str) -> bool {
    hidden_hud_set()
        .as_ref()
        .map(|s| s.contains(id))
        .unwrap_or(false)
}

pub fn set_hud_hidden(app: &AppHandle, id: &str, hidden: bool) {
    let key = id.trim();
    if key.is_empty() {
        return;
    }
    {
        let mut guard = hidden_hud_set();
        let set = guard.as_mut().expect("hidden huds");
        if hidden {
            set.insert(key.to_string());
        } else {
            set.remove(key);
        }
    }
    persist_hidden_huds(app);
}

pub fn close_minimizes_to_taskbar(app: &AppHandle) -> bool {
    load_settings(app)
        .map(|s| s.close_to_taskbar)
        .unwrap_or(true)
}

fn registry_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app_data_dir(app)?.join("registry.json"))
}

pub fn ensure_dirs(app: &AppHandle) -> Result<(), String> {
    let data = app_data_dir(app)?;
    fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    fs::create_dir_all(mods_dir(app)?).map_err(|e| e.to_string())?;
    fs::create_dir_all(plugins_dir(app)?).map_err(|e| e.to_string())?;
    fs::create_dir_all(logs_dir(app)?).map_err(|e| e.to_string())?;
    if !settings_path(app)?.exists() {
        save_settings(app, Settings::default())?;
    }
    if !registry_path(app)?.exists() {
        save_registry(app, &Registry::default())?;
    }
    hydrate_hidden_huds(app);
    Ok(())
}

pub fn detect_game_path() -> Option<String> {
    let candidates = [
        DEFAULT_GAME_PATH.to_string(),
        r"C:\Program Files (x86)\Steam\steamapps\common\SpiritVale".to_string(),
        r"C:\Program Files\Steam\steamapps\common\SpiritVale".to_string(),
        r"D:\SteamLibrary\steamapps\common\SpiritVale".to_string(),
        r"E:\SteamLibrary\steamapps\common\SpiritVale".to_string(),
    ];

    candidates.into_iter().find(|p| {
        let path = Path::new(p);
        path.join("SpiritVale.exe").is_file()
    })
}

pub fn is_game_running() -> bool {
    is_process_running("SpiritVale.exe")
}

fn is_process_running(exe_name: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        return windows_process_running(exe_name);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let output = std::process::Command::new("pgrep")
            .args(["-x", exe_name.trim_end_matches(".exe")])
            .output();
        matches!(output, Ok(o) if !o.stdout.is_empty())
    }
}

#[cfg(target_os = "windows")]
fn windows_process_running(exe_name: &str) -> bool {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let target = exe_name.to_ascii_lowercase();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }

        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

        let mut found = false;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                if name == target {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snap);
        found
    }
}

pub(crate) fn ensure_game_not_running() -> Result<(), String> {
    // Overlay web packs install into AppData; game may stay open.
    Ok(())
}

const DEFAULT_STEAM_APP_ID: &str = "3767850";

pub fn launch_game(app: &AppHandle) -> Result<(), String> {
    if is_game_running() {
        return Err("SpiritVale is already running.".into());
    }

    let settings = load_settings(app)?;
    let game = validate_game_path(&settings)?;
    let app_id = resolve_steam_app_id(&game).unwrap_or_else(|| DEFAULT_STEAM_APP_ID.to_string());

    // Prefer Steam's own launcher so DRM / overlay / cloud auth work.
    if let Some(steam_exe) = resolve_steam_exe(&game) {
        std::process::Command::new(&steam_exe)
            .args(["-applaunch", &app_id])
            .spawn()
            .map_err(|e| format!("Failed to launch via Steam: {e}"))?;
        return Ok(());
    }

    launch_via_steam_uri(&app_id)
}

fn resolve_steam_app_id(game_root: &Path) -> Option<String> {
    let steamapps = game_root.parent()?.parent()?; // .../steamapps/common/Game -> .../steamapps
    if !steamapps
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case("steamapps"))
        .unwrap_or(false)
    {
        return None;
    }

    let install_dir = game_root.file_name()?.to_string_lossy().to_string();
    let entries = fs::read_dir(steamapps).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name()?.to_string_lossy();
        if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
            continue;
        }
        let text = fs::read_to_string(&path).ok()?;
        if !text.contains(&format!("\"installdir\"\t\t\"{install_dir}\""))
            && !text.contains(&format!("\"installdir\"\t\t\"{}\"", install_dir.to_lowercase()))
        {
            // Also accept looser match on installdir line
            let has_install = text.lines().any(|line| {
                let lower = line.to_ascii_lowercase();
                lower.contains("\"installdir\"") && lower.contains(&install_dir.to_ascii_lowercase())
            });
            if !has_install {
                continue;
            }
        }

        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("\"appid\"") {
                let id = rest
                    .trim()
                    .trim_matches('"')
                    .trim()
                    .trim_matches('"')
                    .to_string();
                if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn resolve_steam_exe(game_root: &Path) -> Option<PathBuf> {
    if let Some(steamapps) = game_root.parent().and_then(|p| p.parent()) {
        if let Ok(entries) = fs::read_dir(steamapps) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                    continue;
                }
                if let Ok(text) = fs::read_to_string(&path) {
                    for line in text.lines() {
                        let trimmed = line.trim();
                        if let Some(rest) = trimmed.strip_prefix("\"LauncherPath\"") {
                            let launcher = rest
                                .trim()
                                .trim_matches('"')
                                .trim()
                                .trim_matches('"')
                                .to_string();
                            let launcher_path = PathBuf::from(&launcher);
                            if launcher_path.is_file() {
                                return Some(launcher_path);
                            }
                        }
                    }
                }
            }
        }
    }

    let candidates = [
        r"C:\Program Files (x86)\Steam\steam.exe",
        r"C:\Program Files\Steam\steam.exe",
        r"E:\Steam\steam.exe",
        r"D:\Steam\steam.exe",
    ];
    candidates
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

fn launch_via_steam_uri(app_id: &str) -> Result<(), String> {
    let uri = format!("steam://rungameid/{app_id}");

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &uri])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to open Steam URI ({uri}): {e}"))?;
        return Ok(());
    }

    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("xdg-open")
            .arg(&uri)
            .spawn()
            .map_err(|e| format!("Failed to open Steam URI ({uri}): {e}"))?;
        Ok(())
    }
}

pub fn load_settings(app: &AppHandle) -> Result<Settings, String> {
    let path = settings_path(app)?;
    if !path.exists() {
        return Ok(Settings::default());
    }
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut settings: Settings = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let previous_catalog_url = settings.catalog_url.clone();
    settings.catalog_url = normalize_catalog_url(&settings.catalog_url);
    let mut persist = previous_catalog_url != settings.catalog_url;
    if !text.contains("onboardingComplete") {
        settings.onboarding_complete = !settings.game_path.trim().is_empty();
        persist = true;
    }
    if persist {
        let _ = save_settings(app, settings.clone());
    }
    Ok(settings)
}

pub fn save_settings(app: &AppHandle, mut settings: Settings) -> Result<Settings, String> {
    let path = settings_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if settings.local_character_name.trim().is_empty() {
        if let Ok(existing) = fs::read_to_string(&path) {
            if let Ok(prev) = serde_json::from_str::<Settings>(&existing) {
                if !prev.local_character_name.trim().is_empty() {
                    settings.local_character_name = prev.local_character_name;
                }
            }
        }
    }
    if settings.local_class_name.trim().is_empty() {
        if let Ok(existing) = fs::read_to_string(&path) {
            if let Ok(prev) = serde_json::from_str::<Settings>(&existing) {
                if !prev.local_class_name.trim().is_empty() {
                    settings.local_class_name = prev.local_class_name;
                }
                if settings.local_archetype_id.is_none() {
                    settings.local_archetype_id = prev.local_archetype_id;
                }
                if settings.known_actors.is_empty() && !prev.known_actors.is_empty() {
                    settings.known_actors = prev.known_actors;
                }
            }
        }
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(settings)
}

fn load_registry(app: &AppHandle) -> Result<Registry, String> {
    let path = registry_path(app)?;
    if !path.exists() {
        return Ok(Registry::default());
    }
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn save_registry(app: &AppHandle, registry: &Registry) -> Result<(), String> {
    let path = registry_path(app)?;
    let text = serde_json::to_string_pretty(registry).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

fn display_name_from_zip(file_name: &str) -> String {
    Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
        .replace(['_', '-'], " ")
        .split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn list_mods(app: &AppHandle) -> Result<Vec<ModInfo>, String> {
    let dir = mods_dir(app)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let registry = load_registry(app)?;

    let mut mods = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .and_then(|x| x.to_str())
                .map(|x| x.eq_ignore_ascii_case("zip"))
                .unwrap_or(false)
        })
        .collect();

    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let zip_file = entry.file_name().to_string_lossy().to_string();
        let id = slugify(
            Path::new(&zip_file)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&zip_file),
        );
        let meta = entry.metadata().map_err(|e| e.to_string())?;
        let record = registry.mods.iter().find(|m| m.id == id || m.zip_file == zip_file);

        mods.push(ModInfo {
            id: id.clone(),
            name: record
                .map(|r| r.name.clone())
                .unwrap_or_else(|| display_name_from_zip(&zip_file)),
            zip_file,
            zip_path: path.to_string_lossy().to_string(),
            size_bytes: meta.len(),
            installed: record.is_some(),
            installed_at: record.map(|r| r.installed_at),
            installed_paths: record.map(|r| r.installed_paths.clone()).unwrap_or_default(),
            catalog_id: None,
            catalog_name: None,
            catalog_version: None,
            catalog_update_available: false,
            nexus_linked: false,
            nexus_mod_id: None,
            nexus_url: None,
            nexus_name: None,
            nexus_version: None,
            nexus_update_available: false,
            hud_hidden: hud_is_hidden(&id),
        });
    }

    crate::catalog::enrich_mod_info(app, &mut mods)?;
    Ok(mods)
}

pub fn import_mod(app: &AppHandle, source: &str) -> Result<ModInfo, String> {
    let source_path = PathBuf::from(source);
    if !source_path.is_file() {
        return Err("Selected path is not a file".into());
    }
    let ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if !ext.eq_ignore_ascii_case("zip") {
        return Err("Only .zip mod archives are supported".into());
    }

    let file_name = source_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Invalid file name".to_string())?
        .to_string();

    let dest_dir = mods_dir(app)?;
    fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
    let dest = dest_dir.join(&file_name);

    if dest.exists() {
        return Err(format!("A mod named '{file_name}' is already in the library"));
    }

    fs::copy(&source_path, &dest).map_err(|e| format!("Failed to copy zip: {e}"))?;

    list_mods(app)?
        .into_iter()
        .find(|m| m.zip_file == file_name)
        .ok_or_else(|| "Imported mod not found after copy".into())
}

pub fn remove_mod(app: &AppHandle, id: &str) -> Result<(), String> {
    let mods = list_mods(app)?;
    let mod_info = mods
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Mod '{id}' not found"))?;

    if mod_info.installed {
        uninstall_mod(app, id)?;
    }

    fs::remove_file(&mod_info.zip_path).map_err(|e| format!("Failed to delete zip: {e}"))?;
    Ok(())
}

fn validate_game_path(settings: &Settings) -> Result<PathBuf, String> {
    let game = PathBuf::from(&settings.game_path);
    if settings.game_path.trim().is_empty() {
        return Err("Set the SpiritVale game path in Settings first".into());
    }
    if !game.join("SpiritVale.exe").is_file() {
        return Err(format!(
            "SpiritVale.exe not found at '{}'. Check your game path.",
            game.display()
        ));
    }
    Ok(game)
}

fn normalize_zip_entry(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(name.replace('\\', "/"));
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    if path
        .components()
        .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
    {
        return None;
    }
    Some(path)
}

fn strip_prefix_component(path: &Path, name: &str) -> Option<PathBuf> {
    let mut comps = path.components();
    match comps.next() {
        Some(Component::Normal(first)) if first.to_string_lossy().eq_ignore_ascii_case(name) => {
            let rest: PathBuf = comps.collect();
            if rest.as_os_str().is_empty() {
                None
            } else {
                Some(rest)
            }
        }
        _ => None,
    }
}

/// Resolve zip entry into a path under the plugin install folder.
/// Accepts `{id}/...`, `Plugins/{id}/...`, or loose files; ignores BepInEx/.
fn resolve_web_pack_relative(rel: &Path, folder: &str) -> Option<PathBuf> {
    let first = rel
        .components()
        .next()
        .and_then(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_string()),
            _ => None,
        })
        .unwrap_or_default();

    if first.eq_ignore_ascii_case("BepInEx") {
        return None;
    }

    if first.eq_ignore_ascii_case("Plugins") {
        if let Some(rest) = strip_prefix_component(rel, "Plugins") {
            if let Some(inner) = strip_prefix_component(&rest, folder) {
                return Some(inner);
            }
            // Plugins/<files> without id folder
            return Some(rest);
        }
        return None;
    }

    if let Some(rest) = strip_prefix_component(rel, folder) {
        return Some(rest);
    }

    Some(rel.to_path_buf())
}

fn extract_zip(
    zip_path: &Path,
    plugins_root: &Path,
    folder: &str,
) -> Result<(String, Vec<String>), String> {
    let dest_root = plugins_root.join(folder);
    if dest_root.exists() {
        fs::remove_dir_all(&dest_root).map_err(|e| format!("Failed to clear plugin folder: {e}"))?;
    }
    fs::create_dir_all(&dest_root).map_err(|e| e.to_string())?;

    let file = File::open(zip_path).map_err(|e| format!("Failed to open zip: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Invalid zip: {e}"))?;

    let mut installed_paths = Vec::new();

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }

        let raw_name = entry.name().to_string();
        let Some(rel) = normalize_zip_entry(&raw_name) else {
            continue;
        };

        let Some(inner) = resolve_web_pack_relative(&rel, folder) else {
            continue;
        };
        if inner.as_os_str().is_empty() {
            continue;
        }

        let out_path = dest_root.join(&inner);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        let mut outfile = File::create(&out_path).map_err(|e| e.to_string())?;
        copy(&mut entry, &mut outfile).map_err(|e| e.to_string())?;

        let relative = out_path
            .strip_prefix(plugins_root)
            .unwrap_or(&out_path)
            .to_string_lossy()
            .replace('\\', "/");
        installed_paths.push(relative);
    }

    installed_paths.sort();
    installed_paths.dedup();

    let has_manifest = dest_root.join("manifest.json").is_file();
    if !has_manifest {
        let _ = fs::remove_dir_all(&dest_root);
        return Err(
            "Zip is not a web plugin pack (missing manifest.json). Expected overlay HUD packs."
                .into(),
        );
    }

    Ok((format!("plugins/{folder}"), installed_paths))
}

pub(crate) fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Failed to hash '{}': {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn replace_mod_zip(app: &AppHandle, id: &str, source: &Path) -> Result<ModInfo, String> {
    ensure_game_not_running()?;
    let mods = list_mods(app)?;
    let mod_info = mods
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Mod '{id}' not found in library"))?;
    let was_installed = mod_info.installed;
    if was_installed {
        ensure_game_not_running()?;
        uninstall_mod(app, id)?;
    }

    let dest = PathBuf::from(&mod_info.zip_path);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::copy(source, &dest).map_err(|e| format!("Failed to replace library zip: {e}"))?;

    if was_installed {
        install_mod(app, id)
    } else {
        list_mods(app)?
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| "Mod missing after zip replace".into())
    }
}

pub fn install_mod(app: &AppHandle, id: &str) -> Result<ModInfo, String> {
    ensure_game_not_running()?;
    let plugins_root = plugins_dir(app)?;

    let mods = list_mods(app)?;
    let mod_info = mods
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Plugin '{id}' not found in library"))?;

    if mod_info.installed {
        return Err("Plugin is already enabled. Disable it first to reinstall.".into());
    }

    let zip_path = PathBuf::from(&mod_info.zip_path);
    let (install_root, installed_paths) =
        extract_zip(&zip_path, &plugins_root, &mod_info.id)?;

    if installed_paths.is_empty() {
        return Err("Nothing was extracted from the zip".into());
    }

    let mut registry = load_registry(app)?;
    registry.mods.retain(|m| m.id != id);
    registry.mods.push(InstalledRecord {
        id: mod_info.id.clone(),
        name: mod_info.name.clone(),
        zip_file: mod_info.zip_file.clone(),
        installed_at: Utc::now(),
        installed_paths,
        install_root,
    });
    save_registry(app, &registry)?;

    list_mods(app)?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| "Plugin missing after install".into())
}

pub fn uninstall_mod(app: &AppHandle, id: &str) -> Result<ModInfo, String> {
    ensure_game_not_running()?;
    let plugins_root = plugins_dir(app)?;

    let mut registry = load_registry(app)?;
    let Some(record) = registry.mods.iter().find(|m| m.id == id).cloned() else {
        return Err(format!("Plugin '{id}' is not installed"));
    };

    let plugin_folder = plugins_root.join(id);
    if plugin_folder.is_dir() {
        let _ = fs::remove_dir_all(&plugin_folder);
    }

    // Legacy path cleanup for older installs that tracked relative paths
    let mut dirs_to_consider: Vec<PathBuf> = Vec::new();
    for rel in &record.installed_paths {
        let full = plugins_root.join(rel);
        if full.is_file() {
            let _ = fs::remove_file(&full);
            if let Some(parent) = full.parent() {
                dirs_to_consider.push(parent.to_path_buf());
            }
        } else if full.is_dir() {
            dirs_to_consider.push(full);
        }
    }

    dirs_to_consider.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for dir in dirs_to_consider {
        let plugins = plugins_root.clone();
        if dir == plugins || !dir.starts_with(&plugins) {
            continue;
        }
        let mut current = Some(dir);
        while let Some(path) = current {
            if path == plugins {
                break;
            }
            if fs::remove_dir(&path).is_ok() {
                current = path.parent().map(|p| p.to_path_buf());
            } else {
                break;
            }
        }
    }

    registry.mods.retain(|m| m.id != id);
    save_registry(app, &registry)?;

    // Return library entry (now uninstalled) if zip still exists
    if let Some(info) = list_mods(app)?.into_iter().find(|m| m.id == id) {
        return Ok(info);
    }

    Ok(ModInfo {
        id: record.id,
        name: record.name,
        zip_file: record.zip_file,
        zip_path: String::new(),
        size_bytes: 0,
        installed: false,
        installed_at: None,
        installed_paths: vec![],
        catalog_id: None,
        catalog_name: None,
        catalog_version: None,
        catalog_update_available: false,
        nexus_linked: false,
        nexus_mod_id: None,
        nexus_url: None,
        nexus_name: None,
        nexus_version: None,
        nexus_update_available: false,
        hud_hidden: hud_is_hidden(&id),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFileInfo {
    pub name: String,
    pub size_bytes: u64,
}

pub fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app_data_dir(app)?.join("config");
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create config folder: {e}"))?;
    Ok(dir)
}

fn resolve_config_file(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || Path::new(name).components().count() != 1
    {
        return Err("Invalid config file name.".into());
    }
    if !name.to_ascii_lowercase().ends_with(".cfg") {
        return Err("Only .cfg files can be edited.".into());
    }

    let dir = config_dir(app)?;
    let path = dir.join(name);
    let dir_canon = dir
        .canonicalize()
        .map_err(|e| format!("Failed to resolve config folder: {e}"))?;

    if path.exists() {
        let canon = path
            .canonicalize()
            .map_err(|e| format!("Failed to resolve config file: {e}"))?;
        if !canon.starts_with(&dir_canon) {
            return Err("Config file must stay inside the Plugin Manager config folder.".into());
        }
        return Ok(canon);
    }

    Ok(path)
}

pub fn list_config_files(app: &AppHandle) -> Result<Vec<ConfigFileInfo>, String> {
    let dir = config_dir(app)?;
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| format!("Failed to read config folder: {e}"))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };
        if !name.to_ascii_lowercase().ends_with(".cfg") {
            continue;
        }
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        files.push(ConfigFileInfo { name, size_bytes });
    }
    files.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    Ok(files)
}

fn normalize_match_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn looks_like_plugin_guid(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if value.len() < 5 || value.len() > 128 {
        return false;
    }
    if !value.contains('.') || lower.ends_with(".dll") || lower.ends_with(".cfg") {
        return false;
    }
    if value.starts_with('.') || value.ends_with('.') || value.contains("..") {
        return false;
    }
    value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
        && value.split('.').filter(|p| !p.is_empty()).count() >= 2
}

fn push_unique_ci(values: &mut Vec<String>, value: String) {
    if value.is_empty() {
        return;
    }
    if values
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(&value))
    {
        return;
    }
    values.push(value);
}

fn extract_plugin_guids(bytes: &[u8]) -> Vec<String> {
    let mut guids = Vec::new();

    let mut current = String::new();
    let flush_ascii = |current: &mut String, guids: &mut Vec<String>| {
        if looks_like_plugin_guid(current) {
            push_unique_ci(guids, current.clone());
        }
        current.clear();
    };
    for &b in bytes {
        if (b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-') && b.is_ascii() {
            current.push(b as char);
        } else {
            flush_ascii(&mut current, &mut guids);
        }
    }
    flush_ascii(&mut current, &mut guids);

    let mut i = 0;
    while i + 1 < bytes.len() {
        let mut utf16 = String::new();
        let mut j = i;
        while j + 1 < bytes.len() {
            let code = u16::from_le_bytes([bytes[j], bytes[j + 1]]);
            if code == 0 || code > 127 {
                break;
            }
            let ch = code as u8;
            if ch.is_ascii_alphanumeric() || ch == b'.' || ch == b'_' || ch == b'-' {
                utf16.push(ch as char);
                j += 2;
            } else {
                break;
            }
        }
        if looks_like_plugin_guid(&utf16) {
            push_unique_ci(&mut guids, utf16);
        }
        i += 2;
    }

    guids
}

fn collect_mod_dll_bytes(app: &AppHandle, mod_info: &ModInfo) -> Result<(Vec<String>, Vec<Vec<u8>>), String> {
    let mut stems = Vec::new();
    let mut dll_bytes = Vec::new();
    let settings = load_settings(app)?;
    let game = PathBuf::from(&settings.game_path);

    for rel in &mod_info.installed_paths {
        let lower = rel.to_ascii_lowercase();
        if !lower.ends_with(".dll") {
            continue;
        }
        if let Some(stem) = Path::new(rel).file_stem().and_then(|s| s.to_str()) {
            push_unique_ci(&mut stems, stem.to_string());
        }
        let path = {
            let mut path = game.clone();
            for part in rel.split(['/', '\\']) {
                if !part.is_empty() {
                    path.push(part);
                }
            }
            path
        };
        if let Ok(bytes) = fs::read(&path) {
            dll_bytes.push(bytes);
        }
    }

    if dll_bytes.is_empty() && !mod_info.zip_path.is_empty() {
        let file = File::open(&mod_info.zip_path)
            .map_err(|e| format!("Failed to open mod zip: {e}"))?;
        let mut archive = ZipArchive::new(file).map_err(|e| format!("Invalid mod zip: {e}"))?;
        for idx in 0..archive.len() {
            let mut entry = archive.by_index(idx).map_err(|e| e.to_string())?;
            if !entry.is_file() {
                continue;
            }
            let name = entry.name().replace('\\', "/");
            if !name.to_ascii_lowercase().ends_with(".dll") {
                continue;
            }
            if let Some(stem) = Path::new(&name).file_stem().and_then(|s| s.to_str()) {
                push_unique_ci(&mut stems, stem.to_string());
            }
            let mut bytes = Vec::new();
            copy(&mut entry, &mut bytes).map_err(|e| e.to_string())?;
            // Skip huge native binaries; plugin DLLs are usually modest.
            if bytes.len() <= 32 * 1024 * 1024 {
                dll_bytes.push(bytes);
            }
        }
    }

    push_unique_ci(&mut stems, mod_info.name.clone());
    if let Some(stem) = Path::new(&mod_info.zip_file)
        .file_stem()
        .and_then(|s| s.to_str())
    {
        push_unique_ci(&mut stems, stem.to_string());
    }

    Ok((stems, dll_bytes))
}

fn config_matches_mod(cfg_name: &str, guids: &[String], stems: &[String]) -> bool {
    let stem = match cfg_name
        .strip_suffix(".cfg")
        .or_else(|| cfg_name.strip_suffix(".CFG"))
    {
        Some(s) => s,
        None => return false,
    };
    if stem.eq_ignore_ascii_case("BepInEx") {
        return false;
    }

    for guid in guids {
        if stem.eq_ignore_ascii_case(guid) {
            return true;
        }
    }

    let cfg_key = normalize_match_key(stem);
    let last_segment = stem
        .rsplit('.')
        .next()
        .map(normalize_match_key)
        .unwrap_or_default();

    for candidate in stems {
        let key = normalize_match_key(candidate);
        if key.is_empty() {
            continue;
        }
        if cfg_key == key || cfg_key.contains(&key) || key.contains(&cfg_key) {
            return true;
        }
        if !last_segment.is_empty()
            && last_segment.len() >= 4
            && (key.contains(&last_segment) || last_segment.contains(&key))
        {
            return true;
        }
    }

    false
}

pub fn list_mod_config_files(app: &AppHandle, id: &str) -> Result<Vec<ConfigFileInfo>, String> {
    let mods = list_mods(app)?;
    let mod_info = mods
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Mod '{id}' not found"))?;

    let all = match list_config_files(app) {
        Ok(files) => files,
        Err(_) => return Ok(Vec::new()),
    };

    let (stems, dll_bytes) = collect_mod_dll_bytes(app, &mod_info)?;
    let mut guids = Vec::new();
    for bytes in &dll_bytes {
        for guid in extract_plugin_guids(bytes) {
            push_unique_ci(&mut guids, guid);
        }
    }

    let mut matched: Vec<ConfigFileInfo> = all
        .into_iter()
        .filter(|file| config_matches_mod(&file.name, &guids, &stems))
        .collect();
    matched.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    Ok(matched)
}

pub fn read_config_file(app: &AppHandle, name: &str) -> Result<String, String> {
    let path = resolve_config_file(app, name)?;
    if !path.is_file() {
        return Err(format!("Config file '{}' was not found.", name));
    }
    fs::read_to_string(&path).map_err(|e| format!("Failed to read '{}': {e}", name))
}

pub fn write_config_file(app: &AppHandle, name: &str, contents: &str) -> Result<(), String> {
    let path = resolve_config_file(app, name)?;
    if !path.is_file() {
        return Err(format!(
            "Config file '{}' was not found.",
            name
        ));
    }
    fs::write(&path, contents).map_err(|e| format!("Failed to save '{}': {e}", name))
}

