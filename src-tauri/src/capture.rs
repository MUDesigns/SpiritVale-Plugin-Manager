//! Passive Npcap UDP capture + shared game-state fan-out for overlay webviews.
//! FishNet combat/vitals/cooldown codecs are still incremental; this module
//! counts real UDP and broadcasts honest empty snapshots until decode lands.

use crate::decode::{looks_like_fishnet_rpc, looks_like_litenet};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tauri::AppHandle;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStatus {
    pub running: bool,
    pub device: Option<String>,
    pub udp_packets: u64,
    pub message: String,
    pub game_focused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureDeviceInfo {
    pub name: String,
    pub description: String,
}

struct CaptureInner {
    running: AtomicBool,
    udp_packets: AtomicU64,
    device: Mutex<Option<String>>,
    message: Mutex<String>,
    game_focused: AtomicBool,
}

static CAPTURE: OnceLock<Arc<CaptureInner>> = OnceLock::new();

fn state() -> Arc<CaptureInner> {
    CAPTURE
        .get_or_init(|| {
            Arc::new(CaptureInner {
                running: AtomicBool::new(false),
                udp_packets: AtomicU64::new(0),
                device: Mutex::new(None),
                message: Mutex::new("Capture idle.".into()),
                game_focused: AtomicBool::new(false),
            })
        })
        .clone()
}

fn set_message(s: &CaptureInner, msg: impl Into<String>) {
    if let Ok(mut m) = s.message.lock() {
        *m = msg.into();
    }
}

pub fn get_status() -> CaptureStatus {
    let s = state();
    CaptureStatus {
        running: s.running.load(Ordering::Relaxed),
        device: s.device.lock().ok().and_then(|d| d.clone()),
        udp_packets: s.udp_packets.load(Ordering::Relaxed),
        message: s
            .message
            .lock()
            .map(|m| m.clone())
            .unwrap_or_else(|_| "Capture status unavailable.".into()),
        game_focused: s.game_focused.load(Ordering::Relaxed),
    }
}

pub fn list_devices() -> Result<Vec<CaptureDeviceInfo>, String> {
    #[cfg(target_os = "windows")]
    {
        list_devices_windows()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(vec![CaptureDeviceInfo {
            name: "auto".into(),
            description: "Automatic (unsupported platform)".into(),
        }])
    }
}

#[cfg(target_os = "windows")]
fn list_devices_windows() -> Result<Vec<CaptureDeviceInfo>, String> {
    let mut out = vec![CaptureDeviceInfo {
        name: "auto".into(),
        description: "Automatic (default route / first usable adapter)".into(),
    }];
    match pcap::Device::list() {
        Ok(devices) => {
            for d in devices {
                let desc = d.desc.clone().unwrap_or_else(|| d.name.clone());
                out.push(CaptureDeviceInfo {
                    name: d.name,
                    description: desc,
                });
            }
            Ok(out)
        }
        Err(e) => Err(format!("Failed to list Npcap devices: {e}")),
    }
}

pub fn start_capture(app: AppHandle, device: Option<String>) -> Result<CaptureStatus, String> {
    let npcap = crate::npcap::get_npcap_status();
    if !npcap.winpcap_compatible {
        return Err(npcap.message);
    }

    let s = state();
    if s.running.swap(true, Ordering::SeqCst) {
        return Ok(get_status());
    }

    let device_label = device.unwrap_or_else(|| "auto".into());
    if let Ok(mut d) = s.device.lock() {
        *d = Some(device_label.clone());
    }
    set_message(
        &s,
        format!("Starting capture on {device_label} (passive UDP)…"),
    );
    s.udp_packets.store(0, Ordering::Relaxed);
    crate::domain::set_capturing(true, format!("Starting on {device_label}"));

    let worker = state();
    thread::spawn(move || capture_worker(app, worker, device_label));

    Ok(get_status())
}

pub fn stop_capture() -> CaptureStatus {
    let s = state();
    s.running.store(false, Ordering::SeqCst);
    set_message(&s, "Capture stopped.");
    crate::domain::set_capturing(false, "Capture stopped.");
    get_status()
}

pub fn set_game_focused(focused: bool) {
    state().game_focused.store(focused, Ordering::Relaxed);
    crate::domain::set_focus(focused);
}

fn capture_worker(app: AppHandle, s: Arc<CaptureInner>, device_label: String) {
    #[cfg(target_os = "windows")]
    {
        if let Err(e) = capture_worker_windows(&app, &s, &device_label) {
            set_message(&s, format!("Capture error: {e}"));
            s.running.store(false, Ordering::SeqCst);
            crate::domain::set_capturing(false, format!("Capture failed: {e}"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (&app, &s, &device_label);
        set_message(&s, "Capture is only supported on Windows.");
        s.running.store(false, Ordering::SeqCst);
    }
}

#[cfg(target_os = "windows")]
fn default_route_iface_ip() -> Option<String> {
    let output = std::process::Command::new("route")
        .args(["PRINT", "0.0.0.0"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    // Columns: Network Destination, Netmask, Gateway, Interface, Metric
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("0.0.0.0") {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() >= 4 && cols[0] == "0.0.0.0" {
            return Some(cols[3].to_string());
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn device_has_ip(device: &pcap::Device, ip: &str) -> bool {
    device.addresses.iter().any(|addr| match &addr.addr {
        std::net::IpAddr::V4(v4) => v4.to_string() == ip,
        std::net::IpAddr::V6(_) => false,
    })
}

#[cfg(target_os = "windows")]
fn is_junk_adapter(device: &pcap::Device) -> bool {
    let name = device.name.to_ascii_lowercase();
    let desc = device
        .desc
        .as_ref()
        .map(|x| x.to_ascii_lowercase())
        .unwrap_or_default();
    let blob = format!("{name} {desc}");
    ["loopback", "bluetooth", "wan miniport", "vmware", "hyper-v", "virtualbox", "virtual"]
        .iter()
        .any(|k| blob.contains(k))
}

#[cfg(target_os = "windows")]
fn pick_device(preferred: &str) -> Result<pcap::Device, String> {
    let devices = pcap::Device::list().map_err(|e| e.to_string())?;
    if preferred != "auto" && !preferred.trim().is_empty() {
        let pref = preferred.trim();
        if let Some(d) = devices.iter().find(|d| d.name == pref) {
            return Ok(d.clone());
        }
        let pref_l = pref.to_ascii_lowercase();
        // Exact description match first (C# stores Description as PreferredCaptureDevice).
        if let Some(d) = devices.iter().find(|d| {
            d.desc
                .as_ref()
                .map(|x| x.eq_ignore_ascii_case(pref))
                .unwrap_or(false)
        }) {
            return Ok(d.clone());
        }
        if let Some(d) = devices.iter().find(|d| {
            d.desc
                .as_ref()
                .map(|x| x.to_ascii_lowercase().contains(&pref_l))
                .unwrap_or(false)
                || d.name.to_ascii_lowercase().contains(&pref_l)
        }) {
            return Ok(d.clone());
        }
    }

    if let Some(ip) = default_route_iface_ip() {
        if let Some(d) = devices
            .iter()
            .find(|d| !is_junk_adapter(d) && device_has_ip(d, &ip))
        {
            return Ok(d.clone());
        }
    }

    let usable: Vec<_> = devices
        .iter()
        .filter(|d| !is_junk_adapter(d))
        .cloned()
        .collect();
    usable
        .into_iter()
        .next()
        .or_else(|| devices.into_iter().next())
        .ok_or_else(|| "No Npcap capture devices found.".into())
}

#[cfg(target_os = "windows")]
fn open_capture(device: &pcap::Device) -> Result<pcap::Capture<pcap::Active>, String> {
    let mut last = String::new();
    for promisc in [false, true] {
        match pcap::Capture::from_device(device.clone()) {
            Ok(cap) => {
                let opened = cap
                    .promisc(promisc)
                    .timeout(250)
                    .immediate_mode(true)
                    .open();
                    match opened {
                    Ok(mut active) => {
                        let _ = active.filter("udp", true);
                        return Ok(active);
                    }
                    Err(e) => last = e.to_string(),
                }
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

/// Best-effort UDP payload after Ethernet/IP headers (IPv4).
#[cfg(target_os = "windows")]
fn udp_payload(packet: &[u8]) -> Option<&[u8]> {
    // Ethernet (14) + IPv4 header
    if packet.len() < 34 {
        return None;
    }
    // Skip VLAN tag if present.
    let mut ethertype_off = 12usize;
    let mut ethertype =
        u16::from_be_bytes([packet[ethertype_off], packet[ethertype_off + 1]]);
    let mut ip_off = 14usize;
    if ethertype == 0x8100 && packet.len() >= 18 {
        ethertype_off = 16;
        ethertype = u16::from_be_bytes([packet[ethertype_off], packet[ethertype_off + 1]]);
        ip_off = 18;
    }
    if ethertype != 0x0800 {
        return None; // IPv4 only for now
    }
    if packet.len() < ip_off + 20 {
        return None;
    }
    let ihl = (packet[ip_off] & 0x0f) as usize * 4;
    if ihl < 20 || packet.len() < ip_off + ihl + 8 {
        return None;
    }
    if packet[ip_off + 9] != 17 {
        return None; // UDP
    }
    let udp_off = ip_off + ihl;
    let udp_len = u16::from_be_bytes([packet[udp_off + 4], packet[udp_off + 5]]) as usize;
    if udp_len < 8 {
        return None;
    }
    let payload_off = udp_off + 8;
    let payload_end = (udp_off + udp_len).min(packet.len());
    if payload_off >= payload_end {
        return Some(&[]);
    }
    Some(&packet[payload_off..payload_end])
}

#[cfg(target_os = "windows")]
fn capture_worker_windows(
    _app: &AppHandle,
    s: &Arc<CaptureInner>,
    device_label: &str,
) -> Result<(), String> {
    let device = pick_device(device_label)?;
    let label = device
        .desc
        .clone()
        .unwrap_or_else(|| device.name.clone());
    if let Ok(mut d) = s.device.lock() {
        *d = Some(label.clone());
    }
    set_message(s, format!("Capturing on {label} (passive UDP)."));

    let mut cap = open_capture(&device)?;
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let mut last_focus_check = Instant::now() - Duration::from_secs(1);

    while s.running.load(Ordering::Relaxed) {
        if last_focus_check.elapsed() >= Duration::from_millis(400) {
            last_focus_check = Instant::now();
            let focused = crate::manager::is_game_running() && is_spiritvale_foreground();
            let was = s.game_focused.swap(focused, Ordering::Relaxed);
            if was != focused {
                crate::domain::set_focus(focused);
            }
        }

        match cap.next_packet() {
            Ok(packet) => {
                let data = packet.data;
                if let Some(payload) = udp_payload(data) {
                    let n = s.udp_packets.fetch_add(1, Ordering::Relaxed) + 1;
                    let _ = looks_like_litenet(payload) || looks_like_fishnet_rpc(payload);
                    crate::domain::ingest_udp(payload);
                    if n == 1 || last_emit.elapsed() >= Duration::from_millis(500) {
                        last_emit = Instant::now();
                        set_message(s, format!("Capturing on {label} · {n} UDP"));
                        crate::domain::set_capturing(true, format!("Capturing on {label} · {n} UDP"));
                    }
                }
            }
            Err(pcap::Error::TimeoutExpired) => {
                // Idle poll — domain already holds latest snapshot.
            }
            Err(e) => {
                return Err(e.to_string());
            }
        }
    }
    Ok(())
}

fn is_spiritvale_foreground() -> bool {
    is_spiritvale_foreground_public()
}

pub fn is_spiritvale_foreground_public() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
        unsafe {
            let hwnd: HWND = GetForegroundWindow();
            if hwnd == std::ptr::null_mut() {
                return false;
            }
            let mut title = [0u16; 256];
            let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            if len <= 0 {
                return false;
            }
            let text = String::from_utf16_lossy(&title[..len as usize]);
            text.to_ascii_lowercase().contains("spiritvale")
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}
