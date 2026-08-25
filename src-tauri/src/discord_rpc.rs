//! Discord Rich Presence over local IPC (named pipe, then WebSocket).
//! Presence policy lives in the Discord RPC plugin; this module only transports SET_ACTIVITY.

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_APPLICATION_ID: &str = "1539671893739831327";
const STEAM_STORE_URL: &str = "https://store.steampowered.com/app/3767850/SpiritVale/";
const MIN_SEND_INTERVAL: Duration = Duration::from_secs(2);
const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresencePayload {
    pub details: String,
    pub state: String,
    #[serde(default)]
    pub start_unix: Option<i64>,
    #[serde(default)]
    pub large_image_key: Option<String>,
    #[serde(default)]
    pub steam_button: bool,
    #[serde(default)]
    pub application_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceStatus {
    pub connected: bool,
    pub transport: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub activity_ok: bool,
}

#[derive(Clone)]
enum Pending {
    Activity(PresencePayload),
    Clear,
}

struct Shared {
    pending: Option<Pending>,
    client_id: String,
    connected: bool,
    transport: Option<String>,
    last_error: Option<String>,
    last_activity_json: Option<String>,
    last_send: Option<Instant>,
    activity_ok: bool,
    nonce: u64,
}

static RUN: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

fn shared() -> &'static Mutex<Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    SHARED.get_or_init(|| {
        Mutex::new(Shared {
            pending: None,
            client_id: DEFAULT_APPLICATION_ID.to_string(),
            connected: false,
            transport: None,
            last_error: None,
            last_activity_json: None,
            last_send: None,
            activity_ok: false,
            nonce: 0,
        })
    })
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

fn sanitize_app_id(raw: Option<&str>) -> Option<String> {
    let id = raw.unwrap_or("").trim();
    if id.is_empty() {
        return None;
    }
    if id.len() < 17 || id.len() > 22 || !id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(id.to_string())
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\t' => out.push(' '),
            '\r' => {}
            c if (c as u32) < 32 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn build_activity_json(p: &PresencePayload) -> String {
    let details = escape_json(&truncate(p.details.trim(), 128));
    let state = escape_json(&truncate(p.state.trim(), 128));
    let mut sb = String::with_capacity(256);
    sb.push_str("{\"details\":\"");
    sb.push_str(&details);
    sb.push_str("\",\"state\":\"");
    sb.push_str(&state);
    sb.push('"');

    if let Some(start) = p.start_unix.filter(|&t| t > 0) {
        sb.push_str(",\"timestamps\":{\"start\":");
        sb.push_str(&start.to_string());
        sb.push('}');
    }

    if let Some(key) = p
        .large_image_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sb.push_str(",\"assets\":{\"large_image\":\"");
        sb.push_str(&escape_json(key));
        sb.push_str("\",\"large_text\":\"");
        sb.push_str(&details);
        sb.push_str("\"}");
    }

    if p.steam_button {
        sb.push_str(",\"buttons\":[{\"label\":\"View on Steam\",\"url\":\"");
        sb.push_str(&escape_json(STEAM_STORE_URL));
        sb.push_str("\"}]");
    }

    sb.push('}');
    sb
}

fn resolve_pid() -> u32 {
    crate::game_window::query()
        .map(|g| g.pid)
        .unwrap_or_else(std::process::id)
}

fn ensure_worker() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    RUN.store(true, Ordering::SeqCst);
    let handle = thread::Builder::new()
        .name("discord-rpc".into())
        .spawn(|| {
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(worker)).is_err();
            if panicked {
                set_error("Discord RPC worker crashed; retrying…");
                crate::hostlog::error("Discord RPC worker panicked");
            }
            if let Ok(mut g) = shared().lock() {
                g.connected = false;
                g.transport = None;
            }
            // Allow a later set_presence to spawn a fresh worker.
            STARTED.store(false, Ordering::SeqCst);
        })
        .expect("spawn discord-rpc worker");
    // Detach: keep running until RUN=false / panic recovery.
    std::mem::forget(handle);
}

