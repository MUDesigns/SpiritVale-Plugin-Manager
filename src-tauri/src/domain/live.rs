//! Host-projected vitals, auras, cast bar, and cooldowns for web HUDs.
//! C# nameplate/CDM do this in-plugin; the web SDK needs the host to tick these.

use super::actors::ActorDirectory;
use super::types::{AuraInfo, CastInfo, CooldownSlot};
use crate::decode::codecs;
use crate::decode::packet::{names, DecodedPacket};
use crate::sprites;
use std::collections::HashMap;
use std::time::Instant;

const GRENADE_CD: f32 = 6.0;
/// ApplyEffectDisplays_O restates toggles with ~1–5s remaining (the refresh
/// cadence, not a lifetime). Might/Fury/HighGuard report in this band.
const KEEP_ALIVE_SECS: f32 = 5.5;
/// Skill-icon feed has no timer. Ignore display remaining below this.
const SKILL_COUNTDOWN_SECS: f32 = 10.0;

#[derive(Clone, Copy, Default)]
struct VitalPair {
    current: Option<f64>,
    max: Option<f64>,
}

struct CdState {
    remaining_at: f32,
    max: f32,
    rate: f32,
    stamped_at: Instant,
}

impl CdState {
    fn remaining_now(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.stamped_at).as_secs_f32();
        let rate = if self.rate > 0.001 { self.rate } else { 1.0 };
        (self.remaining_at - elapsed * rate).max(0.0)
    }

    fn set_remaining(&mut self, remaining: f32, now: Instant) {
        self.remaining_at = remaining.max(0.0);
        self.stamped_at = now;
    }
}

struct AuraState {
    id: String,
    remaining_at: f32,
    stamped_at: Instant,
    stacks: i32,
    infinite: bool,
    is_skill: bool,
    /// True once a remaining longer than [`KEEP_ALIVE_SECS`] was observed.
    timed: bool,
}

impl AuraState {
    fn remaining_now(&self, now: Instant) -> f32 {
        if self.infinite {
            return -1.0;
        }
        (self.remaining_at - now.saturating_duration_since(self.stamped_at).as_secs_f32()).max(0.0)
    }
}

struct CastState {
    skill_id: String,
    remaining_at: f32,
    max: f32,
    stamped_at: Instant,
}

impl CastState {
    fn remaining_now(&self, now: Instant) -> f32 {
        (self.remaining_at - now.saturating_duration_since(self.stamped_at).as_secs_f32()).max(0.0)
    }
}

pub struct LiveProjection {
    last_tick: Instant,
    hp: Option<f64>,
    max_hp: Option<f64>,
    mana: Option<f64>,
    max_mana: Option<f64>,
    barrier: Option<f64>,
    health_by_oid: HashMap<i32, VitalPair>,
    mana_by_oid: HashMap<i32, VitalPair>,
    health_oid: Option<i32>,
    /// Which Health object last supplied `max_hp`. Sibling clones must not keep this.
    max_hp_oid: Option<i32>,
    mana_oid: Option<i32>,
    /// Local player's auras. Not keyed by network object id — StatusComponent
    /// siblings despawn constantly and used to wipe the nameplate.
    local_auras: HashMap<String, AuraState>,
    cast: Option<CastState>,
    cooldowns: HashMap<String, CdState>,
    dirty_vitals: bool,
    dirty_cooldowns: bool,
}

impl Default for LiveProjection {
    fn default() -> Self {
        Self {
            last_tick: Instant::now(),
            hp: None,
            max_hp: None,
            mana: None,
            max_mana: None,
            barrier: None,
            health_by_oid: HashMap::new(),
            mana_by_oid: HashMap::new(),
            health_oid: None,
            max_hp_oid: None,
            mana_oid: None,
            local_auras: HashMap::new(),
            cast: None,
            cooldowns: HashMap::new(),
            dirty_vitals: false,
            dirty_cooldowns: false,
        }
    }
}

pub struct LiveDelta {
    pub vitals: bool,
    pub cooldowns: bool,
}

impl LiveProjection {
    pub fn take_delta(&mut self) -> LiveDelta {
        LiveDelta {
            vitals: std::mem::take(&mut self.dirty_vitals),
            cooldowns: std::mem::take(&mut self.dirty_cooldowns),
        }
    }

    pub fn reset_session(&mut self) {
        self.hp = None;
        self.max_hp = None;
        self.mana = None;
        // Keep last real mana pool across a zone. First Skills sync after
        // MapChange often has current and no max; filling max from current
        // is what shows 259/259 until the next map.
        self.max_mana = self.max_mana.filter(|&m| m >= 80.0);
        self.barrier = None;
        self.health_by_oid.clear();
        self.mana_by_oid.clear();
        self.health_oid = None;
        self.max_hp_oid = None;
        self.mana_oid = None;
        self.local_auras.clear();
        self.cast = None;
        self.dirty_vitals = true;
    }

    fn apply_hp(&mut self, current: Option<f64>, max: Option<f64>) {
        let implied_max = max.or(self.max_hp).unwrap_or(0.0);
        let implied_cur = current.unwrap_or(0.0);
        // Dummy / empty Health objects are 0/1. Player pools are much larger.
        if implied_max <= 1.0 && implied_cur <= 1.0 {
            return;
        }
        if implied_max >= 500_000.0 {
            return;
        }
        let mut changed = false;
        if let Some(v) = current {
            if self.hp != Some(v) {
                self.hp = Some(v);
                changed = true;
            }
            // C#: current may raise max, never lower it.
            if self.max_hp.map(|m| v > m).unwrap_or(false) {
                self.max_hp = Some(v);
                changed = true;
            }
        }
        if let Some(v) = max {
            if Self::accept_max(self.max_hp, self.hp, v, true) {
                let v = v.max(self.hp.unwrap_or(0.0)).max(1.0);
                if self.max_hp != Some(v) {
                    self.max_hp = Some(v);
                    changed = true;
                }
            }
        }
        if changed {
            self.dirty_vitals = true;
        }
    }

