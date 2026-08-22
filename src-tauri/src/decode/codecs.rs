//! Damage / SkillState codecs (SpiritVale wire layout).

use crate::decode::wire::{read_bool, read_signed_packed, read_string_utf8_packed};

#[derive(Debug, Clone)]
pub struct DamageFields {
    pub team: i32,
    pub value: i32,
    pub hit: i32,
    pub attacker_id: i32,
    pub damage_source_id: Option<String>,
}

pub fn try_decode_damage(payload: &[u8]) -> Option<DamageFields> {
    let mut o = 0usize;
    let team = read_signed_packed(payload, o)?;
    o = team.next;
    let value = read_signed_packed(payload, o)?;
    o = value.next;
    let _ty = read_signed_packed(payload, o)?;
    o = _ty.next;
    let hit = read_signed_packed(payload, o)?;
    o = hit.next;
    let _hits = read_signed_packed(payload, o)?;
    o = _hits.next;
    let source = read_string_utf8_packed(payload, &mut o)?;
    let attacker = read_signed_packed(payload, o)?;
    o = attacker.next;
    let _clone = read_bool(payload, &mut o)?;
    let _summon = read_bool(payload, &mut o)?;
    let _element = read_signed_packed(payload, o)?;
    o = _element.next;
    let _weapon = read_signed_packed(payload, o)?;
    o = _weapon.next;
    let _range = read_signed_packed(payload, o)?;
    let _ = o;

    if value.value <= 0 {
        return None;
    }
    Some(DamageFields {
        team: team.value,
        value: value.value,
        hit: hit.value,
        attacker_id: attacker.value,
        damage_source_id: source,
    })
}

#[derive(Debug, Clone)]
pub struct SkillStateFields {
    pub id: String,
    pub current_cooldown: f32,
    pub cooldown: f32,
    pub duration: f32,
    pub cast_time: f32,
}

pub fn try_decode_skill_state(payload: &[u8]) -> Option<SkillStateFields> {
    let mut o = 0usize;
    let id = read_string_utf8_packed(payload, &mut o)?.filter(|s| !s.trim().is_empty())?;
    let level = read_signed_packed(payload, o)?;
    o = level.next;
    if o + 20 > payload.len() {
        return Some(SkillStateFields {
            id,
            current_cooldown: 0.0,
            cooldown: 0.0,
            duration: 0.0,
            cast_time: 0.0,
        });
    }
    let current = f32::from_le_bytes(payload[o..o + 4].try_into().ok()?);
    o += 4;
    let cooldown = f32::from_le_bytes(payload[o..o + 4].try_into().ok()?);
    o += 4;
    let duration = f32::from_le_bytes(payload[o..o + 4].try_into().ok()?);
    o += 4;
    let _rate = f32::from_le_bytes(payload[o..o + 4].try_into().ok()?);
    o += 4;
    let _min = f32::from_le_bytes(payload[o..o + 4].try_into().ok()?);
    o += 4;
    let _cost = read_signed_packed(payload, o)?;
    o = _cost.next;
    let _charges = read_signed_packed(payload, o)?;
    o = _charges.next;
    let cast_time = if o + 4 <= payload.len() {
        match payload[o..o + 4].try_into() {
            Ok(b) => f32::from_le_bytes(b),
            Err(_) => 0.0,
        }
    } else {
        0.0
    };
    Some(SkillStateFields {
        id,
        current_cooldown: current,
        cooldown,
        duration,
        cast_time,
    })
}

pub fn looks_like_damage_dto(payload: &[u8]) -> bool {
    try_decode_damage(payload).is_some()
}