pub fn set_presence(payload: PresencePayload) -> Result<(), String> {
    let app_id = sanitize_app_id(payload.application_id.as_deref())
        .or_else(|| Some(DEFAULT_APPLICATION_ID.to_string()))
        .unwrap();

    {
        let mut g = shared().lock().map_err(|e| e.to_string())?;
        if g.client_id != app_id {
            g.client_id = app_id;
            g.last_activity_json = None;
            g.connected = false;
            g.transport = None;
        }
        g.pending = Some(Pending::Activity(payload));
    }
    ensure_worker();
    Ok(())
}

pub fn clear_presence() {
    if let Ok(mut g) = shared().lock() {
        g.pending = Some(Pending::Clear);
        g.last_activity_json = None;
    }
    if STARTED.load(Ordering::SeqCst) {
        ensure_worker();
    }
}

pub fn shutdown() {
    RUN.store(false, Ordering::SeqCst);
    if let Ok(mut g) = shared().lock() {
        g.pending = Some(Pending::Clear);
        g.connected = false;
        g.transport = None;
    }
}

pub fn status() -> PresenceStatus {
    let g = match shared().lock() {
        Ok(g) => g,
        Err(_) => {
            return PresenceStatus {
                connected: false,
                transport: None,
                last_error: Some("lock poisoned".into()),
                activity_ok: false,
            };
        }
    };
    PresenceStatus {
        connected: g.connected,
        transport: g.transport.clone(),
        last_error: g.last_error.clone(),
        activity_ok: g.activity_ok,
    }
}

fn set_error(msg: impl Into<String>) {
    if let Ok(mut g) = shared().lock() {
        g.last_error = Some(msg.into());
        g.connected = false;
        g.transport = None;
        g.activity_ok = false;
    }
}

fn set_connected(transport: &str) {
    if let Ok(mut g) = shared().lock() {
        g.connected = true;
        g.transport = Some(transport.to_string());
        g.last_error = None;
    }
    crate::hostlog::info(format!("Discord RPC connected via {transport}"));
}

fn set_activity_ok(ok: bool, err: Option<String>) {
    if let Ok(mut g) = shared().lock() {
        g.activity_ok = ok;
        if let Some(e) = err {
            g.last_error = Some(e);
        } else if ok {
            g.last_error = None;
        }
    }
}

fn worker() {
    #[cfg(windows)]
    {
        worker_windows();
    }
    #[cfg(not(windows))]
    {
        while RUN.load(Ordering::SeqCst) {
            set_error("Discord RPC is only supported on Windows");
            thread::sleep(Duration::from_secs(5));
        }
    }
}