    fn apply_mp(&mut self, current: Option<f64>, max: Option<f64>) {
        if current.unwrap_or(0.0) <= 1.0 && max.unwrap_or(0.0) <= 1.0 {
            return;
        }
        let mut changed = false;
        if let Some(v) = max {
            let floor = current.or(self.mana).unwrap_or(0.0);
            // Dummy Skills objects can publish maxMana far below the live current (45 vs 289).
            if v + 0.5 >= floor && Self::accept_max(self.max_mana, self.mana, v, false) {
                let v = v.max(floor).max(1.0);
                if self.max_mana != Some(v) {
                    self.max_mana = Some(v);
                    changed = true;
                }
            }
        }
        if let Some(v) = current {
            if self.mana != Some(v) {
                self.mana = Some(v);
                changed = true;
            }
            // Same as HP: current may raise an existing max, never invent one.
            if self.max_mana.map(|m| v > m).unwrap_or(false) {
                self.max_mana = Some(v);
                changed = true;
            }
        }
        if changed {
            self.dirty_vitals = true;
        }
    }

    /// Reject spent-current mirrored as max (234/234) and dummy HP (~201).
    fn accept_max(stored: Option<f64>, current: Option<f64>, incoming: f64, health: bool) -> bool {
        if incoming <= 1.0 || incoming >= 500_000.0 {
            return false;
        }
        let Some(have) = stored else {
            return true;
        };
        if incoming >= have {
            // A clone's larger pool (15k) must not raise max while this pawn
            // is clearly living on a smaller one (~12k current).
            if health {
                if let Some(c) = current {
                    if have >= 400.0
                        && have + 0.5 >= c
                        && incoming > have * 1.08
                        && c < incoming * 0.97
                    {
                        return false;
                    }
                }
            }
            return true;
        }
        if health && incoming < 400.0 && have > 2000.0 {
            return false;
        }
        // After zoning, full HP (current == new max) is the real pool, not a dummy mirror.
        if health && incoming >= 400.0 {
            return true;
        }
        if !health {
            if current.is_some_and(|c| incoming + 0.5 < c) {
                return false;
            }
            // After zoning, Skills sometimes mirrors current as max (259/259)
            // while the real pool (289) is still sitting in stored max.
            let mirrors_current = current.is_some_and(|c| (incoming - c).abs() < 0.51);
            if mirrors_current && incoming < have * 0.98 {
                return false;
            }
            return true;
        }
        let mirrors_current = current.is_some_and(|c| (incoming - c).abs() < 0.51);
        if mirrors_current && incoming < have * 0.98 {
            return false;
        }
        true
    }

    fn pair_score(pair: &VitalPair) -> i64 {
        pair.max.or(pair.current).unwrap_or(0.0).round() as i64
    }

    fn pick_pair(
        map: &HashMap<i32, VitalPair>,
        names: &ActorDirectory,
        pinned: Option<i32>,
        sticky: Option<i32>,
        prefer_lowest_current: bool,
    ) -> Option<(i32, VitalPair)> {
        let mut best: Option<(i32, VitalPair, i32, i32, i32, i64, i64)> = None;
        for (&oid, pair) in map {
            if !names.is_tracked_local(oid) {
                let with_pawn = pinned.is_some_and(|p| names.same_owner(oid, p));
                if !with_pawn || !names.is_local_family(oid) {
                    continue;
                }
            }
            let max = pair.max.or(pair.current).unwrap_or(0.0);
            let cur = pair.current.unwrap_or(0.0);
            if max <= 1.0 && cur <= 1.0 {
                continue;
            }
            // Pets / dummy Health sit under 400. Player pools are thousands.
            if max < 400.0 && cur < 400.0 {
                continue;
            }
            let related = i32::from(pinned.is_some_and(|p| names.same_owner(oid, p)));
            let same_pin = i32::from(pinned == Some(oid));
            let is_sticky = i32::from(sticky == Some(oid));
            let score_max = Self::pair_score(pair);
            let cur_key = pair.current.unwrap_or(max).round() as i64;
            let spent_rank = if prefer_lowest_current { -cur_key } else { 0 };
            let better = match best {
                None => true,
                Some((_, _, b_rel, b_pin, _b_sticky, b_max, b_rank)) => {
                    // Same-owner first, then the smaller player pool (12k pawn vs 15k clone).
                    // Pin/sticky are only tie-breakers — they must not keep the clone.
                    related > b_rel
                        || (related == b_rel && spent_rank > b_rank)
                        || (related == b_rel && spent_rank == b_rank && score_max < b_max)
                        || (related == b_rel
                            && spent_rank == b_rank
                            && score_max == b_max
                            && same_pin > b_pin)
                        || (related == b_rel
                            && spent_rank == b_rank
                            && score_max == b_max
                            && same_pin == b_pin
                            && is_sticky > 0)
                }
            };
            if better {
                best = Some((oid, *pair, related, same_pin, is_sticky, score_max, spent_rank));
            }
        }
        best.map(|(oid, pair, _, _, _, _, _)| (oid, pair))
    }

