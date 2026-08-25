//! Combat encounter / DPS (C# CombatTracker).

use super::actors::ActorDirectory;
use super::types::{CombatEncounterSnapshot, DpsRow, SkillDpsRow};
use crate::decode::codecs;
use crate::decode::packet::DecodedPacket;
use crate::sprites;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const ENCOUNTER_IDLE: Duration = Duration::from_secs(15);

struct SkillAgg {
    skill_id: String,
    total_damage: i64,
    hits: i32,
    crits: i32,
}

struct ActorAgg {
    actor_id: i32,
    total_damage: i64,
    hits: i32,
    crits: i32,
    deaths: i32,
    sticky_name: Option<String>,
    sticky_archetype_id: Option<i32>,
    skills: HashMap<String, SkillAgg>,
}

impl ActorAgg {
    fn new(actor_id: i32) -> Self {
        Self {
            actor_id,
            total_damage: 0,
            hits: 0,
            crits: 0,
            deaths: 0,
            sticky_name: None,
            sticky_archetype_id: None,
            skills: HashMap::new(),
        }
    }
}

pub struct CombatTracker {
    by_actor: HashMap<i32, ActorAgg>,
    encounter_start: Option<Instant>,
    encounter_started_at: Option<String>,
    last_damage_at: Option<Instant>,
    total_damage: i64,
    dps_rows: Vec<DpsRow>,
    leaderboard: Vec<DpsRow>,
    current: Option<CombatEncounterSnapshot>,
}

impl Default for CombatTracker {
    fn default() -> Self {
        Self {
            by_actor: HashMap::new(),
            encounter_start: None,
            encounter_started_at: None,
            last_damage_at: None,
            total_damage: 0,
            dps_rows: Vec::new(),
            leaderboard: Vec::new(),
            current: None,
        }
    }
}

impl CombatTracker {
    #[allow(dead_code)]
    pub fn current(&self) -> Option<&CombatEncounterSnapshot> {
        self.current.as_ref()
    }

    pub fn live_snapshot(&self) -> Option<CombatEncounterSnapshot> {
        let mut snap = self.current.clone()?;
        if let Some(start) = self.encounter_start {
            snap.duration_ms = start.elapsed().as_millis() as u64;
        }
        Some(snap)
    }
    pub fn leaderboard(&self) -> &[DpsRow] {
        &self.leaderboard
    }

    pub fn reset(&mut self) {
        self.by_actor.clear();
        self.encounter_start = None;
        self.encounter_started_at = None;
        self.last_damage_at = None;
        self.total_damage = 0;
        self.dps_rows.clear();
        self.leaderboard.clear();
        self.current = None;
    }

    pub fn consume(
        &mut self,
        packet: &DecodedPacket,
        names: &mut ActorDirectory,
    ) -> CombatEvents {
        let mut events = CombatEvents::default();
        match packet.rpc_name.as_deref() {
            Some("ApplyDamage_C") => self.handle_damage(packet, names, false, &mut events),
            Some("Death_C") => self.handle_damage(packet, names, true, &mut events),
            Some("Recover_C") => self.handle_heal(packet, names, &mut events),
            _ => {}
        }
        events
    }

