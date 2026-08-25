//! Snapshot / event types mirroring ISpiritValeApi (camelCase JSON).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DpsRow {
    pub actor_id: i32,
    pub display_name: String,
    pub total_damage: f64,
    pub dps: f64,
    pub share: f64,
    pub archetype_id: Option<i32>,
    pub class_name: Option<String>,
    pub level: Option<i32>,
    pub hits: i32,
    pub crits: i32,
    pub deaths: i32,
    pub crit_rate: f64,
    pub is_local: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombatEncounterSnapshot {
    pub started_at: String,
    pub duration_ms: u64,
    pub total_damage: f64,
    pub rows: Vec<DpsRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SkillDpsRow {
    pub skill_id: String,
    pub display_name: String,
    pub sprite_id: Option<String>,
    pub total_damage: f64,
    pub dps: f64,
    pub share: f64,
    pub hits: i32,
    pub crits: i32,
    pub crit_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InventoryItem {
    pub item_id: String,
    pub display_name: String,
    pub count: i32,
    pub refine: i32,
    pub location: String,
    pub stats: HashMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSnapshot {
    pub display_name: Option<String>,
    pub character_id: Option<String>,
    pub actor_id: Option<i32>,
    pub level: Option<i32>,
    pub class_name: Option<String>,
    #[serde(default)]
    pub archetype_id: Option<i32>,
    /// True when class came from a character/visual packet, not skill inference.
    #[serde(default)]
    pub class_confirmed: bool,
    pub stats: HashMap<String, f64>,
    pub equipped: Vec<InventoryItem>,
    pub bag: Vec<InventoryItem>,
    pub auras: Vec<AuraInfo>,
    pub cast: Option<CastInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuraInfo {
    pub id: String,
    pub name: String,
    pub stacks: Option<i32>,
    pub remaining_ms: Option<u64>,
    pub sprite_id: Option<String>,
    #[serde(default)]
    pub is_debuff: bool,
    #[serde(default)]
    pub is_skill: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CastInfo {
    pub skill_id: String,
    pub name: String,
    pub cast_time_ms: u64,
    pub elapsed_ms: u64,
    pub sprite_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CooldownSlot {
    pub skill_id: String,
    pub name: String,
    pub remaining_ms: u64,
    pub duration_ms: u64,
    pub sprite_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PartyMember {
    pub player_id: String,
    pub display_name: String,
    pub actor_id: Option<i32>,
    pub health: f64,
    pub max_health: f64,
    pub mana: f64,
    pub max_mana: f64,
    pub statuses: Vec<String>,
    pub is_leader: bool,
    pub is_self: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PartySnapshot {
    pub members: Vec<PartyMember>,
    pub party_id: Option<i32>,
    pub in_party: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorldEntity {
    pub actor_id: i32,
    pub display_name: String,
    pub kind: String,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorldSnapshot {
    pub map_name: Option<String>,
    pub channel: Option<i32>,
    pub entities: Vec<WorldEntity>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ApiSnapshot {
    pub capturing: bool,
    pub capture_status: Option<String>,
    pub game_focused: bool,
    pub encounter: Option<CombatEncounterSnapshot>,
    pub leaderboard: Vec<DpsRow>,
    pub character: Option<CharacterSnapshot>,
    pub party: PartySnapshot,
    pub world: WorldSnapshot,
    pub cooldowns: Vec<CooldownSlot>,
    #[serde(default)]
    pub known_actors: Vec<crate::manager::CachedActor>,
}