    fn replace_hp(&mut self, oid: i32, pair: VitalPair) {
        let switching = self.health_oid != Some(oid);
        self.health_oid = Some(oid);
        if switching {
            // A sibling Health object must not keep a higher stale max after we pin the pawn.
            self.hp = pair.current;
            self.max_hp = pair.max.or(pair.current);
            self.max_hp_oid = Some(oid);
            self.dirty_vitals = true;
        } else {
            self.apply_hp(pair.current, pair.max);
            if pair.max.is_some() {
                self.max_hp_oid = Some(oid);
            } else if self.max_hp_oid != Some(oid) {
                // Current is this oid; max was left over from a clone.
                self.max_hp = pair.max.or(pair.current);
                self.max_hp_oid = Some(oid);
                self.dirty_vitals = true;
            }
        }
    }

    fn publish_best_hp(&mut self, names: &ActorDirectory) {
        let preferred = self
            .mana_oid
            .filter(|id| names.is_tracked_local(*id) || names.is_local_family(*id))
            .or_else(|| {
                names
                    .local_actor_id()
                    .filter(|id| names.is_tracked_local(*id) || names.is_local_family(*id))
            });
        if let Some((oid, pair)) = Self::pick_pair(
            &self.health_by_oid,
            names,
            preferred,
            self.health_oid,
            false,
        )
        {
            let max = pair.max.or(pair.current).unwrap_or(0.0);
            if max < 400.0 && self.max_hp.is_some_and(|h| h > 2000.0) {
                return;
            }
            self.replace_hp(oid, pair);
        }
    }

    fn tiny_mana_pool(current: Option<f64>, max: Option<f64>) -> bool {
        let m = max.unwrap_or(0.0);
        let c = current.unwrap_or(0.0);
        (m > 0.0 && m < 80.0) || (c > 0.0 && c < 80.0 && m < 80.0)
    }

    fn apply_skills_mana(
        &mut self,
        oid: i32,
        current: Option<f64>,
        max: Option<f64>,
        names: &ActorDirectory,
    ) {
        if !names.is_tracked_local(oid) {
            return;
        }
        // Dummy Skills objects publish maxMana 45-ish. Do not steal the live pool.
        if Self::tiny_mana_pool(current, max)
            && (self.max_mana.is_some_and(|m| m >= 80.0)
                || self.mana.is_some_and(|c| c >= 80.0)
                || self.mana_oid.is_some_and(|id| id != oid))
        {
            return;
        }
        let switching = self.mana_oid != Some(oid);
        self.mana_oid = Some(oid);
        if switching {
            self.mana = current;
            let mirrored = matches!((current, max), (Some(c), Some(m)) if (c - m).abs() < 0.51);
            let mut next_max = max.filter(|_| !mirrored || max.is_some_and(|m| m >= 80.0 && self.max_mana.map(|old| m + 0.5 >= old).unwrap_or(true)));
            if mirrored {
                if let Some(old) = self.max_mana {
                    if old >= 80.0 && max.is_some_and(|m| m + 1.0 < old) {
                        next_max = Some(old);
                    }
                }
            }
            if next_max.is_none() {
                next_max = self.max_mana.filter(|&m| {
                    m >= 80.0 && current.map(|c| m + 0.5 >= c).unwrap_or(true)
                });
            }
            if let (Some(c), Some(m)) = (self.mana, next_max) {
                if m + 0.5 < c {
                    next_max = Some(c);
                }
            }
            if let Some(m) = next_max {
                self.max_mana = Some(m);
            }
            self.dirty_vitals = true;
        } else {
            self.apply_mp(current, max);
        }
    }

    fn note_spent_mana(&mut self, next: f64) {
        if self.mana != Some(next) {
            self.mana = Some(next);
            self.dirty_vitals = true;
        }
        if let Some(oid) = self.mana_oid {
            self.mana_by_oid.entry(oid).or_default().current = Some(next);
        }
    }

    fn flush_local_vitals(&mut self, names: &ActorDirectory) {
        self.publish_best_hp(names);
        // Never re-pick a mana pool here — Health syncs used to restore a stale full bar.
        if let Some(oid) = self.mana_oid {
            if let Some(pair) = self.mana_by_oid.get(&oid).copied() {
                self.apply_mp(pair.current, pair.max);
            }
        }
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        self.last_tick = now;
        if let Some(cast) = &self.cast {
            if cast.remaining_now(now) <= 0.02 {
                self.cast = None;
                self.dirty_vitals = true;
            }
        }
        let mut expired: Vec<String> = Vec::new();
        for (k, aura) in &self.local_auras {
            if !aura.infinite && aura.remaining_now(now) <= 0.0 {
                expired.push(k.clone());
            }
        }
        for key in expired {
            if self.local_auras.remove(&key).is_some() {
                self.dirty_vitals = true;
            }
        }
        let mut ready = Vec::new();
        let mut cooling = false;
        for (id, cd) in &self.cooldowns {
            let remaining = cd.remaining_now(now);
            if remaining <= 0.0 {
                ready.push(id.clone());
            } else {
                cooling = true;
            }
        }
        if !ready.is_empty() {
            for id in ready {
                self.cooldowns.remove(&id);
            }
            self.dirty_cooldowns = true;
        } else if cooling {
            self.dirty_cooldowns = true;
        }
    }

