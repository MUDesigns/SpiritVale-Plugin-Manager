//! Embedded rpc-map lookup (C# BuiltinRpcMap / FishNetRpcMap).

use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct RpcParameter {
    pub name: Option<String>,
    pub type_name: Option<String>,
    pub codec: Option<String>,
    #[serde(default)]
    pub fields: Option<Vec<RpcParameter>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcDef {
    pub wire_hash: i32,
    pub packet_kind: String,
    pub method_name: String,
    #[serde(default)]
    pub behaviour_type: Option<String>,
    #[serde(default)]
    pub parameters: Option<Vec<RpcParameter>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BehaviourDef {
    pub type_name: String,
    pub rpcs: Vec<RpcDef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcMap {
    #[serde(default)]
    #[allow(dead_code)]
    pub build_fingerprint: String,
    pub behaviours: Vec<BehaviourDef>,
}

static MAP: OnceLock<RpcMap> = OnceLock::new();

pub fn load() -> &'static RpcMap {
    MAP.get_or_init(|| {
        let embedded = include_str!("../../resources/rpc-map.json");
        serde_json::from_str(embedded).unwrap_or_else(|e| {
            eprintln!("[SpiritVale] rpc-map.json parse failed: {e}");
            RpcMap {
                build_fingerprint: "missing".into(),
                behaviours: Vec::new(),
            }
        })
    })
}

impl RpcMap {
    pub fn find_all(
        &self,
        behaviour_type: Option<&str>,
        packet_kind: &str,
        hash8: i32,
        hash16: Option<i32>,
    ) -> Vec<RpcDef> {
        let mut matches = Vec::new();
        let aliases = behaviour_aliases(behaviour_type);
        for behaviour in &self.behaviours {
            if let Some(want) = behaviour_type {
                let ok = behaviour.type_name == want
                    || aliases.iter().any(|a| behaviour.type_name == *a);
                if !ok {
                    continue;
                }
            }
            for rpc in &behaviour.rpcs {
                if rpc.packet_kind != packet_kind {
                    continue;
                }
                let hit = rpc.wire_hash == hash8
                    || hash16.is_some_and(|h| rpc.wire_hash == h);
                if hit {
                    let mut copy = rpc.clone();
                    copy.behaviour_type = Some(behaviour.type_name.clone());
                    matches.push(copy);
                }
            }
        }
        matches
    }

    pub fn infer_behaviour_type(
        &self,
        packet_kind: &str,
        hash8: i32,
        hash16: Option<i32>,
    ) -> Option<String> {
        let mut found: Option<String> = None;
        for behaviour in &self.behaviours {
            for rpc in &behaviour.rpcs {
                if rpc.packet_kind != packet_kind {
                    continue;
                }
                let hit = rpc.wire_hash == hash8
                    || hash16.is_some_and(|h| rpc.wire_hash == h);
                if !hit {
                    continue;
                }
                if let Some(prev) = &found {
                    if prev != &behaviour.type_name {
                        return None;
                    }
                } else {
                    found = Some(behaviour.type_name.clone());
                }
            }
        }
        found
    }

    /// Fingerprint of observers/target/reconcile hashes (excludes serverRpc).
    pub fn behaviour_fingerprint(rpcs: &[(i32, &str)]) -> String {
        let mut items: Vec<(i32, String)> = rpcs
            .iter()
            .map(|(h, k)| (*h, (*k).to_string()))
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        items
            .into_iter()
            .map(|(h, k)| format!("{k}:{h}"))
            .collect::<Vec<_>>()
            .join("|")
    }

    pub fn match_fingerprint(&self, fingerprint: &str) -> Option<&str> {
        let mut hit: Option<&str> = None;
        for behaviour in &self.behaviours {
            let pairs: Vec<(i32, &str)> = behaviour
                .rpcs
                .iter()
                .filter(|r| r.packet_kind != "serverRpc")
                .map(|r| (r.wire_hash, r.packet_kind.as_str()))
                .collect();
            if Self::behaviour_fingerprint(&pairs) == fingerprint {
                if hit.is_some() && hit != Some(behaviour.type_name.as_str()) {
                    return None;
                }
                hit = Some(behaviour.type_name.as_str());
            }
        }
        hit
    }
}

/// PlayerController / MonsterController inherit BaseUnitController traverse RPCs.
fn behaviour_aliases(behaviour_type: Option<&str>) -> &'static [&'static str] {
    match behaviour_type {
        Some("PlayerController") | Some("MonsterController") => &["BaseUnitController"],
        _ => &[],
    }
}
