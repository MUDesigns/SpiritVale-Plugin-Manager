//! Field enrichment (C# PayloadHeuristics).

use super::codecs;
use super::identity;
use super::packet::{names, DecodedPacket};
use serde_json::json;

pub fn enrich_fields(packet: &mut DecodedPacket) {
    // Hash 4 is TraverseActive only on player/unit controllers. NetworkTransform
    // and other behaviours share that hash and fire constantly near other players.
    if packet.rpc_name.is_none()
        && packet.rpc_hash == Some(4)
        && matches!(packet.packet_name.as_str(), names::TARGET_RPC | names::RPC_LINK)
        && packet
            .network_behaviour_type
            .as_deref()
            .is_some_and(|t| t.contains("PlayerController") || t.contains("BaseUnitController"))
        && packet
            .network_behaviour_type
            .as_deref()
            .is_none_or(|t| !t.contains("Monster"))
    {
        packet.rpc_name = Some("TraverseActive".into());
    }
    // ChannelChange_C if present (observers hash 51 on older maps only).
    if packet.rpc_name.is_none()
        && packet.rpc_hash == Some(51)
        && matches!(packet.packet_name.as_str(), names::OBSERVERS_RPC | names::RPC_LINK)
        && packet
            .network_behaviour_type
            .as_deref()
            .is_some_and(|t| t.contains("PlayerController"))
    {
        packet.rpc_name = Some("ChannelChange_C".into());
    }

    match packet.rpc_name.as_deref() {
        Some("ApplyDamage_C" | "Death_C") => {
            if let Some(dmg) = codecs::try_decode_damage(&packet.payload) {
                codecs::write_damage_fields(packet, &dmg);
            }
        }
        Some("CastBegin_C" | "AutoCast_C" | "ReduceCooldown_T" | "ToggleBegin_C") => {
            codecs::write_skill_fields(packet);
        }
        Some("Recover_C") => {
            if let Some(amount) = super::wire::read_signed_packed(&packet.payload, 0) {
                if amount.value > 0 {
                    packet.fields.insert("amount".into(), json!(amount.value));
                    packet.fields.insert("damage".into(), json!(amount.value));
                }
            }
        }
        Some("LoadCharacter_T" | "CharacterCallback_T" | "CharacterRecordSync_T" | "InventorySync_T") => {
            if let Some(identity) = identity::try_decode_character_data(&packet.payload) {
                packet
                    .fields
                    .insert("displayName".into(), json!(identity.display_name));
                if let Some(uid) = identity.uid {
                    packet.fields.insert("uid".into(), json!(uid));
                }
            }
            let meta = identity::try_decode_character_meta(&packet.payload);
            if let Some(ref meta) = meta {
                packet
                    .fields
                    .entry("displayName".to_string())
                    .or_insert_with(|| json!(meta.display_name.clone()));
                if let Some(uid) = meta.uid.clone() {
                    packet.fields.entry("uid".into()).or_insert(json!(uid));
                }
                if let Some(lv) = meta.level {
                    packet.fields.insert("level".into(), json!(lv));
                }
                if let Some(job) = meta.job_level {
                    packet.fields.insert("jobLevel".into(), json!(job));
                }
                if let Some(class) = meta.class_name.clone() {
                    packet.fields.insert("className".into(), json!(class));
                }
                if let Some(arch) = meta.archetype_id {
                    packet.fields.insert("archetype".into(), json!(arch));
                }
            }

            // Map labels: structured State.MapId first; LoadCharacter may also scan payload.
            // InventorySync is never used for map (too noisy).
            let rpc = packet.rpc_name.as_deref();
            if matches!(
                rpc,
                Some("LoadCharacter_T" | "CharacterCallback_T" | "CharacterRecordSync_T")
            ) {
                let from_meta = meta
                    .as_ref()
                    .and_then(|m| m.map_id.as_deref())
                    .map(|s| s.to_string())
                    .or_else(|| identity::try_decode_character_state_map_id(&packet.payload));
                // Structured State.MapId only — never scan the blob (waypoints poison learning).
                if let Some(label) = from_meta {
                    if identity::resolve_known_map_label(&label).is_some() {
                        packet.fields.insert("mapId".into(), json!(label.clone()));
                        packet.fields.insert("mapName".into(), json!(label.clone()));
                        crate::hostlog::info(format!(
                            "{} State.MapId={label}",
                            rpc.unwrap_or("CharacterRpc")
                        ));
                    }
                } else if rpc == Some("LoadCharacter_T") {
                    crate::hostlog::info(format!(
                        "LoadCharacter had no State.MapId (meta={}, payload={}b)",
                        meta.is_some(),
                        packet.payload.len()
                    ));
                }
            }
        }
        Some("MapChange_C") => {
            enrich_map_change(packet);
            if let Some(map) = packet.field_str("mapName") {
                crate::hostlog::info(format!("MapChange map label={map}"));
            }
        }
        // TraverseActive: numeric mapId only (dto InstancedMapId is not the overworld name).
        Some("TraverseActive") => {
            if let Some(packed) = super::wire::read_signed_packed(&packet.payload, 0) {
                packet.fields.insert("mapId".into(), json!(packed.value));
            }
        }
        Some("ChannelChange_C") => {
            if let Some(ch) = super::wire::read_signed_packed(&packet.payload, 0) {
                if (0..=64).contains(&ch.value) {
                    packet.fields.insert("channel".into(), json!(ch.value));
                }
            }
        }
        Some(
            "ApplyEffectDisplays_O" | "ApplyEffect_T" | "RemoveEffect_T" | "ApplySkillDisplay_O"
            | "RemoveSkillDisplay_O" | "CancelEffect_S",
        ) => {
            codecs::write_status_fields(packet);
        }
        _ => {}
    }

    if packet.packet_name == names::SYNC_TYPE || packet.sync_payload.is_some() {
        codecs::write_vitals_fields(packet);
        let ty = packet.network_behaviour_type.as_deref();
        if ty != Some("HealthComponent") && ty != Some("SkillsComponent") && ty != Some("StatusComponent") {
            let sync = packet.sync_payload.as_deref().unwrap_or(&packet.payload);
            if let Some(identity) = identity::try_decode_visual_data(sync) {
                packet
                    .fields
                    .insert("displayName".into(), json!(identity.display_name));
                packet.sync_name = Some("VisualData".into());
                if packet.sync_index.is_none() {
                    packet.sync_index = Some(5);
                }
                if packet.network_behaviour_type.is_none() {
                    packet.network_behaviour_type = Some("PlayerController".into());
                }
                if let Some(arch) = identity.archetype {
                    packet.fields.insert("archetype".into(), json!(arch));
                }
            }
        }
    }

    if packet.packet_name == names::OBJECT_SPAWN {
        if let Some(identity) = identity::try_scan_spawn_identity(&packet.raw) {
            packet
                .fields
                .insert("displayName".into(), json!(identity.display_name));
            if let Some(arch) = identity.archetype {
                packet.fields.insert("archetype".into(), json!(arch));
            }
        }
    }

    if !packet.fields.contains_key("mapId")
        && matches!(packet.packet_name.as_str(), names::TARGET_RPC | names::RPC_LINK)
        && packet.rpc_name.as_deref() == Some("TraverseActive")
    {
        if let Some(packed) = super::wire::read_signed_packed(&packet.payload, 0) {
            packet.fields.insert("mapId".into(), json!(packed.value));
        }
    }

    if !packet.fields.contains_key("displayName") && packet.payload.len() >= 16 {
        if let Some(character) = identity::try_decode_character_data(&packet.payload) {
            packet
                .fields
                .insert("displayName".into(), json!(character.display_name));
            if let Some(uid) = character.uid {
                packet.fields.insert("uid".into(), json!(uid));
            }
        }
    }

    // Fallback for PlayerSave blobs when RPC name missed: structured State.MapId only.
    if !packet.fields.contains_key("mapName")
        && packet.payload.len() >= 48
        && packet
            .network_behaviour_type
            .as_deref()
            .is_some_and(|t| t.contains("PlayerSave"))
    {
        if let Some(label) = identity::try_decode_character_state_map_id(&packet.payload) {
            packet.fields.insert("mapId".into(), json!(label.clone()));
            packet.fields.insert("mapName".into(), json!(label));
        }
    }
}

fn enrich_map_change(packet: &mut DecodedPacket) {
    let mut o = 0usize;
    if let Some(Some(raw)) = super::wire::read_string_utf8_packed(&packet.payload, &mut o) {
        if let Some(label) = identity::resolve_known_map_label(raw.trim()) {
            packet.fields.insert("mapId".into(), json!(label.clone()));
            packet.fields.insert("mapName".into(), json!(label.clone()));
            packet.fields.insert("displayName".into(), json!(label));
        }
    }
}
