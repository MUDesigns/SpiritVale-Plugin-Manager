mod capture;
mod catalog;
mod decode;
mod discord_rpc;
mod domain;
mod game_window;
mod hotkeys;
mod hostlog;
mod manager;
mod npcap;
mod plugin_runtime;
mod sprites;

use capture::{CaptureDeviceInfo, CaptureStatus};
use catalog::{AppUpdateInfo, CatalogCheckResult, CatalogMod};
use manager::{ConfigFileInfo, ModInfo, Settings};
use npcap::NpcapStatus;
use plugin_runtime::LoadedPlugin;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Manager;

static ALLOW_APP_EXIT: AtomicBool = AtomicBool::new(false);

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_skip_taskbar(false);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn hide_main_to_tray(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        let _ = window.set_skip_taskbar(true);
    }
}

fn install_tray(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let show = MenuItem::with_id(app, "tray-show", "Show Plugin Manager", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "tray-quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("missing window icon")?;
    TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        .tooltip("SpiritVale Plugin Manager")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "tray-show" => show_main_window(app),
            "tray-quit" => {
                ALLOW_APP_EXIT.store(true, Ordering::SeqCst);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

#[tauri::command]
fn get_settings(app: tauri::AppHandle) -> Result<Settings, String> {
    manager::load_settings(&app)
}

#[tauri::command]
fn save_settings(app: tauri::AppHandle, settings: Settings) -> Result<Settings, String> {
    hotkeys::validate(&settings.hotkeys)?;
    let saved = manager::save_settings(&app, settings)?;
    hotkeys::apply(&app, &saved.hotkeys)?;
    Ok(saved)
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
fn discord_set_presence(
    details: String,
    state: String,
    start_unix: Option<i64>,
    large_image_key: Option<String>,
    steam_button: Option<bool>,
    application_id: Option<String>,
) -> Result<(), String> {
    discord_rpc::set_presence(discord_rpc::PresencePayload {
        details,
        state,
        start_unix,
        large_image_key,
        steam_button: steam_button.unwrap_or(false),
        application_id,
    })
}

#[tauri::command]
fn discord_clear_presence() {
    discord_rpc::clear_presence();
}

#[tauri::command]
fn discord_presence_status() -> discord_rpc::PresenceStatus {
    discord_rpc::status()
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
fn get_logs_path(app: tauri::AppHandle) -> Result<String, String> {
    manager::logs_dir(&app).map(|p| p.to_string_lossy().to_string())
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
    let info = if info.installed {
        info
    } else {
        manager::install_mod(&app, &info.id)?
    };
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
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: String,
    ignore: bool,
) -> Result<(), String> {
    plugin_runtime::set_click_through(&app, Some(&window), &id, ignore)
}

#[tauri::command]
fn set_all_plugin_click_through(app: tauri::AppHandle, ignore: bool) -> Result<(), String> {
    plugin_runtime::set_all_interactive(&app, !ignore);
    Ok(())
}

#[tauri::command]
fn reset_plugin_positions(app: tauri::AppHandle) -> Result<u32, String> {
    Ok(plugin_runtime::reset_overlay_positions(&app) as u32)
}

#[tauri::command]
fn toggle_plugin_overlays(app: tauri::AppHandle) -> bool {
    plugin_runtime::toggle_overlays_hidden(&app)
}

#[tauri::command]
fn set_plugin_hud_hidden(app: tauri::AppHandle, id: String, hidden: bool) -> Result<bool, String> {
    plugin_runtime::set_plugin_hud_hidden(&app, &id, hidden)
}

#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    ALLOW_APP_EXIT.store(true, Ordering::SeqCst);
    app.exit(0);
}

#[tauri::command]
fn resize_plugin_window(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: String,
    width: f64,
    height: f64,
    shift_x: Option<f64>,
    shift_y: Option<f64>,
) -> Result<(), String> {
    plugin_runtime::resize_plugin_window(
        &app,
        Some(&window),
        &id,
        width,
        height,
        shift_x,
        shift_y,
    )
}

#[tauri::command]
fn start_plugin_window_drag(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: Option<String>,
    screen_x: Option<f64>,
    screen_y: Option<f64>,
) -> Result<(), String> {
    plugin_runtime::start_plugin_window_drag(&app, &window, id.as_deref(), screen_x, screen_y)
}

#[tauri::command]
fn move_plugin_window_drag(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: Option<String>,
    screen_x: f64,
    screen_y: f64,
) -> Result<(), String> {
    plugin_runtime::move_plugin_window_drag(&app, &window, id.as_deref(), screen_x, screen_y)
}

#[tauri::command]
fn start_plugin_window_scale(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: Option<String>,
    start_scale: f64,
) -> Result<(), String> {
    plugin_runtime::start_plugin_window_scale(&app, &window, id.as_deref(), start_scale)
}

#[tauri::command]
fn open_plugin_settings(app: tauri::AppHandle, id: String) -> Result<(), String> {
    plugin_runtime::open_plugin_settings(&app, &id)
}

#[tauri::command]
fn close_plugin_config(app: tauri::AppHandle, id: String) -> Result<(), String> {
    plugin_runtime::close_plugin_config(&app, &id)
}

#[tauri::command]
fn set_plugin_part_window(
    app: tauri::AppHandle,
    id: String,
    part: String,
    open: bool,
    x: Option<f64>,
    y: Option<f64>,
) -> Result<(), String> {
    plugin_runtime::set_plugin_part_window(&app, &id, &part, open, x, y)
}

#[tauri::command]
fn reload_enabled_plugins(app: tauri::AppHandle) -> Result<(), String> {
    plugin_runtime::schedule_reload_all(app);
    Ok(())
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
fn api_get_skill_breakdown(
    actor_id: i32,
    display_name: Option<String>,
) -> Vec<domain::SkillDpsRow> {
    domain::get_skill_breakdown(actor_id, display_name)
}

#[tauri::command]
fn api_set_include_raw(include_raw: bool) {
    domain::set_include_raw(include_raw);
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
            show_main_window(app);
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
                    use tauri_plugin_global_shortcut::ShortcutState;
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    match hotkeys::action_for(shortcut) {
                        Some(hotkeys::HotkeyAction::UnlockHuds) => {
                            plugin_runtime::schedule_toggle_interactive(app.clone());
                        }
                        Some(hotkeys::HotkeyAction::ResetHudPositions) => {
                            plugin_runtime::schedule_reset_overlay_positions(app.clone());
                        }
                        Some(hotkeys::HotkeyAction::ReloadPlugins) => {
                            plugin_runtime::schedule_reload_all(app.clone());
                        }
                        Some(hotkeys::HotkeyAction::HideHuds) => {
                            plugin_runtime::schedule_toggle_overlays_hidden(app.clone());
                        }
                        Some(hotkeys::HotkeyAction::ResetEncounter) => {
                            domain::reset_encounter();
                            let _ = app.emit(
                                "sv://hotkey",
                                serde_json::json!({ "key": "resetEncounterHotkey" }),
                            );
                        }
                        None => {}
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
            if let Ok(logs) = manager::logs_dir(&handle) {
                hostlog::init(&logs);
            }
            std::panic::set_hook(Box::new(|info| {
                hostlog::error(format!("panic: {info}"));
            }));
            hostlog::info("Plugin Manager starting (map: CharacterState.MapId after zone, ignore stale)");
            crate::decode::map_learn::init();
            crate::decode::map_learn::clear_learned();
            crate::npcap::ensure_dll_search_path();
            domain::bind_app(handle.clone());
            sprites::init(&handle);
            if let Ok(mut settings) = manager::load_settings(&handle) {
                if settings.game_path.is_empty() {
                    if let Some(detected) = manager::detect_game_path() {
                        settings.game_path = detected;
                        let _ = manager::save_settings(&handle, settings.clone());
                    }
                }
                if !settings.local_character_name.trim().is_empty() {
                    domain::seed_local_identity(
                        &settings.local_character_name,
                        if settings.local_class_name.trim().is_empty() {
                            None
                        } else {
                            Some(settings.local_class_name.as_str())
                        },
                        settings.local_archetype_id,
                    );
                }
                if !settings.known_actors.is_empty() {
                    domain::restore_known_actors(&settings.known_actors);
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

            if let Err(err) = manager::load_settings(&handle).and_then(|settings| {
                hotkeys::apply(&handle, &settings.hotkeys)
            }) {
                hostlog::error(format!("register hotkeys: {err}"));
            }

            if let Err(err) = install_tray(app) {
                hostlog::error(format!("tray icon: {err}"));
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
            get_logs_path,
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
            reset_plugin_positions,
            toggle_plugin_overlays,
            set_plugin_hud_hidden,
            quit_app,
            resize_plugin_window,
            start_plugin_window_drag,
            move_plugin_window_drag,
            start_plugin_window_scale,
            open_plugin_settings,
            close_plugin_config,
            set_plugin_part_window,
            reload_enabled_plugins,
            api_get_snapshot,
            api_reset_encounter,
            api_get_skill_breakdown,
            api_set_include_raw,
            sprites_resolve,
            sprites_resolve_skill,
            sprites_resolve_class,
            sprites_resolve_class_name,
            sprites_list_skills,
            discord_set_presence,
            discord_clear_presence,
            discord_presence_status,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => {
                discord_rpc::shutdown();
            }
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::CloseRequested { api, .. },
                ..
            } if label == "main" => {
                if !ALLOW_APP_EXIT.load(Ordering::SeqCst)
                    && manager::close_minimizes_to_taskbar(app)
                {
                    api.prevent_close();
                    hide_main_to_tray(app);
                }
            }
            _ => {}
        });
}
