//! Damage / SkillState / vitals / status codecs (C# overlay Capture FishNet codecs).

use super::packet::DecodedPacket;
use super::wire::{
    read_bool, read_f32_le, read_signed_packed, read_string_utf8_packed,
};
use serde_json::{json, Value};

/// HealthComponent.ApplyDamage_C / Death_C full 32-bit RPC hash (little-endian).
const APPLY_DAMAGE_HASH: [u8; 4] = [0xd4, 0x1e, 0x22, 0x11];

#[derive(Debug, Clone)]
pub struct DamageFields {
    pub team: i32,
    pub value: i32,
    pub hit: i32,
    pub hits: i32,
    pub attacker_id: i32,
    pub damage_source_id: Option<String>,
    pub damage_type: i32,
    pub element: i32,
    pub weapon_type: i32,
    pub range: i32,
}

fn parse_damage_at(payload: &[u8], start: usize) -> Option<(DamageFields, usize)> {
    let mut o = start;
    let team = read_signed_packed(payload, o)?;
    o = team.next;
    let value = read_signed_packed(payload, o)?;
    o = value.next;
    let ty = read_signed_packed(payload, o)?;
    o = ty.next;
    let hit = read_signed_packed(payload, o)?;
    o = hit.next;
    let hits = read_signed_packed(payload, o)?;
    o = hits.next;
    let source = read_string_utf8_packed(payload, &mut o)?;
    let attacker = read_signed_packed(payload, o)?;
    o = attacker.next;
    let _clone = read_bool(payload, &mut o)?;
    let _summon = read_bool(payload, &mut o)?;
    let element = read_signed_packed(payload, o)?;
    o = element.next;
    let weapon = read_signed_packed(payload, o)?;
    o = weapon.next;
    let range = read_signed_packed(payload, o)?;
    o = range.next;
    if value.value <= 0 {
        return None;
    }
    Some((
        DamageFields {
            team: team.value,
            value: value.value,
            hit: hit.value,
            hits: hits.value,
            attacker_id: attacker.value,
            damage_source_id: source,
            damage_type: ty.value,
            element: element.value,
            weapon_type: weapon.value,
            range: range.value,
        },
        o,
    ))
}

pub fn try_decode_damage(payload: &[u8]) -> Option<DamageFields> {
    parse_damage_at(payload, 0).map(|(dmg, _)| dmg)
}

fn damage_looks_strict(dmg: &DamageFields) -> bool {
    (0..=2).contains(&dmg.team)
        && (1..=100_000_000).contains(&dmg.value)
        && (0..=4).contains(&dmg.damage_type)
        && (0..=4).contains(&dmg.hit)
        && (1..=100).contains(&dmg.hits)
        && (0..=9).contains(&dmg.element)
        && (-2..=30).contains(&dmg.weapon_type)
        && (-1..=100_000).contains(&dmg.range)
        && match &dmg.damage_source_id {
            None => true,
            Some(s) => {
                let len = s.len();
                (2..=128).contains(&len)
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || " _.:/-".contains(c) || !c.is_ascii())
            }
        }
}

fn find_slice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Locate a Damage body by full RPC hash, then by a bounded strict scan.
/// Returns the offset of the Damage fields so callers can trim the payload.
pub fn try_scan_damage_by_hash(payload: &[u8]) -> Option<(usize, DamageFields)> {
    let index = find_slice(payload, &APPLY_DAMAGE_HASH)?;
    let start = index + APPLY_DAMAGE_HASH.len();
    let (dmg, _) = parse_damage_at(payload, start)?;
    Some((start, dmg))
}

pub fn try_scan_damage(payload: &[u8]) -> Option<(usize, DamageFields)> {
    if let Some(found) = try_scan_damage_by_hash(payload) {
        return Some(found);
    }
    // Offset 0 without a hash is how unresolved rpcLinks used to mint fake
    // ApplyDamage_C hits (tiny "?" rows on the DPS meter in town).
    if let Some((dmg, _)) = parse_damage_at(payload, 0) {
        if damage_looks_strict(&dmg) {
            return Some((0, dmg));
        }
    }
    let limit = payload.len().saturating_sub(12).min(96);
    for offset in 1..limit {
        if let Some((dmg, _)) = parse_damage_at(payload, offset) {
            if damage_looks_strict(&dmg) {
                return Some((offset, dmg));
            }
        }
    }
    None
}

