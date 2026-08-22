mod capture;
mod catalog;
mod decode;
mod domain;
mod manager;
mod npcap;
mod plugin_runtime;
mod sprites;

use capture::{CaptureDeviceInfo, CaptureStatus};
use catalog::{AppUpdateInfo, CatalogCheckResult, CatalogMod};
use manager::{ConfigFileInfo, ModInfo, Settings};
use npcap::NpcapStatus;
use plugin_runtime::LoadedPlugin;
use tauri::Manager;

#[tauri::command]
fn get_settings(app: tauri::AppHandle) -> Result<Settings, String> {
    manager::load_settings(&app)
}

#[tauri::command]
fn save_settings(app: tauri::AppHandle, settings: Settings) -> Result<Settings, String> {
    manager::save_settings(&app, settings)
}

#[tauri::command]
fn detect_game_path() -> Option<String> {
    manager::detect_game_path()
}

#[tauri::command]
fn is_game_running() -> bool {
    manager::is_game_running()
}

#[tauri::command]
fn launch_game(app: tauri::AppHandle) -> Result<(), String> {
    manager::launch_game(&app)
}

#[tauri::command]
fn list_mods(app: tauri::AppHandle) -> Result<Vec<ModInfo>, String> {
    manager::list_mods(&app)
}

#[tauri::command]
fn import_mod(app: tauri::AppHandle, path: String) -> Result<ModInfo, String> {
    manager::import_mod(&app, &path)
}

#[tauri::command]
fn remove_mod(app: tauri::AppHandle, id: String) -> Result<(), String> {
    manager::remove_mod(&app, &id)
}

#[tauri::command]
fn install_mod(app: tauri::AppHandle, id: String) -> Result<ModInfo, String> {
    let info = manager::install_mod(&app, &id)?;
    // Opening a webview inside the invoke handler deadlocks the UI — defer it.
    plugin_runtime::schedule_enable(app, id);
    Ok(info)
}

