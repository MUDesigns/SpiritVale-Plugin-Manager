pub mod codecs;
pub mod fishnet;
pub mod litenet;
pub mod wire;

pub use fishnet::{DecodedMsg, FishNetSession};
pub use litenet::decode_datagram;

/// Process one UDP payload through LiteNetLib → FishNet.
pub fn process_udp(session: &mut FishNetSession, udp_payload: &[u8]) -> Vec<DecodedMsg> {
    let mut out = Vec::new();
    for leaf in decode_datagram(udp_payload) {
        out.extend(session.decode_leaf(&leaf.payload, leaf.reliable));
    }
    out
}

pub fn looks_like_litenet(payload: &[u8]) -> bool {
    !payload.is_empty()
}

pub fn looks_like_fishnet_rpc(payload: &[u8]) -> bool {
    payload.len() >= 6
}
