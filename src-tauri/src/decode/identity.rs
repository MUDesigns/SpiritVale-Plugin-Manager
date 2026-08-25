//! CharacterData / VisualData identity (C# ActorIdentityCodec + CharacterMetaCodec).

use super::archetypes;
use super::wire::{has_control_chars, read_signed_packed};

#[derive(Debug, Clone)]
pub struct Identity {
    pub display_name: String,
    pub uid: Option<String>,
    pub archetype: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct CharacterMeta {
    pub display_name: String,
    pub uid: Option<String>,
    pub archetype_id: Option<i32>,
    pub class_name: Option<String>,
    pub level: Option<i32>,
    pub job_level: Option<i32>,
    /// CharacterStateData.MapId when present (e.g. `Moonlight_Forest`).
    pub map_id: Option<String>,
}

fn looks_like_guid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    let hex = |c: u8| c.is_ascii_hexdigit();
    let dash = |i: usize| b[i] == b'-';
    b.iter().enumerate().all(|(i, c)| match i {
        8 | 13 | 18 | 23 => dash(i),
        _ => hex(*c),
    })
}

pub fn is_guid_like(s: &str) -> bool {
    looks_like_guid(s)
}

fn read_string_capped(buf: &[u8], offset: &mut usize, max_len: i32) -> Option<String> {
    let length = read_signed_packed(buf, *offset)?;
    if length.value < 0 || length.value > max_len {
        return None;
    }
    let n = length.value as usize;
    if length.next + n > buf.len() {
        return None;
    }
    let s = String::from_utf8_lossy(&buf[length.next..length.next + n]).into_owned();
    if has_control_chars(&s) {
        return None;
    }
    *offset = length.next + n;
    Some(s)
}

pub fn try_decode_character_data(payload: &[u8]) -> Option<Identity> {
    for skip_enum in [true, false] {
        let mut offset = 0usize;
        if skip_enum {
            let packed = match read_signed_packed(payload, offset) {
                Some(p) => p,
                None => continue,
            };
            offset = packed.next;
        }
        let Some(_lead) = read_string_capped(payload, &mut offset, 80) else {
            continue;
        };
        let Some(uid) = read_string_capped(payload, &mut offset, 80) else {
            continue;
        };
        if !looks_like_guid(&uid) {
            continue;
        }
        let Some(_account) = read_string_capped(payload, &mut offset, 80) else {
            continue;
        };
        let Some(skip) = read_signed_packed(payload, offset) else {
            continue;
        };
        offset = skip.next;
        let Some(guild_id) = read_string_capped(payload, &mut offset, 80) else {
            continue;
        };
        if !guild_id.is_empty() && !looks_like_guid(&guild_id) {
            continue;
        }
        let Some(_role) = read_string_capped(payload, &mut offset, 80) else {
            continue;
        };
        let Some(name) = read_string_capped(payload, &mut offset, 64) else {
            continue;
        };
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return Some(Identity {
                display_name: trimmed.to_string(),
                uid: Some(uid),
                archetype: None,
            });
        }
    }
    None
}

struct CharReader<'a> {
    buf: &'a [u8],
    offset: usize,
}

impl<'a> CharReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, offset: 0 }
    }
    fn boolean(&mut self) -> Option<bool> {
        if self.offset >= self.buf.len() {
            return None;
        }
        let b = self.buf[self.offset];
        self.offset += 1;
        Some(b == 1)
    }
    fn object_present(&mut self) -> Option<bool> {
        Some(!self.boolean()?)
    }
    fn packed(&mut self) -> Option<i32> {
        let p = read_signed_packed(self.buf, self.offset)?;
        self.offset = p.next;
        Some(p.value)
    }
    fn string(&mut self, max_len: i32) -> Option<Option<String>> {
        let length = read_signed_packed(self.buf, self.offset)?;
        self.offset = length.next;
        if length.value == -1 {
            return Some(None);
        }
        if length.value < 0 || length.value > max_len {
            return None;
        }
        let n = length.value as usize;
        if self.offset + n > self.buf.len() {
            return None;
        }
        let s = String::from_utf8_lossy(&self.buf[self.offset..self.offset + n]).into_owned();
        self.offset += n;
        Some(Some(s))
    }
    fn list<T, F: FnMut(&mut Self) -> Option<T>>(&mut self, mut read: F) -> Option<Vec<T>> {
        let length = self.packed()?;
        if length == -1 {
            return Some(Vec::new());
        }
        if length < 0 || length > 100_000 {
            return None;
        }
        let mut arr = Vec::with_capacity(length as usize);
        for _ in 0..length {
            arr.push(read(self)?);
        }
        Some(arr)
    }
    fn booleans(&mut self) -> Option<()> {
        self.list(|r| r.boolean())?;
        Some(())
    }
    fn float(&mut self) -> Option<()> {
        if self.offset + 4 > self.buf.len() {
            return None;
        }
        self.offset += 4;
        Some(())
    }
}

