//! FishNet session: tick + messages, ObjectSpawn RpcLink table, rpcLink resolve.

use crate::decode::codecs::{
    looks_like_damage_dto, try_decode_damage, try_decode_skill_state, DamageFields, SkillStateFields,
};
use crate::decode::wire::{read_i32_le, read_signed_packed, read_u16_le, read_u32_le};
use std::collections::HashMap;

const STARTING_RPC_LINK_ID: u16 = 22;
const PACKET_OBJECT_SPAWN: u16 = 3;

#[derive(Debug, Clone)]
pub struct RpcLinkReg {
    pub object_id: i32,
    pub component_index: u8,
    pub rpc_hash: u16,
    pub packet_kind: u16,
}

#[derive(Debug, Clone)]
pub enum DecodedMsg {
    ApplyDamage {
        tick: u32,
        victim_object_id: i32,
        damage: DamageFields,
        rpc_name: String,
    },
    SkillState {
        tick: u32,
        object_id: i32,
        rpc_name: String,
        skill: SkillStateFields,
    },
    Protocol {
        tick: u32,
        packet_id: u16,
        packet_name: String,
        object_id: Option<i32>,
        rpc_name: Option<String>,
        fields: HashMap<String, serde_json::Value>,
    },
}

#[derive(Default)]
pub struct FishNetSession {
    pub links: HashMap<u16, RpcLinkReg>,
    pub names: HashMap<i32, String>,
}

fn take_body<'a>(buf: &'a [u8], o: &mut usize, reliable: bool) -> Result<&'a [u8], ()> {
    if reliable {
        let len = read_signed_packed(buf, *o).ok_or(())?;
        *o = len.next;
        if len.value < 0 {
            return Err(());
        }
        let n = len.value as usize;
        if *o + n > buf.len() {
            return Err(());
        }
        let slice = &buf[*o..*o + n];
        *o += n;
        Ok(slice)
    } else {
        let slice = &buf[*o..];
        *o = buf.len();
        Ok(slice)
    }
}

impl FishNetSession {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn decode_leaf(&mut self, payload: &[u8], reliable: bool) -> Vec<DecodedMsg> {
        let mut out = Vec::new();
        if payload.len() < 6 {
            return out;
        }
        let mut o = 0usize;
        let Some(tick) = read_u32_le(payload, &mut o) else {
            return out;
        };
        while o + 2 <= payload.len() {
            let start = o;
            let Some(packet_id) = read_u16_le(payload, &mut o) else {
                break;
            };
            match self.parse_message(payload, &mut o, tick, packet_id, reliable) {
                Ok(msgs) => out.extend(msgs),
                Err(()) => {
                    // Unknown boundary — stop (do not invent).
                    if o == start {
                        break;
                    }
                    break;
                }
            }
            if !reliable {
                // Unreliable: one message consumes rest of leaf.
                break;
            }
        }
        out
    }

    fn parse_message(
        &mut self,
        buf: &[u8],
        o: &mut usize,
        tick: u32,
        packet_id: u16,
        reliable: bool,
    ) -> Result<Vec<DecodedMsg>, ()> {
        if packet_id == PACKET_OBJECT_SPAWN {
            let body = take_body(buf, o, reliable)?;
            let mut bo = 0usize;
            let _ = self.parse_object_spawn(body, &mut bo);
            return Ok(vec![]);
        }
        if packet_id >= STARTING_RPC_LINK_ID {
            return self.parse_rpc_link(buf, o, tick, packet_id, reliable);
        }
        // Skip unknown fixed packets.
        let _ = take_body(buf, o, reliable)?;
        Ok(vec![])
    }

