//! FishNet message parser (C# MessageParser).

use super::codecs;
use super::identity;
use super::packet::{
    classify, is_fixed_rpc, names, DecodedPacket, ParsedMessage, RpcLinkReg,
};
use super::prefab;
use super::rpc_map::{RpcDef, RpcMap};
use super::spawn;
use super::wire::{
    checked_end, read_i32_at, read_network_behaviour_header, read_network_object_ref,
    read_signed_packed, read_u16_at,
};
use serde_json::json;
use std::collections::HashMap;

#[derive(Default)]
pub struct ConnectionState {
    pub links: HashMap<u16, RpcLinkReg>,
    pub components: HashMap<String, String>,
}

pub fn parse(
    buffer: &[u8],
    start: usize,
    tick: u32,
    state: &mut ConnectionState,
    reliable: bool,
    map: &RpcMap,
) -> ParsedMessage {
    let Some(packet_id) = read_u16_at(buffer, start) else {
        return opaque(buffer, start, tick, names::UNKNOWN);
    };
    let packet_name = classify(packet_id);
    let data_start = start + 2;

    if packet_name == names::RPC_LINK {
        return parse_rpc_link(buffer, start, data_start, tick, packet_id, state, reliable, map);
    }
    if is_fixed_rpc(packet_name) {
        return parse_fixed_rpc(
            buffer, start, data_start, tick, packet_id, packet_name, state, reliable, map,
        );
    }

    match packet_name {
        names::OBJECT_DESPAWN => {
            if let Some(obj) = read_signed_packed(buffer, data_start) {
                if obj.next < buffer.len() {
                    let mut packet = base_packet(buffer, start, obj.next + 1, tick, packet_id, packet_name);
                    packet.object_id = Some(obj.value);
                    return ParsedMessage {
                        packet,
                        end: obj.next + 1,
                        stop: false,
                    };
                }
            }
        }
        names::AUTHENTICATED => {
            if let Some(end) = read_signed_packed(buffer, data_start) {
                let packet = base_packet(buffer, start, end.next, tick, packet_id, packet_name);
                return ParsedMessage {
                    packet,
                    end: end.next,
                    stop: false,
                };
            }
        }
        names::PREDICTED_SPAWN_RESULT => {
            if data_start < buffer.len() {
                if let Some(used) = read_signed_packed(buffer, data_start + 1) {
                    if let Some(end) = read_signed_packed(buffer, used.next) {
                        let packet = base_packet(buffer, start, end.next, tick, packet_id, packet_name);
                        return ParsedMessage {
                            packet,
                            end: end.next,
                            stop: false,
                        };
                    }
                }
            }
        }
        names::SYNC_TYPE => {
            if let Some(header) = read_network_behaviour_header(buffer, data_start) {
                if let Some(length) = read_i32_at(buffer, header.next) {
                    if let Some(end) = checked_end(buffer, header.next + 4, length) {
                        let sync_payload = buffer[header.next + 4..end].to_vec();
                        let mut packet = base_packet(buffer, start, end, tick, packet_id, packet_name);
                        packet.object_id = Some(header.object_id);
                        packet.network_behaviour_index = Some(header.component_index);
                        let key = format!("{}:{}", header.object_id, header.component_index);
                        packet.network_behaviour_type = state.components.get(&key).cloned();
                        if packet.network_behaviour_type.is_none() {
                            if let Some(recovered) =
                                prefab::recover_type(&state.components, header.object_id, header.component_index)
                            {
                                packet.network_behaviour_type = Some(recovered.clone());
                                state.components.insert(key.clone(), recovered);
                                prefab::fill_siblings(&mut state.components, header.object_id);
                            }
                        }
                        packet.sync_payload = Some(sync_payload.clone());
                        packet.payload = sync_payload;
                        if !packet.payload.is_empty() {
                            packet.sync_index = Some(packet.payload[0] as i32);
                        }
                        return ParsedMessage {
                            packet,
                            end,
                            stop: false,
                        };
                    }
                }
            }
        }
        names::BROADCAST => {
            if data_start + 2 <= buffer.len() {
                if let Some(length) = read_signed_packed(buffer, data_start + 2) {
                    if length.value >= 0 {
                        if let Some(end) = checked_end(buffer, length.next, length.value) {
                            let mut packet = base_packet(buffer, start, end, tick, packet_id, packet_name);
                            packet.payload = buffer[length.next..end].to_vec();
                            return ParsedMessage {
                                packet,
                                end,
                                stop: false,
                            };
                        }
                    }
                }
            }
        }
        names::PING_PONG | names::TIMING_UPDATE => {
            if let Some(end) = checked_end(buffer, data_start, 4) {
                let packet = base_packet(buffer, start, end, tick, packet_id, packet_name);
                return ParsedMessage {
                    packet,
                    end,
                    stop: false,
                };
            }
        }
        names::VERSION => {
            if let Some(end) = checked_end(buffer, data_start, 1) {
                let packet = base_packet(buffer, start, end, tick, packet_id, packet_name);
                return ParsedMessage {
                    packet,
                    end,
                    stop: false,
                };
            }
        }
        names::OWNERSHIP_CHANGE => {
            if let Some(obj) = read_network_object_ref(buffer, data_start) {
                if let Some(owner) = read_signed_packed(buffer, obj.next) {
                    let mut packet = base_packet(buffer, start, owner.next, tick, packet_id, packet_name);
                    packet.object_id = Some(obj.object_id);
                    packet.owner_connection_id = Some(owner.value);
                    return ParsedMessage {
                        packet,
                        end: owner.next,
                        stop: false,
                    };
                }
            }
        }
        names::OBJECT_SPAWN => {
            if let Some(spawn) = spawn::try_parse(buffer, data_start, map) {
                for (link_id, registration) in &spawn.registrations {
                    state.links.insert(*link_id, registration.clone());
                }
                for (key, type_name) in &spawn.component_bindings {
                    state.components.insert(key.clone(), type_name.clone());
                }
                let mut packet = base_packet(buffer, start, spawn.end, tick, packet_id, packet_name);
                packet.object_id = Some(spawn.object_id);
                packet.owner_connection_id = Some(spawn.owner_connection_id);
                packet.spawn_prefab_id = spawn.prefab_id;
                packet.payload = buffer[data_start..spawn.end].to_vec();
                return ParsedMessage {
                    packet,
                    end: spawn.end,
                    stop: false,
                };
            }
            let mut opaque = opaque(buffer, start, tick, packet_name);
            if let Some(obj) = read_signed_packed(buffer, data_start) {
                opaque.packet.object_id = Some(obj.value);
            }
            return opaque;
        }
        names::DISCONNECT => {
            let packet = base_packet(buffer, start, buffer.len(), tick, packet_id, packet_name);
            return ParsedMessage {
                packet,
                end: buffer.len(),
                stop: true,
            };
        }
        names::SPLIT => {
            let packet = base_packet(buffer, start, buffer.len(), tick, packet_id, packet_name);
            return ParsedMessage {
                packet,
                end: buffer.len(),
                stop: true,
            };
        }
        _ => {}
    }

    opaque(buffer, start, tick, packet_name)
}

