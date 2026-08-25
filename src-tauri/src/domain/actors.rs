//! Actor id → name / class / owner-sibling map (C# ActorDirectory).

use crate::decode::archetypes;
use crate::decode::identity;
use crate::decode::packet::{names, DecodedPacket};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub struct ActorMeta {
    pub archetype_id: Option<i32>,
    pub class_name: Option<String>,
    pub level: Option<i32>,
    /// True when identity came from a character/visual packet (or a cached packet result).
    pub confirmed: bool,
}

pub struct ActorDirectory {
    names: HashMap<i32, String>,
    meta: HashMap<i32, ActorMeta>,
    owner_by_object: HashMap<i32, i32>,
    objects_by_owner: HashMap<i32, HashSet<i32>>,
    player_ids: HashSet<i32>,
    local_actor_id: Option<i32>,
    local_display_name: Option<String>,
    local_archetype_id: Option<i32>,
    local_class_name: Option<String>,
    local_level: Option<i32>,
    local_class_confirmed: bool,
    local_objects: HashSet<i32>,
    sticky_id_name: HashMap<i32, String>,
    sticky_name_meta: HashMap<String, ActorMeta>,
    /// Unconfirmed class votes from catalog skills (actor_id → archetype → count).
    skill_votes: HashMap<i32, HashMap<i32, i64>>,
}

impl Default for ActorDirectory {
    fn default() -> Self {
        Self {
            names: HashMap::new(),
            meta: HashMap::new(),
            owner_by_object: HashMap::new(),
            objects_by_owner: HashMap::new(),
            player_ids: HashSet::new(),
            local_actor_id: None,
            local_display_name: None,
            local_archetype_id: None,
            local_class_name: None,
            local_level: None,
            local_class_confirmed: false,
            local_objects: HashSet::new(),
            sticky_id_name: HashMap::new(),
            sticky_name_meta: HashMap::new(),
            skill_votes: HashMap::new(),
        }
    }
}

impl ActorDirectory {
    pub fn local_actor_id(&self) -> Option<i32> {
        self.local_actor_id
    }
    pub fn local_display_name(&self) -> Option<&str> {
        self.local_display_name.as_deref()
    }
    pub fn local_level(&self) -> Option<i32> {
        self.local_level
    }
    pub fn local_class_name(&self) -> Option<&str> {
        self.local_class_name.as_deref()
    }
    pub fn local_archetype_id(&self) -> Option<i32> {
        self.local_archetype_id
    }
    pub fn local_class_confirmed(&self) -> bool {
        self.local_class_confirmed
    }
    pub fn remember_class(&mut self, class_name: &str, archetype_id: Option<i32>, confirmed: bool) {
        let class = class_name.trim();
        if class.is_empty() {
            return;
        }
        if self.local_class_confirmed && !confirmed {
            return;
        }
        self.local_class_name = Some(class.to_string());
        if archetype_id.is_some() {
            self.local_archetype_id = archetype_id;
        }
        if confirmed {
            self.local_class_confirmed = true;
        }
        if let Some(name) = self.local_display_name.clone() {
            self.sticky_name_meta.insert(
                name.to_ascii_lowercase(),
                ActorMeta {
                    archetype_id: self.local_archetype_id,
                    class_name: self.local_class_name.clone(),
                    level: self.local_level,
                    confirmed: self.local_class_confirmed,
                },
            );
        }
    }

    pub fn restore_known(&mut self, actors: &[crate::manager::CachedActor]) {
        for a in actors {
            let name = a.name.trim();
            if !is_plausible_player_name(name) {
                continue;
            }
            self.sticky_name_meta.insert(
                name.to_ascii_lowercase(),
                ActorMeta {
                    archetype_id: a.archetype_id,
                    class_name: a.class_name.clone(),
                    level: None,
                    confirmed: a.archetype_id.is_some() || a.class_name.is_some(),
                },
            );
        }
    }