    pub fn skill_breakdown(&self, names: &ActorDirectory, actor_id: i32, display_name: Option<&str>) -> Vec<SkillDpsRow> {
        let seconds = self
            .encounter_start
            .map(|s| s.elapsed().as_secs_f64().max(1.0))
            .unwrap_or(1.0);
        let mut name = display_name
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with("Actor "))
            .map(|s| s.to_string());
        if name.is_none() {
            if let Some(direct) = self.by_actor.get(&actor_id) {
                if let Some(sticky) = &direct.sticky_name {
                    if !sticky.is_empty() {
                        name = Some(sticky.clone());
                    }
                }
            }
        }
        let name = name.unwrap_or_else(|| names.resolve_attribution(actor_id));
        let mut merged: HashMap<String, SkillAgg> = HashMap::new();
        for other in self.by_actor.values() {
            let other_name = other
                .sticky_name
                .clone()
                .unwrap_or_else(|| names.resolve_attribution(other.actor_id));
            let same = other.actor_id == actor_id
                || (!name.starts_with("Actor ")
                    && other_name.eq_ignore_ascii_case(&name));
            if !same {
                continue;
            }
            for (sid, s) in &other.skills {
                let m = merged.entry(sid.clone()).or_insert_with(|| SkillAgg {
                    skill_id: sid.clone(),
                    total_damage: 0,
                    hits: 0,
                    crits: 0,
                });
                m.total_damage += s.total_damage;
                m.hits += s.hits;
                m.crits += s.crits;
            }
        }
        build_skill_rows(merged.into_values().collect(), seconds)
    }

    fn handle_damage(
        &mut self,
        packet: &DecodedPacket,
        names: &mut ActorDirectory,
        death: bool,
        events: &mut CombatEvents,
    ) {
        let decoded = codecs::try_decode_damage(&packet.payload);
        let team = decoded
            .as_ref()
            .map(|d| d.team)
            .or_else(|| packet.field_i32(&["dmg.Team"]));
        let value = decoded
            .as_ref()
            .map(|d| d.value)
            .or_else(|| packet.field_i32(&["dmg.Value", "damage", "amount"]))
            .unwrap_or(0);
        let attacker_id = decoded
            .as_ref()
            .map(|d| d.attacker_id)
            .or_else(|| packet.field_i32(&["dmg.AttackerId", "attackerId"]))
            .unwrap_or(0);
        let target_id = packet.object_id.unwrap_or(0);
        let critical = decoded.as_ref().map(|d| d.hit == 1).unwrap_or(false)
            || packet.field_bool("critical").unwrap_or(false);
        let skill = decoded
            .as_ref()
            .and_then(|d| d.damage_source_id.clone())
            .or_else(|| packet.field_str("dmg.DamageSourceId"));

        if death && target_id > 0 {
            if self.by_actor.contains_key(&target_id) || names.is_tracked_player(target_id) {
                self.by_actor
                    .entry(target_id)
                    .or_insert_with(|| ActorAgg::new(target_id))
                    .deaths += 1;
            }
        }

        // C#: reject only when Team is present and not 0. Missing team is allowed.
        if team.is_some_and(|t| t != 0) || value <= 0 || attacker_id <= 0 || attacker_id == target_id {
            if death {
                events.deaths.push(json!({
                    "tick": packet.tick,
                    "actorId": target_id,
                    "killerActorId": if attacker_id > 0 { Some(attacker_id) } else { None },
                    "actorName": names.resolve_attribution(target_id),
                    "killerName": if attacker_id > 0 {
                        Some(names.resolve_attribution(attacker_id))
                    } else {
                        None
                    }
                }));
                self.publish(names);
                events.encounter_changed = true;
            }
            return;
        }

        if skill.as_deref().is_some_and(is_non_player_source) {
            return;
        }

        names.observe_player_actor(attacker_id);
        self.rotate_if_idle();

        let mut credited = false;
        if self.encounter_start.is_some() || is_local_attacker(names, attacker_id) {
                if self.encounter_start.is_none() {
                    self.encounter_start = Some(Instant::now());
                    self.encounter_started_at = Some(chrono::Utc::now().to_rfc3339());
                }
            let agg = self
                .by_actor
                .entry(attacker_id)
                .or_insert_with(|| ActorAgg::new(attacker_id));
            agg.total_damage += value as i64;
            agg.hits += 1;
            if critical {
                agg.crits += 1;
            }
            let resolved = names.resolve_attribution(attacker_id);
            if !resolved.starts_with("Actor ") {
                agg.sticky_name = Some(resolved);
            }
            let skill_id = skill
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Unknown")
                .to_string();
            names.observe_skill(attacker_id, &skill_id, is_local_attacker(names, attacker_id));
            let skill_key = skill_id.to_ascii_lowercase();
            let skill_agg = agg.skills.entry(skill_key).or_insert_with(|| SkillAgg {
                skill_id,
                total_damage: 0,
                hits: 0,
                crits: 0,
            });
            skill_agg.total_damage += value as i64;
            skill_agg.hits += 1;
            if critical {
                skill_agg.crits += 1;
            }
            self.total_damage += value as i64;
            self.last_damage_at = Some(Instant::now());
            self.publish(names);
            credited = true;
        }

        let source_name = names.resolve_attribution(attacker_id);
        let target_name = if target_id != 0 {
            Some(names.resolve_attribution(target_id))
        } else {
            None
        };
        events.damage.push(json!({
            "tick": packet.tick,
            "sourceActorId": attacker_id,
            "targetActorId": target_id,
            "amount": value,
            "skillLabel": skill,
            "critical": critical,
            "sourceName": source_name,
            "targetName": target_name
        }));
        if death {
            events.deaths.push(json!({
                "tick": packet.tick,
                "actorId": target_id,
                "killerActorId": attacker_id,
                "actorName": target_name,
                "killerName": source_name
            }));
        }
        if credited {
            events.encounter_changed = true;
        }
    }

    fn handle_heal(
        &mut self,
        packet: &DecodedPacket,
        names: &ActorDirectory,
        events: &mut CombatEvents,
    ) {
        let amount = packet.field_i32(&["amount", "damage"]).unwrap_or(0);
        if amount <= 0 {
            return;
        }
        let target_id = packet.object_id.unwrap_or(0);
        events.heals.push(json!({
            "tick": packet.tick,
            "sourceActorId": target_id,
            "targetActorId": target_id,
            "amount": amount,
            "skillLabel": packet.rpc_name,
            "sourceName": names.resolve_attribution(target_id),
            "targetName": names.resolve_attribution(target_id)
        }));
    }

    fn rotate_if_idle(&mut self) {
        if self.encounter_start.is_none() {
            return;
        }
        if let Some(last) = self.last_damage_at {
            if last.elapsed() >= ENCOUNTER_IDLE {
                self.reset();
            }
        }
    }

    fn publish(&mut self, names: &ActorDirectory) {
        let started = self.encounter_start.unwrap_or_else(Instant::now);
        let duration_ms = started.elapsed().as_millis() as u64;
        let seconds = (duration_ms as f64 / 1000.0).max(1.0);

        let mut merged: HashMap<String, ActorAgg> = HashMap::new();
        let local_name = names.local_display_name().map(|s| s.to_ascii_lowercase());
        for agg in self.by_actor.values() {
            let mut name = agg
                .sticky_name
                .clone()
                .unwrap_or_else(|| names.resolve_attribution(agg.actor_id));
            if name.starts_with("Actor ") {
                name = names.resolve_attribution(agg.actor_id);
            }
            let local_row = names.is_local_object(agg.actor_id)
                || names.local_actor_id() == Some(agg.actor_id)
                || local_name.as_ref().is_some_and(|n| {
                    !name.starts_with("Actor ") && name.eq_ignore_ascii_case(n)
                });
            // Unnamed attackers are dummies / false scans / clones that never
            // got VisualData. Showing them as "?" one-hits in town.
            if name.starts_with("Actor ") && !local_row {
                continue;
            }
            let key = if local_row {
                "local".to_string()
            } else if name.starts_with("Actor ") {
                format!("id:{}", agg.actor_id)
            } else {
                format!("name:{}", name.to_ascii_lowercase())
            };
            if let Some(cur) = merged.get_mut(&key) {
                cur.total_damage += agg.total_damage;
                cur.hits += agg.hits;
                cur.crits += agg.crits;
                cur.deaths += agg.deaths;
                if local_row {
                    if let Some(n) = names.local_display_name() {
                        if !n.is_empty() && !n.starts_with("Actor ") {
                            cur.sticky_name = Some(n.to_string());
                        }
                    }
                } else if cur.sticky_name.is_none() {
                    cur.sticky_name = agg.sticky_name.clone();
                }
                if cur.sticky_archetype_id.is_none() {
                    cur.sticky_archetype_id = agg.sticky_archetype_id;
                }
                for (sid, s) in &agg.skills {
                    let ms = cur.skills.entry(sid.clone()).or_insert_with(|| SkillAgg {
                        skill_id: sid.clone(),
                        total_damage: 0,
                        hits: 0,
                        crits: 0,
                    });
                    ms.total_damage += s.total_damage;
                    ms.hits += s.hits;
                    ms.crits += s.crits;
                }
            } else {
                let mut clone = ActorAgg {
                    actor_id: agg.actor_id,
                    total_damage: agg.total_damage,
                    hits: agg.hits,
                    crits: agg.crits,
                    deaths: agg.deaths,
                    sticky_name: if local_row {
                        names
                            .local_display_name()
                            .map(|s| s.to_string())
                            .filter(|s| !s.is_empty() && !s.starts_with("Actor "))
                            .or_else(|| {
                                if !name.starts_with("Actor ") {
                                    Some(name)
                                } else {
                                    agg.sticky_name.clone()
                                }
                            })
                    } else if !name.starts_with("Actor ") {
                        Some(name)
                    } else {
                        agg.sticky_name.clone()
                    },
                    sticky_archetype_id: agg.sticky_archetype_id,
                    skills: HashMap::new(),
                };
                for (k, v) in &agg.skills {
                    clone.skills.insert(
                        k.clone(),
                        SkillAgg {
                            skill_id: v.skill_id.clone(),
                            total_damage: v.total_damage,
                            hits: v.hits,
                            crits: v.crits,
                        },
                    );
                }
                merged.insert(key, clone);
            }
        }

        let visible_total: i64 = merged.values().map(|a| a.total_damage).sum();
        let mut rows: Vec<DpsRow> = merged
            .into_values()
            .map(|a| to_row(&a, seconds, visible_total, names))
            .collect();
        rows.sort_by(|a, b| {
            b.total_damage
                .partial_cmp(&a.total_damage)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        self.dps_rows = rows;
        self.current = self.encounter_start.map(|_| CombatEncounterSnapshot {
            started_at: self
                .encounter_started_at
                .clone()
                .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
            duration_ms,
            total_damage: visible_total as f64,
            rows: self.dps_rows.clone(),
        });
        self.rebuild_leaderboard(names, seconds);
    }

    fn rebuild_leaderboard(&mut self, names: &ActorDirectory, _seconds: f64) {
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let local_id = names.local_actor_id();
        let local_name = names.local_display_name().map(|s| s.to_string());

        let add = |row: DpsRow, list: &mut Vec<DpsRow>, seen: &mut HashSet<String>| {
            let key = if row.display_name.starts_with("Actor ") {
                format!("id:{}", row.actor_id)
            } else {
                row.display_name.clone()
            };
            if seen.insert(key) {
                list.push(row);
            }
        };

        for row in self.dps_rows.iter().filter(|r| r.total_damage > 0.0) {
            add(row.clone(), &mut list, &mut seen);
        }
        if let Some(local_name) = local_name {
            if !seen.contains(&local_name) {
                if let Some(local_dmg) = self.dps_rows.iter().find(|r| {
                    local_id == Some(r.actor_id) || r.display_name.eq_ignore_ascii_case(&local_name)
                }) {
                    add(local_dmg.clone(), &mut list, &mut seen);
                } else {
                    let meta = local_id.map(|id| names.get_meta(id)).unwrap_or_default();
                    add(
                        DpsRow {
                            actor_id: local_id.unwrap_or(0),
                            display_name: local_name,
                            total_damage: 0.0,
                            dps: 0.0,
                            share: 0.0,
                            archetype_id: meta.archetype_id,
                            class_name: meta.class_name.or_else(|| {
                                names.local_class_name().map(|s| s.to_string())
                            }),
                            level: meta.level.or(names.local_level()),
                            hits: 0,
                            crits: 0,
                            deaths: 0,
                            crit_rate: 0.0,
                            is_local: true,
                        },
                        &mut list,
                        &mut seen,
                    );
                }
            }
        }
        list.sort_by(|a, b| {
            b.total_damage
                .partial_cmp(&a.total_damage)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    a.display_name
                        .to_ascii_lowercase()
                        .cmp(&b.display_name.to_ascii_lowercase())
                })
        });
        self.leaderboard = list;
    }
}

