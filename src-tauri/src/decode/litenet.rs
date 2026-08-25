//! LiteNetLib 1.x datagram → leaf payloads for FishNet.

#[derive(Debug, Clone)]
pub struct LiteNetLeaf {
    pub reliable: bool,
    pub payload: Vec<u8>,
    pub sequence: Option<u16>,
    pub channel: Option<u8>,
}

const PROPERTY_MASK: u8 = 0x1f;
const FRAGMENTED_MASK: u8 = 0x80;
const MERGED: u8 = 12;

pub fn decode_datagram(data: &[u8]) -> Vec<LiteNetLeaf> {
    let mut out = Vec::new();
    if data.is_empty() {
        return out;
    }
    decode_packet(data, 0, &mut out);
    out
}

fn decode_packet(bytes: &[u8], depth: u32, out: &mut Vec<LiteNetLeaf>) {
    if bytes.is_empty() || depth > 32 {
        return;
    }
    let first = bytes[0];
    let property = first & PROPERTY_MASK;
    if property == MERGED {
        decode_merged(bytes, depth, out);
        return;
    }
    match property {
        0 => {
            out.push(LiteNetLeaf {
                reliable: false,
                payload: bytes[1..].to_vec(),
                sequence: None,
                channel: None,
            });
        }
        1 => {
            let fragmented = first & FRAGMENTED_MASK != 0;
            let header = if fragmented { 10 } else { 4 };
            if bytes.len() < header {
                return;
            }
            out.push(LiteNetLeaf {
                reliable: true,
                payload: bytes[header..].to_vec(),
                sequence: Some(u16::from_le_bytes([bytes[1], bytes[2]])),
                channel: Some(bytes[3]),
            });
        }
        _ => {}
    }
}

fn decode_merged(bytes: &[u8], depth: u32, out: &mut Vec<LiteNetLeaf>) {
    let mut offset = 1usize;
    while offset + 2 <= bytes.len() {
        let child_len = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as usize;
        offset += 2;
        if child_len == 0 || offset + child_len > bytes.len() {
            break;
        }
        decode_packet(&bytes[offset..offset + child_len], depth + 1, out);
        offset += child_len;
    }
}