    pub fn cached_players(&self) -> Vec<crate::manager::CachedActor> {
        let mut by_key: HashMap<String, crate::manager::CachedActor> = HashMap::new();
        for (key, meta) in &self.sticky_name_meta {
            if !is_plausible_player_name(key) || !meta.confirmed {
                continue;
            }
            by_key.insert(
                key.clone(),
                crate::manager::CachedActor {
                    actor_id: None,
                    name: key.clone(),
                    class_name: meta.class_name.clone(),
                    archetype_id: meta.archetype_id,
                },
            );
        }
        let live_names = self.names.iter().chain(self.sticky_id_name.iter());
        for (id, name) in live_names {
            if !is_plausible_player_name(name) {
                continue;
            }
            let key = name.to_ascii_lowercase();
            let meta = self.get_meta(*id);
            let sticky = self.sticky_name_meta.get(&key);
            let confirmed = meta.confirmed || sticky.is_some_and(|m| m.confirmed);
            if !confirmed {
                continue;
            }
            by_key.insert(
                key,
                crate::manager::CachedActor {
                    actor_id: Some(*id),
                    name: name.clone(),
                    class_name: meta
                        .class_name
                        .or_else(|| sticky.and_then(|m| m.class_name.clone())),
                    archetype_id: meta.archetype_id.or(sticky.and_then(|m| m.archetype_id)),
                },
            );
        }
        let mut out: Vec<_> = by_key.into_values().collect();
        out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        out.truncate(64);
        out
    }
    pub fn observe_skill(&mut self, actor_id: i32, skill_id: &str, is_local: bool) {
        if is_local && self.local_class_confirmed {
            return;
        }
        if actor_id > 0 {
            if self.meta.get(&actor_id).is_some_and(|m| m.confirmed) {
                return;
            }
            if self.confirmed_family_meta(actor_id).is_some() {
                return;
            }
        }
        let Some(info) = crate::sprites::lookup_skill(skill_id) else {
            return;
        };
        let Some(arch) = info.archetype_id else {
            return;
        };
        let key = if actor_id > 0 {
            actor_id
        } else {
            self.local_actor_id.unwrap_or(0)
        };
        *self
            .skill_votes
            .entry(key)
            .or_default()
            .entry(arch)
            .or_insert(0) += 1;
        let winner = self
            .skill_votes
            .get(&key)
            .and_then(|votes| {
                votes
                    .iter()
                    .max_by(|a, b| a.1.cmp(b.1).then_with(|| a.0.cmp(b.0)))
                    .map(|(a, _)| *a)
            });
        let Some(winner) = winner else {
            return;
        };
        let class = info
            .class_name
            .clone()
            .filter(|_| info.archetype_id == Some(winner))
            .or_else(|| archetypes::get_name(Some(winner)).map(|s| s.to_string()));
        if actor_id > 0 {
            let cur = self.meta.get(&actor_id).cloned().unwrap_or_default();
            if !cur.confirmed {
                self.meta.insert(
                    actor_id,
                    ActorMeta {
                        archetype_id: Some(winner),
                        class_name: class.clone().or(cur.class_name),
                        level: cur.level,
                        confirmed: false,
                    },
                );
            }
        }
        if is_local {
            if let Some(class) = class.as_deref() {
                self.remember_class(class, Some(winner), false);
            }
        } else if actor_id > 0 {
            if let Some(name) = self.names.get(&actor_id).cloned() {
                let key = name.to_ascii_lowercase();
                let sticky = self.sticky_name_meta.get(&key).cloned().unwrap_or_default();
                if !sticky.confirmed {
                    self.sticky_name_meta.insert(
                        key,
                        ActorMeta {
                            archetype_id: Some(winner),
                            class_name: class,
                            level: sticky.level,
                            confirmed: false,
                        },
                    );
                }
            }
        }
    }

    fn confirmed_family_meta(&self, actor_id: i32) -> Option<ActorMeta> {
        let owner = self.owner_by_object.get(&actor_id)?;
        let siblings = self.objects_by_owner.get(owner)?;
        siblings.iter().find_map(|sib| {
            self.meta
                .get(sib)
                .filter(|m| m.confirmed && (m.archetype_id.is_some() || m.class_name.is_some()))
                .cloned()
        })
    }

    pub fn has_local_objects(&self) -> bool {
        !self.local_objects.is_empty() || self.local_actor_id.is_some()
    }

