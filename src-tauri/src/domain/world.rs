//! Map / nearby entities (C# WorldTracker).

use super::actors::ActorDirectory;
use super::types::{WorldEntity, WorldSnapshot};
use crate::decode::map_learn;
use crate::decode::packet::{names, DecodedPacket};
use serde_json::json;
use std::collections::HashMap;

#[derive(Default)]
pub struct WorldTracker {
    entities: HashMap<i32, WorldEntity>,
    map_name: Option<String>,
    channel: Option<i32>,
}

pub struct WorldEvents {
    pub changed: bool,
    pub entity: Option<serde_json::Value>,
}

impl Default for WorldEvents {
    fn default() -> Self {
        Self {
            changed: false,
            entity: None,
        }
    }
}

impl WorldTracker {
    pub fn snapshot(&self) -> WorldSnapshot {
        WorldSnapshot {
            map_name: self.map_name.clone(),
            channel: self.channel,
            entities: self.entities.values().cloned().collect(),
        }
    }

    pub fn set_map_name(&mut self, name: impl Into<String>) -> bool {
        let name = name.into();
        let trimmed = name.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("unknown")
            || trimmed.eq_ignore_ascii_case("unknown map")
            || trimmed.starts_with("Actor")
        {
            return false;
        }
        let Some(trimmed) = crate::decode::identity::resolve_known_map_label(trimmed) else {
            return false;
        };
        if self.map_name.as_deref() == Some(trimmed.as_str()) {
            return false;
        }
        self.map_name = Some(trimmed.clone());
        crate::hostlog::info(format!("World map set to {trimmed}"));
        true
    }

    fn clear_map_name(&mut self) -> bool {
        if self.map_name.is_none() {
            return false;
        }
        crate::hostlog::info(format!(
            "World map cleared (was {})",
            self.map_name.as_deref().unwrap_or("?")
        ));
        self.map_name = None;
        true
    }

    pub fn consume(&mut self, packet: &DecodedPacket, names: &mut ActorDirectory) -> WorldEvents {
        let mut events = WorldEvents::default();
        match packet.rpc_name.as_deref() {
            // Local zone: clear display and wait for structured CharacterState.MapId.
            // Do not apply learned names here — a poisoned catalog caused wrong Discord state.
            Some("TraverseActive") => {
                if is_local_player_traverse(packet, names) {
                    if let Some(id) = packet.field_i32(&["mapId"]) {
                        let prev = self.map_name.clone();
                        map_learn::note_local_traverse(id, prev.as_deref());
                        crate::hostlog::info(format!(
                            "Local TraverseActive mapId={id} (awaiting CharacterState.MapId)"
                        ));
                        if self.clear_map_name() {
                            events.changed = true;
                        }
                    }
                }
            }
            Some("LoadCharacter_T" | "CharacterCallback_T" | "CharacterRecordSync_T") => {
                // Structured State.MapId only — never payload-wide title scan (waypoints).
                if let Some(map) = read_structured_map_label(packet) {
                    if let Some(map) = map_learn::accept_state_map_label(&map) {
                        if self.set_map_name(map) {
                            events.changed = true;
                        }
                    }
                }
            }
            Some("MapChange_C") => {
                if let Some(map) = read_structured_map_label(packet)
                    .or_else(|| packet.field_str("displayName").filter(|s| !s.is_empty()))
                {
                    if let Some(map) = map_learn::accept_state_map_label(&map) {
                        if self.set_map_name(map) {
                            events.changed = true;
                        }
                    }
                }
            }
            Some("ChannelChange_C") => {
                if let Some(ch) = packet.field_i32(&["channel"]) {
                    self.channel = Some(ch);
                    events.changed = true;
                }
            }
            Some("MonsterSpawn_C") => {
                let name = read_display_name(packet).unwrap_or_else(|| "Monster".into());
                self.upsert(
                    packet.object_id.unwrap_or(0),
                    "Monster",
                    &name,
                    true,
                    false,
                    names,
                    &mut events,
                );
            }
            _ => {}
        }

        // Unnamed PlayerSave blobs: structured State.MapId only.
        if packet.rpc_name.is_none()
            && packet.payload.len() >= 64
            && packet
                .network_behaviour_type
                .as_deref()
                .is_some_and(|t| t.contains("PlayerSave"))
        {
            if let Some(map) =
                crate::decode::identity::try_decode_character_state_map_id(&packet.payload)
            {
                if let Some(map) = map_learn::accept_state_map_label(&map) {
                    if self.set_map_name(map) {
                        events.changed = true;
                    }
                }
            }
        }

        if packet.packet_name == names::OBJECT_SPAWN {
            if let Some(oid) = packet.object_id {
                if let Some(name) = read_display_name(packet) {
                    let kind = guess_kind(packet);
                    self.upsert(oid, kind, &name, true, kind == "Player", names, &mut events);
                } else {
                    self.upsert(
                        oid,
                        "Entity",
                        &format!("Object {oid}"),
                        false,
                        false,
                        names,
                        &mut events,
                    );
                }
            }
        } else if packet.packet_name == names::SYNC_TYPE {
            if let Some(oid) = packet.object_id {
                if let Some(name) = read_display_name(packet) {
                    self.upsert(oid, "Player", &name, true, true, names, &mut events);
                }
            }
        } else if packet.packet_name == names::OBJECT_DESPAWN {
            if let Some(oid) = packet.object_id {
                if let Some(removed) = self.entities.remove(&oid) {
                    events.entity = Some(json!({
                        "operation": "remove",
                        "entity": removed
                    }));
                    events.changed = true;
                }
            }
        }
        events
    }

