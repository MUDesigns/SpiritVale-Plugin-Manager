//! Load enabled web-pack plugins into transparent always-on-top overlay webviews.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use tauri::http::{header::CONTENT_TYPE, Response};
use tauri::{
    AppHandle, Emitter, LogicalPosition, Manager, PhysicalPosition, Position, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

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
    #[serde(default)]
    pub config_window_label: String,
    #[serde(default)]
    pub part_window_labels: Vec<String>,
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

fn config_label_for(id: &str) -> String {
    format!("{}-cfg", window_label_for(id))
}

fn overlay_labels() -> Vec<String> {
    map()
        .as_ref()
        .map(|m| {
            m.values()
                .flat_map(|p| {
                    let mut labels = vec![p.window_label.clone()];
                    if !p.config_window_label.is_empty() {
                        labels.push(p.config_window_label.clone());
                    }
                    labels.extend(p.part_window_labels.iter().cloned());
                    labels
                })
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn sanitize_part_id(part: &str) -> Result<String, String> {
    let cleaned: String = part
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_string();
    if cleaned.is_empty() || cleaned.len() > 32 {
        return Err("Invalid overlay part id".into());
    }
    Ok(cleaned)
}

fn part_label_for(folder_id: &str, part: &str) -> String {
    format!("{}-p-{}", window_label_for(folder_id), part)
}

fn layout_key_for_part(folder_id: &str, part: &str) -> String {
    format!("{folder_id}::part:{part}")
}

fn remember_part_label(folder_id: &str, label: &str) {
    if let Some(map) = map().as_mut() {
        if let Some(plugin) = map.get_mut(folder_id) {
            if !plugin.part_window_labels.iter().any(|l| l == label) {
                plugin.part_window_labels.push(label.to_string());
            }
        }
    }
}

fn forget_part_label(folder_id: &str, label: &str) {
    if let Some(map) = map().as_mut() {
        if let Some(plugin) = map.get_mut(folder_id) {
            plugin.part_window_labels.retain(|l| l != label);
        }
    }
}

fn destroy_part_windows_for(app: &AppHandle, folder_id: &str) {
    let prefix = format!("{}-p-", window_label_for(folder_id));
    let labels: Vec<String> = overlay_labels()
        .into_iter()
        .filter(|l| l.starts_with(&prefix))
        .collect();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            if let Some(key) = layout_key_for_label(&label) {
                queue_layout_from_window(&key, &window);
            }
            let _ = window.destroy();
        }
        forget_part_label(folder_id, &label);
    }
}

/// Run window create/show after the current IPC call returns (avoids WebView deadlock).
fn schedule_on_main<F>(app: AppHandle, work: F)
where
    F: FnOnce() + Send + 'static,
{
    thread::spawn(move || {
        if let Err(e) = app.run_on_main_thread(work) {
            crate::hostlog::error(format!("run_on_main_thread failed: {e}"));
        }
    });
}

/// Open overlay after the current IPC call returns (avoids main-thread deadlock).
pub fn schedule_enable(app: AppHandle, plugin_folder_id: String) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        let app_for_cb = app.clone();
        let id = plugin_folder_id.clone();
        if let Err(e) = app.run_on_main_thread(move || {
            crate::hostlog::info(format!("enable_plugin({id})"));
            if let Err(err) = enable_plugin(&app_for_cb, &id) {
                crate::hostlog::error(format!("enable_plugin({id}) failed: {err}"));
                let _ = app_for_cb.emit(
                    "sv://plugin-error",
                    serde_json::json!({ "id": id, "error": err }),
                );
            }
        }) {
            crate::hostlog::error(format!("schedule_enable run_on_main_thread: {e}"));
        }
    });
}

fn sprites_base_url() -> &'static str {
    #[cfg(windows)]
    {
        "http://svsprites.localhost/"
    }
    #[cfg(not(windows))]
    {
        "svsprites://localhost/"
    }
}