pub fn write_damage_fields(packet: &mut DecodedPacket, dmg: &DamageFields) {
    packet.fields.insert("dmg.Team".into(), json!(dmg.team));
    packet.fields.insert("dmg.Value".into(), json!(dmg.value));
    packet.fields.insert("dmg.Hit".into(), json!(dmg.hit));
    packet.fields.insert("dmg.Hits".into(), json!(dmg.hits));
    packet.fields.insert(
        "dmg.DamageSourceId".into(),
        match &dmg.damage_source_id {
            Some(s) => json!(s),
            None => Value::Null,
        },
    );
    packet
        .fields
        .insert("dmg.AttackerId".into(), json!(dmg.attacker_id));
    packet.fields.insert("damage".into(), json!(dmg.value));
    packet.fields.insert("amount".into(), json!(dmg.value));
    packet
        .fields
        .insert("attackerId".into(), json!(dmg.attacker_id));
    packet
        .fields
        .insert("critical".into(), json!(dmg.hit == 1));
}

#[derive(Debug, Clone)]
pub struct SkillStateFields {
    pub id: String,
    pub level: i32,
    pub current_cooldown: f32,
    pub cooldown: f32,
    pub duration: f32,
    pub cast_time: f32,
    pub cost: i32,
}

pub fn try_decode_skill_state(payload: &[u8]) -> Option<SkillStateFields> {
    let mut o = 0usize;
    let id = read_string_utf8_packed(payload, &mut o)?.filter(|s| !s.trim().is_empty())?;
    let level = read_signed_packed(payload, o)?;
    o = level.next;
    if o + 20 > payload.len() {
        return Some(SkillStateFields {
            id,
            level: level.value,
            current_cooldown: 0.0,
            cooldown: 0.0,
            duration: 0.0,
            cast_time: 0.0,
            cost: 0,
        });
    }
    let current = read_f32_le(payload, &mut o)?;
    let cooldown = read_f32_le(payload, &mut o)?;
    let duration = read_f32_le(payload, &mut o)?;
    let _rate = read_f32_le(payload, &mut o)?;
    let _min = read_f32_le(payload, &mut o)?;
    let _cost = read_signed_packed(payload, o)?;
    o = _cost.next;
    let _charges = read_signed_packed(payload, o)?;
    o = _charges.next;
    let cast_time = read_f32_le(payload, &mut o).unwrap_or(0.0);
    Some(SkillStateFields {
        id,
        level: level.value,
        current_cooldown: current,
        cooldown,
        duration,
        cast_time,
        cost: _cost.value,
    })
}

pub fn try_decode_cast_begin(payload: &[u8]) -> Option<(SkillStateFields, f32)> {
    let mut o = 0usize;
    let id = read_string_utf8_packed(payload, &mut o)?.filter(|s| !s.trim().is_empty())?;
    let level = read_signed_packed(payload, o)?;
    o = level.next;
    let current = read_f32_le(payload, &mut o)?;
    let cooldown = read_f32_le(payload, &mut o)?;
    let duration = read_f32_le(payload, &mut o)?;
    let _rate = read_f32_le(payload, &mut o)?;
    let _min = read_f32_le(payload, &mut o)?;
    let _cost = read_signed_packed(payload, o)?;
    o = _cost.next;
    let _charges = read_signed_packed(payload, o)?;
    o = _charges.next;
    let dto_cast = read_f32_le(payload, &mut o).unwrap_or(0.0);
    if o + 12 <= payload.len() {
        o += 12;
    }
    if o < payload.len() {
        if let Some(leap) = read_signed_packed(payload, o) {
            o = leap.next;
        }
    }
    let dto = SkillStateFields {
        id,
        level: level.value,
        current_cooldown: current,
        cooldown,
        duration,
        cast_time: dto_cast,
        cost: _cost.value,
    };
    if o >= payload.len() {
        return Some((dto, 0.0));
    }
    if let Some(tid) = read_signed_packed(payload, o) {
        o = tid.next;
    } else {
        return Some((dto, 0.0));
    }
    if o + 12 <= payload.len() {
        o += 12;
    }
    let live = read_f32_le(payload, &mut o).unwrap_or(0.0);
    Some((dto, live))
}

