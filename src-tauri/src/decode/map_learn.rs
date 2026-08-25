//! Zone pairing helper — only trusts structured CharacterState.MapId after a local traverse.
//!
//! We do **not** learn from payload-wide map-title scans (waypoints poison that).
//! Optional id→name memory is only written from structured State after the prior
//! map name has changed, so delayed Callbacks with the old State are ignored.

use crate::decode::identity;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const ZONE_WINDOW: Duration = Duration::from_secs(20);
const CATALOG_FILE: &str = "map-id-catalog.json";

#[derive(Default, Serialize, Deserialize)]
struct CatalogFile {
    entries: HashMap<String, String>,
}

#[derive(Default)]
struct MapLearnState {
    learned: HashMap<i32, String>,
    pending_id: Option<i32>,
    /// Map name before the zone — reject State labels that still match this.
    pre_zone_map: Option<String>,
    pending_until: Option<Instant>,
    path: Option<PathBuf>,
}

static STATE: LazyLock<Mutex<MapLearnState>> =
    LazyLock::new(|| Mutex::new(MapLearnState::default()));

fn catalog_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|appdata| {
        PathBuf::from(appdata)
            .join("SpiritValePluginManager")
            .join(CATALOG_FILE)
    })
}

pub fn init() {
    let path = catalog_path();
    let mut learned = HashMap::new();
    if let Some(ref p) = path {
        if let Ok(raw) = fs::read_to_string(p) {
            if let Ok(file) = serde_json::from_str::<CatalogFile>(&raw) {
                for (k, v) in file.entries {
                    if let Ok(id) = k.parse::<i32>() {
                        if let Some(label) = identity::resolve_known_map_label(&v) {
                            learned.insert(id, label);
                        }
                    }
                }
            }
        }
    }
    if let Ok(mut st) = STATE.lock() {
        st.learned = learned;
        st.path = path;
        if !st.learned.is_empty() {
            crate::hostlog::info(format!(
                "Loaded {} learned map id→name entries",
                st.learned.len()
            ));
        }
    }
}

fn persist(st: &MapLearnState) {
    let Some(path) = st.path.clone().or_else(catalog_path) else {
        return;
    };
    let mut entries = HashMap::new();
    for (id, name) in &st.learned {
        entries.insert(id.to_string(), name.clone());
    }
    let file = CatalogFile { entries };
    if let Ok(raw) = serde_json::to_string_pretty(&file) {
        let _ = fs::write(path, raw);
    }
}

/// Local player started a zone. Clears pending pairing; returns previously learned name
/// only as a soft hint (caller should still wait for CharacterState when possible).
pub fn note_local_traverse(map_id: i32, pre_zone_map: Option<&str>) -> Option<String> {
    let Ok(mut st) = STATE.lock() else {
        return None;
    };
    st.pending_id = Some(map_id);
    st.pre_zone_map = pre_zone_map
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    st.pending_until = Some(Instant::now() + ZONE_WINDOW);
    st.learned.get(&map_id).cloned()
}

pub fn in_zone_window() -> bool {
    let Ok(st) = STATE.lock() else {
        return false;
    };
    st.pending_until
        .is_some_and(|until| Instant::now() <= until)
}

/// Accept a **structured** CharacterState.MapId only.
/// Ignores labels that still match the pre-zone map (stale Callback).
pub fn accept_state_map_label(label: &str) -> Option<String> {
    let resolved = identity::resolve_known_map_label(label)?;
    let Ok(mut st) = STATE.lock() else {
        return Some(resolved);
    };

    if let Some(until) = st.pending_until {
        if Instant::now() <= until {
            if st.pre_zone_map.as_deref() == Some(resolved.as_str()) {
                crate::hostlog::info(format!(
                    "Ignoring stale CharacterState map '{resolved}' (still pre-zone)"
                ));
                return None;
            }
            if let Some(id) = st.pending_id {
                let changed = st.learned.get(&id).map(|s| s.as_str()) != Some(resolved.as_str());
                if changed {
                    crate::hostlog::info(format!("Learned mapId {id} → {resolved}"));
                    st.learned.insert(id, resolved.clone());
                    persist(&st);
                }
            }
            st.pending_id = None;
            st.pre_zone_map = None;
            st.pending_until = None;
        }
    }

    Some(resolved)
}

/// Soft lookup — may be wrong if a prior session learned from bad data.
pub fn resolve_learned(map_id: i32) -> Option<String> {
    STATE.lock().ok()?.learned.get(&map_id).cloned()
}

/// Wipe learned entries (call after fixing a poisoned catalog).
pub fn clear_learned() {
    let Ok(mut st) = STATE.lock() else {
        return;
    };
    st.learned.clear();
    persist(&st);
    crate::hostlog::info("Cleared learned map id→name catalog");
}