fn plugin_init_script(
    folder: &str,
    manifest: &PluginManifest,
    surface: &str,
    part: Option<&str>,
) -> String {
    let part_js = match part {
        Some(p) => format!("\"{}\"", p.replace(['\\', '"'], "")),
        None => "null".to_string(),
    };
    format!(
        r#"
window.__SV_PLUGIN__ = {{
  folderId: {folder:?},
  id: {id:?},
  name: {name:?},
  version: {version:?},
  surface: {surface:?},
  part: {part_js},
  hudsInteractive: {interactive}
}};
window.__SV_SPRITES_BASE__ = {sprites_base:?};
try {{
  document.documentElement.classList.add('sv-surface-' + {surface:?});
  if (window.__SV_PLUGIN__.part) {{
    document.documentElement.classList.add('sv-part-' + window.__SV_PLUGIN__.part);
  }}
}} catch (_) {{}}
try {{
  var svOverflow = document.createElement('style');
  svOverflow.textContent = 'html,body,#app,.sv-hud-root{{overflow:hidden!important;scrollbar-width:none}}html::-webkit-scrollbar,body::-webkit-scrollbar{{width:0!important;height:0!important;display:none!important}}';
  (document.head || document.documentElement).appendChild(svOverflow);
}} catch (_) {{}}
(function () {{
  var lastW = 0, lastH = 0, lastSX = 0, lastSY = 0, fitTimer = 0;
  function contentBox(el) {{
    var origin = el.getBoundingClientRect();
    var minL = 0, minT = 0;
    var maxR = origin.width;
    var maxB = origin.height;
    function walk(node) {{
      var r = node.getBoundingClientRect();
      if (r.width > 0 || r.height > 0) {{
        minL = Math.min(minL, r.left - origin.left);
        minT = Math.min(minT, r.top - origin.top);
        maxR = Math.max(maxR, r.right - origin.left);
        maxB = Math.max(maxB, r.bottom - origin.top);
      }}
      for (var i = 0; i < node.children.length; i++) walk(node.children[i]);
    }}
    walk(el);
    return {{
      shiftX: Math.max(0, -minL),
      shiftY: Math.max(0, -minT),
      width: Math.max(1, maxR - minL),
      height: Math.max(1, maxB - minT)
    }};
  }}
  function fit() {{
    try {{
      if (window.__SV_HUD_SHELL__) return;
      var el = (window.__SV_PLUGIN__ && window.__SV_PLUGIN__.surface === 'config')
        ? (document.getElementById('config') || document.body)
        : (document.getElementById('hud') || document.querySelector('.sv-hud-root') || document.body);
      if (!el) return;
      el.style.paddingLeft = '0px';
      el.style.paddingTop = '0px';
      var box = contentBox(el);
      var sx = Math.max(0, Math.ceil(box.shiftX));
      var sy = Math.max(0, Math.ceil(box.shiftY));
      el.style.paddingLeft = sx ? (sx + 'px') : '';
      el.style.paddingTop = sy ? (sy + 'px') : '';
      var w = Math.max(120, Math.ceil(box.width + 8));
      var h = Math.max(48, Math.ceil(box.height + 8));
      var dx = sx - lastSX;
      var dy = sy - lastSY;
      if (w === lastW && h === lastH && dx === 0 && dy === 0) return;
      lastW = w; lastH = h; lastSX = sx; lastSY = sy;
      var invoke = null;
      if (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke) {{
        invoke = window.__TAURI_INTERNALS__.invoke.bind(window.__TAURI_INTERNALS__);
      }} else if (window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke) {{
        invoke = window.__TAURI__.core.invoke.bind(window.__TAURI__.core);
      }}
      if (invoke) {{
        invoke('resize_plugin_window', {{
          id: window.__SV_PLUGIN__.folderId,
          width: w,
          height: h,
          shiftX: dx,
          shiftY: dy
        }});
      }}
    }} catch (_) {{}}
  }}
  function scheduleFit() {{
    if (fitTimer) return;
    fitTimer = setTimeout(function () {{ fitTimer = 0; fit(); }}, 50);
  }}
  window.addEventListener('load', function () {{
    fit();
    setTimeout(fit, 80);
    setTimeout(fit, 300);
  }});
  if (window.ResizeObserver) {{
    try {{
      var ro = new ResizeObserver(function () {{ scheduleFit(); }});
      var startObs = function () {{
        var el = (window.__SV_PLUGIN__ && window.__SV_PLUGIN__.surface === 'config')
          ? (document.getElementById('config') || document.body)
          : (document.getElementById('hud') || document.querySelector('.sv-hud-root') || document.body);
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
      function onApi(ev) {{
        window.dispatchEvent(new CustomEvent('sv-api', {{ detail: ev.payload }}));
      }}
      listen('__sv_game_state', onApi);
      try {{ listen('sv://api', onApi); }} catch (_) {{}}
      listen('sv://game-state', function (ev) {{
        window.dispatchEvent(new CustomEvent('sv-game-state', {{ detail: ev.payload }}));
        window.dispatchEvent(new CustomEvent('__sv_game_state', {{ detail: ev.payload }}));
      }});
      function forThisPlugin(payload) {{
        if (!payload || typeof payload !== 'object') return true;
        var t = payload.id || payload.folderId || payload.pluginId;
        var p = window.__SV_PLUGIN__ || {{}};
        if (t && t !== p.folderId && t !== p.id) return false;
        if (Object.prototype.hasOwnProperty.call(payload, 'part')) {{
          var want = payload.part == null ? '' : String(payload.part);
          var have = p.part == null ? '' : String(p.part);
          if (want !== have) return false;
        }}
        return true;
      }}
      listen('sv://plugin-ui', function (ev) {{
        if (!forThisPlugin(ev.payload)) return;
        window.dispatchEvent(new CustomEvent('sv-plugin-ui', {{ detail: ev.payload }}));
        window.dispatchEvent(new CustomEvent('sv-hud-interactive', {{ detail: ev.payload }}));
      }});
      listen('sv://hud-interactive', function (ev) {{
        if (!forThisPlugin(ev.payload)) return;
        window.dispatchEvent(new CustomEvent('sv-hud-interactive', {{ detail: ev.payload }}));
      }});
      listen('sv://hotkey', function (ev) {{
        var payload = ev.payload;
        if (!forThisPlugin(payload)) return;
        window.dispatchEvent(new CustomEvent('sv-hotkey', {{ detail: payload }}));
      }});
      listen('sv://plugin-scale', function (ev) {{
        if (!forThisPlugin(ev.payload)) return;
        window.dispatchEvent(new CustomEvent('sv-plugin-scale', {{ detail: ev.payload }}));
      }});
      listen('sv://plugin-scale-end', function (ev) {{
        if (!forThisPlugin(ev.payload)) return;
        window.dispatchEvent(new CustomEvent('sv-plugin-scale-end', {{ detail: ev.payload }}));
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
        folder = folder,
        id = manifest.id,
        name = manifest.name,
        version = manifest.version,
        surface = surface,
        part_js = part_js,
        sprites_base = sprites_base_url(),
        interactive = if HUDS_INTERACTIVE.load(Ordering::SeqCst) {
            "true"
        } else {
            "false"
        },
    )
}

static CONFIG_OPEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn config_open_set() -> std::sync::MutexGuard<'static, Option<HashSet<String>>> {
    let mut guard = CONFIG_OPEN.lock().expect("config open");
    if guard.is_none() {
        *guard = Some(HashSet::new());
    }
    guard
}

fn mark_config_open(label: &str, open: bool) {
    let mut guard = config_open_set();
    let set = guard.as_mut().expect("config open");
    if open {
        set.insert(label.to_string());
    } else {
        set.remove(label);
    }
}

fn config_is_open(label: &str) -> bool {
    CONFIG_OPEN
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.contains(label)))
        .unwrap_or(false)
}

fn close_all_configs(app: &AppHandle) {
    {
        let mut guard = config_open_set();
        if let Some(set) = guard.as_mut() {
            set.clear();
        }
    }
    for label in overlay_labels() {
        if !label.ends_with("-cfg") {
            continue;
        }
        destroy_config_window(app, &label);
    }
}

fn destroy_config_window(app: &AppHandle, label: &str) {
    mark_config_open(label, false);
    if let Some(window) = app.get_webview_window(label) {
        if window.destroy().is_err() {
            let _ = window.hide();
        }
    }
}

fn part_starts_click_through() -> bool {
    !HUDS_INTERACTIVE.load(Ordering::SeqCst)
}

fn part_position_beside_hud(app: &AppHandle, hud_label: &str, part: &str) -> (f64, f64) {
    let extra = match part {
        "hp" => 28.0,
        "mp" => 56.0,
        "cast" => 84.0,
        "buffs" => 112.0,
        "debuffs" => 140.0,
        _ => 0.0,
    };
    let Some(hud) = app.get_webview_window(hud_label) else {
        return (80.0, 120.0 + extra);
    };
    let scale = hud.scale_factor().unwrap_or(1.0);
    let pos = hud
        .outer_position()
        .ok()
        .map(|p| p.to_logical::<f64>(scale));
    // Sit to the left of the nameplate. Config stays on the right.
    let width = 240.0;
    match pos {
        Some(p) => (p.x - width - 12.0, p.y + extra),
        None => (80.0, 120.0 + extra),
    }
}

fn place_part_window(
    app: &AppHandle,
    hud_label: &str,
    window: &WebviewWindow,
    layout_key: &str,
    part: &str,
    x: Option<f64>,
    y: Option<f64>,
) {
    if let (Some(px), Some(py)) = (x, y) {
        let _ = window.set_position(Position::Logical(LogicalPosition::new(px, py)));
        if window_on_any_monitor(app, window) {
            return;
        }
    }
    if crate::manager::load_overlay_layout(app, layout_key).is_some() {
        place_overlay_window(app, window, layout_key);
        if window_on_any_monitor(app, window) {
            let scale = window.scale_factor().unwrap_or(1.0);
            let part_x = window
                .outer_position()
                .ok()
                .map(|p| p.to_logical::<f64>(scale).x);
            let hud_x = app.get_webview_window(hud_label).and_then(|hud| {
                let hs = hud.scale_factor().unwrap_or(1.0);
                hud.outer_position()
                    .ok()
                    .map(|p| p.to_logical::<f64>(hs).x)
            });
            // Old saves parked parts under/right of the plate. Snap those left.
            if part_x.zip(hud_x).is_none_or(|(px, hx)| px <= hx - 20.0) {
                return;
            }
        }
    }
    let (px, py) = part_position_beside_hud(app, hud_label, part);
    let _ = window.set_position(Position::Logical(LogicalPosition::new(px, py)));
}

fn config_position_beside_hud(app: &AppHandle, hud_label: &str) -> (f64, f64) {
    let Some(hud) = app.get_webview_window(hud_label) else {
        return (160.0, 120.0);
    };
    let scale = hud.scale_factor().unwrap_or(1.0);
    let pos = hud
        .outer_position()
        .ok()
        .map(|p| p.to_logical::<f64>(scale));
    let width = hud
        .outer_size()
        .ok()
        .map(|s| s.to_logical::<f64>(scale).width)
        .unwrap_or(0.0);
    match pos {
        Some(p) => (p.x + width + 16.0, p.y),
        None => (160.0, 120.0),
    }
}

fn place_config_window(app: &AppHandle, hud_label: &str, window: &WebviewWindow) {
    let (x, y) = config_position_beside_hud(app, hud_label);
    let _ = window.set_position(Position::Logical(LogicalPosition::new(x, y)));
    apply_overlay_pointer(window, false);
    let _ = window.show();
    reassert_topmost(window);
    let _ = window.set_focus();
}

fn raise_open_configs(app: &AppHandle) {
    for label in overlay_labels() {
        if !label.ends_with("-cfg") || !config_is_open(&label) {
            continue;
        }
        if let Some(window) = app.get_webview_window(&label) {
            apply_overlay_pointer(&window, false);
            let _ = window.show();
            reassert_topmost(&window);
        }
    }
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
    destroy_part_windows_for(app, plugin_folder_id);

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

    let bridge = plugin_init_script(plugin_folder_id, &manifest, "hud", None);

    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(&manifest.name)
        .decorations(false)
        .transparent(true)
        .background_color(overlay_clear())
        .shadow(false)
        .accept_first_mouse(true)
        .focused(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .inner_size(520.0, 200.0)
        .position(pos_x, pos_y)
        .visible(false)
        .focusable(false)
        .initialization_script(&bridge)
        .build()
        .map_err(|e| format!("Failed to open plugin window: {e}"))?;

    place_overlay_window(app, &window, plugin_folder_id);

    let loaded = LoadedPlugin {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        path: root.to_string_lossy().into_owned(),
        window_label: label,
        config_window_label: config_label_for(plugin_folder_id),
        part_window_labels: Vec::new(),
    };

    if let Some(map) = map().as_mut() {
        map.insert(plugin_folder_id.to_string(), loaded.clone());
    }

    apply_overlay_pointer(&window, !HUDS_INTERACTIVE.load(Ordering::SeqCst));
    reveal_overlay_if_allowed(&window);
    queue_layout_from_window(plugin_folder_id, &window);

    // Click-through after first paint so content can render/size.
    // Skip if HUDs are already unlocked — otherwise Unlock HUDs loses the race.
    let win_for_click = window.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(350));
        if !HUDS_INTERACTIVE.load(Ordering::SeqCst) {
            apply_overlay_pointer(&win_for_click, true);
        }
    });

    Ok(loaded)
}

pub fn disable_plugin(app: &AppHandle, plugin_folder_id: &str) -> Result<(), String> {
    let (hud_label, cfg_label, part_labels, folder_key, clear_discord) = {
        let mut guard = map();
        let Some(map) = guard.as_mut() else {
            return Ok(());
        };
        let key = if map.contains_key(plugin_folder_id) {
            Some(plugin_folder_id.to_string())
        } else {
            map.iter()
                .find(|(_, plugin)| {
                    plugin.id == plugin_folder_id
                        || plugin.window_label == window_label_for(plugin_folder_id)
                })
                .map(|(k, _)| k.clone())
        };
        if let Some(key) = key {
            let plugin = map.remove(&key);
            let clear_discord = plugin
                .as_ref()
                .map(|p| p.id == "local.spiritvale.discordrpc" || p.id.contains("discordrpc"))
                .unwrap_or_else(|| {
                    key.contains("discord") || plugin_folder_id.contains("discord")
                });
            let hud = plugin
                .as_ref()
                .map(|p| p.window_label.clone())
                .unwrap_or_else(|| window_label_for(plugin_folder_id));
            let parts = plugin
                .as_ref()
                .map(|p| p.part_window_labels.clone())
                .unwrap_or_default();
            let cfg = plugin
                .map(|p| p.config_window_label)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| config_label_for(plugin_folder_id));
            (hud, cfg, parts, key, clear_discord)
        } else {
            (
                window_label_for(plugin_folder_id),
                config_label_for(plugin_folder_id),
                Vec::new(),
                plugin_folder_id.to_string(),
                plugin_folder_id.contains("discord"),
            )
        }
    };
    if let Some(existing) = app.get_webview_window(&hud_label) {
        queue_layout_from_window(&folder_key, &existing);
        flush_overlay_layouts(app);
        let _ = existing.destroy();
    }
    for label in part_labels {
        if let Some(existing) = app.get_webview_window(&label) {
            let prefix = format!("{}-p-", window_label_for(&folder_key));
            let part = label.strip_prefix(&prefix).unwrap_or("part");
            queue_layout_from_window(&layout_key_for_part(&folder_key, part), &existing);
            let _ = existing.destroy();
        }
    }
    if let Some(existing) = app.get_webview_window(&cfg_label) {
        mark_config_open(&cfg_label, false);
        let _ = existing.destroy();
    }
    if clear_discord {
        crate::discord_rpc::clear_presence();
    }
    Ok(())
}

/// Resolve a loaded plugin by folder id, manifest id, or window label.
fn resolve_loaded(id: &str) -> Option<(String, LoadedPlugin)> {
    let guard = map();
    let map = guard.as_ref()?;
    if let Some(plugin) = map.get(id) {
        return Some((id.to_string(), plugin.clone()));
    }
    map.iter()
        .find(|(_, plugin)| {
            plugin.id == id
                || plugin.window_label == id
                || plugin.window_label == window_label_for(id)
        })
        .map(|(key, plugin)| (key.clone(), plugin.clone()))
}

fn resolve_plugin_window(app: &AppHandle, id: &str) -> Option<tauri::WebviewWindow> {
    let label = resolve_loaded(id)
        .map(|(_, plugin)| plugin.window_label)
        .unwrap_or_else(|| window_label_for(id));
    app.get_webview_window(&label)
}

pub fn set_click_through(
    app: &AppHandle,
    caller: Option<&tauri::WebviewWindow>,
    plugin_folder_id: &str,
    ignore: bool,
) -> Result<(), String> {
    let window = if let Some(caller) = caller.filter(|w| w.label().starts_with("plugin-")) {
        caller.clone()
    } else {
        match resolve_plugin_window(app, plugin_folder_id) {
            Some(w) => w,
            None => return Ok(()),
        }
    };
    // Part windows boot after Unlock HUDs. Their JS used to call ignore=true
    // before hearing the global unlock event; do not let that relock the overlay.
    let click_through = ignore && !HUDS_INTERACTIVE.load(Ordering::SeqCst);
    apply_overlay_pointer(&window, click_through);
    // Keep overlays painted after lock. set_focusable(false) hides WebView2
    // windows on Windows, which made every HUD vanish on the second F2.
    show_overlay_inactive(&window);
    Ok(())
}

use std::sync::atomic::{AtomicBool, Ordering};

static HUDS_INTERACTIVE: AtomicBool = AtomicBool::new(false);
static RELOAD_BUSY: AtomicBool = AtomicBool::new(false);
static OVERLAYS_HIDDEN: AtomicBool = AtomicBool::new(false);
static LAST_OVERLAY_TOGGLE: Mutex<Option<Instant>> = Mutex::new(None);

fn overlay_clear() -> tauri::webview::Color {
    tauri::webview::Color(0, 0, 0, 0)
}

/// Toggle overlay mouse interactivity (global hotkey / Unlock HUDs).
pub fn toggle_all_interactive(app: &AppHandle) -> bool {
    let next = !HUDS_INTERACTIVE.load(Ordering::SeqCst);
    set_all_interactive(app, next);
    next
}

pub fn set_all_interactive(app: &AppHandle, interactive: bool) {
    HUDS_INTERACTIVE.store(interactive, Ordering::SeqCst);
    let _ = set_all_click_through(app, !interactive);
    if interactive {
        OVERLAYS_HIDDEN.store(false, Ordering::SeqCst);
        set_all_visible(app, true);
    }
    if !interactive {
        close_all_configs(app);
    }
}

/// F2 / Ctrl+F2 from the global-shortcut thread. Window ops must run on main.
pub fn schedule_toggle_interactive(app: AppHandle) {
    schedule_on_main(app.clone(), move || {
        let on = toggle_all_interactive(&app);
        let _ = app.emit(
            "sv://hotkey",
            serde_json::json!({ "key": "hud-interactive", "interactive": on }),
        );
    });
}

/// Hide or show one plugin overlay. The plugin stays enabled.
pub fn set_plugin_hud_hidden(app: &AppHandle, id: &str, hidden: bool) -> Result<bool, String> {
    let folder = resolve_loaded(id)
        .map(|(key, _)| key)
        .unwrap_or_else(|| id.trim().to_string());
    if folder.is_empty() {
        return Err("Missing plugin id".into());
    }
    crate::manager::set_hud_hidden(app, &folder, hidden);
    if hidden {
        let _ = close_plugin_config(app, &folder);
    }
    let labels = resolve_loaded(&folder)
        .map(|(_, plugin)| {
            let mut labels = vec![plugin.window_label];
            if !plugin.config_window_label.is_empty() {
                labels.push(plugin.config_window_label);
            }
            labels.extend(plugin.part_window_labels);
            labels
        })
        .unwrap_or_else(|| vec![window_label_for(&folder)]);
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            if hidden {
                hide_overlay(&window);
            } else if label.ends_with("-cfg") {
                continue;
            } else {
                show_overlay_inactive(&window);
                reassert_topmost(&window);
            }
        }
    }
    let _ = app.emit(
        "sv://plugin-hud-hidden",
        serde_json::json!({ "id": folder, "hidden": hidden }),
    );
    crate::hostlog::info(format!("plugin hud hidden={hidden} id={folder}"));
    Ok(hidden)
}

/// Ctrl+H: hide or show every overlay HUD (does not disable plugins).
pub fn toggle_overlays_hidden(app: &AppHandle) -> bool {
    if let Ok(mut last) = LAST_OVERLAY_TOGGLE.lock() {
        if let Some(at) = *last {
            if at.elapsed() < Duration::from_millis(280) {
                return OVERLAYS_HIDDEN.load(Ordering::SeqCst);
            }
        }
        *last = Some(Instant::now());
    }
    let next = !OVERLAYS_HIDDEN.load(Ordering::SeqCst);
    OVERLAYS_HIDDEN.store(next, Ordering::SeqCst);
    set_all_visible(app, !next);
    crate::hostlog::info(format!(
        "overlays hidden={next} windows={}",
        overlay_labels().len()
    ));
    next
}

pub fn schedule_toggle_overlays_hidden(app: AppHandle) {
    schedule_on_main(app.clone(), move || {
        let hidden = toggle_overlays_hidden(&app);
        let _ = app.emit(
            "sv://hotkey",
            serde_json::json!({ "key": "toggle-overlays", "hidden": hidden }),
        );
    });
}

pub fn set_all_click_through(app: &AppHandle, ignore: bool) -> Result<(), String> {
    let labels = overlay_labels();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            if label.ends_with("-cfg") {
                if ignore || !config_is_open(&label) {
                    let _ = window.hide();
                } else {
                    apply_overlay_pointer(&window, false);
                }
                continue;
            }
            apply_overlay_pointer(&window, ignore);
            show_overlay_inactive(&window);
            let _ = window.emit(
                "sv://hud-interactive",
                serde_json::json!({ "interactive": !ignore }),
            );
        }
    }
    if !OVERLAYS_HIDDEN.load(Ordering::SeqCst) {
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
    caller: Option<&tauri::WebviewWindow>,
    plugin_folder_id: &str,
    width: f64,
    height: f64,
    shift_x: Option<f64>,
    shift_y: Option<f64>,
) -> Result<(), String> {
    let window = if let Some(caller) = caller.filter(|w| w.label().starts_with("plugin-")) {
        caller.clone()
    } else {
        match resolve_plugin_window(app, plugin_folder_id) {
            Some(w) => w,
            None => return Ok(()),
        }
    };
    let dx = shift_x.unwrap_or(0.0);
    let dy = shift_y.unwrap_or(0.0);
    if dx.abs() > 0.5 || dy.abs() > 0.5 {
        if let Ok(pos) = window.outer_position() {
            let scale = window.scale_factor().unwrap_or(1.0);
            let nx = pos.x - (dx * scale).round() as i32;
            let ny = pos.y - (dy * scale).round() as i32;
            let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
                nx, ny,
            )));
        }
    }
    use tauri::Size::Logical;
    // Part overlays can measure 0×0 before their bar/name paints; 1×1 is invisible.
    let part = window.label().contains("-p-");
    let min_w = if part { 80.0 } else { 1.0 };
    let min_h = if part { 32.0 } else { 1.0 };
    window
        .set_size(Logical(tauri::LogicalSize::new(
            width.clamp(min_w, 3840.0),
            height.clamp(min_h, 2160.0),
        )))
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Begin native window drag for a plugin overlay (called from HUD drag handle).
/// Prefer the invoking overlay HWND so the drag starts on the same mouse-down.
/// When screen coordinates are provided, start a JS-driven move session instead
/// of OS startDragging (transparent WebView2 windows ignore that gesture).
pub fn start_plugin_window_drag(
    app: &AppHandle,
    caller: &tauri::WebviewWindow,
    plugin_folder_id: Option<&str>,
    screen_x: Option<f64>,
    screen_y: Option<f64>,
) -> Result<(), String> {
    let window = resolve_drag_window(app, caller, plugin_folder_id)?;
    let _ = window.set_ignore_cursor_events(false);
    apply_overlay_pointer(&window, false);
    if let (Some(sx), Some(sy)) = (screen_x, screen_y) {
        begin_move_session(&window, sx, sy)?;
        return Ok(());
    }
    window.start_dragging().map_err(|e| e.to_string())
}

pub fn move_plugin_window_drag(
    app: &AppHandle,
    caller: &tauri::WebviewWindow,
    plugin_folder_id: Option<&str>,
    screen_x: f64,
    screen_y: f64,
) -> Result<(), String> {
    let window = resolve_drag_window(app, caller, plugin_folder_id)?;
    apply_move_session(&window, screen_x, screen_y)
}

fn resolve_drag_window(
    app: &AppHandle,
    caller: &tauri::WebviewWindow,
    plugin_folder_id: Option<&str>,
) -> Result<tauri::WebviewWindow, String> {
    if caller.label().starts_with("plugin-") {
        Ok(caller.clone())
    } else if let Some(id) = plugin_folder_id {
        resolve_plugin_window(app, id)
            .ok_or_else(|| format!("Plugin window not found: {id}"))
    } else {
        Ok(caller.clone())
    }
}

static DRAG_SESSION: Mutex<Option<(String, f64, f64)>> = Mutex::new(None);

fn begin_move_session(window: &tauri::WebviewWindow, screen_x: f64, screen_y: f64) -> Result<(), String> {
    let scale = window.scale_factor().unwrap_or(1.0);
    let pos = window.outer_position().map_err(|e| e.to_string())?;
    let logical = pos.to_logical::<f64>(scale);
    *DRAG_SESSION.lock().expect("drag session") =
        Some((window.label().to_string(), screen_x - logical.x, screen_y - logical.y));
    Ok(())
}

fn apply_move_session(
    window: &tauri::WebviewWindow,
    screen_x: f64,
    screen_y: f64,
) -> Result<(), String> {
    let guard = DRAG_SESSION.lock().expect("drag session");
    let Some((label, ox, oy)) = guard.as_ref() else {
        return Ok(());
    };
    if label != window.label() {
        return Ok(());
    }
    let x = screen_x - *ox;
    let y = screen_y - *oy;
    drop(guard);
    window
        .set_position(Position::Logical(LogicalPosition::new(x, y)))
        .map_err(|e| e.to_string())?;
    if let Some(folder) = layout_key_for_label(window.label()) {
        queue_layout_from_window(&folder, window);
    }
    Ok(())
}

fn overlay_folder_id(plugin_folder_id: Option<&str>, window: &WebviewWindow) -> String {
    plugin_folder_id
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| {
            layout_key_for_label(window.label()).map(|key| {
                key.split("::part:")
                    .next()
                    .unwrap_or(key.as_str())
                    .to_string()
            })
        })
        .unwrap_or_default()
}