    pub fn consume(&mut self, packet: &DecodedPacket, names: &mut ActorDirectory) {
        // Do not wipe last HP/MP/auras on authenticated — other FishNet connections
        // emit it, and Health/Status often stay silent until a value changes.
        if matches!(packet.rpc_name.as_deref(), Some("MapChange_C"))
            || (packet.rpc_name.as_deref() == Some("TraverseActive")
                && is_local_zone_traverse(packet, names))
        {
            crate::hostlog::info(format!(
                "Live session reset rpc={} oid={:?} ty={:?}",
                packet.rpc_name.as_deref().unwrap_or("?"),
                packet.object_id,
                packet.network_behaviour_type
            ));
            self.reset_session();
        }

        let oid = packet.object_id.unwrap_or(0);
        let local = names.is_tracked_local(oid) || names.is_local_family(oid);
        let skill_id = packet
            .field_str("dto.Id")
            .or_else(|| packet.field_str("skillId"))
            .or_else(|| packet.field_str("statusId"))
            .or_else(|| packet.field_str("id"));
        let grenade = skill_id.as_deref().is_some_and(is_on_hit_recast);

        if let Some(id) = skill_id.as_deref() {
            if matches!(
                packet.rpc_name.as_deref(),
                Some("CastBegin_C" | "AutoCast_C" | "ToggleBegin_C")
            ) {
                names.observe_skill(oid, id, local);
            }
        }

        if packet.packet_name == names::SYNC_TYPE
            && (packet.fields.contains_key("currentHealth")
                || packet.fields.contains_key("maxHealth")
                || packet.fields.contains_key("currentMana")
                || packet.fields.contains_key("maxMana"))
        {
            let hp = packet.field_f64(&["currentHealth", "sync.currentHealth"]);
            let max_hp = packet.field_f64(&["maxHealth", "sync.maxHealth"]);
            let mp = packet.field_f64(&["currentMana", "sync.currentMana"]);
            let max_mp = packet.field_f64(&["maxMana", "sync.maxMana"]);
            let ty = packet.network_behaviour_type.as_deref();
            // Index 4 is Skills on the player pawn; Combat on monsters. Type wins.
            let skills = ty == Some("SkillsComponent")
                || (ty.is_none() && packet.network_behaviour_index == Some(4));
            let health = ty == Some("HealthComponent")
                || (ty.is_none() && packet.network_behaviour_index == Some(2));
            if (hp.is_some() || max_hp.is_some()) && !skills {
                let slot = self.health_by_oid.entry(oid).or_default();
                if let Some(v) = hp {
                    slot.current = Some(v);
                }
                if let Some(v) = max_hp {
                    let cur = hp.or(slot.current).unwrap_or(0.0);
                    let keep_smaller = slot.max.is_some_and(|old| {
                        old >= 400.0
                            && v > old
                            && old + 0.5 >= cur
                            && cur > 0.0
                            && cur < v * 0.97
                    });
                    if !keep_smaller {
                        slot.max = Some(v);
                    }
                }
            }
            if skills && (mp.is_some() || max_mp.is_some()) {
                let max_mana = max_mp.unwrap_or(mp.unwrap_or(0.0));
                if max_mana > 1.0 || mp.unwrap_or(0.0) > 1.0 {
                    let slot = self.mana_by_oid.entry(oid).or_default();
                    if let Some(v) = mp {
                        slot.current = Some(v);
                    }
                    if let Some(v) = max_mp {
                        slot.max = Some(v);
                    }
                }
            }

            // Vitals follow the serverRpc-pinned pawn only. Owner-siblings include
            // dummy Health (~201) that used to overwrite the real 12k pool.
            if names.is_tracked_local(oid) {
                if health && !skills {
                    let incoming_max = max_hp.or(hp).unwrap_or(0.0);
                    if incoming_max >= 500_000.0 {
                        names.forget_local_object(oid);
                        self.health_by_oid.remove(&oid);
                        if self.health_oid == Some(oid) {
                            self.health_oid = None;
                        }
                    } else {
                        if let Some(barrier) = packet.field_f64(&["barrier", "sync.barrier"]) {
                            if self.health_oid.is_none() || self.health_oid == Some(oid) {
                                self.barrier = Some(barrier);
                                self.dirty_vitals = true;
                            }
                        }
                        self.publish_best_hp(names);
                    }
                }
                if skills && (mp.is_some() || max_mp.is_some()) {
                    self.apply_skills_mana(oid, mp, max_mp, names);
                }
            }
        }

        if packet.packet_name == names::SERVER_RPC {
            self.flush_local_vitals(names);
        }

        if packet.packet_name == names::OBJECT_DESPAWN {
            if oid > 0 {
                self.health_by_oid.remove(&oid);
                self.mana_by_oid.remove(&oid);
                if self.health_oid == Some(oid) {
                    self.health_oid = None;
                }
                if self.mana_oid == Some(oid) {
                    self.mana_oid = None;
                }
                self.flush_local_vitals(names);
            }
        }

        match packet.rpc_name.as_deref() {
            Some("CastBegin_C" | "AutoCast_C" | "ToggleBegin_C") => {
                if !local && names.has_local_objects() && !grenade {
                    return;
                }
                self.apply_cast(packet);
                if local {
                    if let Some(cost) = packet.field_f64(&["dto.Cost"]) {
                        if cost > 0.0 {
                            if let Some(mp) = self.mana {
                                self.note_spent_mana((mp - cost).max(0.0));
                            }
                        }
                    }
                }
                if let Some(cast_s) = packet.field_f64(&["castTime", "dto.CastTime"]) {
                    if cast_s > 0.05 {
                        let id = skill_id.clone().unwrap_or_else(|| "Unknown".into());
                        self.cast = Some(CastState {
                            skill_id: id,
                            remaining_at: cast_s as f32,
                            max: cast_s as f32,
                            stamped_at: Instant::now(),
                        });
                        self.dirty_vitals = true;
                    }
                }
            }
            Some("Recover_C") => {
                if local
                    && (packet.network_behaviour_type.as_deref() == Some("SkillsComponent")
                        || packet.network_behaviour_index == Some(4))
                {
                    if let Some(amt) = packet.field_f64(&["amount"]) {
                        if amt > 0.0 {
                            if let Some(mp) = self.mana {
                                let max = self.max_mana.unwrap_or(mp);
                                self.note_spent_mana((mp + amt).min(max));
                            }
                        }
                    }
                }
            }
            Some("ReduceCooldown_T") => {
                if local {
                    self.apply_reduce(packet);
                }
            }
            Some("ApplyEffect_T") => {
                if grenade && names.is_local_family(oid) {
                    self.start_grenade();
                }
                // Owner-only RPC — this is the local player's status, even if the
                // StatusComponent object is not in `_localObjects` yet.
                if oid > 0 {
                    if let Some(id) = packet
                        .field_str("statusId")
                        .or_else(|| packet.field_str("id"))
                    {
                        self.upsert_aura(id, -1.0, 1, false);
                    }
                }
            }
            Some("ApplySkillDisplay_O") => {
                if grenade && names.is_local_family(oid) {
                    self.start_grenade();
                }
                if local {
                    if let Some(id) = packet
                        .field_str("id")
                        .or_else(|| packet.field_str("skillId"))
                    {
                        self.upsert_aura(id, -1.0, 1, true);
                    }
                }
            }
            Some("ApplyEffectDisplays_O") => {
                self.apply_displays(packet, oid, local);
            }
            Some("RemoveEffect_T") => {
                if oid > 0 {
                    if let Some(id) = packet
                        .field_str("statusId")
                        .or_else(|| packet.field_str("id"))
                        .or(skill_id)
                    {
                        self.remove_aura(&id);
                    }
                }
            }
            Some("RemoveSkillDisplay_O" | "CancelEffect_S") => {
                if local {
                    if let Some(id) = packet
                        .field_str("statusId")
                        .or_else(|| packet.field_str("id"))
                        .or(skill_id)
                    {
                        self.remove_aura(&id);
                    }
                }
            }
            Some("CastComplete_C" | "CastCancel_C" | "CastInterrupt_C") => {
                if local && self.cast.take().is_some() {
                    self.dirty_vitals = true;
                }
            }
            Some("FullHeal_C") => {
                if local {
                    if let Some(max) = self.max_hp {
                        self.hp = Some(max);
                        self.dirty_vitals = true;
                    }
                }
            }
            Some("Death_C") => {
                if local {
                    self.hp = Some(0.0);
                    self.cast = None;
                    self.dirty_vitals = true;
                }
            }
            _ => {}
        }
    }

