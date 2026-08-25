//! Decoded FishNet packet + packet-name table (C# FishNetTypes).

use serde_json::Value;
use std::collections::HashMap;

pub const STARTING_RPC_LINK_ID: u16 = 22;

pub mod names {
    pub const AUTHENTICATED: &str = "authenticated";
    pub const SPLIT: &str = "split";
    pub const OBJECT_SPAWN: &str = "objectSpawn";
    pub const OBJECT_DESPAWN: &str = "objectDespawn";
    pub const PREDICTED_SPAWN_RESULT: &str = "predictedSpawnResult";
    pub const SYNC_TYPE: &str = "syncType";
    pub const SERVER_RPC: &str = "serverRpc";
    pub const OBSERVERS_RPC: &str = "observersRpc";
    pub const TARGET_RPC: &str = "targetRpc";
    pub const OWNERSHIP_CHANGE: &str = "ownershipChange";
    pub const BROADCAST: &str = "broadcast";
    pub const PING_PONG: &str = "pingPong";
    pub const REPLICATE: &str = "replicate";
    pub const RECONCILE: &str = "reconcile";
    pub const DISCONNECT: &str = "disconnect";
    pub const TIMING_UPDATE: &str = "timingUpdate";
    pub const STATE_UPDATE: &str = "stateUpdate";
    pub const VERSION: &str = "version";
    pub const RPC_LINK: &str = "rpcLink";
    pub const UNKNOWN: &str = "unknown";
}

pub fn classify(packet_id: u16) -> &'static str {
    match packet_id {
        0 => "unset",
        1 => names::AUTHENTICATED,
        2 => names::SPLIT,
        3 => names::OBJECT_SPAWN,
        4 => names::OBJECT_DESPAWN,
        5 => names::PREDICTED_SPAWN_RESULT,
        7 => names::SYNC_TYPE,
        8 => names::SERVER_RPC,
        9 => names::OBSERVERS_RPC,
        10 => names::TARGET_RPC,
        11 => names::OWNERSHIP_CHANGE,
        12 => names::BROADCAST,
        13 => "bulkSpawnOrDespawn",
        14 => names::PING_PONG,
        15 => names::REPLICATE,
        16 => names::RECONCILE,
        17 => names::DISCONNECT,
        18 => names::TIMING_UPDATE,
        20 => names::STATE_UPDATE,
        21 => names::VERSION,
        id if id >= STARTING_RPC_LINK_ID => names::RPC_LINK,
        _ => names::UNKNOWN,
    }
}

pub fn is_fixed_rpc(name: &str) -> bool {
    matches!(
        name,
        names::SERVER_RPC | names::OBSERVERS_RPC | names::TARGET_RPC
    )
}

pub fn linked_packet_name(kind: u16) -> Option<&'static str> {
    match kind {
        9 => Some(names::OBSERVERS_RPC),
        10 => Some(names::TARGET_RPC),
        16 => Some(names::RECONCILE),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct RpcLinkReg {
    pub object_id: i32,
    pub component_index: u8,
    pub rpc_hash: u16,
    pub packet_name: String,
    pub network_behaviour_type: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PacketDirection {
    #[default]
    Unknown,
    Inbound,
    Outbound,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedPacket {
    pub tick: u32,
    pub packet_id: u16,
    pub packet_name: String,
    pub raw: Vec<u8>,
    pub payload: Vec<u8>,
    pub object_id: Option<i32>,
    pub network_behaviour_index: Option<u8>,
    pub network_behaviour_type: Option<String>,
    pub rpc_hash: Option<i32>,
    pub rpc_name: Option<String>,
    pub sync_name: Option<String>,
    pub sync_index: Option<i32>,
    pub sync_payload: Option<Vec<u8>>,
    pub broadcast_name: Option<String>,
    pub owner_connection_id: Option<i32>,
    pub link_id: Option<u16>,
    pub link_resolved: Option<bool>,
    pub spawn_prefab_id: Option<i32>,
    pub direction: PacketDirection,
    pub fields: HashMap<String, Value>,
}

impl DecodedPacket {
    pub fn field_str(&self, key: &str) -> Option<String> {
        self.fields.get(key).and_then(|v| match v {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            other => other.as_str().map(|s| s.to_string()),
        })
    }

    pub fn field_i32(&self, keys: &[&str]) -> Option<i32> {
        for key in keys {
            if let Some(v) = self.fields.get(*key) {
                if let Some(n) = v.as_i64() {
                    return Some(n as i32);
                }
                if let Some(s) = v.as_str() {
                    if let Ok(n) = s.parse::<i32>() {
                        return Some(n);
                    }
                }
            }
        }
        None
    }

    pub fn field_bool(&self, key: &str) -> Option<bool> {
        self.fields.get(key).and_then(|v| v.as_bool())
    }

    pub fn field_f64(&self, keys: &[&str]) -> Option<f64> {
        for key in keys {
            if let Some(v) = self.fields.get(*key) {
                if let Some(n) = v.as_f64() {
                    return Some(n);
                }
                if let Some(n) = v.as_i64() {
                    return Some(n as f64);
                }
                if let Some(s) = v.as_str() {
                    if let Ok(n) = s.parse::<f64>() {
                        return Some(n);
                    }
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone)]
pub struct ParsedMessage {
    pub packet: DecodedPacket,
    pub end: usize,
    pub stop: bool,
}