fn overlay_part_id(folder_id: &str, window: &WebviewWindow) -> Option<String> {
    let prefix = format!("{}-p-", window_label_for(folder_id));
    window.label().strip_prefix(&prefix).map(|s| s.to_string())
}

fn emit_overlay(window: &WebviewWindow, event: &str, payload: serde_json::Value) {
    let label = window.label().to_string();
    let _ = window.emit_to(&label, event, payload);
}

/// Poll the OS cursor until mouse-up and emit scale values into the overlay.
/// JS pointer-capture does not work on transparent WebView2 HUD windows.
pub fn start_plugin_window_scale(
    app: &AppHandle,
    caller: &tauri::WebviewWindow,
    plugin_folder_id: Option<&str>,
    start_scale: f64,
) -> Result<(), String> {
    let window = resolve_drag_window(app, caller, plugin_folder_id)?;
    let _ = window.set_ignore_cursor_events(false);
    apply_overlay_pointer(&window, false);
    let start_scale = start_scale.clamp(0.5, 2.5);
    let dpi = window.scale_factor().unwrap_or(1.0);
    let folder_id = overlay_folder_id(plugin_folder_id, &window);
    let part = overlay_part_id(&folder_id, &window);
    let win = window.clone();
    thread::spawn(move || {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::POINT;
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
            use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

            let scale_payload = |scale: f64| {
                serde_json::json!({
                    "scale": scale,
                    "id": folder_id,
                    "folderId": folder_id,
                    "part": part,
                })
            };
            let end_payload = serde_json::json!({
                "id": folder_id,
                "folderId": folder_id,
                "part": part,
            });

            let mut origin = POINT { x: 0, y: 0 };
            unsafe {
                if GetCursorPos(&mut origin) == 0 {
                    return;
                }
            }
            let mut held = false;
            for _ in 0..40 {
                let down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000 != 0 };
                if down {
                    held = true;
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            if !held {
                emit_overlay(&win, "sv://plugin-scale-end", end_payload.clone());
                return;
            }
            let step = 200.0 * dpi.max(0.5);
            loop {
                let down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000 != 0 };
                if !down {
                    break;
                }
                let mut pt = POINT { x: 0, y: 0 };
                let ok = unsafe { GetCursorPos(&mut pt) != 0 };
                if !ok {
                    break;
                }
                let delta = (pt.x - origin.x) as f64 + (pt.y - origin.y) as f64;
                let scale = (start_scale + delta / step).clamp(0.5, 2.5);
                emit_overlay(&win, "sv://plugin-scale", scale_payload(scale));
                thread::sleep(Duration::from_millis(16));
            }
            emit_overlay(&win, "sv://plugin-scale-end", end_payload);
        }
    });
    Ok(())
}

