use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{copy, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;

use crate::manager::{self, ModInfo};

const USER_AGENT: &str = "SpiritVale-Plugin-Manager/1.1.3";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CatalogMod {
    pub id: String,
    pub name: String,
    pub latest_version: String,
    #[serde(default)]
    pub changelog: String,
    pub filename: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub download_url: String,
    #[serde(default)]
    pub published_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CatalogArtifact {
    pub filename: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppRelease {
    pub version: String,
    #[serde(default)]
    pub changelog: String,
    pub published_at: Option<String>,
    pub installer: Option<CatalogArtifact>,
    pub portable: Option<CatalogArtifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CatalogFile {
    #[serde(default)]
    pub mods: Vec<CatalogMod>,
    pub app: Option<AppRelease>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogCheckResult {
    pub checked: u32,
    pub updates: u32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub changelog: Option<String>,
    pub installer_url: Option<String>,
    pub installer_filename: Option<String>,
    pub portable_url: Option<String>,
}

static CACHED: Mutex<Option<CatalogFile>> = Mutex::new(None);

fn catalog_base(app: &AppHandle) -> Result<String, String> {
    let settings = manager::load_settings(app)?;
    let url = settings.catalog_url.trim().trim_end_matches('/');
    if url.is_empty() {
        return Err("Catalog URL is not configured.".into());
    }
    Ok(url.to_string())
}

fn http_get_json<T: for<'de> Deserialize<'de>>(url: &str) -> Result<T, String> {
    let response = ureq::get(url)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "application/json")
        .timeout(Duration::from_secs(8))
        .call()
        .map_err(|e| format!("Catalog request failed: {e}"))?;
    let text = response
        .into_string()
        .map_err(|e| format!("Catalog response read failed: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("Invalid catalog JSON: {e}"))
}

pub fn fetch_catalog(app: &AppHandle) -> Result<CatalogFile, String> {
    let url = format!("{}/api/catalog", catalog_base(app)?);
    match http_get_json::<CatalogFile>(&url) {
        Ok(catalog) => {
            if let Ok(mut guard) = CACHED.lock() {
                *guard = Some(catalog.clone());
            }
            Ok(catalog)
        }
        Err(err) => {
            crate::hostlog::warn(format!("catalog fetch failed: {err}"));
            Err(err)
        }
    }
}

fn cached_catalog() -> Option<CatalogFile> {
    CACHED.lock().ok().and_then(|g| g.clone())
}

fn find_catalog_mod<'a>(catalog: &'a CatalogFile, local: &ModInfo) -> Option<&'a CatalogMod> {
    catalog
        .mods
        .iter()
        .find(|remote| remote.id == local.id || remote.id == manager::slugify(&local.name))
        .or_else(|| {
            let stem = Path::new(&local.zip_file)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            catalog
                .mods
                .iter()
                .find(|remote| remote.id == manager::slugify(stem))
        })
        .or_else(|| {
            let hash = manager::sha256_file(Path::new(&local.zip_path)).ok()?;
            catalog
                .mods
                .iter()
                .find(|remote| remote.sha256.eq_ignore_ascii_case(&hash))
        })
}

fn version_newer(remote: &str, local: &str) -> bool {
    let parse = |v: &str| {
        v.split(|c: char| !c.is_ascii_digit() && c != '.')
            .next()
            .unwrap_or(v)
            .split('.')
            .filter_map(|p| p.parse::<u64>().ok())
            .collect::<Vec<_>>()
    };
    let a = parse(remote);
    let b = parse(local);
    if a.is_empty() || b.is_empty() {
        return remote != local && !remote.is_empty();
    }
    for i in 0..a.len().max(b.len()) {
        let left = a.get(i).copied().unwrap_or(0);
        let right = b.get(i).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

pub fn enrich_mod_info(app: &AppHandle, mods: &mut [ModInfo]) -> Result<(), String> {
    let catalog = match cached_catalog() {
        Some(catalog) => catalog,
        None => match fetch_catalog(app) {
            Ok(catalog) => catalog,
            Err(_) => return Ok(()),
        },
    };
    for local in mods.iter_mut() {
        let Some(remote) = find_catalog_mod(&catalog, local) else {
            continue;
        };
        let hash_diff = manager::sha256_file(Path::new(&local.zip_path))
            .map(|hash| hash != remote.sha256.to_ascii_lowercase())
            .unwrap_or(true);
        local.catalog_id = Some(remote.id.clone());
        local.catalog_name = Some(remote.name.clone());
        local.catalog_version = Some(remote.latest_version.clone());
        local.catalog_update_available = hash_diff;
        if !remote.name.trim().is_empty() {
            local.name = remote.name.clone();
        }
    }
    Ok(())
}

pub fn check_updates(app: &AppHandle) -> Result<CatalogCheckResult, String> {
    let catalog = fetch_catalog(app)?;
    let mods = manager::list_mods(app)?;
    let checked = mods.len() as u32;
    let updates = mods.iter().filter(|m| m.catalog_update_available).count() as u32;
    let available = catalog.mods.len() as u32;
    let message = match updates {
        0 => format!("No catalog updates. {available} mod(s) listed."),
        n => format!("{n} catalog update(s) available."),
    };
    Ok(CatalogCheckResult {
        checked,
        updates,
        message,
    })
}

fn download_to_cache(app: &AppHandle, url: &str, filename: &str) -> Result<PathBuf, String> {
    let cache = manager::app_data_dir(app)?.join("cache");
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = cache.join(format!("{stamp}-{filename}"));
    let response = ureq::get(url)
        .set("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(30))
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;
    let mut reader = response.into_reader();
    let mut file = File::create(&path).map_err(|e| e.to_string())?;
    copy(&mut reader, &mut file).map_err(|e| format!("Failed to save download: {e}"))?;
    file.flush().map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn install_from_catalog(app: &AppHandle, catalog_id: &str) -> Result<ModInfo, String> {
    let catalog = fetch_catalog(app)?;
    let remote = catalog
        .mods
        .iter()
        .find(|m| m.id == catalog_id)
        .ok_or_else(|| format!("Catalog mod '{catalog_id}' was not found."))?
        .clone();
    let downloaded = download_to_cache(app, &remote.download_url, &format!("{catalog_id}.zip"))?;

    let mods = manager::list_mods(app)?;
    if mods.iter().any(|m| m.id == catalog_id || m.catalog_id.as_deref() == Some(catalog_id)) {
        let id = mods
            .iter()
            .find(|m| m.id == catalog_id || m.catalog_id.as_deref() == Some(catalog_id))
            .map(|m| m.id.clone())
            .unwrap();
        return manager::replace_mod_zip(app, &id, &downloaded);
    }

    let dest = manager::mods_dir(app)?.join(format!("{catalog_id}.zip"));
    if dest.exists() {
        return manager::replace_mod_zip(app, catalog_id, &downloaded);
    }
    fs::copy(&downloaded, &dest).map_err(|e| format!("Failed to import catalog zip: {e}"))?;
    manager::list_mods(app)?
        .into_iter()
        .find(|m| m.id == catalog_id)
        .ok_or_else(|| "Imported catalog mod not found in library.".into())
}

pub fn update_mod(app: &AppHandle, id: &str) -> Result<ModInfo, String> {
    let mods = manager::list_mods(app)?;
    let local = mods
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Mod '{id}' not found"))?;
    let catalog_id = local
        .catalog_id
        .clone()
        .ok_or_else(|| "This mod is not in the catalog.".to_string())?;
    install_from_catalog(app, &catalog_id)
}

pub fn catalog_mods(app: &AppHandle) -> Result<Vec<CatalogMod>, String> {
    Ok(fetch_catalog(app)?.mods)
}

pub fn open_website() -> Result<(), String> {
    open_url(&manager::catalog_website_url())
}

pub fn open_mod_page(id: &str) -> Result<(), String> {
    let catalog_id = id.trim().to_ascii_lowercase();
    if catalog_id.is_empty()
        || !catalog_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
    {
        return Err("Invalid catalog id.".into());
    }
    let origin = manager::default_catalog_url();
    let base = origin.trim_end_matches('/');
    open_url(&format!("{base}/mods/{catalog_id}"))
}

fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub fn check_app_update(app: &AppHandle) -> Result<AppUpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let url = format!("{}/api/app", catalog_base(app)?);
    let release: Option<AppRelease> = match http_get_json(&url) {
        Ok(release) => release,
        Err(_) => {
            return Ok(AppUpdateInfo {
                current_version: current,
                latest_version: None,
                update_available: false,
                changelog: None,
                installer_url: None,
                installer_filename: None,
                portable_url: None,
            });
        }
    };
    let Some(release) = release else {
        return Ok(AppUpdateInfo {
            current_version: current,
            latest_version: None,
            update_available: false,
            changelog: None,
            installer_url: None,
            installer_filename: None,
            portable_url: None,
        });
    };
    Ok(AppUpdateInfo {
        update_available: version_newer(&release.version, &current),
        current_version: current,
        latest_version: Some(release.version),
        changelog: if release.changelog.is_empty() {
            None
        } else {
            Some(release.changelog)
        },
        installer_url: release.installer.as_ref().map(|a| a.download_url.clone()),
        installer_filename: release.installer.as_ref().map(|a| a.filename.clone()),
        portable_url: release.portable.as_ref().map(|a| a.download_url.clone()),
    })
}

pub fn install_app_update(app: &AppHandle) -> Result<String, String> {
    let info = check_app_update(app)?;
    if let Some(url) = info.installer_url.clone() {
        let filename = info
            .installer_filename
            .unwrap_or_else(|| "SpiritValeModManager-setup.exe".to_string());
        let path = download_to_cache(app, &url, &filename)?;
        std::process::Command::new(&path)
            .spawn()
            .map_err(|e| format!("Failed to start installer: {e}"))?;
        return Ok(path.to_string_lossy().to_string());
    }
    let url = info
        .portable_url
        .ok_or_else(|| "No installer or portable build is published yet.".to_string())?;
    let path = download_to_cache(app, &url, "SpiritValeModManager-portable.zip")?;
    Ok(path.to_string_lossy().to_string())
}
