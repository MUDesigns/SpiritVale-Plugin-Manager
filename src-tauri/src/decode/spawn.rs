//! ObjectSpawn parser (C# SpawnParser).

use super::packet::{linked_packet_name, classify, RpcLinkReg, STARTING_RPC_LINK_ID};
use super::prefab;
use super::rpc_map::RpcMap;
use super::wire::{
    checked_end, read_i32_at, read_network_object_ref, read_signed_packed, read_u16_at,
};

pub struct SpawnCandidate {
    pub end: usize,
    pub object_id: i32,
    pub owner_connection_id: i32,
    pub prefab_id: Option<i32>,
    pub registrations: Vec<(u16, RpcLinkReg)>,
    pub component_bindings: Vec<(String, String)>,
}

pub fn try_parse(buffer: &[u8], start: usize, map: &RpcMap) -> Option<SpawnCandidate> {
    if start >= buffer.len() {
        return None;
    }
    let flags = buffer[start];
    if flags & !0x1f != 0 {
        return None;
    }
    let kind_bits = flags & 0x0e;
    if kind_bits != 0x02 && kind_bits != 0x04 && kind_bits != 0x08 {
        return None;
    }
    let nested = flags & 0x01 != 0;
    let mut offset = start + 1;

    if nested {
        if offset >= buffer.len() {
            return None;
        }
        offset += 1;
        let parent = read_network_object_ref(buffer, offset)?;
        offset = parent.next;
        if offset >= buffer.len() {
            return None;
        }
        offset += 1;
    }

    let object_ref = read_signed_packed(buffer, offset)?;
    if object_ref.value < 0 {
        return None;
    }
    offset = object_ref.next;
    let collection_id = read_u16_at(buffer, offset)?;
    offset += 2;
    let skip = read_signed_packed(buffer, offset)?;
    offset = skip.next;
    let owner = read_signed_packed(buffer, offset)?;
    offset = owner.next;
    if offset >= buffer.len() {
        return None;
    }
    let transform_flags = buffer[offset];
    if transform_flags & !0x07 != 0 {
        return None;
    }
    offset += 1;

    if transform_flags & 0x01 != 0 {
        offset = checked_end(buffer, offset, 12)?;
    }

    let rotation_widths: &[usize] = if transform_flags & 0x02 != 0 {
        &[8, 4, 16]
    } else {
        &[0]
    };

    let mut best = None;
    for &rotation_bytes in rotation_widths {
        let mut candidate_offset = match checked_end(buffer, offset, rotation_bytes as i32) {
            Some(v) => v,
            None => continue,
        };
        if transform_flags & 0x04 != 0 {
            candidate_offset = match checked_end(buffer, candidate_offset, 12) {
                Some(v) => v,
                None => continue,
            };
        }

        let mut prefab_id = None;
        if flags & 0x02 != 0 {
            if candidate_offset + 8 > buffer.len() {
                continue;
            }
            candidate_offset += 8;
        } else {
            let Some(prefab) = read_signed_packed(buffer, candidate_offset) else {
                continue;
            };
            if prefab.value < 0 {
                continue;
            }
            prefab_id = Some(prefab.value);
            candidate_offset = prefab.next;
        }

        let Some(payload_length) = read_i32_at(buffer, candidate_offset) else {
            continue;
        };
        candidate_offset += 4;
        let Some(after_custom) = checked_end(buffer, candidate_offset, payload_length) else {
            continue;
        };
        candidate_offset = after_custom;

        let Some(links_length) = read_u16_at(buffer, candidate_offset) else {
            continue;
        };
        let links_start = candidate_offset + 2;
        let Some(links_end) = checked_end(buffer, links_start, links_length as i32) else {
            continue;
        };
        let Some(registrations) =
            parse_link_registrations(buffer, links_start, links_end, object_ref.value)
        else {
            continue;
        };
        candidate_offset = links_end;

        let Some(sync_length) = read_i32_at(buffer, candidate_offset) else {
            continue;
        };
        candidate_offset += 4;
        let Some(after_sync) = checked_end(buffer, candidate_offset, sync_length) else {
            continue;
        };
        candidate_offset = after_sync;
        if !is_plausible_boundary(buffer, candidate_offset) {
            continue;
        }

        let mut bindings = bind_behaviour_types(&registrations, map);
        if let Some(pid) = prefab_id {
            for extra in prefab::bind(collection_id, pid, object_ref.value) {
                if !bindings.iter().any(|(k, _)| k == &extra.0) {
                    bindings.push(extra);
                }
            }
        }

        let typed: Vec<(u16, RpcLinkReg)> = registrations
            .into_iter()
            .map(|(link_id, mut reg)| {
                let key = format!("{}:{}", reg.object_id, reg.component_index);
                if let Some((_, ty)) = bindings.iter().find(|(k, _)| k == &key) {
                    reg.network_behaviour_type = Some(ty.clone());
                }
                (link_id, reg)
            })
            .collect();

        if best.is_none() {
            best = Some(SpawnCandidate {
                end: candidate_offset,
                object_id: object_ref.value,
                owner_connection_id: owner.value,
                prefab_id,
                registrations: typed,
                component_bindings: bindings,
            });
        }
    }
    best
}

fn parse_link_registrations(
    buffer: &[u8],
    start: usize,
    end: usize,
    object_id: i32,
) -> Option<Vec<(u16, RpcLinkReg)>> {
    let mut registrations = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut offset = start;
    while offset < end {
        if end - offset < 3 {
            return None;
        }
        let component_index = buffer[offset];
        let count = read_u16_at(buffer, offset + 1)? as usize;
        if count < 1 || count > (end - offset - 3) / 6 {
            return None;
        }
        offset += 3;
        for _ in 0..count {
            if end - offset < 6 {
                return None;
            }
            let link_id = read_u16_at(buffer, offset)?;
            let rpc_hash = read_u16_at(buffer, offset + 2)?;
            let kind = read_u16_at(buffer, offset + 4)?;
            let Some(packet_name) = linked_packet_name(kind) else {
                return None;
            };
            if link_id < STARTING_RPC_LINK_ID || !seen.insert(link_id) {
                return None;
            }
            registrations.push((
                link_id,
                RpcLinkReg {
                    object_id,
                    component_index,
                    rpc_hash,
                    packet_name: packet_name.to_string(),
                    network_behaviour_type: None,
                },
            ));
            offset += 6;
        }
    }
    if offset == end {
        Some(registrations)
    } else {
        None
    }
}

fn bind_behaviour_types(
    registrations: &[(u16, RpcLinkReg)],
    map: &RpcMap,
) -> Vec<(String, String)> {
    let mut by_component: std::collections::HashMap<String, Vec<&RpcLinkReg>> =
        std::collections::HashMap::new();
    for (_, reg) in registrations {
        let key = format!("{}:{}", reg.object_id, reg.component_index);
        by_component.entry(key).or_default().push(reg);
    }
    let mut result = Vec::new();
    for (key, values) in by_component {
        let pairs: Vec<(i32, &str)> = values
            .iter()
            .map(|r| (r.rpc_hash as i32, r.packet_name.as_str()))
            .collect();
        let fingerprint = RpcMap::behaviour_fingerprint(&pairs);
        if let Some(ty) = map.match_fingerprint(&fingerprint) {
            result.push((key, ty.to_string()));
        }
    }
    result
}

fn is_plausible_boundary(buffer: &[u8], offset: usize) -> bool {
    if offset == buffer.len() {
        return true;
    }
    if buffer.len() - offset < 2 {
        return false;
    }
    classify(read_u16_at(buffer, offset).unwrap_or(0)) != super::packet::names::UNKNOWN
}