    pub fn vitals_stats(&self) -> HashMap<String, f64> {
        let mut stats = HashMap::new();
        if let Some(hp) = self.hp {
            stats.insert("hp".into(), hp);
            stats.insert("currentHealth".into(), hp);
        }
        if let Some(max) = self.max_hp {
            // Floor at current so a bar never exceeds 100%, but do not drop max to current.
            let max = max.max(self.hp.unwrap_or(0.0)).max(1.0);
            stats.insert("maxHp".into(), max);
            stats.insert("maxHealth".into(), max);
        }
        if let Some(mp) = self.mana {
            stats.insert("mana".into(), mp);
            stats.insert("currentMana".into(), mp);
        }
        if let Some(max) = self.max_mana {
            let max = max.max(self.mana.unwrap_or(0.0)).max(1.0);
            stats.insert("maxMana".into(), max);
        }
        if let Some(barrier) = self.barrier {
            stats.insert("barrier".into(), barrier);
        }
        stats
    }

    pub fn has_local_auras(&self, _names: &ActorDirectory) -> bool {
        !self.local_auras.is_empty()
    }

    pub fn aura_list(&self, _names: &ActorDirectory) -> Vec<AuraInfo> {
        let now = Instant::now();
        let mut by_id: HashMap<String, AuraInfo> = HashMap::new();
        for aura in self.local_auras.values() {
                if should_hide(&aura.id) || !aura_id_ok(&aura.id) {
                    continue;
                }
                let known_status = sprites::is_catalog_status(&aura.id);
                // Haste (and similar) exist in both catalogs. A status packet must
                // not be classified as a skill just because the skill list shares the id.
                let known_skill =
                    (aura.is_skill || sprites::is_catalog_skill(&aura.id)) && !known_status;
                let status = sprites::resolve_status(&aura.id);
                let skill = sprites::resolve_skill(&aura.id);
                let name = if known_status {
                    status.display_name.clone()
                } else if skill.display_name != aura.id {
                    skill.display_name.clone()
                } else {
                    aura.id.clone()
                };
                let sprite_id = sprites::first_packed_sprite(&[
                    status.sprite_id.as_deref(),
                    skill.sprite_id.as_deref(),
                    Some(aura.id.as_str()),
                ]);
                // Unknown ids with no sprite render as a single letter (the "S" chip).
                if sprite_id.is_none() && !known_status && !known_skill {
                    continue;
                }
                let remaining_now = aura.remaining_now(now);
                if !aura.infinite && remaining_now <= 0.0 {
                    continue;
                }
                let remaining_ms = if aura.infinite {
                    None
                } else {
                    Some((remaining_now * 1000.0) as u64)
                };
                let key = aura.id.to_ascii_lowercase();
                by_id
                    .entry(key)
                    .and_modify(|cur| {
                        if aura.stacks > cur.stacks.unwrap_or(1) {
                            cur.stacks = Some(aura.stacks);
                        }
                        if aura.infinite {
                            cur.remaining_ms = None;
                        } else if let (Some(incoming), Some(have)) = (remaining_ms, cur.remaining_ms)
                        {
                            if incoming > have {
                                cur.remaining_ms = remaining_ms;
                            }
                        }
                        if known_status {
                            cur.is_skill = false;
                            cur.sprite_id = sprite_id.clone();
                            cur.name = name.clone();
                            cur.is_debuff = status.is_debuff;
                        } else if known_skill {
                            cur.is_skill = true;
                        }
                    })
                    .or_insert(AuraInfo {
                        id: aura.id.clone(),
                        name,
                        stacks: Some(aura.stacks),
                        remaining_ms,
                        sprite_id,
                        is_debuff: status.is_debuff,
                        is_skill: known_skill,
                    });
        }
        let mut list: Vec<_> = by_id.into_values().collect();
        list.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        list
    }