#[cfg(windows)]
fn worker_windows() {
    crate::hostlog::info("Discord RPC worker started");
    let mut transport: Option<Box<dyn DiscordTransport>> = None;
    let mut connected_id = String::new();

    while RUN.load(Ordering::SeqCst) {
        let (client_id, pending, force_send) = {
            let mut g = match shared().lock() {
                Ok(g) => g,
                Err(_) => {
                    thread::sleep(Duration::from_millis(250));
                    continue;
                }
            };
            let client_id = g.client_id.clone();
            let pending = g.pending.take();
            let force = match &pending {
                Some(Pending::Clear) => true,
                Some(Pending::Activity(p)) => {
                    let json = build_activity_json(p);
                    let changed = g.last_activity_json.as_deref() != Some(json.as_str());
                    let due = g
                        .last_send
                        .map(|t| t.elapsed() >= MIN_SEND_INTERVAL)
                        .unwrap_or(true);
                    if changed {
                        g.last_activity_json = Some(json);
                        true
                    } else if due {
                        // Heartbeat same payload occasionally.
                        true
                    } else {
                        // Unchanged and rate-limited — drop; nothing new to send.
                        false
                    }
                }
                None => false,
            };
            (client_id, pending, force)
        };

        if client_id.is_empty() {
            transport = None;
            thread::sleep(Duration::from_millis(500));
            continue;
        }

        if transport.is_none() || connected_id != client_id {
            transport = None;
            connected_id.clear();
            match try_connect(&client_id) {
                Some((t, name)) => {
                    set_connected(&name);
                    connected_id = client_id.clone();
                    transport = Some(t);
                }
                None => {
                    thread::sleep(Duration::from_secs(4));
                    continue;
                }
            }
        }

        let Some(t) = transport.as_mut() else {
            thread::sleep(Duration::from_millis(250));
            continue;
        };

        if !t.pump() {
            set_error("Discord IPC connection lost");
            transport = None;
            connected_id.clear();
            continue;
        }

        if !force_send {
            thread::sleep(Duration::from_millis(250));
            continue;
        }

        let pid = resolve_pid();
        let frame = match &pending {
            Some(Pending::Clear) | None => build_set_activity(None, pid),
            Some(Pending::Activity(_)) => {
                let json = shared()
                    .lock()
                    .ok()
                    .and_then(|g| g.last_activity_json.clone())
                    .unwrap_or_else(|| "{}".into());
                build_set_activity(Some(&json), pid)
            }
        };

        if !t.send_frame(OP_FRAME, &frame) {
            set_error("Discord IPC write failed");
            transport = None;
            connected_id.clear();
            continue;
        }

        // Read ack / ERROR so we know whether presence actually applied.
        match t.read_response(Duration::from_millis(800)) {
            Some(resp) if resp.to_ascii_uppercase().contains("ERROR") => {
                crate::hostlog::error(format!("Discord SET_ACTIVITY error: {resp}"));
                set_activity_ok(false, Some(truncate(&resp, 180)));
                // Auth/scope failures need a reconnect with a better transport.
                if resp.contains("code\":4006")
                    || resp.contains("Invalid")
                    || resp.contains("scope")
                    || resp.contains("Unauthorized")
                {
                    set_error(format!("Discord rejected SET_ACTIVITY: {}", truncate(&resp, 120)));
                    transport = None;
                    connected_id.clear();
                }
            }
            Some(_) => {
                set_activity_ok(true, None);
                crate::hostlog::info("Discord SET_ACTIVITY accepted");
            }
            None => {
                // Pipe often does not reply promptly; treat write success as ok.
                set_activity_ok(true, None);
            }
        }

        if let Ok(mut g) = shared().lock() {
            g.last_send = Some(Instant::now());
            if matches!(pending, Some(Pending::Clear)) {
                g.last_activity_json = None;
                g.activity_ok = false;
            }
        }

        thread::sleep(Duration::from_millis(250));
    }

    // Final clear best-effort.
    if let Some(mut t) = transport.take() {
        let pid = resolve_pid();
        let _ = t.send_frame(OP_FRAME, &build_set_activity(None, pid));
    }
    if let Ok(mut g) = shared().lock() {
        g.connected = false;
        g.transport = None;
    }
}

fn build_set_activity(activity_json: Option<&str>, pid: u32) -> String {
    let nonce = {
        let mut g = shared().lock().expect("discord shared");
        g.nonce += 1;
        g.nonce
    };
    let mut sb = String::with_capacity(128 + activity_json.map(|s| s.len()).unwrap_or(0));
    sb.push_str("{\"cmd\":\"SET_ACTIVITY\",\"nonce\":\"");
    sb.push_str(&nonce.to_string());
    sb.push_str("\",\"args\":{\"pid\":");
    sb.push_str(&pid.to_string());
    sb.push_str(",\"activity\":");
    match activity_json {
        Some(j) => sb.push_str(j),
        None => sb.push_str("null"),
    }
    sb.push_str("}}");
    sb
}

#[cfg(windows)]
fn try_connect(client_id: &str) -> Option<(Box<dyn DiscordTransport>, String)> {
    if let Some(pipe) = try_connect_pipe(client_id) {
        return Some((pipe, "pipe".into()));
    }
    if let Some(ws) = try_connect_ws(client_id) {
        return Some((ws, "ws".into()));
    }
    set_error("Discord desktop is not reachable (is it running?)");
    None
}

#[cfg(windows)]
trait DiscordTransport: Send {
    fn pump(&mut self) -> bool;
    fn send_frame(&mut self, opcode: u32, json: &str) -> bool;
    fn read_response(&mut self, timeout: Duration) -> Option<String>;
}

