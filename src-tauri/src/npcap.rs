use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcapStatus {
    pub installed: bool,
    pub winpcap_compatible: bool,
    pub message: String,
    pub download_url: String,
}

const NPCAP_DOWNLOAD: &str = "https://npcap.com/#download";
const NPCAP_RUNTIME_DIR: &str = r"C:\Windows\System32\Npcap";

/// Put Npcap's runtime directory first on PATH so wpcap.dll loads without
/// requiring the WinPcap-compat copy in System32.
pub fn ensure_dll_search_path() {
    #[cfg(target_os = "windows")]
    {
        let npcap = PathBuf::from(NPCAP_RUNTIME_DIR);
        if !npcap.is_dir() {
            return;
        }
        let current = std::env::var_os("PATH").unwrap_or_default();
        let current_text = current.to_string_lossy().to_ascii_lowercase();
        if current_text.contains(r"system32\npcap") {
            return;
        }
        let mut combined = npcap.into_os_string();
        combined.push(";");
        combined.push(current);
        std::env::set_var("PATH", combined);
    }
}

pub fn wpcap_available() -> bool {
    PathBuf::from(r"C:\Windows\System32\wpcap.dll").is_file()
        || PathBuf::from(NPCAP_RUNTIME_DIR).join("wpcap.dll").is_file()
}

/// Detect Npcap via common install paths and whether wpcap.dll can be loaded.
pub fn get_npcap_status() -> NpcapStatus {
    ensure_dll_search_path();
    let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let program_files_x86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());

    let candidates = [
        PathBuf::from(&program_files).join("Npcap"),
        PathBuf::from(&program_files_x86).join("Npcap"),
        PathBuf::from(NPCAP_RUNTIME_DIR),
    ];

    let installed = candidates.iter().any(|p| p.is_dir())
        || PathBuf::from(r"C:\Windows\System32\wpcap.dll").is_file()
        || PathBuf::from(r"C:\Windows\System32\Packet.dll").is_file()
        || PathBuf::from(NPCAP_RUNTIME_DIR).join("Packet.dll").is_file();

    let capture_ready = installed && wpcap_available();

    let message = if capture_ready {
        if PathBuf::from(r"C:\Windows\System32\wpcap.dll").is_file() {
            "Npcap is installed and ready for capture.".to_string()
        } else {
            "Npcap is installed (native runtime). Capture is ready.".to_string()
        }
    } else if installed {
        "Npcap is installed, but wpcap.dll was not found. Reinstall Npcap.".to_string()
    } else {
        "Npcap is not installed. Overlay plugins need Npcap to read SpiritVale network traffic."
            .to_string()
    };

    NpcapStatus {
        installed,
        winpcap_compatible: capture_ready,
        message,
        download_url: NPCAP_DOWNLOAD.to_string(),
    }
}

pub fn open_npcap_download() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", NPCAP_DOWNLOAD])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Npcap install is only supported on Windows.".into())
    }
}
