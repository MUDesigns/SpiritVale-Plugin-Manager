//! Load enabled web-pack plugins into transparent always-on-top overlay webviews.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use tauri::http::{header::CONTENT_TYPE, Response};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default = "default_main")]
    pub main: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, alias = "catalogId")]
    pub catalog_id: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn default_main() -> String {
    "index.html".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub path: String,
    pub window_label: String,
}

static LOADED: Mutex<Option<HashMap<String, LoadedPlugin>>> = Mutex::new(None);

fn map() -> std::sync::MutexGuard<'static, Option<HashMap<String, LoadedPlugin>>> {
    let mut guard = LOADED.lock().expect("plugin map poisoned");
    if guard.is_none() {
        *guard = Some(HashMap::new());
    }
    guard
}

pub fn plugins_root(app: &AppHandle) -> Result<PathBuf, String> {
    crate::manager::plugins_dir(app)
}

pub fn read_manifest(dir: &Path) -> Result<PluginManifest, String> {
    let path = dir.join("manifest.json");
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("Missing manifest.json in {}: {e}", dir.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("Invalid manifest.json: {e}"))
}

fn window_label_for(id: &str) -> String {
    // Hyphen prefix matches capabilities `plugin-*` (underscore form kept in ACL too).
    let cleaned: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("plugin-{cleaned}")
}

/// Open overlay after the current IPC call returns (avoids main-thread deadlock).
pub fn schedule_enable(app: AppHandle, plugin_folder_id: String) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        let app_for_cb = app.clone();
        let id = plugin_folder_id.clone();
        if let Err(e) = app.run_on_main_thread(move || {
            if let Err(err) = enable_plugin(&app_for_cb, &id) {
                eprintln!("[SpiritVale] enable_plugin({id}) failed: {err}");
                let _ = app_for_cb.emit(
                    "sv://plugin-error",
                    serde_json::json!({ "id": id, "error": err }),
                );
            }
        }) {
            eprintln!("[SpiritVale] schedule_enable run_on_main_thread: {e}");
        }
    });
}

pub fn schedule_disable(app: AppHandle, plugin_folder_id: String) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        let app_for_cb = app.clone();
        let id = plugin_folder_id.clone();
        let _ = app.run_on_main_thread(move || {
            let _ = disable_plugin(&app_for_cb, &id);
        });
    });
}

pub fn enable_plugin(app: &AppHandle, plugin_folder_id: &str) -> Result<LoadedPlugin, String> {
    let root = plugins_root(app)?.join(plugin_folder_id);
    if !root.is_dir() {
        return Err(format!("Plugin folder not found: {}", root.display()));
    }
    let manifest = read_manifest(&root)?;
    let main = root.join(&manifest.main);
    if !main.is_file() {
        return Err(format!("Plugin main file missing: {}", main.display()));
    }

    let label = window_label_for(plugin_folder_id);
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.destroy();
    }

    // Custom protocol (not file://) so ES module scripts and relative assets load in WebView2.
    let url_str = format!(
        "svplugin://localhost/{}/{}",
        plugin_folder_id.trim_matches('/'),
        manifest.main.trim_start_matches('/')
    );
    let url: url::Url = url_str
        .parse()
        .map_err(|e: url::ParseError| e.to_string())?;

    let loaded_count = map().as_ref().map(|m| m.len()).unwrap_or(0) as f64;
    let pos_x = 48.0 + (loaded_count * 28.0);
    let pos_y = 48.0 + (loaded_count * 36.0);

    let bridge = format!(
        r#"
window.__SV_PLUGIN__ = {{
  folderId: {folder:?},
  id: {id:?},
  name: {name:?},
  version: {version:?}
}};
window.__SV_SPRITES_BASE__ = "svsprites://localhost/";
(function () {{
  // Never blank the HUD from focus events — the host shows/hides the window.
  function fit() {{
    try {{
      var el = document.getElementById('hud') || document.querySelector('.sv-hud-root') || document.body;
      if (!el) return;
      var r = el.getBoundingClientRect();
      var w = Math.max(120, Math.ceil(r.width + 8));
      var h = Math.max(48, Math.ceil(r.height + 8));
      var invoke = null;
      if (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke) {{
        invoke = window.__TAURI_INTERNALS__.invoke.bind(window.__TAURI_INTERNALS__);
      }} else if (window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke) {{
        invoke = window.__TAURI__.core.invoke.bind(window.__TAURI__.core);
      }}
      if (invoke) {{
        invoke('resize_plugin_window', {{ id: window.__SV_PLUGIN__.folderId, width: w, height: h }});
      }}
    }} catch (_) {{}}
  }}
  window.addEventListener('load', function () {{
    fit();
    setTimeout(fit, 80);
    setTimeout(fit, 300);
  }});
  if (window.ResizeObserver) {{
    try {{
      var ro = new ResizeObserver(function () {{ fit(); }});
      var startObs = function () {{
        var el = document.getElementById('hud') || document.querySelector('.sv-hud-root') || document.body;
        if (el) ro.observe(el);
      }};
      if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', startObs);
      else startObs();
    }} catch (_) {{}}
  }}
  function resolveListen() {{
    try {{
      if (window.__TAURI__ && window.__TAURI__.event && window.__TAURI__.event.listen) {{
        return window.__TAURI__.event.listen.bind(window.__TAURI__.event);
      }}
    }} catch (_) {{}}
    return null;
  }}
  function bindEvents() {{
    try {{
      var listen = resolveListen();
      if (!listen) return false;
      listen('sv://api', function (ev) {{
        window.dispatchEvent(new CustomEvent('sv-api', {{ detail: ev.payload }}));
      }});
      listen('sv://game-state', function (ev) {{
        window.dispatchEvent(new CustomEvent('sv-game-state', {{ detail: ev.payload }}));
        window.dispatchEvent(new CustomEvent('__sv_game_state', {{ detail: ev.payload }}));
      }});
      listen('sv://hud-interactive', function (ev) {{
        window.dispatchEvent(new CustomEvent('sv-hud-interactive', {{ detail: ev.payload }}));
      }});
      listen('sv://hotkey', function (ev) {{
        var payload = ev.payload;
        window.dispatchEvent(new CustomEvent('sv-hotkey', {{ detail: payload }}));
      }});
      return true;
    }} catch (_) {{
      return false;
    }}
  }}
  (function tryBindEvents() {{
    if (bindEvents()) return;
    var tries = 0;
    var timer = setInterval(function () {{
      tries += 1;
      if (bindEvents() || tries >= 50) clearInterval(timer);
    }}, 100);
  }})();
}})();
"#,
        folder = plugin_folder_id,
        id = manifest.id,
        name = manifest.name,
        version = manifest.version
    );

    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(&manifest.name)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .inner_size(520.0, 200.0)
        .position(pos_x, pos_y)
        .visible(true)
        .initialization_script(&bridge)
        .build()
        .map_err(|e| format!("Failed to open plugin window: {e}"))?;

    // Click-through after first paint so content can render/size.
    let win_for_click = window.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(350));
        let _ = win_for_click.set_ignore_cursor_events(true);
    });

    let loaded = LoadedPlugin {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        path: root.to_string_lossy().into_owned(),
        window_label: label,
    };

    if let Some(map) = map().as_mut() {
        map.insert(plugin_folder_id.to_string(), loaded.clone());
    }
    Ok(loaded)
}