#[cfg(windows)]
fn write_frame(stream: &mut dyn Write, opcode: u32, json: &str) -> bool {
    let body = json.as_bytes();
    let mut header = [0u8; 8];
    header[0..4].copy_from_slice(&opcode.to_le_bytes());
    header[4..8].copy_from_slice(&(body.len() as u32).to_le_bytes());
    stream.write_all(&header).is_ok() && (body.is_empty() || stream.write_all(body).is_ok())
}

#[cfg(windows)]
fn read_frame(stream: &mut dyn Read, timeout: Duration) -> Option<(u32, String)> {
    let deadline = Instant::now() + timeout;
    let mut header = [0u8; 8];
    if !read_exact_deadline(stream, &mut header, deadline) {
        return None;
    }
    let opcode = u32::from_le_bytes(header[0..4].try_into().ok()?);
    let len = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
    if len > 64 * 1024 {
        return None;
    }
    if len == 0 {
        return Some((opcode, String::new()));
    }
    let mut body = vec![0u8; len];
    if !read_exact_deadline(stream, &mut body, deadline) {
        return None;
    }
    Some((opcode, String::from_utf8_lossy(&body).into_owned()))
}

#[cfg(windows)]
fn read_exact_deadline(stream: &mut dyn Read, buf: &mut [u8], deadline: Instant) -> bool {
    let mut read = 0;
    while read < buf.len() {
        if Instant::now() >= deadline {
            return false;
        }
        match stream.read(&mut buf[read..]) {
            Ok(0) => return false,
            Ok(n) => read += n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(15));
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => return false,
        }
    }
    true
}

#[cfg(windows)]
struct PipeTransport {
    stream: std::fs::File,
}

#[cfg(windows)]
impl DiscordTransport for PipeTransport {
    fn pump(&mut self) -> bool {
        true
    }

    fn send_frame(&mut self, opcode: u32, json: &str) -> bool {
        write_frame(&mut self.stream, opcode, json)
    }

    fn read_response(&mut self, timeout: Duration) -> Option<String> {
        read_frame(&mut self.stream, timeout).map(|(_, json)| json)
    }
}