/// Unlock the HUD and open this plugin's settings in a separate overlay window.
/// Window create must not run inside an invoke handler — it deadlocks the UI.
pub fn open_plugin_settings(app: &AppHandle, id: &str) -> Result<(), String> {
    let (folder_id, loaded) = resolve_loaded(id).ok_or_else(|| {
        "That plugin is not running. Enable it in the table, then open Settings.".to_string()
    })?;
    crate::hostlog::info(format!(
        "open_plugin_settings id={id} folder={folder_id} label={}",
        loaded.config_window_label
    ));
    let app = app.clone();
    schedule_on_main(app.clone(), move || {
        if let Err(err) = open_plugin_settings_on_main(&app, &folder_id, &loaded) {
            crate::hostlog::error(format!(
                "open_plugin_settings({folder_id}) failed: {err}"
            ));
            let _ = app.emit(
                "sv://plugin-error",
                serde_json::json!({ "id": folder_id, "error": err }),
            );
        }
    });
    Ok(())
}

fn open_plugin_settings_on_main(
    app: &AppHandle,
    folder_id: &str,
    loaded: &LoadedPlugin,
) -> Result<(), String> {
    HUDS_INTERACTIVE.store(true, Ordering::SeqCst);
    if let Some(hud) = app.get_webview_window(&loaded.window_label) {
        apply_overlay_pointer(&hud, false);
        show_overlay_inactive(&hud);
        let _ = hud.emit(
            "sv://hud-interactive",
            serde_json::json!({
                "id": folder_id,
                "folderId": folder_id,
                "pluginId": loaded.id,
                "interactive": true,
                "showConfig": false,
            }),
        );
    }
    open_config_window(app, folder_id, loaded)?;
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.emit(
            "sv://hud-interactive",
            serde_json::json!({ "interactive": true }),
        );
    }
    crate::hostlog::info(format!("settings window ready for {folder_id}"));
    Ok(())
}

