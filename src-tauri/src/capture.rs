//! Passive Npcap UDP capture + shared game-state fan-out for overlay webviews.
//! FishNet combat/vitals/cooldown codecs are still incremental; this module
//! counts real UDP and broadcasts honest empty snapshots until decode lands.

use crate::decode::{looks_like_fishnet_rpc, looks_like_litenet, PacketDirection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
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
    crate::npcap::ensure_dll_search_path();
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
    crate::npcap::ensure_dll_search_path();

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

/// UDP payload after Ethernet / VLAN / raw-IP / IPv6 headers, plus endpoints.
#[cfg(target_os = "windows")]
struct CapturedUdp<'a> {
    payload: &'a [u8],
    source: IpAddr,
    destination: IpAddr,
}

#[cfg(target_os = "windows")]
fn captured_udp(frame: &[u8], linktype: i32) -> Option<CapturedUdp<'_>> {
    if let Some(parsed) = udp_from_frame(frame, linktype) {
        return Some(parsed);
    }
    udp_from_ip(frame)
}

#[cfg(target_os = "windows")]
fn udp_from_frame(frame: &[u8], linktype: i32) -> Option<CapturedUdp<'_>> {
    let ip = extract_ip(frame, linktype)?;
    udp_from_ip(ip)
}

#[cfg(target_os = "windows")]
fn direction_for(packet: &CapturedUdp<'_>, local: &HashSet<IpAddr>) -> PacketDirection {
    if local.contains(&packet.source) {
        PacketDirection::Outbound
    } else if local.contains(&packet.destination) {
        PacketDirection::Inbound
    } else {
        PacketDirection::Unknown
    }
}

#[cfg(target_os = "windows")]
fn extract_ip(frame: &[u8], linktype: i32) -> Option<&[u8]> {
    match linktype {
        0 | 108 => frame.get(4..).filter(|ip| ip_version(ip).is_some()),
        12 | 14 | 101 => frame.get(..).filter(|ip| ip_version(ip).is_some()),
        113 => {
            if frame.len() < 16 {
                return None;
            }
            let ether_type = u16::from_be_bytes([frame[14], frame[15]]);
            if ether_type == 0x0800 || ether_type == 0x86dd {
                Some(&frame[16..])
            } else {
                None
            }
        }
        _ => extract_ethernet_ip(frame),
    }
}

#[cfg(target_os = "windows")]
fn extract_ethernet_ip(frame: &[u8]) -> Option<&[u8]> {
    if frame.len() < 14 {
        return None;
    }
    let mut offset = 14usize;
    let mut ether_type = u16::from_be_bytes([frame[12], frame[13]]);
    while ether_type == 0x8100 || ether_type == 0x88a8 || ether_type == 0x9100 {
        if frame.len() < offset + 4 {
            return None;
        }
        ether_type = u16::from_be_bytes([frame[offset + 2], frame[offset + 3]]);
        offset += 4;
    }
    if ether_type != 0x0800 && ether_type != 0x86dd {
        return None;
    }
    frame.get(offset..)
}

#[cfg(target_os = "windows")]
fn ip_version(ip: &[u8]) -> Option<u8> {
    let v = ip.first().copied()? >> 4;
    (v == 4 || v == 6).then_some(v)
}

#[cfg(target_os = "windows")]
fn udp_from_ip(ip: &[u8]) -> Option<CapturedUdp<'_>> {
    match ip_version(ip)? {
        4 => ipv4_udp(ip),
        6 => ipv6_udp(ip),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn ipv4_udp(ip: &[u8]) -> Option<CapturedUdp<'_>> {
    if ip.len() < 20 {
        return None;
    }
    let ihl = (ip[0] & 0x0f) as usize * 4;
    if ihl < 20 || ip.len() < ihl + 8 {
        return None;
    }
    if ip[9] != 17 {
        return None;
    }
    let source = IpAddr::V4(Ipv4Addr::new(ip[12], ip[13], ip[14], ip[15]));
    let destination = IpAddr::V4(Ipv4Addr::new(ip[16], ip[17], ip[18], ip[19]));
    let payload = udp_after_header(ip, ihl)?;
    Some(CapturedUdp {
        payload,
        source,
        destination,
    })
}

#[cfg(target_os = "windows")]
fn ipv6_udp(ip: &[u8]) -> Option<CapturedUdp<'_>> {
    if ip.len() < 40 {
        return None;
    }
    let mut src_octets = [0u8; 16];
    let mut dst_octets = [0u8; 16];
    src_octets.copy_from_slice(&ip[8..24]);
    dst_octets.copy_from_slice(&ip[24..40]);
    let source = IpAddr::V6(Ipv6Addr::from(src_octets));
    let destination = IpAddr::V6(Ipv6Addr::from(dst_octets));
    let mut next = ip[6];
    let mut offset = 40usize;
    for _ in 0..8 {
        if next == 17 {
            let payload = udp_after_header(ip, offset)?;
            return Some(CapturedUdp {
                payload,
                source,
                destination,
            });
        }
        if ![0, 43, 44, 51, 60].contains(&next) {
            return None;
        }
        if offset + 2 > ip.len() {
            return None;
        }
        let ext_len = if next == 44 {
            8
        } else if next == 51 {
            (ip[offset + 1] as usize + 2) * 4
        } else {
            (ip[offset + 1] as usize + 1) * 8
        };
        next = ip[offset];
        offset = offset.checked_add(ext_len)?;
        if offset > ip.len() {
            return None;
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn udp_after_header(ip: &[u8], udp_off: usize) -> Option<&[u8]> {
    if ip.len() < udp_off + 8 {
        return None;
    }
    let udp_len = u16::from_be_bytes([ip[udp_off + 4], ip[udp_off + 5]]) as usize;
    let payload_off = udp_off + 8;
    if payload_off > ip.len() {
        return None;
    }
    let payload_end = if udp_len >= 8 {
        (udp_off + udp_len).min(ip.len())
    } else {
        ip.len()
    };
    if payload_off > payload_end {
        return Some(&[]);
    }
    Some(&ip[payload_off..payload_end])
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
    let linktype = cap.get_datalink().0;
    let local_addrs: HashSet<IpAddr> = device.addresses.iter().map(|a| a.addr).collect();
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
                if let Some(udp) = captured_udp(data, linktype) {
                    let n = s.udp_packets.fetch_add(1, Ordering::Relaxed) + 1;
                    let _ = looks_like_litenet(udp.payload) || looks_like_fishnet_rpc(udp.payload);
                    crate::domain::ingest_udp(udp.payload, direction_for(&udp, &local_addrs));
                    if n == 1 || last_emit.elapsed() >= Duration::from_millis(500) {
                        last_emit = Instant::now();
                        set_message(s, format!("Capturing on {label} · {n} UDP"));
                        crate::domain::set_capturing(true, format!("Capturing on {label} · {n} UDP"));
                    }
                }
            }
            Err(pcap::Error::TimeoutExpired) => {
                crate::domain::tick_live();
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
    crate::game_window::is_game_foreground()
}
