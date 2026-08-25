//! Class / archetype names and class-icon stems (C# ArchetypeNames).

pub fn get_name(archetype_id: Option<i32>) -> Option<&'static str> {
    match archetype_id? {
        -1 => Some("Novice"),
        0 => Some("Warrior"),
        1 => Some("Mage"),
        2 => Some("Rogue"),
        3 => Some("Knight"),
        4 => Some("Summoner"),
        5 => Some("Acolyte"),
        6 => Some("Scout"),
        10 => Some("Paladin"),
        11 => Some("Dragon Knight"),
        12 => Some("Berserker"),
        13 => Some("Revenant"),
        14 => Some("Priest"),
        15 => Some("Monk"),
        16 => Some("Wizard"),
        17 => Some("Chronomancer"),
        18 => Some("Druid"),
        19 => Some("Warlock"),
        20 => Some("Assassin"),
        21 => Some("Shinobi"),
        22 => Some("Gunslinger"),
        23 => Some("Ranger"),
        24 => Some("Jester"),
        25 => Some("Nightshade"),
        26 => Some("Necromancer"),
        27 => Some("Spellblade"),
        28 => Some("Blade Master"),
        29 => Some("Mechanist"),
        30 => Some("Alchemist"),
        31 => Some("Weaver"),
        _ => None,
    }
}

pub fn class_icon_stems(archetype_id: Option<i32>) -> Vec<String> {
    let Some(id) = archetype_id else {
        return Vec::new();
    };
    let mut list: Vec<String> = preferred_stems(id)
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    if let Some(name) = get_name(Some(id)) {
        let compact = name.replace(' ', "").to_ascii_lowercase();
        let dashed = name.replace(' ', "-").to_ascii_lowercase();
        for stem in [
            format!("class-{dashed}"),
            format!("class-{compact}"),
            format!("{compact}-2"),
            format!("class-{dashed}-2"),
            compact,
            dashed,
        ] {
            if !list
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&stem))
            {
                list.push(stem);
            }
        }
    }
    list
}

fn preferred_stems(id: i32) -> &'static [&'static str] {
    match id {
        0 => &["class-warrior"],
        1 => &["class-mage"],
        2 => &["class-rogue"],
        3 => &["class-knight"],
        4 => &["class-summoner"],
        5 => &["class-acolyte"],
        6 => &["class-scout"],
        10 => &["class-paladin-2", "class-paladin"],
        11 => &["dragonknight", "class-dragon-knight", "class-dragonknight"],
        12 => &["class-berserker-2", "class-berserker"],
        13 => &["revenant", "class-revenant"],
        14 => &["priest", "class-priest"],
        15 => &["monk", "class-monk"],
        16 => &["wizard", "class-wizard"],
        17 => &["chronomancer", "class-chronomancer"],
        18 => &["druid", "class-druid"],
        19 => &["warlock", "class-warlock"],
        20 => &["assassin", "class-assassin"],
        21 => &["shinobi", "class-shinobi"],
        22 => &["gunslinger", "class-gunslinger"],
        23 => &["ranger", "class-ranger"],
        24 => &["jester", "class-jester"],
        25 => &["assassin", "class-nightshade"],
        26 => &["necromancer", "class-necromancer"],
        27 => &["wizard", "class-spellblade"],
        28 => &["dragonknight", "class-blade-master", "blademaster"],
        29 => &["class-mechanist", "mechanist"],
        30 => &["class-alchemist", "alchemist"],
        31 => &["weaver", "class-weaver"],
        _ => &[],
    }
}
