//! Local character identity (C# CharacterTracker).

use super::actors::ActorDirectory;
use super::types::{AuraInfo, CastInfo, CharacterSnapshot};
use crate::decode::identity;
use crate::decode::packet::{names, DecodedPacket};
use std::collections::HashMap;

#[derive(Default)]
pub struct CharacterTracker {
    local: Option<CharacterSnapshot>,
}

impl CharacterTracker {
    pub fn local(&self) -> Option<&CharacterSnapshot> {
        self.local.as_ref()
    }

    pub fn consume(&mut self, packet: &DecodedPacket, names: &mut ActorDirectory) -> bool {
        match packet.rpc_name.as_deref() {
            Some(
                "LoadCharacter_T" | "CharacterCallback_T" | "CharacterRecordSync_T" | "InventorySync_T",
            ) => {
                let meta = identity::try_decode_character_meta(&packet.payload);
                let identity = identity::try_decode_character_data(&packet.payload);
                let prev = self.local.clone();

                let mut name = packet.field_str("displayName");
                if name.as_deref().is_none_or(str::is_empty) {
                    name = meta.as_ref().map(|m| m.display_name.clone());
                }
                if name.as_deref().is_none_or(str::is_empty) {
                    name = identity.as_ref().map(|i| i.display_name.clone());
                }
                if name.as_deref().is_none_or(str::is_empty) {
                    name = prev
                        .as_ref()
                        .and_then(|l| l.display_name.clone())
                        .or_else(|| names.local_display_name().map(|s| s.to_string()));
                }

                let mut uid = packet.field_str("uid");
                if uid.as_deref().is_none_or(str::is_empty) {
                    uid = identity
                        .as_ref()
                        .and_then(|i| i.uid.clone())
                        .or_else(|| prev.as_ref().and_then(|l| l.character_id.clone()));
                }

                if let Some(actor_id) = packet.object_id {
                    names.set_local_identity(Some(actor_id), name.as_deref());
                    if let Some(meta) = &meta {
                        // StatusComponent SyncVar Level is live truth. CharacterMeta on
                        // InventorySync/Callback is easy to mis-align and must not clobber it.
                        let level_for_meta = if names.local_level().is_some() {
                            None
                        } else {
                            meta.level
                        };
                        names.set_meta(actor_id, meta.archetype_id, level_for_meta, true);
                    }
                } else if name.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                    let local_id = names.local_actor_id();
                    names.set_local_identity(local_id, name.as_deref());
                    if let Some(meta) = &meta {
                        let level_for_meta = if names.local_level().is_some() {
                            None
                        } else {
                            meta.level
                        };
                        names.set_meta(
                            local_id.unwrap_or(0),
                            meta.archetype_id,
                            level_for_meta,
                            true,
                        );
                    }
                }

                let mut stats = prev.as_ref().map(|l| l.stats.clone()).unwrap_or_default();
                let field_level = packet.field_i32(&["level"]);
                // Prefer Status SyncVar (local_level) over CharacterMeta/heuristic fields.
                let level = names
                    .local_level()
                    .or_else(|| prev.as_ref().and_then(|l| l.level))
                    .or(meta.as_ref().and_then(|m| m.level))
                    .or(field_level);
                if let Some(lv) = level.filter(|n| *n > 0) {
                    stats.insert("level".into(), lv as f64);
                }
                if let Some(job) = meta
                    .as_ref()
                    .and_then(|m| m.job_level)
                    .or_else(|| packet.field_i32(&["jobLevel"]))
                    .filter(|n| *n > 0)
                {
                    stats.insert("jobLevel".into(), job as f64);
                }

                self.local = Some(CharacterSnapshot {
                    display_name: Some(name.unwrap_or_else(|| "You".into())),
                    character_id: uid,
                    actor_id: packet
                        .object_id
                        .or_else(|| prev.as_ref().and_then(|l| l.actor_id))
                        .or(names.local_actor_id()),
                    level,
                    class_name: meta
                        .as_ref()
                        .and_then(|m| m.class_name.clone())
                        .or_else(|| packet.field_str("className"))
                        .or_else(|| names.local_class_name().map(|s| s.to_string()))
                        .or_else(|| prev.as_ref().and_then(|l| l.class_name.clone())),
                    archetype_id: meta
                        .as_ref()
                        .and_then(|m| m.archetype_id)
                        .or_else(|| packet.field_i32(&["archetype"]))
                        .or(names.local_archetype_id())
                        .or_else(|| prev.as_ref().and_then(|l| l.archetype_id)),
                    class_confirmed: names.local_class_confirmed()
                        || prev.as_ref().map(|l| l.class_confirmed).unwrap_or(false),
                    stats,
                    equipped: prev.as_ref().map(|l| l.equipped.clone()).unwrap_or_default(),
                    bag: prev.as_ref().map(|l| l.bag.clone()).unwrap_or_default(),
                    auras: prev.as_ref().map(|l| l.auras.clone()).unwrap_or_default(),
                    cast: prev.as_ref().and_then(|l| l.cast.clone()),
                });
                true
            }
            _ if packet.packet_name == names::AUTHENTICATED => {
                // Neighbouring FishNet connections also emit authenticated. Keep last
                // HP/MP/auras — Health/Status often do not re-sync until they change.
                let prev = self.local.clone();
                self.local = Some(CharacterSnapshot {
                    display_name: prev
                        .as_ref()
                        .and_then(|l| l.display_name.clone())
                        .or_else(|| names.local_display_name().map(|s| s.to_string()))
                        .or(Some("You".into())),
                    character_id: prev.as_ref().and_then(|l| l.character_id.clone()),
                    actor_id: prev.as_ref().and_then(|l| l.actor_id),
                    level: prev.as_ref().and_then(|l| l.level).or(names.local_level()),
                    class_name: prev
                        .as_ref()
                        .and_then(|l| l.class_name.clone())
                        .or_else(|| names.local_class_name().map(|s| s.to_string())),
                    archetype_id: prev
                        .as_ref()
                        .and_then(|m| m.archetype_id)
                        .or(names.local_archetype_id()),
                    class_confirmed: prev.as_ref().map(|l| l.class_confirmed).unwrap_or(false)
                        || names.local_class_confirmed(),
                    stats: prev.as_ref().map(|l| l.stats.clone()).unwrap_or_default(),
                    equipped: prev.as_ref().map(|l| l.equipped.clone()).unwrap_or_default(),
                    bag: prev.as_ref().map(|l| l.bag.clone()).unwrap_or_default(),
                    auras: prev.as_ref().map(|l| l.auras.clone()).unwrap_or_default(),
                    cast: prev.as_ref().and_then(|l| l.cast.clone()),
                });
                true
            }
            _ => false,
        }
    }

    pub fn set_local(&mut self, snapshot: CharacterSnapshot, names: &mut ActorDirectory) {
        if let Some(id) = snapshot.actor_id {
            names.set_local_identity(Some(id), snapshot.display_name.as_deref());
        }
        self.local = Some(snapshot);
    }

    pub fn seed_name(&mut self, name: &str, names: &mut ActorDirectory) {
        let name = name.trim();
        if name.is_empty() || name == "You" || name == "Local Player" {
            return;
        }
        names.set_local_identity(None, Some(name));
        match &mut self.local {
            Some(local) => {
                if local
                    .display_name
                    .as_deref()
                    .is_none_or(|s| s.is_empty() || s == "You" || s == "Local Player")
                {
                    local.display_name = Some(name.to_string());
                }
            }
            None => {
                self.local = Some(CharacterSnapshot {
                    display_name: Some(name.to_string()),
                    ..Default::default()
                });
            }
        }
    }

    pub fn merge_live(
        &mut self,
        stats: HashMap<String, f64>,
        auras: Vec<AuraInfo>,
        cast: Option<CastInfo>,
        pinned: bool,
        keep_stale_auras: bool,
    ) {
        let Some(local) = self.local.as_mut() else {
            self.local = Some(CharacterSnapshot {
                stats,
                auras,
                cast,
                ..Default::default()
            });
            return;
        };
        // Overlay vitals by key. An HP-only (or empty) emit must not wipe mana.
        for (k, v) in stats {
            local.stats.insert(k, v);
        }
        if !auras.is_empty() {
            local.auras = auras;
        } else if !keep_stale_auras {
            local.auras = auras;
        }
        if pinned || cast.is_some() {
            local.cast = cast;
        }
    }
}