pub fn try_decode_reduce(payload: &[u8]) -> Option<(String, f32)> {
    let mut o = 0usize;
    let id = read_string_utf8_packed(payload, &mut o)?.filter(|s| !s.trim().is_empty())?;
    let value = read_f32_le(payload, &mut o)?;
    Some((id, value))
}

pub fn try_decode_toggle_id(payload: &[u8]) -> Option<String> {
    let mut o = 0usize;
    read_string_utf8_packed(payload, &mut o)?.filter(|s| !s.trim().is_empty())
}

pub fn write_skill_dto(packet: &mut DecodedPacket, dto: &SkillStateFields) {
    packet.fields.insert("dto.Id".into(), json!(dto.id));
    packet.fields.insert("skillId".into(), json!(dto.id));
    packet.fields.insert("dto.Level".into(), json!(dto.level));
    packet
        .fields
        .insert("dto.CurrentCooldown".into(), json!(dto.current_cooldown));
    packet
        .fields
        .insert("dto.Cooldown".into(), json!(dto.cooldown));
    packet
        .fields
        .insert("dto.Duration".into(), json!(dto.duration));
    if dto.cost > 0 {
        packet.fields.insert("dto.Cost".into(), json!(dto.cost));
    }
    if dto.cast_time > 0.0 {
        packet
            .fields
            .insert("dto.CastTime".into(), json!(dto.cast_time));
    }
}

pub fn write_skill_fields(packet: &mut DecodedPacket) {
    match packet.rpc_name.as_deref() {
        Some("CastBegin_C") => {
            if let Some((dto, live)) = try_decode_cast_begin(&packet.payload) {
                write_skill_dto(packet, &dto);
                if live > 0.0 {
                    packet.fields.insert("castTime".into(), json!(live));
                } else if dto.cast_time > 0.0 {
                    packet
                        .fields
                        .insert("castTime".into(), json!(dto.cast_time));
                }
            } else if let Some(dto) = try_decode_skill_state(&packet.payload) {
                write_skill_dto(packet, &dto);
            }
        }
        Some("AutoCast_C") => {
            if let Some(dto) = try_decode_skill_state(&packet.payload) {
                write_skill_dto(packet, &dto);
            }
        }
        Some("ReduceCooldown_T") => {
            if let Some((id, value)) = try_decode_reduce(&packet.payload) {
                packet.fields.insert("skillId".into(), json!(id));
                packet.fields.insert("value".into(), json!(value));
            }
        }
        Some("ToggleBegin_C") => {
            if let Some(id) = try_decode_toggle_id(&packet.payload) {
                packet.fields.insert("id".into(), json!(id));
                packet.fields.insert("skillId".into(), json!(id));
            }
        }
        _ => {}
    }
}