pub fn close_plugin_config(app: &AppHandle, id: &str) -> Result<(), String> {
    let label = resolve_loaded(id)
        .map(|(_, p)| {
            if p.config_window_label.is_empty() {
                config_label_for(id)
            } else {
                p.config_window_label
            }
        })
        .unwrap_or_else(|| config_label_for(id));
    destroy_config_window(app, &label);
    Ok(())
}

pub fn set_plugin_part_window(
    app: &AppHandle,
    id: &str,
    part: &str,
    open: bool,
    x: Option<f64>,
    y: Option<f64>,
) -> Result<(), String> {
    let part = sanitize_part_id(part)?;
    crate::hostlog::info(format!(
        "set_plugin_part_window id={id} part={part} open={open} x={x:?} y={y:?}"
    ));
    let (folder_id, _) = resolve_loaded(id).ok_or_else(|| {
        format!("That plugin is not running (id={id}). Enable it, then decouple HUD parts.")
    })?;
    let app = app.clone();
    let folder = folder_id.clone();
    schedule_on_main(app.clone(), move || {
        if open {
            if let Err(err) = open_part_window_on_main(&app, &folder, &part, x, y) {
                crate::hostlog::error(format!(
                    "open_part_window({folder}/{part}) failed: {err}"
                ));
            }
        } else {
            close_part_window_on_main(&app, &folder, &part);
        }
    });
    Ok(())
}

