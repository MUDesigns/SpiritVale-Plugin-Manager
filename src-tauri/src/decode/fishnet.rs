//! FishNet session: tick + bundled messages (C# FishNetSessionDecoder).

use super::litenet::LiteNetLeaf;
use super::message::{self, ConnectionState};
use super::packet::DecodedPacket;
use super::rpc_map;
use super::wire::read_u32_le;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

const RETRANSMIT_WINDOW: Duration = Duration::from_secs(2);

pub struct FishNetSession {
    pub state: ConnectionState,
    seen_reliable: HashMap<(u8, u16), (u64, Instant)>,
}

impl Default for FishNetSession {
    fn default() -> Self {
        Self {
            state: ConnectionState::default(),
            seen_reliable: HashMap::new(),
        }
    }
}

impl FishNetSession {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn should_skip_retransmit(&mut self, leaf: &LiteNetLeaf) -> bool {
        let Some(sequence) = leaf.sequence else {
            return false;
        };
        if !leaf.reliable {
            return false;
        }
        let channel = leaf.channel.unwrap_or(0);
        let hash = hash_bytes(&leaf.payload);
        let now = Instant::now();
        self.seen_reliable
            .retain(|_, (_, seen_at)| now.saturating_duration_since(*seen_at) < RETRANSMIT_WINDOW);
        if let Some((prev_hash, seen_at)) = self.seen_reliable.get(&(channel, sequence)) {
            if *prev_hash == hash && now.saturating_duration_since(*seen_at) < RETRANSMIT_WINDOW {
                return true;
            }
        }
        self.seen_reliable
            .insert((channel, sequence), (hash, now));
        false
    }

    pub fn decode_leaf(&mut self, payload: &[u8], reliable: bool) -> Vec<DecodedPacket> {
        if payload.len() < 6 {
            return Vec::new();
        }
        let mut o = 0usize;
        let Some(tick) = read_u32_le(payload, &mut o) else {
            return Vec::new();
        };
        let map = rpc_map::load();
        let mut packets = Vec::new();
        while payload.len() - o >= 2 {
            let parsed = message::parse(payload, o, tick, &mut self.state, reliable, map);
            if parsed.packet.packet_name == super::packet::names::DISCONNECT {
                self.state.links.clear();
                self.state.components.clear();
            }
            let stop = parsed.stop;
            let end = parsed.end;
            packets.push(parsed.packet);
            if stop || end <= o {
                break;
            }
            o = end;
        }
        packets
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}