    pub fn shares_owner_with_local(&self, object_id: i32) -> bool {
        if object_id <= 0 {
            return false;
        }
        let Some(owner) = self.owner_by_object.get(&object_id) else {
            return false;
        };
        let Some(set) = self.objects_by_owner.get(owner) else {
            return false;
        };
        if let Some(local) = self.local_actor_id {
            if set.contains(&local) {
                return true;
            }
        }
        set.iter().any(|sib| self.local_objects.contains(sib))
    }

    pub fn remember_local_object(&mut self, object_id: i32) {
        if object_id > 0 {
            self.local_objects.insert(object_id);
        }
    }

    pub fn forget_local_object(&mut self, object_id: i32) {
        self.local_objects.remove(&object_id);
        if self.local_actor_id == Some(object_id) {
            self.local_actor_id = self.local_objects.iter().copied().next();
        }
    }

    /// Exact membership (C# `_localObjects`). Used for auras.
    pub fn is_tracked_local(&self, object_id: i32) -> bool {
        object_id > 0
            && (self.local_objects.contains(&object_id) || self.local_actor_id == Some(object_id))
    }

    /// Exact membership or an owner-sibling of a remembered local object.
    /// Use for Health/Skills vitals so the player HealthComponent (often a
    /// sibling of PlayerController) updates without promoting nearby dummies.
    pub fn is_local_family(&self, object_id: i32) -> bool {
        if self.is_tracked_local(object_id) {
            return true;
        }
        if !self.shares_owner_with_local(object_id) {
            return false;
        }
        // Unowned/server objects often share owner 0 with the whole scene.
        let n = self
            .owner_by_object
            .get(&object_id)
            .and_then(|owner| self.objects_by_owner.get(owner))
            .map(|set| set.len())
            .unwrap_or(0);
        n > 0 && n <= 24
    }

    /// True when both objects share a real owner connection (not scene-wide owner 0).
    pub fn same_owner(&self, a: i32, b: i32) -> bool {
        if a <= 0 || b <= 0 {
            return false;
        }
        if a == b {
            return true;
        }
        let Some(oa) = self.owner_by_object.get(&a) else {
            return false;
        };
        let Some(ob) = self.owner_by_object.get(&b) else {
            return false;
        };
        if oa != ob {
            return false;
        }
        // Owner 0 is the unowned/server bucket and can contain the whole scene.
        if *oa == 0 {
            return self.is_tracked_local(a) && self.is_tracked_local(b);
        }
        true
    }

    pub fn is_local_object(&self, object_id: i32) -> bool {
        if object_id <= 0 {
            return false;
        }
        if self.local_objects.contains(&object_id) {
            return true;
        }
        if self.local_actor_id == Some(object_id) {
            return true;
        }
        let Some(owner) = self.owner_by_object.get(&object_id) else {
            return false;
        };
        let Some(set) = self.objects_by_owner.get(owner) else {
            return false;
        };
        if let Some(local) = self.local_actor_id {
            if set.contains(&local) {
                return true;
            }
        }
        set.iter().any(|sib| self.local_objects.contains(sib))
    }

    pub fn get_meta(&self, actor_id: i32) -> ActorMeta {
        if let Some(m) = self.meta.get(&actor_id) {
            if m.confirmed {
                return m.clone();
            }
            if let Some(better) = self.confirmed_family_meta(actor_id) {
                return better;
            }
            return m.clone();
        }
        if let Some(better) = self.confirmed_family_meta(actor_id) {
            return better;
        }
        if self.local_actor_id == Some(actor_id) {
            return ActorMeta {
                archetype_id: self.local_archetype_id,
                class_name: self.local_class_name.clone(),
                level: self.local_level,
                confirmed: self.local_class_confirmed,
            };
        }
        if let Some(owner) = self.owner_by_object.get(&actor_id) {
            if let Some(siblings) = self.objects_by_owner.get(owner) {
                for sib in siblings {
                    if let Some(sm) = self.meta.get(sib) {
                        if sm.archetype_id.is_some() || sm.level.is_some() {
                            return sm.clone();
                        }
                    }
                }
            }
        }
        ActorMeta::default()
    }