pub fn try_decode_character_meta(payload: &[u8]) -> Option<CharacterMeta> {
    for skip_enum in [true, false] {
        let mut r = CharReader::new(payload);
        if skip_enum && r.packed().is_none() {
            continue;
        }
        if r.object_present().is_none() {
            continue;
        }
        let uid = match r.string(80) {
            Some(v) => v,
            None => continue,
        };
        let _ = r.string(80);
        if r.packed().is_none() {
            continue;
        }
        let _ = r.string(80);
        let _ = r.string(80);
        let Some(Some(name)) = r.string(64) else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        if r.object_present().is_none() {
            continue;
        }
        let mut ok = true;
        for _ in 0..10 {
            if r.packed().is_none() {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        if r.object_present().is_none() || r.booleans().is_none() {
            continue;
        }
        if r
            .list(|rr| {
                rr.object_present()?;
                rr.packed()?;
                rr.string(256)?;
                rr.packed()?;
                rr.boolean()?;
                Some(0)
            })
            .is_none()
        {
            continue;
        }
        let _ = r.string(256);
        let _ = r.string(256);
        let _ = r.string(256);
        let Some(archetype_ids) = r.list(|rr| rr.packed()) else {
            continue;
        };
        let Some(level) = r.packed() else {
            continue;
        };
        let _ = r.packed(); // Exp
        let job_level = r.packed().unwrap_or(0);
        let map_id = read_state_map_id(&mut r);
        let arch_id = archetype_ids.last().copied();
        let class_name = archetypes::get_name(arch_id).map(|s| s.to_string());
        return Some(CharacterMeta {
            display_name: name.to_string(),
            uid,
            archetype_id: arch_id,
            class_name,
            level: if level > 0 { Some(level) } else { None },
            job_level: if job_level > 0 { Some(job_level) } else { None },
            map_id,
        });
    }
    None
}

/// Read CharacterStateData.MapId after JobExp in a CharacterData DTO reader.
fn read_state_map_id(r: &mut CharReader<'_>) -> Option<String> {
    let _ = r.packed(); // JobExp
    if r.object_present()? != true {
        return None;
    }
    r.float()?;
    r.float()?;
    let mid = r.string(256)??;
    let trimmed = mid.trim();
    if let Some(label) = resolve_map_label(trimmed) {
        return Some(label);
    }
    // Keep the raw wire title even if it is not in our allowlist yet.
    if looks_like_map_title(trimmed) {
        return Some(trimmed.to_string());
    }
    None
}

/// Best-effort State.MapId when full CharacterMeta alignment fails.
pub fn try_decode_character_state_map_id(payload: &[u8]) -> Option<String> {
    if let Some(meta) = try_decode_character_meta(payload) {
        if let Some(map) = meta.map_id {
            return Some(map);
        }
    }
    // Walk CharacterData like the capture-tools decoder and pull State.MapId only.
    walk_character_state_map_id(payload, true).or_else(|| walk_character_state_map_id(payload, false))
}

fn walk_character_state_map_id(payload: &[u8], skip_enum: bool) -> Option<String> {
    let mut r = CharReader::new(payload);
    if skip_enum {
        r.packed()?;
    }
    r.object_present()?;
    r.string(80)?; // UID
    r.string(80)?; // Account
    r.packed()?;
    r.string(80)?;
    r.string(80)?;
    let Some(Some(name)) = r.string(64) else {
        return None;
    };
    if name.trim().is_empty() {
        return None;
    }
    r.object_present()?; // Appearance
    for _ in 0..10 {
        r.packed()?;
    }
    r.object_present()?; // EquipAppearance
    r.booleans()?;
    r.list(|rr| {
        rr.object_present()?;
        rr.packed()?;
        rr.string(256)?;
        rr.packed()?;
        rr.boolean()?;
        Some(0)
    })?;
    let _ = r.string(256);
    let _ = r.string(256);
    let _ = r.string(256);
    r.list(|rr| rr.packed())?; // Archetypes
    r.packed()?; // Level
    r.packed()?; // Exp
    r.packed()?; // JobLevel
    r.packed()?; // JobExp
    if r.object_present()? != true {
        return None;
    }
    r.float()?;
    r.float()?;
    let mid = r.string(256)??;
    let trimmed = mid.trim();
    if trimmed.is_empty() {
        return None;
    }
    resolve_map_label(trimmed).or_else(|| {
        if looks_like_map_title(trimmed) {
            Some(trimmed.to_string())
        } else {
            None
        }
    })
}

/// True when `name` matches a current-build MapConfig.Name (case-insensitive).
#[allow(dead_code)]
pub fn is_known_map_config_name(name: &str) -> bool {
    canonical_map_config_name(name).is_some()
}

/// Canonical MapConfig.Name for a known map, if any (exact / fuzzy, no aliases).
pub fn canonical_map_config_name(name: &str) -> Option<&'static str> {
    exact_known_map(name).or_else(|| fuzzy_known_map(name))
}

/// Resolve a wire MapId / title to a display label.
/// Accepts spaced names, underscored ids, aliases, and (for structured State.MapId)
/// plausible free-form titles.
pub fn resolve_map_label(raw: &str) -> Option<String> {
    resolve_known_map_label(raw).or_else(|| {
        let human = humanize_map_id(raw.trim());
        if looks_like_map_title(&human) {
            Some(human)
        } else {
            None
        }
    })
}

/// Only known MapConfig titles / aliases — safe for payload-wide scans.
pub fn resolve_known_map_label(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.len() < 2 || t.len() > 64 || has_control_chars(t) || looks_like_guid(t) {
        return None;
    }
    if t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if let Some(c) = exact_known_map(t) {
        return Some(c.to_string());
    }
    let human = humanize_map_id(t);
    if let Some(c) = exact_known_map(&human) {
        return Some(c.to_string());
    }
    if let Some(c) = fuzzy_known_map(t).or_else(|| fuzzy_known_map(&human)) {
        return Some(c.to_string());
    }
    if let Some(alias) = alias_to_known(t).or_else(|| alias_to_known(&human)) {
        return Some(alias.to_string());
    }
    None
}

fn exact_known_map(name: &str) -> Option<&'static str> {
    KNOWN_MAP_CONFIG_NAMES
        .iter()
        .find(|n| n.eq_ignore_ascii_case(name.trim()))
        .copied()
}