    pub fn cast_info(&self) -> Option<CastInfo> {
        let cast = self.cast.as_ref()?;
        if cast.max <= 0.02 {
            return None;
        }
        let now = Instant::now();
        let remaining = cast.remaining_now(now);
        if remaining <= 0.02 {
            return None;
        }
        let resolved = sprites::resolve_skill(&cast.skill_id);
        let elapsed = ((cast.max - remaining).max(0.0) * 1000.0) as u64;
        Some(CastInfo {
            skill_id: cast.skill_id.clone(),
            name: resolved.display_name,
            cast_time_ms: (cast.max * 1000.0) as u64,
            elapsed_ms: elapsed,
            sprite_id: resolved.sprite_id,
        })
    }

    pub fn cooldown_slots(&self) -> Vec<CooldownSlot> {
        let now = Instant::now();
        let mut list: Vec<_> = self
            .cooldowns
            .iter()
            .filter_map(|(id, cd)| {
                let remaining = cd.remaining_now(now);
                if remaining <= 0.0 {
                    return None;
                }
                let resolved = sprites::resolve_skill(id);
                let remaining_ms = (remaining * 1000.0) as u64;
                let duration_ms = (cd.max.max(remaining).max(0.0) * 1000.0) as u64;
                Some(CooldownSlot {
                    skill_id: id.clone(),
                    name: resolved.display_name,
                    remaining_ms,
                    duration_ms: if duration_ms == 0 {
                        remaining_ms
                    } else {
                        duration_ms
                    },
                    sprite_id: resolved.sprite_id,
                })
            })
            .collect();
        list.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        list
    }

    fn apply_cast(&mut self, packet: &DecodedPacket) {
        let Some(raw_id) = packet
            .field_str("dto.Id")
            .or_else(|| packet.field_str("skillId"))
        else {
            return;
        };
        if should_hide(&raw_id) {
            return;
        }
        let id = canonical_id(&raw_id);
        let now = Instant::now();
        let current = packet
            .field_f64(&["dto.CurrentCooldown"])
            .unwrap_or(0.0) as f32;
        let mut max = packet.field_f64(&["dto.Cooldown"]).unwrap_or(0.0) as f32;
        let duration = packet.field_f64(&["dto.Duration"]).unwrap_or(0.0) as f32;
        let rate = packet
            .field_f64(&["dto.CooldownRecoveryRate"])
            .unwrap_or(1.0) as f32;
        if max <= 0.001 && current <= 0.001 {
            max = duration;
        }
        if max <= 0.001 && current <= 0.001 {
            if is_on_hit_recast(&raw_id) {
                self.start_grenade();
            }
            return;
        }
        let state = self.cooldowns.entry(id.clone()).or_insert(CdState {
            remaining_at: 0.0,
            max: 0.0,
            rate: 1.0,
            stamped_at: now,
        });
        if max > 0.001 {
            state.max = max;
        } else if current > 0.001 {
            state.max = current;
        }
        if rate > 0.001 {
            state.rate = rate;
        }
        if is_on_hit_recast(&raw_id) {
            if state.remaining_now(now) > 0.5 {
                return;
            }
            if state.max < GRENADE_CD {
                state.max = GRENADE_CD;
            }
            state.set_remaining(state.max, now);
            self.dirty_cooldowns = true;
            return;
        }
        let incoming = if current > 0.001 { current } else { state.max };
        if incoming <= 0.001 {
            return;
        }
        state.set_remaining(incoming, now);
        self.dirty_cooldowns = true;
    }

    fn apply_reduce(&mut self, packet: &DecodedPacket) {
        let Some(id) = packet.field_str("skillId") else {
            return;
        };
        let value = packet.field_f64(&["value"]).unwrap_or(0.0) as f32;
        let now = Instant::now();
        if let Some(state) = self.cooldowns.get_mut(&canonical_id(&id)) {
            let next = (state.remaining_now(now) - value).max(0.0);
            state.set_remaining(next, now);
            self.dirty_cooldowns = true;
        }
    }

