//! Prefab component layouts (C# PrefabLayouts).

use std::collections::HashMap;

const PLAYER: &[(u8, &str)] = &[
    (0, "PlayerController"),
    (1, "MoveComponent"),
    (2, "HealthComponent"),
    (3, "CombatComponent"),
    (4, "SkillsComponent"),
    (5, "StatusComponent"),
    (6, "SummoningComponent"),
    (7, "PlayerSave"),
    (8, "FishNet.Component.Transforming.NetworkTransform"),
];

const MONSTER: &[(u8, &str)] = &[
    (0, "MonsterController"),
    (1, "FishNet.Component.Transforming.NetworkTransform"),
    (2, "MoveComponent"),
    (3, "HealthComponent"),
    (4, "CombatComponent"),
    (5, "SkillsComponent"),
    (6, "StatusComponent"),
    (7, "SummoningComponent"),
];

pub fn bind(collection_id: u16, prefab_id: i32, object_id: i32) -> Vec<(String, String)> {
    let Some(layout) = layout_for_prefab(collection_id, prefab_id) else {
        return Vec::new();
    };
    layout
        .iter()
        .map(|(index, ty)| (format!("{object_id}:{index}"), (*ty).to_string()))
        .collect()
}

pub fn recover_type(
    components: &HashMap<String, String>,
    object_id: i32,
    component_index: u8,
) -> Option<String> {
    let known = known_for(components, object_id);
    let layout = layout_from_known(&known)?;
    layout
        .iter()
        .find(|(index, _)| *index == component_index)
        .map(|(_, ty)| (*ty).to_string())
}

pub fn fill_siblings(components: &mut HashMap<String, String>, object_id: i32) {
    let known = known_for(components, object_id);
    let Some(layout) = layout_from_known(&known) else {
        return;
    };
    for (index, ty) in layout {
        components
            .entry(format!("{object_id}:{index}"))
            .or_insert_with(|| (*ty).to_string());
    }
}

fn known_for(components: &HashMap<String, String>, object_id: i32) -> HashMap<u8, String> {
    let prefix = format!("{object_id}:");
    let mut known = HashMap::new();
    for (key, type_name) in components {
        if let Some(rest) = key.strip_prefix(&prefix) {
            if let Ok(index) = rest.parse::<u8>() {
                known.insert(index, type_name.clone());
            }
        }
    }
    known
}

fn layout_for_prefab(collection_id: u16, prefab_id: i32) -> Option<&'static [(u8, &'static str)]> {
    if collection_id != 0 {
        return None;
    }
    match prefab_id {
        1 | 4 => Some(PLAYER),
        5 => Some(MONSTER),
        _ => None,
    }
}

fn layout_from_known(known: &HashMap<u8, String>) -> Option<&'static [(u8, &'static str)]> {
    for (index, ty) in known {
        match ty.as_str() {
            "PlayerController" | "PlayerSave" => return Some(PLAYER),
            "MonsterController" => return Some(MONSTER),
            "SkillsComponent" if *index == 4 => return Some(PLAYER),
            "SkillsComponent" if *index == 5 => return Some(MONSTER),
            "HealthComponent" if *index == 2 => return Some(PLAYER),
            "HealthComponent" if *index == 3 => return Some(MONSTER),
            "StatusComponent" if *index == 5 => return Some(PLAYER),
            "StatusComponent" if *index == 6 => return Some(MONSTER),
            _ => {}
        }
    }
    None
}