#[cfg(windows)]
fn try_connect_pipe(client_id: &str) -> Option<Box<dyn DiscordTransport>> {
    for i in 0..10 {
        for path in [
            format!(r"\\?\pipe\discord-ipc-{i}"),
            format!(r"\\.\pipe\discord-ipc-{i}"),
        ] {
            let Some(mut file) = open_discord_pipe(&path) else {
                continue;
            };
            let handshake = format!("{{\"v\":1,\"client_id\":\"{client_id}\"}}");
            if !write_frame(&mut file, OP_HANDSHAKE, &handshake) {
                continue;
            }
            thread::sleep(Duration::from_millis(50));
            match read_frame(&mut file, Duration::from_millis(2000)) {
                Some((OP_CLOSE, json)) => {
                    set_error(format!("Named pipe handshake closed: {json}"));
                    continue;
                }
                Some(_) => {
                    crate::hostlog::info(format!("Discord RPC named pipe ok ({path})"));
                    return Some(Box::new(PipeTransport { stream: file }));
                }
                None => {
                    crate::hostlog::info(format!(
                        "Discord RPC named pipe write ok ({path}, no READY yet)"
                    ));
                    return Some(Box::new(PipeTransport { stream: file }));
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn open_discord_pipe(path: &str) -> Option<std::fs::File> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = WaitNamedPipeW(wide.as_ptr(), 200);
        // Match Discord's own client: share mode 0, no FILE_SHARE_*.
        let handle: HANDLE = CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .ok();
        }
        let owned = OwnedHandle::from_raw_handle(handle as *mut std::ffi::c_void);
        Some(std::fs::File::from(owned))
    }
}

#[cfg(windows)]
struct WsTransport {
    stream: TcpStream,
    mask_key: [u8; 4],
}

#[cfg(windows)]
impl DiscordTransport for WsTransport {
    fn pump(&mut self) -> bool {
        self.stream
            .set_read_timeout(Some(Duration::from_millis(1)))
            .ok();
        loop {
            match read_ws_frame(&mut self.stream) {
                Ok(None) => break,
                Ok(Some((opcode, payload))) => {
                    if opcode == 8 {
                        set_error(format!(
                            "Discord WebSocket closed: {}",
                            String::from_utf8_lossy(&payload)
                        ));
                        return false;
                    }
                    if opcode == 9 {
                        let _ = write_ws_frame(&mut self.stream, 10, &payload, &self.mask_key);
                    }
                    let text = String::from_utf8_lossy(&payload);
                    if text.to_ascii_uppercase().contains("ERROR") {
                        crate::hostlog::error(format!("Discord WebSocket error: {text}"));
                        set_activity_ok(false, Some(truncate(&text, 180)));
                    }
                }
                Err(_) => break,
            }
        }
        true
    }

    fn send_frame(&mut self, _opcode: u32, json: &str) -> bool {
        write_ws_frame(&mut self.stream, 1, json.as_bytes(), &self.mask_key)
    }

    fn read_response(&mut self, timeout: Duration) -> Option<String> {
        self.stream.set_read_timeout(Some(timeout)).ok();
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            match read_ws_frame(&mut self.stream) {
                Ok(Some((opcode, payload))) => {
                    if opcode == 8 {
                        return Some(format!(
                            "closed: {}",
                            String::from_utf8_lossy(&payload)
                        ));
                    }
                    if opcode == 9 {
                        let _ = write_ws_frame(&mut self.stream, 10, &payload, &self.mask_key);
                        continue;
                    }
                    if opcode == 1 || opcode == 2 {
                        return Some(String::from_utf8_lossy(&payload).into_owned());
                    }
                }
                Ok(None) => thread::sleep(Duration::from_millis(20)),
                Err(_) => return None,
            }
        }
        None
    }
}

#[cfg(windows)]
fn try_connect_ws(client_id: &str) -> Option<Box<dyn DiscordTransport>> {
    // Empty Origin only → Discord grants `rpc.local` (required for SET_ACTIVITY).
    // Origins like https://localhost can connect via rpc_origins but reject
    // unauthenticated SET_ACTIVITY, which looks "connected" with no presence.
    for port in 6463u16..=6472 {
        if let Some(ws) = ws_handshake(port, client_id, "") {
            return Some(ws);
        }
    }
    None
}

#[cfg(windows)]
fn ws_handshake(port: u16, client_id: &str, origin: &str) -> Option<Box<dyn DiscordTransport>> {
    let mut stream = TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().ok()?,
        Duration::from_millis(400),
    )
    .ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(2000)))
        .ok()?;
    stream
        .set_write_timeout(Some(Duration::from_millis(2000)))
        .ok()?;

    let key = {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        Instant::now().hash(&mut h);
        client_id.hash(&mut h);
        let bytes = h.finish().to_le_bytes();
        let mut raw = [0u8; 16];
        raw[..8].copy_from_slice(&bytes);
        raw[8..].copy_from_slice(b"SpiritVa");
        base64_encode(&raw)
    };

    let mut req = format!(
        "GET /?v=1&client_id={client_id}&encoding=json HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
    );
    if !origin.is_empty() {
        req.push_str("Origin: ");
        req.push_str(origin);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).ok()?;

    let header = read_http_header(&mut stream, Duration::from_millis(1500))?;
    if !header.contains("101") {
        return None;
    }

    let mut mask_key = [0u8; 4];
    {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        port.hash(&mut h);
        Instant::now().hash(&mut h);
        let n = h.finish();
        mask_key.copy_from_slice(&n.to_le_bytes()[..4]);
    }

    // READY may arrive immediately, or only after a JSON handshake frame (legacy).
    let ready = wait_ws_ready(&mut stream, &mask_key, client_id, Duration::from_millis(3000));
    if !ready {
        return None;
    }

    stream
        .set_read_timeout(Some(Duration::from_millis(1)))
        .ok()?;
    crate::hostlog::info(format!(
        "Discord RPC WebSocket ok (127.0.0.1:{port}, origin {})",
        if origin.is_empty() {
            "(none / rpc.local)"
        } else {
            origin
        }
    ));
    Some(Box::new(WsTransport { stream, mask_key }))
}