    fn parse_rpc_link(
        &mut self,
        buf: &[u8],
        o: &mut usize,
        tick: u32,
        link_id: u16,
        reliable: bool,
    ) -> Result<Vec<DecodedMsg>, ()> {
        let payload = if reliable {
            let len = read_signed_packed(buf, *o).ok_or(())?;
            *o = len.next;
            if len.value < 0 {
                return Err(());
            }
            let n = len.value as usize;
            if *o + n > buf.len() {
                return Err(());
            }
            let slice = &buf[*o..*o + n];
            *o += n;
            slice
        } else {
            let slice = &buf[*o..];
            *o = buf.len();
            slice
        };

        let reg = self.links.get(&link_id).cloned();
        let object_id = reg.as_ref().map(|r| r.object_id);
        let rpc_hash = reg.as_ref().map(|r| r.rpc_hash).unwrap_or(0);
        let packet_kind = reg.as_ref().map(|r| r.packet_kind).unwrap_or(9);

        let mut msgs = Vec::new();

        // Prefer ApplyDamage when payload matches Damage DTO (hash 0 collision).
        if let Some(dmg) = try_decode_damage(payload) {
            if object_id.is_some() || looks_like_damage_dto(payload) {
                let victim = object_id.unwrap_or(-1);
                msgs.push(DecodedMsg::ApplyDamage {
                    tick,
                    victim_object_id: victim,
                    damage: dmg,
                    rpc_name: "ApplyDamage_C".into(),
                });
                return Ok(msgs);
            }
        }

        if let Some(skill) = try_decode_skill_state(payload) {
            if rpc_hash == 0 || packet_kind == 9 || packet_kind == 10 {
                msgs.push(DecodedMsg::SkillState {
                    tick,
                    object_id: object_id.unwrap_or(-1),
                    rpc_name: "CastBegin_C".into(),
                    skill,
                });
            }
        }

        let mut fields = HashMap::new();
        if let Some(id) = object_id {
            fields.insert("objectId".into(), serde_json::json!(id));
        }
        fields.insert("rpcHash".into(), serde_json::json!(rpc_hash));
        fields.insert("linkId".into(), serde_json::json!(link_id));

        msgs.push(DecodedMsg::Protocol {
            tick,
            packet_id: link_id,
            packet_name: "rpcLink".into(),
            object_id,
            rpc_name: None,
            fields,
        });
        Ok(msgs)
    }

    fn parse_object_spawn(&mut self, buf: &[u8], o: &mut usize) -> Result<(), ()> {
        // Best-effort ObjectSpawn → link registrations (see SpawnParser / skill notes).
        if *o >= buf.len() {
            return Err(());
        }
        let flags = buf[*o];
        *o += 1;

        // Nested object
        if flags & 1 != 0 {
            if *o >= buf.len() {
                return Err(());
            }
            *o += 1; // nested flags
            let noref = read_signed_packed(buf, *o).ok_or(())?;
            *o = noref.next;
            if noref.value != -1 {
                if *o >= buf.len() {
                    return Err(());
                }
                *o += 1; // spawned
            }
            if *o >= buf.len() {
                return Err(());
            }
            *o += 1; // component
        }

        let object_id = read_signed_packed(buf, *o).ok_or(())?;
        *o = object_id.next;
        let _collection = read_u16_le(buf, o).ok_or(())?;
        let _skip = read_signed_packed(buf, *o).ok_or(())?;
        *o = _skip.next;
        let _owner = read_signed_packed(buf, *o).ok_or(())?;
        *o = _owner.next;

        if *o >= buf.len() {
            return Err(());
        }
        let transform_flags = buf[*o];
        *o += 1;
        if transform_flags & 1 != 0 {
            *o += 12; // pos
        }
        if transform_flags & 2 != 0 {
            // rotation: try 8 bytes (common)
            if *o + 8 <= buf.len() {
                *o += 8;
            }
        }
        if transform_flags & 4 != 0 {
            *o += 12; // scale
        }

        if flags & 0x02 != 0 {
            // sceneId u64
            *o += 8;
        } else {
            let prefab = read_signed_packed(buf, *o).ok_or(())?;
            *o = prefab.next;
        }

        let custom_len = read_i32_le(buf, o).ok_or(())?;
        if custom_len < 0 || *o + custom_len as usize > buf.len() {
            return Err(());
        }
        *o += custom_len as usize;

        let links_len = read_u16_le(buf, o).ok_or(())? as usize;
        if *o + links_len > buf.len() {
            return Err(());
        }
        let links_end = *o + links_len;
        self.parse_links(buf, o, links_end, object_id.value)?;
        *o = links_end;

        // sync remainder — if reliable outer length was used we may not be here;
        // consume sync len when present.
        if *o + 4 <= buf.len() {
            if let Some(sync_len) = read_i32_le(buf, o) {
                if sync_len >= 0 && *o + sync_len as usize <= buf.len() {
                    *o += sync_len as usize;
                }
            }
        }
        Ok(())
    }

    fn parse_links(
        &mut self,
        buf: &[u8],
        o: &mut usize,
        end: usize,
        object_id: i32,
    ) -> Result<(), ()> {
        while *o + 3 <= end {
            let component_index = buf[*o];
            *o += 1;
            let count = read_u16_le(buf, o).ok_or(())? as usize;
            for _ in 0..count {
                if *o + 6 > end {
                    return Ok(());
                }
                let link_id = read_u16_le(buf, o).ok_or(())?;
                let rpc_hash = read_u16_le(buf, o).ok_or(())?;
                let packet_kind = read_u16_le(buf, o).ok_or(())?;
                if link_id >= STARTING_RPC_LINK_ID {
                    self.links.insert(
                        link_id,
                        RpcLinkReg {
                            object_id,
                            component_index,
                            rpc_hash,
                            packet_kind,
                        },
                    );
                }
            }
        }
        Ok(())
    }
}
