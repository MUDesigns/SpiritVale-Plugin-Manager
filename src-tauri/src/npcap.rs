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

/// Detect Npcap via common install paths and WinPcap-compatible DLL presence.
pub fn get_npcap_status() -> NpcapStatus {
    let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let program_files_x86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());

    let candidates = [
        PathBuf::from(&program_files).join("Npcap"),
        PathBuf::from(&program_files_x86).join("Npcap"),
        PathBuf::from(r"C:\Windows\System32\Npcap"),
    ];

    let installed = candidates.iter().any(|p| p.is_dir())
        || PathBuf::from(r"C:\Windows\System32\wpcap.dll").is_file()
        || PathBuf::from(r"C:\Windows\System32\Packet.dll").is_file();

    let winpcap_compatible = PathBuf::from(r"C:\Windows\System32\wpcap.dll").is_file();

    let message = if installed && winpcap_compatible {
        "Npcap is installed with WinPcap API compatibility.".to_string()
    } else if installed {
        "Npcap is installed, but WinPcap API-compatible mode was not detected. Reinstall Npcap and enable WinPcap API support.".to_string()
    } else {
        "Npcap is not installed. Overlay plugins need Npcap to read SpiritVale network traffic.".to_string()
    };

    NpcapStatus {
        installed,
        winpcap_compatible: installed && winpcap_compatible,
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