fn parse_rpc_link(
    buffer: &[u8],
    start: usize,
    data_start: usize,
    tick: u32,
    packet_id: u16,
    state: &mut ConnectionState,
    reliable: bool,
    map: &RpcMap,
) -> ParsedMessage {
    let mut payload_start = data_start;
    let mut end = buffer.len();
    let mut stop = !reliable;
    if reliable {
        match read_signed_packed(buffer, data_start) {
            Some(length) if length.value >= 0 => {
                payload_start = length.next;
                match checked_end(buffer, payload_start, length.value) {
                    Some(e) => {
                        end = e;
                        stop = false;
                    }
                    None => {
                        let mut unresolved = opaque(buffer, start, tick, names::RPC_LINK);
                        unresolved.packet.link_id = Some(packet_id);
                        unresolved.packet.link_resolved = Some(false);
                        return unresolved;
                    }
                }
            }
            _ => {
                let mut unresolved = opaque(buffer, start, tick, names::RPC_LINK);
                unresolved.packet.link_id = Some(packet_id);
                unresolved.packet.link_resolved = Some(false);
                return unresolved;
            }
        }
    }

    let mut packet = base_packet(buffer, start, end, tick, packet_id, names::RPC_LINK);
    packet.link_id = Some(packet_id);
    packet.payload = buffer.get(payload_start..end).unwrap_or(&[]).to_vec();
    if let Some(registration) = state.links.get(&packet_id).cloned() {
        packet.link_resolved = Some(true);
        packet.object_id = Some(registration.object_id);
        packet.network_behaviour_index = Some(registration.component_index);
        packet.rpc_hash = Some(registration.rpc_hash as i32);
        packet.network_behaviour_type = registration.network_behaviour_type.clone().or_else(|| {
            state
                .components
                .get(&format!(
                    "{}:{}",
                    registration.object_id, registration.component_index
                ))
                .cloned()
        });
        apply_rpc_lookup(
            &mut packet,
            map,
            &registration.packet_name,
            registration.rpc_hash as i32,
            None,
        );
    } else {
        packet.link_resolved = Some(false);
        if !maybe_apply_heuristic_damage(&mut packet) {
            if let Some(character) = identity::try_decode_character_data(&packet.payload) {
                packet
                    .fields
                    .insert("displayName".into(), json!(character.display_name));
                if let Some(uid) = character.uid {
                    packet.fields.insert("uid".into(), json!(uid));
                }
            }
        }
    }
    ParsedMessage { packet, end, stop }
}

