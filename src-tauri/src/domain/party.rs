//! Party members / invites (C# PartyTracker).

use super::actors::ActorDirectory;
use super::types::{PartyMember, PartySnapshot};
use crate::decode::packet::DecodedPacket;
use serde_json::json;

#[derive(Default)]
pub struct PartyTracker {
    members: Vec<PartyMember>,
    party_id: Option<i32>,
}

pub struct PartyEvents {
    pub changed: bool,
    pub invite: Option<serde_json::Value>,
}

impl Default for PartyEvents {
    fn default() -> Self {
        Self {
            changed: false,
            invite: None,
        }
    }
}

impl PartyTracker {
    pub fn snapshot(&self) -> PartySnapshot {
        PartySnapshot {
            members: self.members.clone(),
            party_id: self.party_id,
            in_party: !self.members.is_empty(),
        }
    }

    pub fn consume(&mut self, packet: &DecodedPacket, names: &mut ActorDirectory) -> PartyEvents {
        let mut events = PartyEvents::default();
        match packet.rpc_name.as_deref() {
            Some("ShowPartyInvite_T") => {
                events.invite = Some(json!({
                    "inviterName": packet.field_str("inviterName")
                        .or_else(|| read_display_name(packet))
                        .unwrap_or_else(|| "Unknown".into()),
                    "inviterId": packet.field_str("inviterId").unwrap_or_default(),
                    "partyId": packet.field_i32(&["partyId"])
                }));
            }
            Some("PartyUpdate_C" | "PartyMemberUpdate_T") => {
                let name = read_display_name(packet).unwrap_or_else(|| "You".into());
                if let Some(id) = packet.object_id {
                    names.set_name(id, &name, true);
                }
                if self.members.is_empty() {
                    self.members.push(PartyMember {
                        player_id: "local".into(),
                        display_name: name,
                        actor_id: packet.object_id,
                        health: 1.0,
                        max_health: 1.0,
                        mana: 1.0,
                        max_mana: 1.0,
                        statuses: Vec::new(),
                        is_leader: true,
                        is_self: true,
                    });
                    if self.party_id.is_none() {
                        self.party_id = Some(1);
                    }
                    events.changed = true;
                } else if let Some(aid) = packet.object_id {
                    if let Some(m) = self.members.iter_mut().find(|m| m.actor_id == Some(aid)) {
                        m.display_name = name;
                        events.changed = true;
                    }
                }
            }
            _ => {}
        }
        events
    }

    pub fn update_member_vitals(
        &mut self,
        actor_id: i32,
        health: f64,
        max_health: f64,
        mana: f64,
        max_mana: f64,
    ) -> bool {
        if let Some(m) = self.members.iter_mut().find(|m| m.actor_id == Some(actor_id)) {
            m.health = health;
            m.max_health = max_health;
            m.mana = mana;
            m.max_mana = max_mana;
            return true;
        }
        false
    }
}

fn read_display_name(packet: &DecodedPacket) -> Option<String> {
    if let Some(s) = packet.field_str("displayName") {
        if s.len() >= 2 {
            return Some(s);
        }
    }
    if let Some(serde_json::Value::Array(list)) = packet.fields.get("nameCandidates") {
        if let Some(serde_json::Value::String(s)) = list.first() {
            if !s.is_empty() {
                return Some(s.clone());
            }
        }
    }
    packet.field_str("inviterName")
}