#[derive(Default)]
pub struct CombatEvents {
    pub damage: Vec<serde_json::Value>,
    pub heals: Vec<serde_json::Value>,
    pub deaths: Vec<serde_json::Value>,
    pub encounter_changed: bool,
}

fn is_non_player_source(id: &str) -> bool {
    let u = id.to_ascii_uppercase();
    u.starts_with("NPC_") || u.contains("TRAININGDUMMY") || u.contains("TRAINING_DUMMY")
}

fn is_local_attacker(names: &ActorDirectory, attacker_id: i32) -> bool {
    if attacker_id <= 0 {
        return false;
    }
    if names.is_local_object(attacker_id) {
        return true;
    }
    let Some(local_name) = names.local_display_name() else {
        return false;
    };
    let resolved = names.resolve_attribution(attacker_id);
    !resolved.starts_with("Actor ") && resolved.eq_ignore_ascii_case(local_name)
}

fn to_row(a: &ActorAgg, seconds: f64, total: i64, names: &ActorDirectory) -> DpsRow {
    let name = a
        .sticky_name
        .clone()
        .unwrap_or_else(|| names.resolve_attribution(a.actor_id));
    let meta = names.get_meta(a.actor_id);
    let votes: Vec<(String, i64)> = a
        .skills
        .iter()
        .map(|(k, v)| (k.clone(), v.total_damage))
        .collect();
    let inferred = if meta.confirmed {
        None
    } else {
        sprites::infer_archetype(&votes, None)
    };
    let arch = if meta.confirmed {
        meta.archetype_id.or(a.sticky_archetype_id)
    } else {
        inferred.or(meta.archetype_id).or(a.sticky_archetype_id)
    };
    let is_local = names.is_local_object(a.actor_id)
        || names
            .local_display_name()
            .is_some_and(|n| name.eq_ignore_ascii_case(n));
    DpsRow {
        actor_id: a.actor_id,
        display_name: name,
        total_damage: a.total_damage as f64,
        dps: a.total_damage as f64 / seconds,
        share: if total > 0 {
            a.total_damage as f64 / total as f64
        } else {
            0.0
        },
        archetype_id: arch,
        class_name: meta
            .class_name
            .or_else(|| sprites::resolve_class_name(arch.unwrap_or(-999))),
        level: meta.level,
        hits: a.hits,
        crits: a.crits,
        deaths: a.deaths,
        crit_rate: if a.hits > 0 {
            a.crits as f64 / a.hits as f64
        } else {
            0.0
        },
        is_local,
    }
}