fn normalize_map_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn fuzzy_known_map(name: &str) -> Option<&'static str> {
    let key = normalize_map_key(name);
    if key.len() < 3 {
        return None;
    }
    KNOWN_MAP_CONFIG_NAMES
        .iter()
        .find(|n| normalize_map_key(n) == key)
        .copied()
}

fn alias_to_known(name: &str) -> Option<&'static str> {
    let key = normalize_map_key(name);
    for (alias, canonical) in MAP_NAME_ALIASES {
        if normalize_map_key(alias) == key {
            return Some(*canonical);
        }
    }
    None
}

fn looks_like_map_title(s: &str) -> bool {
    let t = s.trim();
    if t.len() < 3 || t.len() > 64 {
        return false;
    }
    if !t
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '\'' | '-' | '_' | '.'))
    {
        return false;
    }
    // Prefer multi-word titles or CamelCase tokens over single junk words.
    t.contains(' ')
        || t.contains('_')
        || (t.chars().any(|c| c.is_ascii_uppercase()) && t.chars().any(|c| c.is_ascii_lowercase()))
}

/// Numeric FishNet mapId → display name.
///
/// Disabled: MapManager.Maps index order drifts between builds; the capture-tools
/// catalog no longer matches live (e.g. id 24 ≠ Goblin Cave 2). Prefer CharacterState.MapId.
#[allow(dead_code)]
pub fn resolve_bundled_map_name(_map_id: i32) -> Option<&'static str> {
    None
}