#[cfg(windows)]
fn wait_ws_ready(
    stream: &mut TcpStream,
    mask_key: &[u8; 4],
    client_id: &str,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    stream.set_read_timeout(Some(Duration::from_millis(200))).ok();
    let mut sent_handshake = false;
    while Instant::now() < deadline {
        match read_ws_frame(stream) {
            Ok(Some((opcode, payload))) => {
                if opcode == 8 {
                    return false;
                }
                if opcode == 9 {
                    let _ = write_ws_frame(stream, 10, &payload, mask_key);
                    continue;
                }
                let text = String::from_utf8_lossy(&payload);
                if text.contains("READY") {
                    return true;
                }
            }
            Ok(None) => {
                if !sent_handshake {
                    // Discord sometimes upgrades first, then expects a handshake frame.
                    let handshake = format!("{{\"v\":1,\"client_id\":\"{client_id}\"}}");
                    if !write_ws_frame(stream, 1, handshake.as_bytes(), mask_key) {
                        return false;
                    }
                    sent_handshake = true;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                if !sent_handshake {
                    let handshake = format!("{{\"v\":1,\"client_id\":\"{client_id}\"}}");
                    if !write_ws_frame(stream, 1, handshake.as_bytes(), mask_key) {
                        return false;
                    }
                    sent_handshake = true;
                    continue;
                }
                return false;
            }
        }
    }
    false
}

#[cfg(windows)]
fn read_http_header(stream: &mut TcpStream, timeout: Duration) -> Option<String> {
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while Instant::now() < deadline {
        match stream.read(&mut byte) {
            Ok(1) => {
                buf.push(byte[0]);
                if buf.len() >= 4
                    && buf[buf.len() - 4] == b'\r'
                    && buf[buf.len() - 3] == b'\n'
                    && buf[buf.len() - 2] == b'\r'
                    && buf[buf.len() - 1] == b'\n'
                {
                    return Some(String::from_utf8_lossy(&buf).into_owned());
                }
                if buf.len() > 4096 {
                    break;
                }
            }
            Ok(0) => break,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
            Ok(_) => {}
        }
    }
    if buf.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(&buf).into_owned())
    }
}

#[cfg(windows)]
fn write_ws_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8], mask_key: &[u8; 4]) -> bool {
    let mut frame = Vec::with_capacity(8 + payload.len());
    frame.push(0x80 | (opcode & 0x0f));
    if payload.len() <= 125 {
        frame.push(0x80 | payload.len() as u8);
    } else if payload.len() <= 65535 {
        frame.push(0x80 | 126);
        frame.push((payload.len() >> 8) as u8);
        frame.push(payload.len() as u8);
    } else {
        return false;
    }
    frame.extend_from_slice(mask_key);
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask_key[i & 3]);
    }
    stream.write_all(&frame).is_ok()
}

#[cfg(windows)]
fn read_ws_frame(stream: &mut TcpStream) -> Result<Option<(u8, Vec<u8>)>, ()> {
    let mut head = [0u8; 2];
    match stream.read_exact(&mut head) {
        Ok(()) => {}
        Err(e)
            if e.kind() == std::io::ErrorKind::WouldBlock
                || e.kind() == std::io::ErrorKind::TimedOut =>
        {
            return Ok(None);
        }
        Err(_) => return Err(()),
    }
    let opcode = head[0] & 0x0f;
    let masked = (head[1] & 0x80) != 0;
    let mut len = (head[1] & 0x7f) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext).map_err(|_| ())?;
        len = ((ext[0] as usize) << 8) | ext[1] as usize;
    } else if len == 127 {
        return Err(());
    }
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask).map_err(|_| ())?;
    }
    let mut payload = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut payload).map_err(|_| ())?;
        if masked {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mask[i & 3];
            }
        }
    }
    Ok(Some((opcode, payload)))
}

fn base64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8) | data[i + 2] as u32;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
        out.push(T[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = data.len() - i;
    if rem == 1 {
        let n = (data[i] as u32) << 16;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8);
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}