    pub fn set_meta(&mut self, actor_id: i32, archetype_id: Option<i32>, level: Option<i32>, is_local: bool) {
        if actor_id <= 0 && !is_local {
            return;
        }
        let class_name = archetypes::get_name(archetype_id).map(|s| s.to_string());
        let confirming = archetype_id.is_some();
        if actor_id > 0 {
            let cur = self.meta.get(&actor_id).cloned().unwrap_or_default();
            let next = ActorMeta {
                archetype_id: archetype_id.or(cur.archetype_id),
                class_name: class_name
                    .clone()
                    .or(cur.class_name)
                    .or_else(|| archetypes::get_name(cur.archetype_id).map(|s| s.to_string())),
                level: level.or(cur.level),
                confirmed: confirming || cur.confirmed,
            };
            self.meta.insert(actor_id, next.clone());
            self.player_ids.insert(actor_id);
            if let Some(owner) = self.owner_by_object.get(&actor_id).copied() {
                if let Some(siblings) = self.objects_by_owner.get(&owner).cloned() {
                    for sib in siblings {
                        if sib == actor_id {
                            continue;
                        }
                        let sm = self.meta.get(&sib).cloned().unwrap_or_default();
                        self.meta.insert(
                            sib,
                            ActorMeta {
                                archetype_id: archetype_id.or(sm.archetype_id).or(next.archetype_id),
                                class_name: class_name
                                    .clone()
                                    .or(sm.class_name)
                                    .or(next.class_name.clone()),
                                level: level.or(sm.level).or(next.level),
                                confirmed: next.confirmed || sm.confirmed,
                            },
                        );
                    }
                }
            }
        }
        if is_local || self.local_actor_id == Some(actor_id) {
            if confirming {
                if let Some(a) = archetype_id {
                    self.local_archetype_id = Some(a);
                    self.local_class_name = class_name.or(self.local_class_name.clone());
                }
                self.local_class_confirmed = true;
            }
            if let Some(l) = level {
                self.local_level = Some(l);
            }
            if let Some(name) = self.local_display_name.clone() {
                self.sticky_name_meta.insert(
                    name.to_ascii_lowercase(),
                    ActorMeta {
                        archetype_id: self.local_archetype_id,
                        class_name: self.local_class_name.clone(),
                        level: self.local_level,
                        confirmed: self.local_class_confirmed,
                    },
                );
            }
        }
    }

    pub fn set_local_identity(&mut self, actor_id: Option<i32>, display_name: Option<&str>) {
        if let Some(name) = display_name.map(str::trim).filter(|s| !s.is_empty()) {
            self.local_display_name = Some(name.to_string());
        }
        if let Some(id) = actor_id.filter(|id| *id > 0) {
            self.local_actor_id = Some(id);
            self.player_ids.insert(id);
            self.remember_local_object(id);
            if let Some(name) = self.local_display_name.clone() {
                self.names.insert(id, name.clone());
                self.propagate_owner_name(id, &name);
            }
        } else if let (Some(existing), Some(name)) = (self.local_actor_id, self.local_display_name.clone()) {
            self.names.insert(existing, name);
        }
    }