/// Older / alternate titles → current MapConfig.Name.
const MAP_NAME_ALIASES: &[(&str, &str)] = &[
    ("Abyss Castle Crypt", "Castle Crypt"),
    ("Abyss Castle Dungeon", "Castle Dungeon"),
    ("Abyss Castle Keep", "Castle Keep"),
    ("Abyss Castle Library", "Castle Library"),
    ("Dark Fortress Lv1", "Dark Fortress 1"),
    ("Dark Fortress Lv2", "Dark Fortress 2"),
    ("Windy Desert", "Desert Field 1"),
    ("Windy Desert North", "Desert Field 2"),
    ("Windy Desert South", "Desert Field 3"),
    ("The Forge", "Forge"),
    ("Goblin Field", "Goblin Field 1"),
    ("Crystal Cave", "Ice Cave"),
    ("Starfall Tundra", "Ice Field"),
    ("Stormreef Isle", "Island Dungeon"),
    ("Forest Labyrinth", "Labyrinth 1"),
    ("Lake Field", "Lake Field 1"),
    ("Wayfarer's Landing", "Port Town"),
    ("Sanctum of Light", "Sanctum Inner"),
    ("Nevaris Sewers", "Sewers"),
    ("Sunken Depths", "Sunken Depths 1"),
    ("Forgotten Depths 1", "Dungeon Outside"),
    ("Forgotten Depths 2", "Dungeon Boss"),
    ("The Echoing Spire", "Eternal Tower"),
    ("Fairy Glen", "Enchanted Forest"),
    ("Turtle Nexus", "Cyber City"),
    ("Underground Cavern", "Poison Cave"),
];

/// Current-build MapConfig.Name values (from game config dump).
const KNOWN_MAP_CONFIG_NAMES: &[&str] = &[
    "Ancient Ruins",
    "Bunny Woods",
    "Castle Crypt",
    "Castle Dungeon",
    "Castle Keep",
    "Castle Library",
    "Cyber City",
    "Dark Forest",
    "Dark Fortress 1",
    "Dark Fortress 2",
    "Demon's Maw",
    "Desert Field 1",
    "Desert Field 2",
    "Desert Field 3",
    "Dungeon Boss",
    "Dungeon Outside",
    "Enchanted Forest",
    "Eternal Tower",
    "Eternal Tower Boss",
    "Eternal Tower Entrance",
    "Festering Woods 1",
    "Festering Woods 2",
    "Forest Field 1",
    "Forest Field 2",
    "Forge",
    "Goblin Cave 1",
    "Goblin Cave 2",
    "Goblin Field 1",
    "Goblin Village",
    "Goblin Warcamp",
    "Ice Cave",
    "Ice Field",
    "Island Dungeon",
    "Labyrinth 1",
    "Labyrinth 2",
    "Labyrinth 3",
    "Labyrinth 4",
    "Lake Field 1",
    "Mystic Lake 1",
    "Mystic Lake 2",
    "Nevaris",
    "Night Garden",
    "Poison Cave",
    "Port Town",
    "Pvp Arena",
    "Pvp Skirmish",
    "Sanctum Inner",
    "Sanctum Throne",
    "Sewers",
    "Sunken Depths 1",
    "Sunken Depths 2",
    "Sunny Meadows 1",
    "Sunny Meadows 2",
    "Swamp",
    "Swamp Wilderness",
    "Treant Trail",
    "Worm Nest",
];