pub fn write_vitals_fields(packet: &mut DecodedPacket) {
    if packet.packet_name != super::packet::names::SYNC_TYPE {
        return;
    }
    let payload = packet
        .sync_payload
        .clone()
        .unwrap_or_else(|| packet.payload.clone());
    let idx = packet.network_behaviour_index;
    let ty = packet.network_behaviour_type.clone();
    let ty = ty.as_deref();
    // Player pawn: 2 = Health, 4 = Skills, 5 = Status. Decode by index even when
    // spawn bound the wrong type, otherwise HP stays on a dummy ~201 pool.
    let as_status = ty == Some("StatusComponent") || (ty.is_none() && idx == Some(5));
    let as_skills = ty == Some("SkillsComponent")
        || (idx == Some(4) && ty != Some("CombatComponent") && ty != Some("HealthComponent"));
    let as_health = ty == Some("HealthComponent")
        || (idx == Some(2) && ty != Some("MoveComponent") && ty != Some("SkillsComponent"));
    if packet.network_behaviour_type.is_none() {
        packet.network_behaviour_type = if as_health {
            Some("HealthComponent".into())
        } else if as_skills {
            Some("SkillsComponent".into())
        } else if as_status {
            Some("StatusComponent".into())
        } else {
            None
        };
    }
    if as_status && !as_health && !as_skills {
        write_status_level_fields(packet, &payload);
        return;
    }
    let values = read_packed_pairs(&payload);
    if values.is_empty() {
        return;
    }
    if as_health && !as_skills {
        packet.sync_name.get_or_insert_with(|| "Health".into());
        if let Some(hp) = values.get(&0) {
            packet.fields.insert("currentHealth".into(), json!(*hp));
            packet.fields.insert("sync.currentHealth".into(), json!(*hp));
        }
        if let Some(max) = values.get(&1) {
            packet.fields.insert("maxHealth".into(), json!(*max));
            packet.fields.insert("sync.maxHealth".into(), json!(*max));
        }
    } else {
        packet.sync_name.get_or_insert_with(|| "Mana".into());
        if let Some(mp) = values.get(&0) {
            packet.fields.insert("currentMana".into(), json!(*mp));
            packet.fields.insert("sync.currentMana".into(), json!(*mp));
        }
        if let Some(max) = values.get(&1) {
            packet.fields.insert("maxMana".into(), json!(*max));
            packet.fields.insert("sync.maxMana".into(), json!(*max));
        }
    }
}

/// StatusComponent SyncVars (declaration order): 0=Data, 1=Level, 2=JobLevel.
fn write_status_level_fields(packet: &mut DecodedPacket, payload: &[u8]) {
    if payload.is_empty() {
        return;
    }
    let mut o = 0usize;
    while o < payload.len() && o < 48 {
        let index = payload[o] as i32;
        o += 1;
        // Skip non-int SyncVars (0 = Data blob) — we cannot size them safely.
        if index == 0 {
            break;
        }
        if index > 8 {
            break;
        }
        let Some(packed) = read_signed_packed(payload, o) else {
            break;
        };
        o = packed.next;
        if !(1..=200).contains(&packed.value) {
            continue;
        }
        if index == 1 {
            packet.fields.insert("level".into(), json!(packed.value));
            packet.sync_name.get_or_insert_with(|| "Level".into());
        } else if index == 2 {
            packet.fields.insert("jobLevel".into(), json!(packed.value));
            packet.sync_name.get_or_insert_with(|| "JobLevel".into());
        }
    }
}

fn read_packed_pairs(payload: &[u8]) -> std::collections::HashMap<i32, i32> {
    let mut values = std::collections::HashMap::new();
    let mut o = 0usize;
    while o < payload.len() {
        let index = payload[o];
        o += 1;
        let Some(packed) = read_signed_packed(payload, o) else {
            break;
        };
        o = packed.next;
        if index > 1 {
            continue;
        }
        if (0..=100_000_000).contains(&packed.value) {
            values.insert(index as i32, packed.value);
        }
    }
    values
}

#[derive(Debug, Clone)]
pub struct StatusApply {
    pub id: String,
    pub remaining: f32,
    pub stacks: i32,
    pub max_stacks: i32,
}