fn parse_fixed_rpc(
    buffer: &[u8],
    start: usize,
    data_start: usize,
    tick: u32,
    packet_id: u16,
    packet_name: &str,
    state: &mut ConnectionState,
    reliable: bool,
    map: &RpcMap,
) -> ParsedMessage {
    let Some(header) = read_network_behaviour_header(buffer, data_start) else {
        return opaque(buffer, start, tick, packet_name);
    };
    let mut rpc_start = header.next;
    let mut end = buffer.len();
    let mut stop = !reliable;
    if reliable {
        let Some(length) = read_signed_packed(buffer, rpc_start) else {
            return opaque(buffer, start, tick, packet_name);
        };
        if length.value < 1 {
            return opaque(buffer, start, tick, packet_name);
        }
        rpc_start = length.next;
        let Some(e) = checked_end(buffer, rpc_start, length.value) else {
            return opaque(buffer, start, tick, packet_name);
        };
        end = e;
        stop = false;
    }
    if rpc_start >= buffer.len() {
        return opaque(buffer, start, tick, packet_name);
    }

    let mut packet = base_packet(buffer, start, end, tick, packet_id, packet_name);
    packet.object_id = Some(header.object_id);
    packet.network_behaviour_index = Some(header.component_index);
    let key = format!("{}:{}", header.object_id, header.component_index);
    packet.network_behaviour_type = state.components.get(&key).cloned();

    let hash8 = buffer[rpc_start] as i32;
    let hash16 = if end - rpc_start >= 2 {
        read_u16_at(buffer, rpc_start).map(|v| v as i32)
    } else {
        None
    };
    packet.rpc_hash = Some(hash8);
    let hash_width_guess = if hash16.is_some_and(|h| h > 0xff) { 2 } else { 1 };
    packet.payload = buffer
        .get(rpc_start + hash_width_guess..end)
        .unwrap_or(&[])
        .to_vec();

    if packet.network_behaviour_type.is_none() {
        if let Some(inferred) = map.infer_behaviour_type(packet_name, hash8, hash16) {
            packet.network_behaviour_type = Some(inferred.clone());
            state.components.insert(key.clone(), inferred);
            prefab::fill_siblings(&mut state.components, header.object_id);
        }
    }

    apply_rpc_lookup(&mut packet, map, packet_name, hash8, hash16);
    if let Some(ty) = packet.network_behaviour_type.clone() {
        state.components.entry(key).or_insert(ty);
        prefab::fill_siblings(&mut state.components, header.object_id);
    }
    let hash_width = if packet.rpc_hash.is_some_and(|h| h > 0xff) {
        2
    } else {
        1
    };
    if hash_width != hash_width_guess {
        packet.payload = buffer.get(rpc_start + hash_width..end).unwrap_or(&[]).to_vec();
    }

    if packet.rpc_name.is_none() {
        if !maybe_apply_damage_hash(&mut packet) {
            if let Some(character) = identity::try_decode_character_data(&packet.payload) {
                packet
                    .fields
                    .insert("displayName".into(), json!(character.display_name));
                if let Some(uid) = character.uid {
                    packet.fields.insert("uid".into(), json!(uid));
                }
            }
        }
    }

    ParsedMessage { packet, end, stop }
}

fn maybe_apply_heuristic_damage(packet: &mut DecodedPacket) -> bool {
    apply_scanned_damage(
        packet,
        codecs::try_scan_damage_by_hash(&packet.payload)
            .or_else(|| codecs::try_scan_damage_by_hash(&packet.raw))
            .or_else(|| codecs::try_scan_damage(&packet.payload)),
    )
}

fn maybe_apply_damage_hash(packet: &mut DecodedPacket) -> bool {
    apply_scanned_damage(
        packet,
        codecs::try_scan_damage_by_hash(&packet.payload)
            .or_else(|| codecs::try_scan_damage_by_hash(&packet.raw)),
    )
}

fn apply_scanned_damage(
    packet: &mut DecodedPacket,
    found: Option<(usize, codecs::DamageFields)>,
) -> bool {
    if packet.rpc_name.is_some() {
        return false;
    }
    let Some((offset, dmg)) = found else {
        return false;
    };
    if offset > 0 && offset < packet.payload.len() {
        packet.payload = packet.payload[offset..].to_vec();
    }
    packet.rpc_name = Some("ApplyDamage_C".into());
    if packet.network_behaviour_type.is_none() {
        packet.network_behaviour_type = Some("HealthComponent".into());
    }
    codecs::write_damage_fields(packet, &dmg);
    true
}