    fn apply_displays(&mut self, packet: &DecodedPacket, oid: i32, local: bool) {
        if oid <= 0 || !local {
            return;
        }
        let from_fields = packet.fields.get("effectApplies").is_some();
        if from_fields {
            if let Some(serde_json::Value::Array(rows)) = packet.fields.get("effectApplies") {
                for row in rows {
                    let Some(text) = row.as_str() else { continue };
                    let parts: Vec<&str> = text.split('\t').collect();
                    if parts.is_empty() {
                        continue;
                    }
                    let id = parts[0].to_string();
                    if is_on_hit_recast(&id) && local {
                        self.start_grenade();
                    }
                    if should_hide(&id) || !aura_id_ok(&id) {
                        continue;
                    }
                    let remaining = parts
                        .get(1)
                        .and_then(|s| s.parse::<f32>().ok())
                        .unwrap_or(-1.0);
                    let stacks = parts
                        .get(2)
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(1);
                    self.upsert_aura(id, remaining, stacks, false);
                }
            }
            if let Some(serde_json::Value::Array(rows)) = packet.fields.get("effectRemoves") {
                for row in rows {
                    if let Some(id) = row.as_str() {
                        self.remove_aura(id);
                    }
                }
            }
            return;
        }
        if let Some((applies, removes)) = codecs::try_decode_displays(&packet.payload) {
            for a in applies {
                if is_on_hit_recast(&a.id) && local {
                    self.start_grenade();
                }
                if should_hide(&a.id) || !aura_id_ok(&a.id) {
                    continue;
                }
                self.upsert_aura(a.id, a.remaining, a.stacks.max(1), false);
            }
            for id in removes {
                self.remove_aura(&id);
            }
        }
    }

    fn upsert_aura(&mut self, id: String, remaining: f32, stacks: i32, is_skill: bool) {
        if should_hide(&id) || !aura_id_ok(&id) {
            return;
        }
        let now = Instant::now();
        let key = id.to_ascii_lowercase();
        let keep_skill = self.local_auras.get(&key).map(|a| a.is_skill).unwrap_or(false);
        let prior = self
            .local_auras
            .get(&key)
            .map(|ex| (ex.timed, ex.remaining_now(now)));
        let prior_timed = prior.map(|(timed, _)| timed).unwrap_or(false);
        let prior_left = prior.map(|(_, left)| left).unwrap_or(0.0);
        // Display-feed 0 means "no timer" for toggles, not "expired". Only a
        // buff that already had a real countdown should drop at 0.
        if remaining == 0.0 && prior_timed {
            if self.local_auras.remove(&key).is_some() {
                self.dirty_vitals = true;
            }
            return;
        }
        let remaining = if remaining <= 0.0 { -1.0 } else { remaining };
        let skill_like = is_skill || keep_skill;
        let countdown_floor = if skill_like {
            SKILL_COUNTDOWN_SECS
        } else {
            KEEP_ALIVE_SECS
        };
        let real_countdown = remaining > countdown_floor && remaining.is_finite();
        let keep_alive = remaining > 0.0 && remaining <= countdown_floor && remaining.is_finite();
        // remaining=-1: no timer on the wire. remaining≈1s: display-feed heartbeat
        // for toggles/stances. Only a remaining longer than the keep-alive window
        // is a real countdown.
        let (infinite, remaining_at, timed) = if real_countdown {
            (false, remaining, true)
        } else if keep_alive && prior_timed {
            (false, remaining, true)
        } else if keep_alive {
            (true, 0.0, false)
        } else if prior_timed && prior_left > 0.0 {
            (false, prior_left, true)
        } else {
            (true, 0.0, false)
        };
        let as_status = sprites::is_catalog_status(&id);
        self.local_auras.insert(
            key,
            AuraState {
                id,
                remaining_at,
                stamped_at: now,
                stacks: stacks.max(1),
                infinite,
                is_skill: if as_status {
                    false
                } else {
                    keep_skill || is_skill
                },
                timed,
            },
        );
        self.dirty_vitals = true;
    }

    fn remove_aura(&mut self, id: &str) {
        let key = id.to_ascii_lowercase();
        if self.local_auras.remove(&key).is_some() {
            self.dirty_vitals = true;
        }
    }

    fn start_grenade(&mut self) {
        let now = Instant::now();
        let state = self
            .cooldowns
            .entry("ExplosiveGrenade".into())
            .or_insert(CdState {
                remaining_at: 0.0,
                max: 0.0,
                rate: 1.0,
                stamped_at: now,
            });
        if state.remaining_now(now) > 0.5 {
            return;
        }
        if state.max < GRENADE_CD {
            state.max = GRENADE_CD;
        }
        let remaining = if state.max > 0.001 {
            state.max
        } else {
            GRENADE_CD
        };
        if state.rate < 0.1 {
            state.rate = 1.0;
        }
        state.set_remaining(remaining, now);
        self.dirty_cooldowns = true;
    }
}

fn is_local_zone_traverse(packet: &DecodedPacket, names: &ActorDirectory) -> bool {
    let ty = packet.network_behaviour_type.as_deref().unwrap_or("");
    if !ty.contains("PlayerController") {
        return false;
    }
    // Nearby players' controllers must not count. is_local_object/is_local_family
    // leak owner-0 scene siblings, which is why auras died next to other people.
    match packet.object_id {
        Some(oid) => names.is_tracked_local(oid),
        None => false,
    }
}

fn should_hide(id: &str) -> bool {
    id.to_ascii_uppercase().starts_with("NPC_")
        || id.eq_ignore_ascii_case("AutoAttack")
        || id.eq_ignore_ascii_case("Mount")
        || id.to_ascii_lowercase().starts_with("gamemaster")
}