    fn upsert(
        &mut self,
        actor_id: i32,
        kind: &str,
        name: &str,
        register_name: bool,
        mark_player: bool,
        names: &mut ActorDirectory,
        events: &mut WorldEvents,
    ) {
        if actor_id == 0 {
            return;
        }
        if register_name {
            names.set_name(actor_id, name, mark_player);
        }
        let entity = WorldEntity {
            actor_id,
            display_name: names.resolve(actor_id),
            kind: kind.to_string(),
            x: None,
            y: None,
            z: None,
        };
        self.entities.insert(actor_id, entity.clone());
        events.entity = Some(json!({
            "operation": "upsert",
            "entity": entity
        }));
        events.changed = true;
    }
}

fn is_local_player_traverse(packet: &DecodedPacket, names: &ActorDirectory) -> bool {
    let ty = packet.network_behaviour_type.as_deref().unwrap_or("");
    if ty.contains("Monster") {
        return false;
    }
    if !(ty.contains("Player") || ty.is_empty()) {
        return false;
    }
    match packet.object_id {
        Some(oid) => names.is_local_object(oid) || names.is_local_family(oid),
        None => ty.contains("PlayerController"),
    }
}

/// Map label stamped by heuristics from structured CharacterState only.
fn read_structured_map_label(packet: &DecodedPacket) -> Option<String> {
    // Prefer mapName when heuristics marked it from State (not numeric mapId).
    if let Some(name) = packet.field_str("mapName") {
        return crate::decode::identity::resolve_known_map_label(&name);
    }
    // mapId field may be a string title when State was decoded that way.
    if let Some(serde_json::Value::String(id)) = packet.fields.get("mapId") {
        return crate::decode::identity::resolve_known_map_label(id);
    }
    None
}

fn guess_kind(packet: &DecodedPacket) -> &'static str {
    let t = packet.network_behaviour_type.as_deref().unwrap_or("");
    if t.to_ascii_lowercase().contains("monster") {
        "Monster"
    } else if t.to_ascii_lowercase().contains("player") {
        "Player"
    } else {
        "Entity"
    }
}

fn read_display_name(packet: &DecodedPacket) -> Option<String> {
    if let Some(s) = packet.field_str("displayName") {
        if s.len() >= 2 {
            return Some(s);
        }
    }
    if let Some(serde_json::Value::Array(list)) = packet.fields.get("nameCandidates") {
        if let Some(serde_json::Value::String(s)) = list.first() {
            if !s.is_empty() {
                return Some(s.clone());
            }
        }
    }
    None
}