pub fn disable_plugin(app: &AppHandle, plugin_folder_id: &str) -> Result<(), String> {
    let label = {
        let mut guard = map();
        let Some(map) = guard.as_mut() else {
            return Ok(());
        };
        map.remove(plugin_folder_id)
            .map(|p| p.window_label)
            .unwrap_or_else(|| window_label_for(plugin_folder_id))
    };
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.destroy();
    }
    Ok(())
}

pub fn set_click_through(app: &AppHandle, plugin_folder_id: &str, ignore: bool) -> Result<(), String> {
    let label = {
        let guard = map();
        guard
            .as_ref()
            .and_then(|m| m.get(plugin_folder_id))
            .map(|p| p.window_label.clone())
            .unwrap_or_else(|| window_label_for(plugin_folder_id))
    };
    if let Some(window) = app.get_webview_window(&label) {
        window
            .set_ignore_cursor_events(ignore)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

use std::sync::atomic::{AtomicBool, Ordering};

static HUDS_INTERACTIVE: AtomicBool = AtomicBool::new(false);

/// Toggle overlay mouse interactivity (global hotkey / Unlock HUDs).
pub fn toggle_all_interactive(app: &AppHandle) -> bool {
    let next = !HUDS_INTERACTIVE.load(Ordering::SeqCst);
    set_all_interactive(app, next);
    next
}

pub fn set_all_interactive(app: &AppHandle, interactive: bool) {
    HUDS_INTERACTIVE.store(interactive, Ordering::SeqCst);
    let _ = set_all_click_through(app, !interactive);
}

pub fn set_all_click_through(app: &AppHandle, ignore: bool) -> Result<(), String> {
    let labels: Vec<String> = map()
        .as_ref()
        .map(|m| m.values().map(|p| p.window_label.clone()).collect())
        .unwrap_or_default();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.set_ignore_cursor_events(ignore);
            let _ = window.emit(
                "sv://hud-interactive",
                serde_json::json!({ "interactive": !ignore }),
            );
            // Never steal focus across every HUD — that fights the game and flashes
            // always-on-top windows. Unlock only enables mouse; user clicks the HUD.
        }
    }
    // Keep overlays up while editing even if the game briefly loses foreground.
    if !ignore {
        set_all_visible(app, true);
    }
    let _ = app.emit(
        "sv://hud-interactive",
        serde_json::json!({ "interactive": !ignore }),
    );
    Ok(())
}