fn apply_rpc_lookup(
    packet: &mut DecodedPacket,
    map: &RpcMap,
    packet_kind: &str,
    hash8: i32,
    hash16: Option<i32>,
) {
    let matches = map.find_all(packet.network_behaviour_type.as_deref(), packet_kind, hash8, hash16);
    if matches.is_empty() {
        return;
    }
    let chosen: RpcDef = if matches.len() == 1 {
        matches.into_iter().next().unwrap()
    } else {
        let mut picked = None;
        for candidate in &matches {
            if matches!(candidate.method_name.as_str(), "ApplyDamage_C" | "Death_C")
                && codecs::try_decode_damage(&packet.payload).is_some()
            {
                picked = Some(candidate.clone());
                break;
            }
        }
        picked.unwrap_or_else(|| {
            matches
                .iter()
                .find(|m| m.method_name == "ApplyDamage_C")
                .cloned()
                .unwrap_or_else(|| matches[0].clone())
        })
    };

    // rpc-map often omits CharacterData parameters for PlayerSave targetRpcs. Those
    // payloads are large by design — do not treat "empty params + non-empty body" as a
    // false match (that previously left LoadCharacter_T / Callback unnamed forever).
    let empty_params = chosen.parameters.as_ref().map(|p| p.is_empty()).unwrap_or(true);
    if empty_params
        && !packet.payload.is_empty()
        && !matches!(
            chosen.method_name.as_str(),
            "ApplyDamage_C"
                | "Death_C"
                | "Recover_C"
                | "Attack_C"
                | "LoadCharacter_T"
                | "CharacterCallback_T"
                | "CharacterRecordSync_T"
                | "InventorySync_T"
                | "MapChange_C"
                | "ChannelChange_C"
        )
    {
        return;
    }

    packet.rpc_name = Some(chosen.method_name.clone());
    packet.rpc_hash = Some(chosen.wire_hash);
    if packet.network_behaviour_type.is_none() {
        packet.network_behaviour_type = chosen.behaviour_type.clone();
    }

    match chosen.method_name.as_str() {
        "ApplyDamage_C" | "Death_C" => {
            if let Some(dmg) = codecs::try_decode_damage(&packet.payload) {
                codecs::write_damage_fields(packet, &dmg);
            }
        }
        "CastBegin_C" | "AutoCast_C" | "ReduceCooldown_T" | "ToggleBegin_C" => {
            codecs::write_skill_fields(packet);
        }
        "ApplyEffectDisplays_O" | "ApplyEffect_T" | "RemoveEffect_T" | "ApplySkillDisplay_O"
        | "RemoveSkillDisplay_O" | "CancelEffect_S" => {
            codecs::write_status_fields(packet);
        }
        "TraverseActive" => {
            if let Some(packed) = read_signed_packed(&packet.payload, 0) {
                packet.fields.insert("mapId".into(), json!(packed.value));
            }
        }
        "MapChange_C" => {
            write_map_change_fields(packet);
        }
        _ => {}
    }
}

/// MapChange_C carries a map config id / title string (overlay uses this for live map).
fn write_map_change_fields(packet: &mut DecodedPacket) {
    let mut o = 0usize;
    if let Some(Some(raw)) = super::wire::read_string_utf8_packed(&packet.payload, &mut o) {
        if let Some(label) = identity::resolve_map_label(raw.trim()) {
            packet.fields.insert("mapId".into(), json!(label.clone()));
            packet.fields.insert("mapName".into(), json!(label.clone()));
            packet.fields.insert("displayName".into(), json!(label));
        }
    } else if let Some(label) = identity::find_known_map_in_payload(&packet.payload) {
        packet.fields.insert("mapId".into(), json!(label.clone()));
        packet.fields.insert("mapName".into(), json!(label));
        packet.fields.insert("displayName".into(), json!(label));
    }
}

fn base_packet(
    buffer: &[u8],
    start: usize,
    end: usize,
    tick: u32,
    packet_id: u16,
    packet_name: &str,
) -> DecodedPacket {
    let end = end.min(buffer.len()).max(start);
    let raw = buffer[start..end].to_vec();
    let payload_start = (start + 2).min(end);
    DecodedPacket {
        tick,
        packet_id,
        packet_name: packet_name.to_string(),
        raw,
        payload: buffer[payload_start..end].to_vec(),
        ..DecodedPacket::default()
    }
}

fn opaque(buffer: &[u8], start: usize, tick: u32, packet_name: &str) -> ParsedMessage {
    let packet_id = read_u16_at(buffer, start).unwrap_or(0);
    let packet = base_packet(buffer, start, buffer.len(), tick, packet_id, packet_name);
    ParsedMessage {
        packet,
        end: buffer.len(),
        stop: true,
    }
}