fn close_part_window_on_main(app: &AppHandle, folder_id: &str, part: &str) {
    let label = part_label_for(folder_id, part);
    if let Some(window) = app.get_webview_window(&label) {
        queue_layout_from_window(&layout_key_for_part(folder_id, part), &window);
        flush_overlay_layouts(app);
        let _ = window.destroy();
    }
    forget_part_label(folder_id, &label);
}

fn open_part_window_on_main(
    app: &AppHandle,
    folder_id: &str,
    part: &str,
    x: Option<f64>,
    y: Option<f64>,
) -> Result<(), String> {
    let loaded = resolve_loaded(folder_id)
        .ok_or_else(|| "Plugin is not running.".to_string())?
        .1;
    let hud_label = loaded.window_label.clone();
    let label = part_label_for(folder_id, part);
    let layout_key = layout_key_for_part(folder_id, part);
    remember_part_label(folder_id, &label);
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.set_focusable(true);
        place_part_window(app, &hud_label, &existing, &layout_key, part, x, y);
        apply_overlay_pointer(&existing, part_starts_click_through());
        show_overlay_inactive(&existing);
        reassert_topmost(&existing);
        queue_layout_from_window(&layout_key, &existing);
        let _ = existing.emit(
            "sv://hud-interactive",
            serde_json::json!({ "interactive": HUDS_INTERACTIVE.load(Ordering::SeqCst) }),
        );
        return Ok(());
    }

    let root = PathBuf::from(&loaded.path);
    let manifest = read_manifest(&root)?;
    let url_str = format!(
        "svplugin://localhost/{}/{}?svPart={part}",
        folder_id.trim_matches('/'),
        manifest.main.trim_start_matches('/')
    );
    let url: url::Url = url_str.parse().map_err(|e: url::ParseError| e.to_string())?;
    let bridge = plugin_init_script(folder_id, &manifest, "part", Some(part));
    let (pos_x, pos_y) = part_position_beside_hud(app, &hud_label, part);

    // Same show path as the main HUD: start hidden, then ShowWindow(SW_SHOWNOACTIVATE).
    // visible(true)+transparent WebView2 often never composites. Query string keeps
    // this document distinct from the HUD/config instances of the same file.
    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(&format!("{} — {part}", manifest.name))
        .decorations(false)
        .transparent(true)
        .background_color(overlay_clear())
        .shadow(false)
        .accept_first_mouse(true)
        .focused(false)
        .focusable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .inner_size(280.0, 80.0)
        .position(pos_x, pos_y)
        .visible(false)
        .initialization_script(&bridge)
        .build()
        .map_err(|e| format!("Failed to open part window: {e}"))?;

    let _ = window.set_focusable(true);
    let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(280.0, 80.0)));
    place_part_window(app, &hud_label, &window, &layout_key, part, x, y);
    apply_overlay_pointer(&window, part_starts_click_through());
    reveal_overlay_if_allowed(&window);
    reassert_topmost(&window);
    queue_layout_from_window(&layout_key, &window);
    let _ = window.emit(
        "sv://hud-interactive",
        serde_json::json!({ "interactive": HUDS_INTERACTIVE.load(Ordering::SeqCst) }),
    );

    let win_for_click = window.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        show_overlay_inactive(&win_for_click);
        reassert_topmost(&win_for_click);
        thread::sleep(Duration::from_millis(300));
        show_overlay_inactive(&win_for_click);
        reassert_topmost(&win_for_click);
        apply_overlay_pointer(&win_for_click, part_starts_click_through());
        let _ = win_for_click.emit(
            "sv://hud-interactive",
            serde_json::json!({ "interactive": HUDS_INTERACTIVE.load(Ordering::SeqCst) }),
        );
        thread::sleep(Duration::from_millis(500));
        apply_overlay_pointer(&win_for_click, part_starts_click_through());
        let _ = win_for_click.emit(
            "sv://hud-interactive",
            serde_json::json!({ "interactive": HUDS_INTERACTIVE.load(Ordering::SeqCst) }),
        );
    });
    crate::hostlog::info(format!("part window ready {label}"));
    Ok(())
}

