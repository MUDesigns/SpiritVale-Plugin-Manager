//! Global overlay hotkeys. Bindings are stored in Settings and registered at runtime.

use std::collections::HashSet;
use std::str::FromStr;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::hostlog;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    UnlockHuds,
    ResetHudPositions,
    ReloadPlugins,
    HideHuds,
    ResetEncounter,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyBindings {
    #[serde(default = "default_unlock_huds")]
    pub unlock_huds: String,
    #[serde(default = "default_reset_hud_positions")]
    pub reset_hud_positions: String,
    #[serde(default = "default_reload_plugins")]
    pub reload_plugins: String,
    #[serde(default = "default_hide_huds")]
    pub hide_huds: String,
    #[serde(default = "default_reset_encounter")]
    pub reset_encounter: String,
}

fn default_unlock_huds() -> String {
    "F2".into()
}
fn default_reset_hud_positions() -> String {
    "F3".into()
}
fn default_reload_plugins() -> String {
    "F4".into()
}
fn default_hide_huds() -> String {
    "Ctrl+H".into()
}
fn default_reset_encounter() -> String {
    "Ctrl+R".into()
}

impl Default for HotkeyBindings {
    fn default() -> Self {
        Self {
            unlock_huds: default_unlock_huds(),
            reset_hud_positions: default_reset_hud_positions(),
            reload_plugins: default_reload_plugins(),
            hide_huds: default_hide_huds(),
            reset_encounter: default_reset_encounter(),
        }
    }
}

impl HotkeyBindings {
    fn labeled(&self) -> [(&'static str, &str); 5] {
        [
            ("Unlock HUDs", self.unlock_huds.trim()),
            ("Reset HUD positions", self.reset_hud_positions.trim()),
            ("Reload plugins", self.reload_plugins.trim()),
            ("Hide HUDs", self.hide_huds.trim()),
            ("Reset encounter", self.reset_encounter.trim()),
        ]
    }
}

static CACHED: Mutex<Option<HotkeyBindings>> = Mutex::new(None);

fn cache_bindings(bindings: HotkeyBindings) {
    *CACHED.lock().expect("hotkey cache") = Some(bindings);
}

fn cached_bindings() -> HotkeyBindings {
    CACHED
        .lock()
        .expect("hotkey cache")
        .clone()
        .unwrap_or_default()
}

fn parse_binding(raw: &str) -> Result<Shortcut, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty hotkey".into());
    }
    Shortcut::from_str(trimmed).map_err(|e| e.to_string())
}

pub fn validate(bindings: &HotkeyBindings) -> Result<(), String> {
    let mut seen = HashSet::new();
    for (label, accel) in bindings.labeled() {
        if accel.is_empty() {
            continue;
        }
        let shortcut = parse_binding(accel).map_err(|e| format!("{label}: {e}"))?;
        if !seen.insert(shortcut.id()) {
            return Err(format!("{accel} is already used by another action"));
        }
    }
    Ok(())
}

pub fn apply(app: &AppHandle, bindings: &HotkeyBindings) -> Result<(), String> {
    validate(bindings)?;
    let gs = app.global_shortcut();
    if let Err(err) = gs.unregister_all() {
        hostlog::error(format!("unregister hotkeys: {err}"));
    }
    for (label, accel) in bindings.labeled() {
        if accel.is_empty() {
            continue;
        }
        if let Err(err) = gs.register(accel) {
            return Err(format!("{label} ({accel}): {err}"));
        }
    }
    cache_bindings(bindings.clone());
    Ok(())
}

pub fn action_for(shortcut: &Shortcut) -> Option<HotkeyAction> {
    let bindings = cached_bindings();
    let pairs = [
        (HotkeyAction::UnlockHuds, bindings.unlock_huds.as_str()),
        (
            HotkeyAction::ResetHudPositions,
            bindings.reset_hud_positions.as_str(),
        ),
        (HotkeyAction::ReloadPlugins, bindings.reload_plugins.as_str()),
        (HotkeyAction::HideHuds, bindings.hide_huds.as_str()),
        (
            HotkeyAction::ResetEncounter,
            bindings.reset_encounter.as_str(),
        ),
    ];
    for (action, accel) in pairs {
        if accel.trim().is_empty() {
            continue;
        }
        if let Ok(bound) = parse_binding(accel) {
            if bound.id() == shortcut.id()
                || shortcut.matches(bound.mods, bound.key)
                || bound.matches(shortcut.mods, shortcut.key)
            {
                return Some(action);
            }
        }
    }
    None
}