pub fn try_decode_displays(payload: &[u8]) -> Option<(Vec<StatusApply>, Vec<String>)> {
    let mut o = 0usize;
    let count = read_signed_packed(payload, o)?;
    o = count.next;
    if count.value < -1 {
        return None;
    }
    let mut applies = Vec::new();
    for _ in 0..count.value.max(0) {
        let id = read_string_utf8_packed(payload, &mut o)?.filter(|s| !s.trim().is_empty())?;
        let remaining = read_f32_le(payload, &mut o)?;
        let stacks = read_signed_packed(payload, o)?;
        o = stacks.next;
        let max_stacks = read_signed_packed(payload, o)?;
        o = max_stacks.next;
        if o >= payload.len() {
            return None;
        }
        let flag = payload[o];
        if flag > 1 {
            return None;
        }
        o += 1;
        if stacks.value < 0 {
            return None;
        }
        let rem = if remaining < 0.0 || !remaining.is_finite() {
            -1.0
        } else {
            remaining
        };
        applies.push(StatusApply {
            id,
            remaining: rem,
            stacks: stacks.value,
            max_stacks: max_stacks.value.max(0),
        });
    }
    let remove_count = read_signed_packed(payload, o)?;
    o = remove_count.next;
    if remove_count.value < -1 {
        return None;
    }
    let mut removes = Vec::new();
    for _ in 0..remove_count.value.max(0) {
        if let Some(Some(id)) = read_string_utf8_packed(payload, &mut o) {
            if !id.trim().is_empty() {
                removes.push(id);
            }
        }
    }
    if o != payload.len() {
        return None;
    }
    Some((applies, removes))
}

pub fn write_status_fields(packet: &mut DecodedPacket) {
    match packet.rpc_name.as_deref() {
        Some("ApplyEffectDisplays_O") => {
            if let Some((applies, removes)) = try_decode_displays(&packet.payload) {
                let apply_rows: Vec<String> = applies
                    .iter()
                    .map(|a| format!("{}\t{:.3}\t{}\t{}", a.id, a.remaining, a.stacks, a.max_stacks))
                    .collect();
                packet
                    .fields
                    .insert("effectApplies".into(), json!(apply_rows));
                packet
                    .fields
                    .insert("effectRemoves".into(), json!(removes));
                packet
                    .fields
                    .insert("applyCount".into(), json!(applies.len()));
                packet
                    .fields
                    .insert("removeCount".into(), json!(removes.len()));
            }
        }
        Some("ApplyEffect_T" | "RemoveEffect_T") => write_id_level(packet, "statusId"),
        Some("ApplySkillDisplay_O") => write_id_level(packet, "id"),
        Some("RemoveSkillDisplay_O" | "CancelEffect_S") => write_id_only(packet),
        _ => {}
    }
}

fn write_id_level(packet: &mut DecodedPacket, status_key: &str) {
    let mut o = 0usize;
    let Some(Some(id)) = read_string_utf8_packed(&packet.payload, &mut o) else {
        return;
    };
    if id.trim().len() < 3 {
        return;
    }
    packet.fields.insert(status_key.into(), json!(id));
    packet.fields.insert("id".into(), json!(id));
    if status_key != "statusId" {
        packet.fields.insert("skillId".into(), json!(id));
    }
    if let Some(level) = read_signed_packed(&packet.payload, o) {
        packet.fields.insert("level".into(), json!(level.value));
    }
}

fn write_id_only(packet: &mut DecodedPacket) {
    let mut o = 0usize;
    let Some(Some(id)) = read_string_utf8_packed(&packet.payload, &mut o) else {
        return;
    };
    if id.trim().len() < 3 {
        return;
    }
    packet.fields.insert("id".into(), json!(id));
    packet.fields.insert("skillId".into(), json!(id));
    packet.fields.insert("statusId".into(), json!(id));
}

#[allow(dead_code)]
pub fn looks_like_damage_dto(payload: &[u8]) -> bool {
    try_decode_damage(payload).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heuristic_scan_rejects_loose_offset_zero() {
        // Valid packed Damage with hits=0 — named ApplyDamage_C still decodes,
        // but the unresolved-link scanner must not mint a fake hit.
        let payload = [
            0,    // team 0
            40,   // value 20 (zigzag)
            0,    // type
            0,    // hit
            0,    // hits 0 — fails strict
            1,    // source null (zigzag -1)
            10,   // attacker 5
            0, 0, // clone, summon
            0, 0, 0, // element, weapon, range
        ];
        assert!(try_decode_damage(&payload).is_some());
        assert!(try_scan_damage(&payload).is_none());
    }
}