fn open_config_window(
    app: &AppHandle,
    folder_id: &str,
    loaded: &LoadedPlugin,
) -> Result<(), String> {
    let label = if loaded.config_window_label.is_empty() {
        config_label_for(folder_id)
    } else {
        loaded.config_window_label.clone()
    };
    mark_config_open(&label, true);
    if let Some(existing) = app.get_webview_window(&label) {
        crate::hostlog::info(format!("reusing settings window {label}"));
        let _ = existing.set_ignore_cursor_events(false);
        place_config_window(app, &loaded.window_label, &existing);
        return Ok(());
    }

    let root = PathBuf::from(&loaded.path);
    let manifest = read_manifest(&root)?;
    let url_str = format!(
        "svplugin://localhost/{}/{}",
        folder_id.trim_matches('/'),
        manifest.main.trim_start_matches('/')
    );
    let url: url::Url = url_str.parse().map_err(|e: url::ParseError| e.to_string())?;
    let (pos_x, pos_y) = config_position_beside_hud(app, &loaded.window_label);

    let bridge = plugin_init_script(folder_id, &manifest, "config", None);
    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(&format!("{} settings", manifest.name))
        .decorations(false)
        .transparent(true)
        .background_color(overlay_clear())
        .shadow(false)
        .accept_first_mouse(true)
        .focused(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .inner_size(380.0, 640.0)
        .position(pos_x, pos_y)
        .visible(true)
        .initialization_script(&bridge)
        .build()
        .map_err(|e| format!("Failed to open settings window: {e}"))?;
    let _ = window.set_ignore_cursor_events(false);
    reassert_topmost(&window);
    crate::hostlog::info(format!("created settings window {label}"));
    Ok(())
}

pub fn set_all_visible(app: &AppHandle, visible: bool) {
    let labels = overlay_labels();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            let is_config = label.ends_with("-cfg");
            if visible {
                if is_config && !config_is_open(&label) {
                    hide_overlay(&window);
                } else if is_config {
                    if OVERLAYS_HIDDEN.load(Ordering::SeqCst) {
                        hide_overlay(&window);
                    } else {
                        let _ = window.show();
                    }
                } else {
                    show_overlay_inactive(&window);
                    reassert_topmost(&window);
                }
            } else {
                hide_overlay(&window);
            }
        }
    }
    if visible {
        raise_open_configs(app);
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
        let mut last_show = true;
        loop {
            follow_game_window(&app);
            flush_overlay_layouts(&app);
            let show = should_show_overlays(&app) && !OVERLAYS_HIDDEN.load(Ordering::SeqCst);
            if show != last_show {
                set_all_visible(&app, show);
                last_show = show;
            } else if show {
                for label in overlay_labels() {
                    if label.ends_with("-cfg") {
                        continue;
                    }
                    if let Some(window) = app.get_webview_window(&label) {
                        reassert_topmost(&window);
                    }
                }
                raise_open_configs(&app);
            }
            thread::sleep(Duration::from_millis(250));
        }
    });
}

fn huds_interactive() -> bool {
    HUDS_INTERACTIVE.load(Ordering::SeqCst)
}

fn should_show_overlays(app: &AppHandle) -> bool {
    if huds_interactive() {
        return true;
    }
    if !crate::manager::is_game_running() {
        return true;
    }
    // Show while the client is up and not minimized. Requiring the game to be
    // the foreground window hid every HUD whenever that check missed (Unity
    // child focus, exclusive fullscreen, etc.) — Unlock HUDs was the only way
    // they reappeared.
    if let Some(game) = crate::game_window::query() {
        return !game.minimized;
    }
    if crate::capture::is_spiritvale_foreground_public() {
        return true;
    }
    if crate::game_window::foreground_is_our_process() {
        return true;
    }
    if let Some(main) = app.get_webview_window("main") {
        if main.is_focused().unwrap_or(false) {
            return true;
        }
    }
    true
}

fn folder_id_for_label(label: &str) -> Option<String> {
    let guard = map();
    let map = guard.as_ref()?;
    map.iter().find_map(|(folder, plugin)| {
        if plugin.window_label == label
            || plugin.config_window_label == label
            || plugin.part_window_labels.iter().any(|l| l == label)
        {
            Some(folder.clone())
        } else {
            None
        }
    })
}

fn layout_key_for_label(label: &str) -> Option<String> {
    let guard = map();
    let map = guard.as_ref()?;
    map.iter().find_map(|(folder, plugin)| {
        if plugin.window_label == label {
            return Some(folder.clone());
        }
        if plugin.config_window_label == label {
            return None;
        }
        let prefix = format!("{}-p-", window_label_for(folder));
        if let Some(part) = label.strip_prefix(&prefix) {
            if plugin.part_window_labels.iter().any(|l| l == label) {
                return Some(layout_key_for_part(folder, part));
            }
        }
        None
    })
}

fn logical_position(window: &WebviewWindow) -> Option<(f64, f64)> {
    let scale = window.scale_factor().unwrap_or(1.0);
    let pos = window.outer_position().ok()?;
    let logical = pos.to_logical::<f64>(scale);
    Some((logical.x, logical.y))
}

fn point_on_any_monitor(app: &AppHandle, x: i32, y: i32) -> bool {
    let Ok(list) = app.available_monitors() else {
        return true;
    };
    if list.is_empty() {
        return true;
    }
    list.iter().any(|m| {
        let p = m.position();
        let s = m.size();
        let x1 = p.x;
        let y1 = p.y;
        let x2 = p.x.saturating_add_unsigned(s.width);
        let y2 = p.y.saturating_add_unsigned(s.height);
        x >= x1 && x < x2 && y >= y1 && y < y2
    })
}

fn window_on_any_monitor(app: &AppHandle, window: &WebviewWindow) -> bool {
    let Ok(pos) = window.outer_position() else {
        return true;
    };
    let Ok(size) = window.outer_size() else {
        return point_on_any_monitor(app, pos.x, pos.y);
    };
    let cx = pos.x + (size.width as i32 / 2).max(1);
    let cy = pos.y + (size.height as i32 / 2).max(1);
    point_on_any_monitor(app, cx, cy)
}

fn reset_origin_physical(app: &AppHandle) -> PhysicalPosition<i32> {
    if let Some(game) = crate::game_window::query() {
        if !game.minimized && game.width > 200 && game.height > 200 {
            return PhysicalPosition::new(game.x + 24, game.y + 56);
        }
    }
    let monitor = app
        .get_webview_window("main")
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let p = m.position();
        return PhysicalPosition::new(p.x + 48, p.y + 48);
    }
    PhysicalPosition::new(48, 48)
}

fn place_overlay_window(app: &AppHandle, window: &WebviewWindow, folder_id: &str) {
    let mut on_screen = false;
    if let Some(layout) = crate::manager::load_overlay_layout(app, folder_id) {
        let _ = window.set_position(Position::Logical(LogicalPosition::new(layout.x, layout.y)));
        on_screen = window_on_any_monitor(app, window);
    }
    if !on_screen {
        let i = map().as_ref().map(|m| m.len()).unwrap_or(0) as i32;
        let origin = reset_origin_physical(app);
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(
            origin.x + i * 36,
            origin.y + i * 48,
        )));
    }
}