    pub fn set_name(&mut self, actor_id: i32, name: &str, mark_player: bool) {
        if actor_id <= 0 {
            return;
        }
        let name = name.trim();
        if !is_plausible_player_name(name) {
            return;
        }
        if mark_player {
            self.player_ids.insert(actor_id);
        }
        self.names.insert(actor_id, name.to_string());
        self.sticky_id_name.insert(actor_id, name.to_string());
        if let Some(meta) = self.sticky_name_meta.get(&name.to_ascii_lowercase()).cloned() {
            let cur = self.meta.get(&actor_id).cloned().unwrap_or_default();
            self.meta.insert(
                actor_id,
                ActorMeta {
                    archetype_id: if meta.confirmed {
                        meta.archetype_id.or(cur.archetype_id)
                    } else {
                        cur.archetype_id.or(meta.archetype_id)
                    },
                    class_name: if meta.confirmed {
                        meta.class_name.clone().or(cur.class_name.clone())
                    } else {
                        cur.class_name.clone().or(meta.class_name.clone())
                    },
                    level: cur.level.or(meta.level),
                    confirmed: cur.confirmed || meta.confirmed,
                },
            );
        }
        self.propagate_owner_name(actor_id, name);
        if self.local_actor_id == Some(actor_id) {
            self.local_display_name = Some(name.to_string());
        }
        if let Some(meta) = self.sticky_name_meta.get(&name.to_ascii_lowercase()) {
            if meta.confirmed
                && (self.local_actor_id == Some(actor_id)
                    || self
                        .local_display_name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(name)))
            {
                self.local_class_confirmed = true;
                self.local_archetype_id = meta.archetype_id.or(self.local_archetype_id);
                if let Some(class) = meta.class_name.clone() {
                    self.local_class_name = Some(class);
                }
            }
        }
    }

    pub fn observe_player_actor(&mut self, actor_id: i32) {
        if actor_id <= 0 {
            return;
        }
        if let Some(owner) = self.owner_by_object.get(&actor_id).copied() {
            if let Some(siblings) = self.objects_by_owner.get(&owner).cloned() {
                for sib in siblings {
                    if let Some(n) = self.names.get(&sib).cloned() {
                        if is_plausible_player_name(&n) {
                            self.names.insert(actor_id, n);
                            break;
                        }
                    }
                }
            }
        }
        if self
            .names
            .get(&actor_id)
            .is_some_and(|n| is_plausible_player_name(n))
        {
            self.player_ids.insert(actor_id);
        }
    }

    pub fn note_ownership(&mut self, actor_id: i32, owner_connection_id: i32) {
        if actor_id <= 0 || owner_connection_id < 0 {
            return;
        }
        if self.owner_by_object.get(&actor_id) == Some(&owner_connection_id) {
            return;
        }
        if let Some(prev) = self.owner_by_object.remove(&actor_id) {
            if let Some(old) = self.objects_by_owner.get_mut(&prev) {
                old.remove(&actor_id);
                if old.is_empty() {
                    self.objects_by_owner.remove(&prev);
                }
            }
        }
        self.owner_by_object.insert(actor_id, owner_connection_id);
        self.objects_by_owner
            .entry(owner_connection_id)
            .or_default()
            .insert(actor_id);

        let set = self
            .objects_by_owner
            .get(&owner_connection_id)
            .cloned()
            .unwrap_or_default();
        let mut best: Option<String> = None;
        for oid in &set {
            if let Some(n) = self.names.get(oid) {
                if is_plausible_player_name(n) {
                    best = Some(n.clone());
                    break;
                }
            }
        }
        if best.is_none() {
            if let (Some(local_name), Some(local)) = (&self.local_display_name, self.local_actor_id) {
                if set.contains(&local) {
                    best = Some(local_name.clone());
                }
            }
        }
        if let Some(best) = best {
            for oid in set {
                if let Some(cur) = self.names.get(&oid) {
                    if is_plausible_player_name(cur) && cur != &best {
                        continue;
                    }
                }
                self.names.insert(oid, best.clone());
            }
        }
    }

    pub fn remove(&mut self, actor_id: i32) {
        if let Some(owner) = self.owner_by_object.remove(&actor_id) {
            if let Some(set) = self.objects_by_owner.get_mut(&owner) {
                set.remove(&actor_id);
                if set.is_empty() {
                    self.objects_by_owner.remove(&owner);
                }
            }
        }
    }

    pub fn resolve(&self, actor_id: i32) -> String {
        self.resolve_unlocked(actor_id)
    }

    pub fn resolve_attribution(&self, actor_id: i32) -> String {
        let direct = self.resolve_unlocked(actor_id);
        if !direct.starts_with("Actor ") {
            return direct;
        }
        if let Some(owner) = self.owner_by_object.get(&actor_id) {
            if let Some(siblings) = self.objects_by_owner.get(owner) {
                for sib in siblings {
                    if let Some(n) = self.names.get(sib) {
                        if is_plausible_player_name(n) {
                            return n.clone();
                        }
                    }
                }
            }
        }
        direct
    }

    pub fn is_tracked_player(&self, actor_id: i32) -> bool {
        if actor_id <= 0 {
            return false;
        }
        if self.local_actor_id == Some(actor_id) || self.player_ids.contains(&actor_id) {
            return true;
        }
        self.names
            .get(&actor_id)
            .is_some_and(|n| is_plausible_player_name(n))
    }

    pub fn consume_identity_packet(&mut self, packet: &DecodedPacket) {
        if let (Some(owner), Some(owned)) = (packet.owner_connection_id, packet.object_id) {
            self.note_ownership(owned, owner);
        }
        if packet.packet_name == names::OWNERSHIP_CHANGE {
            if let (Some(oid), Some(owner)) = (packet.object_id, packet.owner_connection_id) {
                self.note_ownership(oid, owner);
            }
        }

        match packet.rpc_name.as_deref() {
            Some("LoadCharacter_T" | "CharacterCallback_T") => {
                let meta = identity::try_decode_character_meta(&packet.payload);
                let mut name = packet.field_str("displayName");
                if name.as_deref().is_none_or(str::is_empty) {
                    name = meta.as_ref().map(|m| m.display_name.clone());
                }
                if name.as_deref().is_none_or(str::is_empty) {
                    name = identity::try_decode_character_data(&packet.payload)
                        .map(|i| i.display_name);
                }
                if name.as_deref().is_none_or(str::is_empty) {
                    name = identity::try_scan_loose_display_name(&packet.payload);
                }
                self.set_local_identity(packet.object_id, name.as_deref());
                if let Some(meta) = meta {
                    // Status SyncVar owns live level after spawn. Only seed from LoadCharacter
                    // (or Callback when we still have no level).
                    let level_for_meta = if packet.rpc_name.as_deref() == Some("LoadCharacter_T")
                        || self.local_level.is_none()
                    {
                        meta.level
                    } else {
                        None
                    };
                    self.set_meta(
                        packet.object_id.or(self.local_actor_id).unwrap_or(0),
                        meta.archetype_id,
                        level_for_meta,
                        true,
                    );
                }
            }
            Some("MapChange_C") => self.clear_objects_keep_local_name(),
            _ => {}
        }

        if packet.payload.len() >= 16
            && !matches!(
                packet.rpc_name.as_deref(),
                Some("LoadCharacter_T" | "CharacterCallback_T")
            )
        {
            if let Some(discovered) = identity::try_decode_character_data(&packet.payload) {
                match packet.network_behaviour_type.as_deref() {
                    Some("PlayerSave") => {
                        self.set_local_identity(packet.object_id, Some(&discovered.display_name));
                    }
                    Some("PlayerController") => {
                        if let Some(oid) = packet.object_id {
                            self.set_name(oid, &discovered.display_name, true);
                        }
                    }
                    _ if self.local_display_name.is_none() => {
                        self.set_local_identity(packet.object_id, Some(&discovered.display_name));
                    }
                    _ => {
                        if let Some(oid) = packet.object_id {
                            if self.local_display_name.as_deref()
                                != Some(discovered.display_name.as_str())
                            {
                                self.set_name(oid, &discovered.display_name, true);
                            }
                        }
                    }
                }
            }
        }

        if packet.packet_name == names::SYNC_TYPE {
            if let Some(sync_oid) = packet.object_id {
                let payload = packet.sync_payload.as_deref().unwrap_or(&packet.payload);
                let mut name = packet.field_str("displayName");
                let identity = identity::try_decode_visual_data(payload)
                    .or_else(|| identity::try_scan_spawn_identity(payload));
                if name.as_deref().is_none_or(str::is_empty) {
                    name = identity.as_ref().map(|i| i.display_name.clone());
                }
                if let Some(name) = name.filter(|s| !s.is_empty()) {
                    self.set_name(sync_oid, &name, true);
                }
                let is_local = self.is_tracked_local(sync_oid) || self.is_local_family(sync_oid);
                let arch = identity
                    .and_then(|i| i.archetype)
                    .or_else(|| packet.field_i32(&["archetype"]));
                let level = packet.field_i32(&["level"]);
                if arch.is_some() || level.is_some() {
                    self.set_meta(sync_oid, arch, level, is_local);
                }
            }
        }

        if packet.packet_name == names::OBJECT_SPAWN {
            if let Some(spawn_oid) = packet.object_id {
                let mut name = packet.field_str("displayName");
                let identity = identity::try_scan_spawn_identity(&packet.raw);
                if name.as_deref().is_none_or(str::is_empty) {
                    name = identity.as_ref().map(|i| i.display_name.clone());
                }
                let named_local = name.as_deref().is_some_and(|n| {
                    self.local_display_name
                        .as_deref()
                        .is_some_and(|local| local.eq_ignore_ascii_case(n))
                });
                if let Some(name) = name.filter(|s| !s.is_empty()) {
                    self.set_name(spawn_oid, &name, true);
                }
                if let Some(arch) = identity.as_ref().and_then(|i| i.archetype) {
                    let is_local = named_local
                        || self.is_tracked_local(spawn_oid)
                        || self.is_local_family(spawn_oid);
                    self.set_meta(spawn_oid, Some(arch), None, is_local);
                }
                if let Some(owner) = packet.owner_connection_id {
                    self.note_ownership(spawn_oid, owner);
                }
            }
        }

        if packet.packet_name == names::OBJECT_DESPAWN {
            if let Some(oid) = packet.object_id {
                self.remove(oid);
            }
        }

        if packet.packet_name == names::SERVER_RPC {
            if let Some(oid) = packet.object_id.filter(|id| *id > 0) {
                if is_unit_behaviour(packet.network_behaviour_type.as_deref()) {
                    self.remember_local_object(oid);
                    self.player_ids.insert(oid);
                    if let Some(name) = self.local_display_name.clone() {
                        self.names.insert(oid, name.clone());
                        self.propagate_owner_name(oid, &name);
                    }
                    if self.local_actor_id.is_none() {
                        self.local_actor_id = Some(oid);
                    }
                }
            }
        }

        if packet.packet_name == names::AUTHENTICATED {
            self.clear_objects_keep_local_name();
        }
    }

    pub fn clear_objects_keep_local_name(&mut self) {
        let keep_name = self.local_display_name.clone();
        let keep_arch = self.local_archetype_id;
        let keep_class = self.local_class_name.clone();
        let keep_level = self.local_level;
        let keep_confirmed = self.local_class_confirmed;
        self.names.clear();
        self.meta.clear();
        self.player_ids.clear();
        self.owner_by_object.clear();
        self.objects_by_owner.clear();
        self.skill_votes.clear();
        self.local_display_name = keep_name.clone();
        self.local_archetype_id = keep_arch;
        self.local_class_name = keep_class;
        self.local_level = keep_level;
        self.local_class_confirmed = keep_confirmed;
        self.local_actor_id = None;
        self.local_objects.clear();
        if let Some(name) = keep_name {
            if let Some(meta) = self.sticky_name_meta.get(&name.to_ascii_lowercase()) {
                if meta.confirmed || !self.local_class_confirmed {
                    self.local_archetype_id = self.local_archetype_id.or(meta.archetype_id);
                    if self.local_class_name.is_none() {
                        self.local_class_name = meta.class_name.clone();
                    }
                    if meta.confirmed {
                        self.local_class_confirmed = true;
                    }
                }
            }
        }
    }

    fn resolve_unlocked(&self, actor_id: i32) -> String {
        if actor_id > 0 && self.local_actor_id == Some(actor_id) {
            return self
                .local_display_name
                .clone()
                .unwrap_or_else(|| "You".into());
        }
        if let Some(name) = self.names.get(&actor_id) {
            return name.clone();
        }
        if let Some(name) = self.sticky_id_name.get(&actor_id) {
            return name.clone();
        }
        if actor_id > 0 {
            format!("Actor {actor_id}")
        } else {
            "Unknown".into()
        }
    }

    fn propagate_owner_name(&mut self, actor_id: i32, name: &str) {
        let Some(owner) = self.owner_by_object.get(&actor_id).copied() else {
            return;
        };
        let Some(siblings) = self.objects_by_owner.get(&owner).cloned() else {
            return;
        };
        for sib in siblings {
            if sib == actor_id {
                continue;
            }
            if let Some(cur) = self.names.get(&sib) {
                if is_plausible_player_name(cur) && cur != name {
                    continue;
                }
            }
            self.names.insert(sib, name.to_string());
            self.player_ids.insert(sib);
        }
    }
}

fn is_unit_behaviour(ty: Option<&str>) -> bool {
    matches!(
        ty,
        Some("PlayerController")
            | Some("HealthComponent")
            | Some("SkillsComponent")
            | Some("StatusComponent")
            | Some("CombatComponent")
    )
}

fn is_plausible_player_name(name: &str) -> bool {
    if name.is_empty() || name.starts_with("Actor ") || name.starts_with("Object ") {
        return false;
    }
    if name.eq_ignore_ascii_case("Monster") || name.eq_ignore_ascii_case("Unknown") {
        return false;
    }
    (2..=32).contains(&name.len())
}