#[tauri::command]
fn uninstall_mod(app: tauri::AppHandle, id: String) -> Result<ModInfo, String> {
    let _ = plugin_runtime::disable_plugin(&app, &id);
    manager::uninstall_mod(&app, &id)
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[tauri::command]
fn get_library_path(app: tauri::AppHandle) -> Result<String, String> {
    manager::mods_dir(&app).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn set_library_path(
    app: tauri::AppHandle,
    path: String,
    move_files: bool,
) -> Result<Settings, String> {
    manager::set_library_path(&app, path, move_files)
}

#[tauri::command]
fn get_plugins_path(app: tauri::AppHandle) -> Result<String, String> {
    manager::plugins_dir(&app).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn get_config_path(app: tauri::AppHandle) -> Result<String, String> {
    manager::config_dir(&app).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn list_config_files(app: tauri::AppHandle) -> Result<Vec<ConfigFileInfo>, String> {
    manager::list_config_files(&app)
}

#[tauri::command]
fn list_mod_config_files(app: tauri::AppHandle, id: String) -> Result<Vec<ConfigFileInfo>, String> {
    manager::list_mod_config_files(&app, &id)
}

#[tauri::command]
fn read_config_file(app: tauri::AppHandle, name: String) -> Result<String, String> {
    manager::read_config_file(&app, &name)
}

#[tauri::command]
fn write_config_file(app: tauri::AppHandle, name: String, contents: String) -> Result<(), String> {
    manager::write_config_file(&app, &name, &contents)
}

#[tauri::command]
fn get_npcap_status() -> NpcapStatus {
    npcap::get_npcap_status()
}

#[tauri::command]
fn open_npcap_download() -> Result<(), String> {
    npcap::open_npcap_download()
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Only http(s) links can be opened.".into());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", trimmed])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[tauri::command]
fn check_catalog_updates(app: tauri::AppHandle) -> Result<CatalogCheckResult, String> {
    catalog::check_updates(&app)
}

#[tauri::command]
fn list_catalog_mods(app: tauri::AppHandle) -> Result<Vec<CatalogMod>, String> {
    catalog::catalog_mods(&app)
}

#[tauri::command]
fn install_from_catalog(app: tauri::AppHandle, id: String) -> Result<ModInfo, String> {
    let info = catalog::install_from_catalog(&app, &id)?;
    plugin_runtime::schedule_enable(app, info.id.clone());
    Ok(info)
}

#[tauri::command]
fn update_catalog_mod(app: tauri::AppHandle, id: String) -> Result<ModInfo, String> {
    let _ = plugin_runtime::disable_plugin(&app, &id);
    let info = catalog::update_mod(&app, &id)?;
    plugin_runtime::schedule_enable(app, info.id.clone());
    Ok(info)
}

#[tauri::command]
fn check_app_update(app: tauri::AppHandle) -> Result<AppUpdateInfo, String> {
    catalog::check_app_update(&app)
}

#[tauri::command]
fn install_app_update(app: tauri::AppHandle) -> Result<String, String> {
    catalog::install_app_update(&app)
}

#[tauri::command]
fn open_catalog_website() -> Result<(), String> {
    catalog::open_website()
}

#[tauri::command]
fn open_catalog_mod_page(id: String) -> Result<(), String> {
    catalog::open_mod_page(&id)
}

#[tauri::command]
fn get_capture_status() -> CaptureStatus {
    capture::get_status()
}

#[tauri::command]
fn list_capture_devices() -> Result<Vec<CaptureDeviceInfo>, String> {
    capture::list_devices()
}

#[tauri::command]
fn start_capture(app: tauri::AppHandle, device: Option<String>) -> Result<CaptureStatus, String> {
    capture::start_capture(app, device)
}

#[tauri::command]
fn stop_capture() -> CaptureStatus {
    capture::stop_capture()
}

#[tauri::command]
fn list_loaded_plugins() -> Vec<LoadedPlugin> {
    plugin_runtime::list_loaded()
}

#[tauri::command]
fn set_plugin_click_through(
    app: tauri::AppHandle,
    id: String,
    ignore: bool,
) -> Result<(), String> {
    plugin_runtime::set_click_through(&app, &id, ignore)
}

#[tauri::command]
fn set_all_plugin_click_through(app: tauri::AppHandle, ignore: bool) -> Result<(), String> {
    plugin_runtime::set_all_interactive(&app, !ignore);
    Ok(())
}

#[tauri::command]
fn resize_plugin_window(
    app: tauri::AppHandle,
    id: String,
    width: f64,
    height: f64,
) -> Result<(), String> {
    plugin_runtime::resize_plugin_window(&app, &id, width, height)
}

#[tauri::command]
fn start_plugin_window_drag(app: tauri::AppHandle, id: String) -> Result<(), String> {
    plugin_runtime::start_plugin_window_drag(&app, &id)
}

#[tauri::command]
fn reload_enabled_plugins(app: tauri::AppHandle) -> Result<(), String> {
    plugin_runtime::sync_enabled_from_registry(&app)
}

#[tauri::command]
fn api_get_snapshot() -> domain::ApiSnapshot {
    domain::get_snapshot()
}

#[tauri::command]
fn api_reset_encounter() {
    domain::reset_encounter();
}

#[tauri::command]
fn sprites_resolve(sprite_id: String) -> Option<String> {
    sprites::resolve_sprite(&sprite_id)
}

#[tauri::command]
fn sprites_resolve_skill(skill_id: String) -> sprites::SkillResolve {
    sprites::resolve_skill(&skill_id)
}

#[tauri::command]
fn sprites_resolve_class(archetype_id: i32) -> Option<String> {
    sprites::resolve_class(archetype_id)
}

#[tauri::command]
fn sprites_resolve_class_name(archetype_id: i32) -> Option<String> {
    sprites::resolve_class_name(archetype_id)
}

#[tauri::command]
fn sprites_list_skills() -> Vec<sprites::SkillCatalogEntry> {
    sprites::list_skills()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    use tauri::Emitter;
                    use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut, ShortcutState};
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let ctrl_f2 = shortcut.matches(Modifiers::CONTROL, Code::F2);
                    let plain_f2 = shortcut.matches(Modifiers::empty(), Code::F2);
                    let ctrl_f3 = shortcut.matches(Modifiers::CONTROL, Code::F3);
                    let plain_f3 = shortcut.matches(Modifiers::empty(), Code::F3);
                    if ctrl_f2 || plain_f2 {
                        let on = plugin_runtime::toggle_all_interactive(app);
                        // Only notify interactive state — do not also send toggle-edit,
                        // or plugins flip editing twice (open→close) and flash.
                        let _ = app.emit(
                            "sv://hotkey",
                            serde_json::json!({ "key": "hud-interactive", "interactive": on }),
                        );
                    } else if ctrl_f3 || plain_f3 {
                        plugin_runtime::set_all_interactive(app, true);
                        let _ = app.emit(
                            "sv://hotkey",
                            serde_json::json!({ "key": "toggle-config", "interactive": true }),
                        );
                    }
                })
                .build(),
        )
        .register_asynchronous_uri_scheme_protocol("svplugin", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let uri = request.uri().to_string();
            std::thread::spawn(move || match plugin_runtime::handle_svplugin_request(&app, &uri)
            {
                Ok(response) => responder.respond(response),
                Err(err) => {
                    let body = err.into_bytes();
                    let response = tauri::http::Response::builder()
                        .status(404)
                        .header("Content-Type", "text/plain; charset=utf-8")
                        .body(body)
                        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
                    responder.respond(response);
                }
            });
        })
        .register_asynchronous_uri_scheme_protocol("svsprites", |_ctx, request, responder| {
            let uri = request.uri().to_string();
            std::thread::spawn(move || match sprites::handle_svsprites_request(&uri) {
                Ok(bytes) => {
                    let response = tauri::http::Response::builder()
                        .status(200)
                        .header("Content-Type", "image/png")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(bytes)
                        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
                    responder.respond(response);
                }
                Err(err) => {
                    let body = err.into_bytes();
                    let response = tauri::http::Response::builder()
                        .status(404)
                        .header("Content-Type", "text/plain; charset=utf-8")
                        .body(body)
                        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
                    responder.respond(response);
                }
            });
        })
        .setup(|app| {
            let handle = app.handle().clone();
            manager::ensure_dirs(&handle).map_err(|e| e.to_string())?;
            domain::bind_app(handle.clone());
            let dump = manager::load_settings(&handle)
                .ok()
                .map(|s| s.sprite_dump_path)
                .filter(|p| !p.trim().is_empty());
            sprites::init(&handle, dump.as_deref());
            if let Ok(mut settings) = manager::load_settings(&handle) {
                if settings.game_path.is_empty() {
                    if let Some(detected) = manager::detect_game_path() {
                        settings.game_path = detected;
                        let _ = manager::save_settings(&handle, settings);
                    }
                }
            }
            #[cfg(any(windows, target_os = "linux"))]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let _ = app.deep_link().register_all();
            }
            if let (Some(window), Some(icon)) = (
                app.get_webview_window("main"),
                app.default_window_icon().cloned(),
            ) {
                let _ = window.set_icon(icon);
            }
            // Defer overlay opens so setup/IPC never deadlocks on WebView create.
            let _ = plugin_runtime::sync_enabled_from_registry(&handle);
            plugin_runtime::start_focus_watcher(handle.clone());

            {
                use tauri_plugin_global_shortcut::{
                    Code, GlobalShortcutExt, Modifiers, Shortcut,
                };
                let gs = handle.global_shortcut();
                for (mods, code, label) in [
                    (Some(Modifiers::CONTROL), Code::F2, "Ctrl+F2"),
                    (Some(Modifiers::CONTROL), Code::F3, "Ctrl+F3"),
                    (None, Code::F2, "F2"),
                    (None, Code::F3, "F3"),
                ] {
                    if let Err(e) = gs.register(Shortcut::new(mods, code)) {
                        eprintln!("[SpiritVale] global shortcut {label} failed: {e}");
                    }
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            detect_game_path,
            is_game_running,
            launch_game,
            list_mods,
            import_mod,
            remove_mod,
            install_mod,
            uninstall_mod,
            open_path,
            get_library_path,
            set_library_path,
            get_plugins_path,
            get_config_path,
            list_config_files,
            list_mod_config_files,
            read_config_file,
            write_config_file,
            get_npcap_status,
            open_npcap_download,
            open_external_url,
            check_catalog_updates,
            list_catalog_mods,
            install_from_catalog,
            update_catalog_mod,
            check_app_update,
            install_app_update,
            open_catalog_website,
            open_catalog_mod_page,
            get_capture_status,
            list_capture_devices,
            start_capture,
            stop_capture,
            list_loaded_plugins,
            set_plugin_click_through,
            set_all_plugin_click_through,
            resize_plugin_window,
            start_plugin_window_drag,
            reload_enabled_plugins,
            api_get_snapshot,
            api_reset_encounter,
            sprites_resolve,
            sprites_resolve_skill,
            sprites_resolve_class,
            sprites_resolve_class_name,
            sprites_list_skills,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