/// Stack enabled HUDs on the current game/monitor and drop saved off-screen coords.
pub fn reset_overlay_positions(app: &AppHandle) -> usize {
    crate::manager::clear_overlay_layouts(app);
    let origin = reset_origin_physical(app);
    let labels: Vec<String> = overlay_labels()
        .into_iter()
        .filter(|l| !l.ends_with("-cfg"))
        .collect();
    let mut moved = 0usize;
    for (i, label) in labels.iter().enumerate() {
        let Some(window) = app.get_webview_window(label) else {
            continue;
        };
        let x = origin.x + (i as i32) * 36;
        let y = origin.y + (i as i32) * 48;
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(x, y)));
        show_overlay_inactive(&window);
        reassert_topmost(&window);
        if let Some(key) = layout_key_for_label(label) {
            queue_layout_from_window(&key, &window);
        }
        moved += 1;
    }
    flush_overlay_layouts(app);
    set_all_visible(app, true);
    set_all_interactive(app, true);
    crate::hostlog::info(format!(
        "reset overlay positions: moved={moved} origin=({}, {})",
        origin.x, origin.y
    ));
    moved
}

pub fn schedule_reset_overlay_positions(app: AppHandle) {
    schedule_on_main(app.clone(), move || {
        let moved = reset_overlay_positions(&app);
        let _ = app.emit(
            "sv://hotkey",
            serde_json::json!({
                "key": "reset-positions",
                "moved": moved,
                "interactive": true,
            }),
        );
    });
}

/// F4 / Ctrl+F4: disable then re-enable every installed plugin.
pub fn schedule_reload_all(app: AppHandle) {
    if RELOAD_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = app.emit(
        "sv://hotkey",
        serde_json::json!({ "key": "reload-plugins", "phase": "start" }),
    );
    schedule_on_main(app.clone(), move || {
        let count = reload_all_plugins(&app);
        let _ = app.emit(
            "sv://hotkey",
            serde_json::json!({
                "key": "reload-plugins",
                "phase": "done",
                "count": count,
            }),
        );
        RELOAD_BUSY.store(false, Ordering::SeqCst);
    });
}

fn reload_all_plugins(app: &AppHandle) -> usize {
    let ids: Vec<String> = match crate::manager::list_mods(app) {
        Ok(mods) => mods
            .into_iter()
            .filter(|m| m.installed)
            .map(|m| m.id)
            .collect(),
        Err(err) => {
            crate::hostlog::error(format!("reload list_mods failed: {err}"));
            map()
                .as_ref()
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default()
        }
    };
    crate::hostlog::info(format!("reloading {} plugin(s)", ids.len()));
    for id in &ids {
        if let Err(err) = disable_plugin(app, id) {
            crate::hostlog::error(format!("reload disable_plugin({id}) failed: {err}"));
        }
    }
    let mut count = 0usize;
    for id in &ids {
        match enable_plugin(app, id) {
            Ok(_) => count += 1,
            Err(err) => {
                crate::hostlog::error(format!("reload enable_plugin({id}) failed: {err}"));
                let _ = app.emit(
                    "sv://plugin-error",
                    serde_json::json!({ "id": id, "error": err }),
                );
            }
        }
    }
    count
}

static PENDING_LAYOUTS: Mutex<Option<HashMap<String, crate::manager::OverlayLayout>>> =
    Mutex::new(None);
static LAST_GAME: Mutex<Option<crate::game_window::GameClientRect>> = Mutex::new(None);

fn queue_layout_from_window(folder_id: &str, window: &WebviewWindow) {
    let Some((x, y)) = logical_position(window) else {
        return;
    };
    let mut guard = PENDING_LAYOUTS.lock().expect("pending layouts");
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(
        folder_id.to_string(),
        crate::manager::OverlayLayout { x, y },
    );
}

fn flush_overlay_layouts(app: &AppHandle) {
    let pending = {
        let mut guard = PENDING_LAYOUTS.lock().expect("pending layouts");
        guard.take().unwrap_or_default()
    };
    for (id, layout) in pending {
        crate::manager::save_overlay_layout(app, &id, layout);
    }
}

fn apply_overlay_pointer(window: &WebviewWindow, click_through: bool) {
    let _ = window.set_ignore_cursor_events(click_through);
    // Never set_focusable(false): WebView2 treats that as hide-the-window.
    let _ = window.set_focusable(true);
    set_noactivate(window, click_through);
}

fn hide_overlay(window: &WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        if let Some(hwnd) = window_hwnd(window) {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            return;
        }
    }
    let _ = window.hide();
}

fn reveal_overlay_if_allowed(window: &WebviewWindow) {
    show_overlay_inactive(window);
}

fn show_overlay_inactive(window: &WebviewWindow) {
    if OVERLAYS_HIDDEN.load(Ordering::SeqCst) {
        hide_overlay(window);
        return;
    }
    if let Some(folder) = folder_id_for_label(window.label()) {
        if crate::manager::hud_is_hidden(&folder) {
            hide_overlay(window);
            return;
        }
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
        if let Some(hwnd) = window_hwnd(window) {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            reassert_topmost(window);
            return;
        }
    }
    let _ = window.show();
}

fn reassert_topmost(window: &WebviewWindow) {
    let _ = window.set_always_on_top(true);
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };
        if let Some(hwnd) = window_hwnd(window) {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

fn set_noactivate(window: &WebviewWindow, enabled: bool) {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
        };
        let Some(hwnd) = window_hwnd(window) else {
            return;
        };
        unsafe {
            let mut style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if enabled {
                style |= WS_EX_NOACTIVATE as isize;
            } else {
                style &= !(WS_EX_NOACTIVATE as isize);
            }
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, enabled);
    }
}

#[cfg(target_os = "windows")]
fn window_hwnd(window: &WebviewWindow) -> Option<windows_sys::Win32::Foundation::HWND> {
    window.hwnd().ok().map(|h| h.0 as _)
}

fn follow_game_window(app: &AppHandle) {
    let Some(game) = crate::game_window::query() else {
        *LAST_GAME.lock().expect("last game") = None;
        return;
    };
    let previous = {
        let mut guard = LAST_GAME.lock().expect("last game");
        let prev = *guard;
        *guard = Some(game);
        prev
    };
    let Some(prev) = previous else {
        return;
    };
    let dx = game.x - prev.x;
    let dy = game.y - prev.y;
    if dx == 0 && dy == 0 {
        return;
    }
    for label in overlay_labels() {
        if label.ends_with("-cfg") {
            continue;
        }
        let Some(window) = app.get_webview_window(&label) else {
            continue;
        };
        let Ok(pos) = window.outer_position() else {
            continue;
        };
        let Ok(size) = window.outer_size() else {
            continue;
        };
        if !crate::game_window::rects_intersect(
            pos.x,
            pos.y,
            size.width as i32,
            size.height as i32,
            prev.x,
            prev.y,
            prev.width,
            prev.height,
        ) {
            continue;
        }
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(
            pos.x + dx,
            pos.y + dy,
        )));
        if let Some(folder) = layout_key_for_label(&label) {
            queue_layout_from_window(&folder, &window);
        }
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
