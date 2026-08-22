//! In-memory game state mirroring ISpiritValeApi subsystems.

use crate::decode::{DecodedMsg, FishNetSession};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const ENCOUNTER_IDLE: Duration = Duration::from_secs(15);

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
pub struct CharacterSnapshot {
    pub display_name: Option<String>,
    pub character_id: Option<String>,
    pub actor_id: Option<i32>,
    pub level: Option<i32>,
    pub class_name: Option<String>,
    pub stats: HashMap<String, f64>,
    pub equipped: Vec<serde_json::Value>,
    pub bag: Vec<serde_json::Value>,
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
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PartySnapshot {
    pub members: Vec<serde_json::Value>,
    pub party_id: Option<i32>,
    pub in_party: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorldSnapshot {
    pub map_name: Option<String>,
    pub channel: Option<i32>,
    pub entities: Vec<serde_json::Value>,
}

struct ActorAgg {
    name: String,
    damage: f64,
    hits: i32,
    crits: i32,
    deaths: i32,
    is_local: bool,
}

struct DomainInner {
    session: FishNetSession,
    app: Option<AppHandle>,
    capturing: bool,
    capture_status: String,
    game_focused: bool,
    encounter_start: Option<Instant>,
    last_damage_at: Option<Instant>,
    actors: HashMap<i32, ActorAgg>,
    local_actor_id: Option<i32>,
    local_name: Option<String>,
    character: CharacterSnapshot,
    cooldowns: HashMap<String, CooldownSlot>,
}

static DOMAIN: OnceLock<Mutex<DomainInner>> = OnceLock::new();

fn domain() -> &'static Mutex<DomainInner> {
    DOMAIN.get_or_init(|| {
        Mutex::new(DomainInner {
            session: FishNetSession::new(),
            app: None,
            capturing: false,
            capture_status: "Idle".into(),
            game_focused: true,
            encounter_start: None,
            last_damage_at: None,
            actors: HashMap::new(),
            local_actor_id: None,
            local_name: None,
            character: CharacterSnapshot::default(),
            cooldowns: HashMap::new(),
        })
    })
}

pub fn bind_app(app: AppHandle) {
    if let Ok(mut d) = domain().lock() {
        d.app = Some(app);
    }
}

pub fn set_capturing(on: bool, status: impl Into<String>) {
    if let Ok(mut d) = domain().lock() {
        d.capturing = on;
        d.capture_status = status.into();
        let app = d.app.clone();
        let status = d.capture_status.clone();
        drop(d);
        if let Some(app) = app {
            emit(
                &app,
                serde_json::json!({
                    "domain": "host",
                    "event": "capture",
                    "payload": { "capturing": on, "status": status }
                }),
            );
        }
    }
}

pub fn set_focus(focused: bool) {
    if let Ok(mut d) = domain().lock() {
        d.game_focused = focused;
        let app = d.app.clone();
        drop(d);
        if let Some(app) = app {
            emit(
                &app,
                serde_json::json!({
                    "domain": "host",
                    "event": "focus",
                    "payload": { "focused": focused }
                }),
            );
        }
    }
}

pub fn reset_encounter() {
    if let Ok(mut d) = domain().lock() {
        d.encounter_start = None;
        d.last_damage_at = None;
        d.actors.clear();
        let app = d.app.clone();
        drop(d);
        if let Some(app) = app {
            emit_encounter(&app, None);
        }
    }
}

pub fn get_snapshot() -> ApiSnapshot {
    let Ok(mut d) = domain().lock() else {
        return ApiSnapshot::default();
    };
    expire_idle(&mut d);
    build_snapshot(&d)
}

pub fn ingest_udp(payload: &[u8]) {
    let Ok(mut d) = domain().lock() else {
        return;
    };
    let msgs = crate::decode::process_udp(&mut d.session, payload);
    let app = d.app.clone();
    for msg in msgs {
        apply_msg(&mut d, &app, msg);
    }
}

fn apply_msg(d: &mut DomainInner, app: &Option<AppHandle>, msg: DecodedMsg) {
    match msg {
        DecodedMsg::ApplyDamage {
            tick,
            victim_object_id,
            damage,
            rpc_name,
        } => {
            // Team filter: only exclude when decoded team is non-player.
            if damage.team != 0 {
                // still emit protocol for debugging
            } else if damage.value > 0 && damage.attacker_id > 0 && damage.attacker_id != victim_object_id
            {
                // Encounter starts when we see player-team damage; prefer local when known.
                let is_local = d.local_actor_id == Some(damage.attacker_id)
                    || d.local_actor_id.is_none();
                if d.encounter_start.is_none() {
                    if is_local || d.local_actor_id.is_none() {
                        d.encounter_start = Some(Instant::now());
                        if d.local_actor_id.is_none() {
                            d.local_actor_id = Some(damage.attacker_id);
                        }
                    }
                }
                if d.encounter_start.is_some() {
                    d.last_damage_at = Some(Instant::now());
                    let name = d
                        .session
                        .names
                        .get(&damage.attacker_id)
                        .cloned()
                        .unwrap_or_else(|| format!("Actor {}", damage.attacker_id));
                    let agg = d.actors.entry(damage.attacker_id).or_insert(ActorAgg {
                        name,
                        damage: 0.0,
                        hits: 0,
                        crits: 0,
                        deaths: 0,
                        is_local: d.local_actor_id == Some(damage.attacker_id),
                    });
                    agg.damage += damage.value as f64;
                    agg.hits += 1;
                    if damage.hit == 1 {
                        agg.crits += 1;
                    }
                    if let Some(app) = app {
                        emit(
                            app,
                            serde_json::json!({
                                "domain": "combat",
                                "event": "damage",
                                "payload": {
                                    "tick": tick,
                                    "sourceActorId": damage.attacker_id,
                                    "targetActorId": victim_object_id,
                                    "amount": damage.value,
                                    "skillLabel": damage.damage_source_id,
                                    "critical": damage.hit == 1,
                                    "sourceName": agg.name,
                                    "targetName": null
                                }
                            }),
                        );
                        let snap = encounter_snapshot(d);
                        emit_encounter(app, snap);
                    }
                }
            }
            if let Some(app) = app {
                emit(
                    app,
                    serde_json::json!({
                        "domain": "protocol",
                        "event": "packet",
                        "payload": {
                            "tick": tick,
                            "packetName": "rpcLink",
                            "packetId": 0,
                            "objectId": victim_object_id,
                            "rpcName": rpc_name,
                            "networkBehaviourType": "HealthComponent",
                            "fields": {
                                "dmg.Team": damage.team,
                                "dmg.Value": damage.value,
                                "dmg.AttackerId": damage.attacker_id,
                                "dmg.Hit": damage.hit
                            }
                        }
                    }),
                );
            }
        }
        DecodedMsg::SkillState {
            tick,
            object_id,
            rpc_name,
            skill,
        } => {
            let remaining_ms = (skill.current_cooldown.max(0.0) * 1000.0) as u64;
            let duration_ms = (skill.cooldown.max(skill.duration).max(0.0) * 1000.0) as u64;
            let slot = CooldownSlot {
                skill_id: skill.id.clone(),
                name: skill.id.clone(),
                remaining_ms,
                duration_ms: if duration_ms == 0 { remaining_ms } else { duration_ms },
                sprite_id: None,
            };
            d.cooldowns.insert(skill.id.clone(), slot.clone());
            if d.local_actor_id.is_none() && object_id > 0 {
                d.local_actor_id = Some(object_id);
            }
            if let Some(app) = app {
                let skills: Vec<_> = d.cooldowns.values().cloned().collect();
                emit(
                    app,
                    serde_json::json!({
                        "domain": "cooldowns",
                        "event": "changed",
                        "payload": { "skills": skills }
                    }),
                );
                emit(
                    app,
                    serde_json::json!({
                        "domain": "protocol",
                        "event": "packet",
                        "payload": {
                            "tick": tick,
                            "packetName": "rpcLink",
                            "packetId": 0,
                            "objectId": object_id,
                            "rpcName": rpc_name,
                            "fields": {
                                "dto.Id": skill.id,
                                "dto.CurrentCooldown": skill.current_cooldown,
                                "dto.Cooldown": skill.cooldown,
                                "dto.Duration": skill.duration,
                                "dto.CastTime": skill.cast_time,
                                "skillId": skill.id
                            }
                        }
                    }),
                );
            }
        }
        DecodedMsg::Protocol {
            tick,
            packet_id,
            packet_name,
            object_id,
            rpc_name,
            fields,
        } => {
            if let Some(app) = app {
                emit(
                    app,
                    serde_json::json!({
                        "domain": "protocol",
                        "event": "packet",
                        "payload": {
                            "tick": tick,
                            "packetName": packet_name,
                            "packetId": packet_id,
                            "objectId": object_id,
                            "rpcName": rpc_name,
                            "fields": fields
                        }
                    }),
                );
            }
        }
    }
}

fn expire_idle(d: &mut DomainInner) {
    if let (Some(_start), Some(last)) = (d.encounter_start, d.last_damage_at) {
        if last.elapsed() >= ENCOUNTER_IDLE {
            d.encounter_start = None;
            d.last_damage_at = None;
            d.actors.clear();
            if let Some(app) = &d.app {
                emit_encounter(app, None);
            }
        }
    }
}

fn encounter_snapshot(d: &DomainInner) -> Option<CombatEncounterSnapshot> {
    let start = d.encounter_start?;
    let duration_ms = start.elapsed().as_millis() as u64;
    let total: f64 = d.actors.values().map(|a| a.damage).sum();
    let secs = (duration_ms as f64 / 1000.0).max(0.001);
    let mut rows: Vec<DpsRow> = d
        .actors
        .iter()
        .map(|(id, a)| DpsRow {
            actor_id: *id,
            display_name: a.name.clone(),
            total_damage: a.damage,
            dps: a.damage / secs,
            share: if total > 0.0 { a.damage / total } else { 0.0 },
            archetype_id: None,
            class_name: None,
            level: None,
            hits: a.hits,
            crits: a.crits,
            deaths: a.deaths,
            crit_rate: if a.hits > 0 {
                a.crits as f64 / a.hits as f64
            } else {
                0.0
            },
            is_local: a.is_local || d.local_actor_id == Some(*id),
        })
        .collect();
    rows.sort_by(|a, b| {
        b.total_damage
            .partial_cmp(&a.total_damage)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Some(CombatEncounterSnapshot {
        started_at: chrono::Utc::now().to_rfc3339(),
        duration_ms,
        total_damage: total,
        rows,
    })
}

fn build_snapshot(d: &DomainInner) -> ApiSnapshot {
    let encounter = encounter_snapshot(d);
    let leaderboard = encounter
        .as_ref()
        .map(|e| e.rows.clone())
        .unwrap_or_default();
    let mut character = d.character.clone();
    if character.display_name.is_none() {
        character.display_name = d.local_name.clone();
    }
    if character.actor_id.is_none() {
        character.actor_id = d.local_actor_id;
    }
    ApiSnapshot {
        capturing: d.capturing,
        capture_status: Some(d.capture_status.clone()),
        game_focused: d.game_focused,
        encounter,
        leaderboard,
        character: Some(character),
        party: PartySnapshot::default(),
        world: WorldSnapshot::default(),
        cooldowns: d.cooldowns.values().cloned().collect(),
    }
}

fn emit_encounter(app: &AppHandle, snap: Option<CombatEncounterSnapshot>) {
    emit(
        app,
        serde_json::json!({
            "domain": "combat",
            "event": "encounterChanged",
            "payload": snap
        }),
    );
}

fn emit(app: &AppHandle, payload: serde_json::Value) {
    let _ = app.emit("sv://api", &payload);
    let _ = app.emit("__sv_game_state", &payload);
}