fn build_skill_rows(mut skills: Vec<SkillAgg>, seconds: f64) -> Vec<SkillDpsRow> {
    skills.sort_by(|a, b| b.total_damage.cmp(&a.total_damage));
    let total: i64 = skills.iter().map(|s| s.total_damage).sum();
    skills
        .into_iter()
        .map(|s| {
            let resolved = sprites::resolve_skill(&s.skill_id);
            SkillDpsRow {
                skill_id: s.skill_id,
                display_name: resolved.display_name,
                sprite_id: resolved.sprite_id,
                total_damage: s.total_damage as f64,
                dps: s.total_damage as f64 / seconds,
                share: if total > 0 {
                    s.total_damage as f64 / total as f64
                } else {
                    0.0
                },
                hits: s.hits,
                crits: s.crits,
                crit_rate: if s.hits > 0 {
                    s.crits as f64 / s.hits as f64
                } else {
                    0.0
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::packet::DecodedPacket;
    use serde_json::json;

    fn dmg(target: i32, attacker: i32, value: i32) -> DecodedPacket {
        let mut p = DecodedPacket::default();
        p.rpc_name = Some("ApplyDamage_C".into());
        p.object_id = Some(target);
        p.fields.insert("dmg.Team".into(), json!(0));
        p.fields.insert("dmg.Value".into(), json!(value));
        p.fields.insert("dmg.AttackerId".into(), json!(attacker));
        p
    }

    #[test]
    fn unnamed_one_hits_do_not_appear_on_meter() {
        let mut combat = CombatTracker::default();
        let mut names = ActorDirectory::default();
        names.set_local_identity(Some(1), Some("Skramz"));
        combat.consume(&dmg(50, 1, 1000), &mut names);
        combat.consume(&dmg(50, 99, 20), &mut names);
        combat.consume(&dmg(50, 100, 36), &mut names);
        let snap = combat.live_snapshot().expect("encounter");
        assert_eq!(snap.rows.len(), 1);
        assert_eq!(snap.rows[0].display_name, "Skramz");
        assert!((snap.total_damage - 1000.0).abs() < f64::EPSILON);
    }

    #[test]
    fn named_nearby_player_still_appears() {
        let mut combat = CombatTracker::default();
        let mut names = ActorDirectory::default();
        names.set_local_identity(Some(1), Some("Skramz"));
        names.set_name(2, "Razir", true);
        combat.consume(&dmg(50, 1, 1000), &mut names);
        combat.consume(&dmg(50, 2, 400), &mut names);
        let snap = combat.live_snapshot().expect("encounter");
        assert_eq!(snap.rows.len(), 2);
        assert!(snap.rows.iter().any(|r| r.display_name == "Razir"));
    }
}