fn aura_id_ok(id: &str) -> bool {
    let t = id.trim();
    let letters = t.chars().filter(|c| c.is_ascii_alphabetic()).count();
    t.len() >= 3
        && letters >= 3
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ' ')
}

fn is_on_hit_recast(id: &str) -> bool {
    let compact: String = id.chars().filter(|c| !c.is_whitespace()).collect();
    compact.to_ascii_lowercase().contains("explosivegrenade")
        || compact.eq_ignore_ascii_case("LauncherBoost")
}

fn canonical_id(id: &str) -> String {
    if is_on_hit_recast(id) {
        "ExplosiveGrenade".into()
    } else {
        id.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_clone_hp_max_while_pawn_uses_smaller_pool() {
        assert!(!LiveProjection::accept_max(
            Some(12_651.0),
            Some(12_651.0),
            15_370.0,
            true,
        ));
    }

    #[test]
    fn reject_mirrored_mana_max_after_zone() {
        assert!(!LiveProjection::accept_max(
            Some(289.0),
            Some(259.0),
            259.0,
            false,
        ));
    }

    #[test]
    fn apply_without_timer_stays_until_remove() {
        let mut live = LiveProjection::default();
        live.upsert_aura("SilentEdge".into(), -1.0, 1, true);
        let aura = live.local_auras.get("silentedge").expect("aura inserted");
        assert!(aura.infinite);
        live.upsert_aura("SilentEdge".into(), -1.0, 1, false);
        let aura = live.local_auras.get("silentedge").expect("still present");
        assert!(aura.infinite);
    }

    #[test]
    fn display_remaining_turns_toggle_into_timed() {
        let mut live = LiveProjection::default();
        live.upsert_aura("Haste".into(), -1.0, 1, false);
        live.upsert_aura("Haste".into(), 12.0, 1, false);
        let aura = live.local_auras.get("haste").expect("aura inserted");
        assert!(!aura.infinite);
        assert!(aura.timed);
        assert!((aura.remaining_at - 12.0).abs() < f32::EPSILON);
    }

    #[test]
    fn keep_alive_remaining_does_not_start_a_fuse() {
        let mut live = LiveProjection::default();
        live.upsert_aura("SilentEdge".into(), -1.0, 1, true);
        live.upsert_aura("SilentEdge".into(), 2.0, 1, false);
        let aura = live.local_auras.get("silentedge").expect("aura inserted");
        assert!(aura.infinite);
        assert!(!aura.timed);
    }

    #[test]
    fn timed_buff_still_counts_down_in_keep_alive_window() {
        let mut live = LiveProjection::default();
        live.upsert_aura("Haste".into(), 30.0, 1, false);
        live.upsert_aura("Haste".into(), 2.0, 1, false);
        let aura = live.local_auras.get("haste").expect("aura inserted");
        assert!(!aura.infinite);
        assert!(aura.timed);
        assert!((aura.remaining_at - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn zero_remaining_drops_timed_aura() {
        let mut live = LiveProjection::default();
        live.upsert_aura("Haste".into(), 12.0, 1, false);
        live.upsert_aura("Haste".into(), 0.0, 1, false);
        assert!(live.local_auras.is_empty());
    }

    #[test]
    fn zero_remaining_keeps_toggle_aura() {
        let mut live = LiveProjection::default();
        live.upsert_aura("SilentEdge".into(), -1.0, 1, true);
        live.upsert_aura("SilentEdge".into(), 0.0, 1, false);
        let aura = live.local_auras.get("silentedge").expect("toggle still present");
        assert!(aura.infinite);
    }

    fn traverse_packet(oid: Option<i32>, ty: &str) -> DecodedPacket {
        DecodedPacket {
            rpc_name: Some("TraverseActive".into()),
            object_id: oid,
            network_behaviour_type: Some(ty.into()),
            ..DecodedPacket::default()
        }
    }

    #[test]
    fn nearby_traverse_does_not_wipe_auras() {
        let mut live = LiveProjection::default();
        let mut names = ActorDirectory::default();
        live.upsert_aura("Haste".into(), 30.0, 1, false);
        live.consume(&traverse_packet(Some(999), "PlayerController"), &mut names);
        assert!(
            live.local_auras.contains_key("haste"),
            "nearby TraverseActive must not reset local auras"
        );
        live.consume(
            &DecodedPacket {
                rpc_name: Some("MapChange_C".into()),
                ..DecodedPacket::default()
            },
            &mut names,
        );
        assert!(live.local_auras.is_empty());
    }

    #[test]
    fn nearby_network_transform_does_not_wipe_auras() {
        let mut live = LiveProjection::default();
        let mut names = ActorDirectory::default();
        names.remember_local_object(50491);
        live.upsert_aura("Haste".into(), 30.0, 1, false);
        live.consume(
            &traverse_packet(Some(50491), "FishNet.Component.Transforming.NetworkTransform"),
            &mut names,
        );
        assert!(
            live.local_auras.contains_key("haste"),
            "local-family NetworkTransform must not reset auras"
        );
    }

    #[test]
    fn local_player_controller_traverse_does_wipe_auras() {
        let mut live = LiveProjection::default();
        let mut names = ActorDirectory::default();
        names.remember_local_object(11);
        live.upsert_aura("Haste".into(), 30.0, 1, false);
        live.consume(&traverse_packet(Some(11), "PlayerController"), &mut names);
        assert!(live.local_auras.is_empty());
    }
}
