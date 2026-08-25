pub mod archetypes;
pub mod codecs;
pub mod fishnet;
pub mod heuristics;
pub mod identity;
pub mod litenet;
pub mod map_learn;
pub mod message;
pub mod packet;
pub mod prefab;
pub mod rpc_map;
pub mod spawn;
pub mod wire;

pub use fishnet::FishNetSession;
pub use packet::{DecodedPacket, PacketDirection};

use heuristics::enrich_fields;
use litenet::decode_datagram;

/// Process one UDP payload through LiteNetLib → FishNet and enrich fields.
pub fn process_udp(session: &mut FishNetSession, udp_payload: &[u8]) -> Vec<DecodedPacket> {
    let mut out = Vec::new();
    for leaf in decode_datagram(udp_payload) {
        if session.should_skip_retransmit(&leaf) {
            continue;
        }
        for mut packet in session.decode_leaf(&leaf.payload, leaf.reliable) {
            enrich_fields(&mut packet);
            out.push(packet);
        }
    }
    out
}

pub fn looks_like_litenet(payload: &[u8]) -> bool {
    !payload.is_empty()
}

pub fn looks_like_fishnet_rpc(payload: &[u8]) -> bool {
    payload.len() >= 6
}