pub fn resize_plugin_window(
    app: &AppHandle,
    plugin_folder_id: &str,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let label = {
        let guard = map();
        guard
            .as_ref()
            .and_then(|m| m.get(plugin_folder_id))
            .map(|p| p.window_label.clone())
            .unwrap_or_else(|| window_label_for(plugin_folder_id))
    };
    if let Some(window) = app.get_webview_window(&label) {
        use tauri::Size::Logical;
        window
            .set_size(Logical(tauri::LogicalSize::new(
                width.clamp(1.0, 2400.0),
                height.clamp(1.0, 1600.0),
            )))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Begin native window drag for a plugin overlay (called from HUD drag handle).
pub fn start_plugin_window_drag(app: &AppHandle, plugin_folder_id: &str) -> Result<(), String> {
    let label = {
        let guard = map();
        guard
            .as_ref()
            .and_then(|m| m.get(plugin_folder_id))
            .map(|p| p.window_label.clone())
            .unwrap_or_else(|| window_label_for(plugin_folder_id))
    };
    let window = app
        .get_webview_window(&label)
        .ok_or_else(|| format!("Plugin window not found: {label}"))?;
    // Ensure the window can receive the drag gesture.
    let _ = window.set_ignore_cursor_events(false);
    window.start_dragging().map_err(|e| e.to_string())
}

pub fn set_all_visible(app: &AppHandle, visible: bool) {
    let labels: Vec<String> = map()
        .as_ref()
        .map(|m| m.values().map(|p| p.window_label.clone()).collect())
        .unwrap_or_default();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            if visible {
                let _ = window.show();
            } else {
                let _ = window.hide();
            }
        }
    }
}

static FOCUS_WATCHER: Mutex<bool> = Mutex::new(false);

/// Poll focus and hide overlay windows when neither the game, manager, nor HUDs are up front.
pub fn start_focus_watcher(app: AppHandle) {
    let mut started = FOCUS_WATCHER.lock().expect("focus watcher");
    if *started {
        return;
    }
    *started = true;
    drop(started);
    thread::spawn(move || {
        let mut last = true;
        loop {
            let show = should_show_overlays(&app);
            if show != last {
                set_all_visible(&app, show);
                last = show;
            }
            thread::sleep(Duration::from_millis(400));
        }
    });
}

pub fn huds_interactive() -> bool {
    HUDS_INTERACTIVE.load(Ordering::SeqCst)
}

fn should_show_overlays(app: &AppHandle) -> bool {
    // Editing / unlocked: never hide — otherwise clicking a HUD (game loses
    // foreground) immediately hides the window and flashes forever.
    if HUDS_INTERACTIVE.load(Ordering::SeqCst) {
        return true;
    }
    if !crate::manager::is_game_running() {
        return true;
    }
    if crate::capture::is_spiritvale_foreground_public() {
        return true;
    }
    if foreground_is_our_process() {
        return true;
    }
    if let Some(main) = app.get_webview_window("main") {
        if main.is_focused().unwrap_or(false) {
            return true;
        }
    }
    let labels: Vec<String> = map()
        .as_ref()
        .map(|m| m.values().map(|p| p.window_label.clone()).collect())
        .unwrap_or_default();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            if window.is_focused().unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

/// True when the foreground HWND belongs to this process (manager or overlay webview).
fn foreground_is_our_process() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        unsafe {
            let hwnd: HWND = GetForegroundWindow();
            if hwnd.is_null() {
                return false;
            }
            let mut pid: u32 = 0;
            let _ = GetWindowThreadProcessId(hwnd, &mut pid);
            pid != 0 && pid == GetCurrentProcessId()
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn list_loaded() -> Vec<LoadedPlugin> {
    map()
        .as_ref()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default()
}

pub fn sync_enabled_from_registry(app: &AppHandle) -> Result<(), String> {
    let mods = crate::manager::list_mods(app)?;
    for m in mods {
        if m.installed {
            schedule_enable(app.clone(), m.id);
        } else {
            let _ = disable_plugin(app, &m.id);
        }
    }
    Ok(())
}

fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "map" => "application/json",
        _ => "application/octet-stream",
    }
}

/// Serve installed plugin files for overlay webviews (`svplugin://localhost/{id}/...`).
pub fn handle_svplugin_request(app: &AppHandle, uri: &str) -> Result<Response<Vec<u8>>, String> {
    let parsed: url::Url = uri.parse().map_err(|e: url::ParseError| e.to_string())?;
    let path = parsed.path().trim_start_matches('/');
    let mut parts = path.splitn(2, '/');
    let folder = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("index.html");
    if folder.is_empty() || folder.contains("..") || rest.contains("..") {
        return Err("Invalid plugin asset path".into());
    }

    let root = plugins_root(app)?.join(folder);
    let file = root.join(rest);
    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("Plugin not found: {e}"))?;
    let canon_file = file
        .canonicalize()
        .map_err(|e| format!("Asset not found: {e}"))?;
    if !canon_file.starts_with(&canon_root) {
        return Err("Path escapes plugin folder".into());
    }

    let bytes = fs::read(&canon_file).map_err(|e| e.to_string())?;
    Response::builder()
        .header(CONTENT_TYPE, guess_mime(&canon_file))
        .header("Access-Control-Allow-Origin", "*")
        .body(bytes)
        .map_err(|e| e.to_string())
}