/// Scan length-prefixed UTF-8 strings for a known MapConfig.Name title.
/// Prefers the first hit (CharacterState.MapId appears before WaypointsUnlocked).
pub fn find_known_map_in_payload(payload: &[u8]) -> Option<String> {
    let mut i = 0usize;
    while i + 2 < payload.len() {
        let Some(len) = read_signed_packed(payload, i) else {
            i += 1;
            continue;
        };
        if !(3..=64).contains(&len.value) {
            i += 1;
            continue;
        }
        let n = len.value as usize;
        if len.next + n > payload.len() {
            i += 1;
            continue;
        }
        let s = std::str::from_utf8(&payload[len.next..len.next + n]).unwrap_or("");
        if let Some(label) = resolve_known_map_label(s) {
            return Some(label);
        }
        i = len.next;
    }
    None
}

/// Turn wire map ids like `Moonlight_Forest` into a display label.
/// Already-human titles ("Bunny Woods") pass through with light cleanup.
pub fn humanize_map_id(id: &str) -> String {
    let trimmed = id.trim();
    if trimmed.contains(' ') && !trimmed.contains('_') {
        return trimmed.to_string();
    }
    let mut out = String::with_capacity(id.len() + 8);
    let mut prev_lower = false;
    let mut prev_break = true;
    for c in trimmed.chars() {
        if c == '_' || c == '-' || c == '.' {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            prev_lower = false;
            prev_break = true;
            continue;
        }
        if c.is_uppercase() && prev_lower && !out.is_empty() {
            out.push(' ');
        }
        if prev_break {
            for ch in c.to_uppercase() {
                out.push(ch);
            }
        } else {
            out.push(c);
        }
        prev_lower = c.is_lowercase();
        prev_break = false;
    }
    out.trim().to_string()
}

fn try_read_visual_name_at(payload: &[u8], offset: usize) -> Option<Identity> {
    let length = read_signed_packed(payload, offset)?;
    if !(1..=128).contains(&length.value) {
        return None;
    }
    let n = length.value as usize;
    if length.next + n > payload.len() {
        return None;
    }
    let name = String::from_utf8_lossy(&payload[length.next..length.next + n]).into_owned();
    if name.trim().is_empty() || has_control_chars(&name) {
        return None;
    }
    let archetype = read_signed_packed(payload, length.next + n)?;
    if !(0..=1000).contains(&archetype.value) {
        return None;
    }
    Some(Identity {
        display_name: name.trim().to_string(),
        uid: None,
        archetype: Some(archetype.value),
    })
}

pub fn try_decode_visual_data(sync_payload: &[u8]) -> Option<Identity> {
    if sync_payload.len() < 2 {
        return None;
    }
    if sync_payload[0] == 5 {
        if let Some(at) = try_read_visual_name_at(sync_payload, 1) {
            return Some(at);
        }
    }
    try_scan_spawn_identity(sync_payload)
}

pub fn try_scan_spawn_identity(payload: &[u8]) -> Option<Identity> {
    let mut matches: Vec<Identity> = Vec::new();
    for i in 0..payload.len().saturating_sub(2) {
        if payload[i] != 5 {
            continue;
        }
        if let Some(identity) = try_read_visual_name_at(payload, i + 1) {
            let key = format!("{}|{:?}", identity.display_name, identity.archetype);
            if !matches
                .iter()
                .any(|m| format!("{}|{:?}", m.display_name, m.archetype) == key)
            {
                matches.push(identity);
            }
        }
    }
    if matches.len() == 1 {
        matches.pop()
    } else {
        None
    }
}

pub fn try_scan_loose_display_name(payload: &[u8]) -> Option<String> {
    let mut strings = Vec::new();
    for i in 0..payload.len().saturating_sub(2) {
        let Some(length) = read_signed_packed(payload, i) else {
            continue;
        };
        if !(2..=48).contains(&length.value) {
            continue;
        }
        let n = length.value as usize;
        if length.next + n > payload.len() {
            continue;
        }
        let s = String::from_utf8_lossy(&payload[length.next..length.next + n]).into_owned();
        if has_control_chars(&s) || s.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        strings.push(s);
    }
    if let Some(guid_idx) = strings.iter().position(|s| looks_like_guid(s)) {
        for s in strings.iter().skip(guid_idx + 1) {
            if looks_like_guid(s) {
                continue;
            }
            if (2..=24).contains(&s.len()) && s.chars().any(|c| c.is_alphabetic()) {
                return Some(s.clone());
            }
        }
    }
    strings.into_iter().find(|s| {
        !looks_like_guid(s)
            && (3..=20).contains(&s.len())
            && s.chars().any(|c| c.is_alphabetic())
            && s.chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == ' ')
    })
}

#[allow(dead_code)]
pub fn extract_printable_strings(payload: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    for i in 0..payload.len().saturating_sub(2) {
        let Some(len) = read_signed_packed(payload, i) else {
            continue;
        };
        if !(2..=32).contains(&len.value) {
            continue;
        }
        let n = len.value as usize;
        if len.next + n > payload.len() {
            continue;
        }
        let slice = &payload[len.next..len.next + n];
        if !slice
            .iter()
            .all(|b| *b >= 0x20 && *b < 0x7f)
        {
            continue;
        }
        let letters = slice.iter().filter(|b| (**b as char).is_ascii_alphabetic()).count();
        if letters < 2 {
            continue;
        }
        let s = String::from_utf8_lossy(slice).into_owned();
        if !found.iter().any(|e| e == &s) {
            found.push(s);
        }
        if found.len() >= 4 {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(out: &mut Vec<u8>, value: i32) {
        let mut v = ((value as i64) << 1) ^ ((value as i64) >> 63);
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
                out.push(b);
            } else {
                out.push(b);
                break;
            }
        }
    }
    fn string(out: &mut Vec<u8>, s: &str) {
        packed(out, s.len() as i32);
        out.extend_from_slice(s.as_bytes());
    }
    fn boolb(out: &mut Vec<u8>, v: bool) {
        out.push(if v { 1 } else { 0 });
    }
    fn float(out: &mut Vec<u8>, v: f32) {
        out.extend_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn character_meta_reads_spaced_map_id() {
        let mut out = Vec::new();
        boolb(&mut out, false);
        string(&mut out, "example-character-id");
        string(&mut out, "example-account");
        packed(&mut out, 7);
        string(&mut out, "");
        string(&mut out, "");
        string(&mut out, "Example Hero");
        boolb(&mut out, false);
        for i in 0..10 {
            packed(&mut out, i);
        }
        boolb(&mut out, false);
        packed(&mut out, 0); // booleans
        packed(&mut out, 0); // cosmetics
        string(&mut out, "Trailblazer");
        string(&mut out, "");
        string(&mut out, "");
        packed(&mut out, 2);
        packed(&mut out, 0);
        packed(&mut out, 12);
        packed(&mut out, 42);
        packed(&mut out, 12345);
        packed(&mut out, 18);
        packed(&mut out, 678);
        boolb(&mut out, false); // State present
        float(&mut out, 1.0);
        float(&mut out, 1.0);
        string(&mut out, "Bunny Woods");

        let meta = try_decode_character_meta(&out).expect("meta");
        assert_eq!(meta.display_name, "Example Hero");
        assert_eq!(meta.level, Some(42));
        assert_eq!(meta.map_id.as_deref(), Some("Bunny Woods"));
        assert_eq!(
            find_known_map_in_payload(&out).as_deref(),
            Some("Bunny Woods")
        );
        assert_eq!(resolve_bundled_map_name(1), None);
        assert_eq!(resolve_bundled_map_name(24), None);
        assert!(is_known_map_config_name("Nevaris"));
        assert!(is_known_map_config_name("Sunny Meadows 2"));
        assert!(!is_known_map_config_name("Abyss Castle Dungeon"));
        assert_eq!(
            resolve_map_label("Abyss Castle Dungeon").as_deref(),
            Some("Castle Dungeon")
        );
        assert_eq!(resolve_map_label("Bunny_Woods").as_deref(), Some("Bunny Woods"));
    }
}
