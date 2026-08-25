//! Sprite catalog mirroring C# SpriteCatalog / ISpriteCatalog.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCatalogEntry {
    pub id: String,
    pub display_name: String,
    pub sprite_id: Option<String>,
    pub class_name: Option<String>,
    pub archetype_id: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillResolve {
    pub display_name: String,
    pub sprite_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusInfo {
    pub id: String,
    pub display_name: String,
    pub sprite_id: Option<String>,
    #[serde(default)]
    pub is_debuff: bool,
}

struct SpriteState {
    shipped_dir: PathBuf,
    stem_to_path: HashMap<String, PathBuf>,
    skills: Vec<SkillCatalogEntry>,
    skill_by_id: HashMap<String, SkillCatalogEntry>,
    status_by_id: HashMap<String, StatusInfo>,
}

static SPRITES: OnceLock<Mutex<SpriteState>> = OnceLock::new();

fn state() -> &'static Mutex<SpriteState> {
    SPRITES.get_or_init(|| {
        Mutex::new(SpriteState {
            shipped_dir: PathBuf::new(),
            stem_to_path: HashMap::new(),
            skills: Vec::new(),
            skill_by_id: HashMap::new(),
            status_by_id: HashMap::new(),
        })
    })
}

pub fn init(app: &AppHandle) {
    let resource = resource_sprites_dir(app);
    let shipped = if resource.is_dir() {
        resource
    } else {
        PathBuf::from(r"X:\projects\SpiritVale-Overlay\src\SpiritVale.Overlay.Host\Assets\Sprites")
    };
    let catalog_path = shipped
        .parent()
        .map(|p| p.join("skill-catalog.json"))
        .unwrap_or_else(|| shipped.join("skill-catalog.json"));
    let catalog_alt = app
        .path()
        .resource_dir()
        .ok()
        .map(|p| p.join("skill-catalog.json"));
    let status_path = shipped
        .parent()
        .map(|p| p.join("status-catalog.json"))
        .unwrap_or_else(|| shipped.join("status-catalog.json"));
    let status_alt = app
        .path()
        .resource_dir()
        .ok()
        .map(|p| p.join("status-catalog.json"));

    if let Ok(mut s) = state().lock() {
        s.shipped_dir = shipped.clone();
        reindex(&mut s);
        crate::hostlog::info(format!(
            "sprites indexed {} pngs from {}",
            s.stem_to_path.len(),
            shipped.display()
        ));
        load_catalog(
            &mut s,
            &[
                catalog_path,
                catalog_alt.unwrap_or_default(),
                PathBuf::from(
                    r"X:\projects\SpiritVale-Overlay\src\SpiritVale.Overlay.Domain\Resources\skill-catalog.json",
                ),
            ],
        );
        load_status_catalog(
            &mut s,
            &[
                status_path,
                status_alt.unwrap_or_default(),
                PathBuf::from(
                    r"X:\projects\SpiritVale-Overlay-PlayerNamePlate\src\status-catalog.json",
                ),
            ],
        );
    }
}

fn resource_sprites_dir(app: &AppHandle) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = app.path().resource_dir() {
        candidates.push(dir.join("sprites"));
        candidates.push(dir.join("resources").join("sprites"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("resources").join("sprites"));
            candidates.push(parent.join("sprites"));
        }
    }
    candidates.push(PathBuf::from("src-tauri/resources/sprites"));
    candidates.push(PathBuf::from("resources/sprites"));
    candidates
        .into_iter()
        .find(|p| p.is_dir())
        .unwrap_or_else(|| PathBuf::from("sprites"))
}

fn reindex(s: &mut SpriteState) {
    s.stem_to_path.clear();
    index_dir(&s.shipped_dir, &mut s.stem_to_path, false);
}

fn index_dir(dir: &Path, map: &mut HashMap<String, PathBuf>, dump_mode: bool) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".png") {
            continue;
        }
        let stem = if dump_mode {
            // strip -sharedassets0.assets-…
            name.trim_end_matches(".png")
                .trim_end_matches(".PNG")
                .split("-sharedassets")
                .next()
                .unwrap_or(name)
                .to_string()
        } else {
            Path::new(name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(name)
                .to_string()
        };
        map.insert(stem.to_ascii_lowercase(), path);
    }
}

fn load_catalog(s: &mut SpriteState, candidates: &[PathBuf]) {
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        // Accept either array or { skills: [...] }
        let parsed: Result<Vec<SkillCatalogEntry>, _> = serde_json::from_str(&text);
        let list = if let Ok(v) = parsed {
            v
        } else {
            #[derive(Deserialize)]
            struct Wrap {
                #[serde(default)]
                skills: Vec<SkillCatalogEntry>,
                #[serde(default)]
                items: Vec<SkillCatalogEntry>,
            }
            let wrap: Wrap = serde_json::from_str(&text).unwrap_or(Wrap {
                skills: vec![],
                items: vec![],
            });
            if !wrap.skills.is_empty() {
                wrap.skills
            } else {
                wrap.items
            }
        };
        if list.is_empty() {
            // try loose JSON objects with id/name/spriteId
            if let Ok(vals) = serde_json::from_str::<Vec<serde_json::Value>>(&text) {
                let mut out = Vec::new();
                for v in vals {
                    let id = v
                        .get("id")
                        .or_else(|| v.get("Id"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string();
                    if id.is_empty() {
                        continue;
                    }
                    let display_name = v
                        .get("displayName")
                        .or_else(|| v.get("name"))
                        .or_else(|| v.get("DisplayName"))
                        .and_then(|x| x.as_str())
                        .unwrap_or(&id)
                        .to_string();
                    let sprite_id = v
                        .get("spriteId")
                        .or_else(|| v.get("SpriteId"))
                        .and_then(|x| x.as_str())
                        .map(|s| s.to_string());
                    let class_name = v
                        .get("className")
                        .or_else(|| v.get("ClassName"))
                        .and_then(|x| x.as_str())
                        .map(|s| s.to_string());
                    let archetype_id = v
                        .get("archetypeId")
                        .or_else(|| v.get("ArchetypeId"))
                        .and_then(|x| x.as_i64())
                        .map(|n| n as i32);
                    out.push(SkillCatalogEntry {
                        id,
                        display_name,
                        sprite_id,
                        class_name,
                        archetype_id,
                    });
                }
                if !out.is_empty() {
                    s.skills = out;
                } else {
                    continue;
                }
            } else {
                continue;
            }
        } else {
            s.skills = list;
        }
        s.skill_by_id.clear();
        for e in &s.skills {
            insert_catalog_alias(&mut s.skill_by_id, &e.id, e.clone());
        }
        return;
    }
}

/// "Combo Ready", "combo_ready", and "ComboReady" all map to comboready.
fn catalog_key(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn lookup_by_id<'a, T>(map: &'a HashMap<String, T>, id: &str) -> Option<&'a T> {
    let lower = id.to_ascii_lowercase();
    map.get(&lower).or_else(|| {
        let compact = catalog_key(id);
        if compact.is_empty() || compact == lower {
            None
        } else {
            map.get(&compact)
        }
    })
}

fn insert_catalog_alias<T: Clone>(map: &mut HashMap<String, T>, id: &str, value: T) {
    let lower = id.to_ascii_lowercase();
    let compact = catalog_key(id);
    map.insert(lower.clone(), value.clone());
    if compact != lower && !compact.is_empty() {
        map.entry(compact).or_insert(value);
    }
}

fn url_for_stem(stem: &str) -> String {
    let encoded = urlencoding_stem(stem);
    // WebView2 serves custom schemes as http://<scheme>.localhost/...
    #[cfg(windows)]
    {
        format!("http://svsprites.localhost/{encoded}.png")
    }
    #[cfg(not(windows))]
    {
        format!("svsprites://localhost/{encoded}.png")
    }
}

fn urlencoding_stem(stem: &str) -> String {
    stem.replace(' ', "%20")
}

pub fn resolve_sprite(sprite_id: &str) -> Option<String> {
    let stem = sprite_id.trim().trim_end_matches(".png").trim_end_matches(".PNG");
    if stem.is_empty() {
        return None;
    }
    let Ok(s) = state().lock() else {
        return None;
    };
    let key = stem.to_ascii_lowercase();
    if s.stem_to_path.contains_key(&key) {
        return Some(url_for_stem(stem));
    }
    let compact = catalog_key(stem);
    if compact != key && s.stem_to_path.contains_key(&compact) {
        return Some(url_for_stem(&compact));
    }
    // Skill catalog may point at Skills_264 while the packed status icon is Conditions_14.
    if let Some(skill) = s
        .skills
        .iter()
        .find(|e| e.sprite_id.as_deref().is_some_and(|id| id.eq_ignore_ascii_case(stem)))
    {
        if let Some(status) = s.status_by_id.get(&skill.id.to_ascii_lowercase()) {
            if let Some(sid) = status.sprite_id.as_deref() {
                if s.stem_to_path.contains_key(&sid.to_ascii_lowercase()) {
                    return Some(url_for_stem(sid));
                }
            }
        }
    }
    if let Some(status) = lookup_by_id(&s.status_by_id, stem) {
        if let Some(sid) = status.sprite_id.as_deref() {
            if s.stem_to_path.contains_key(&sid.to_ascii_lowercase()) {
                return Some(url_for_stem(sid));
            }
        }
    }
    None
}

fn packed_stem(s: &SpriteState, stem: &str) -> Option<String> {
    let key = stem.to_ascii_lowercase();
    if s.stem_to_path.contains_key(&key) {
        return Some(stem.to_string());
    }
    let compact = catalog_key(stem);
    if compact != key && s.stem_to_path.contains_key(&compact) {
        return Some(compact);
    }
    None
}

pub fn first_packed_sprite(candidates: &[Option<&str>]) -> Option<String> {
    let Ok(s) = state().lock() else {
        return None;
    };
    for id in candidates.iter().flatten() {
        let stem = id.trim().trim_end_matches(".png").trim_end_matches(".PNG");
        if stem.is_empty() {
            continue;
        }
        if let Some(hit) = packed_stem(&s, stem) {
            return Some(hit);
        }
        if let Some(status) = lookup_by_id(&s.status_by_id, stem) {
            if let Some(sid) = status.sprite_id.as_deref() {
                if let Some(hit) = packed_stem(&s, sid) {
                    return Some(hit);
                }
            }
        }
        if let Some(skill) = lookup_by_id(&s.skill_by_id, stem) {
            if let Some(sid) = skill.sprite_id.as_deref() {
                if let Some(hit) = packed_stem(&s, sid) {
                    return Some(hit);
                }
            }
        }
    }
    None
}

pub fn resolve_path_on_disk(sprite_id: &str) -> Option<PathBuf> {
    let stem = sprite_id
        .trim()
        .trim_end_matches(".png")
        .trim_end_matches(".PNG")
        .to_ascii_lowercase();
    let Ok(s) = state().lock() else {
        return None;
    };
    s.stem_to_path.get(&stem).cloned().or_else(|| {
        let compact = catalog_key(&stem);
        if compact != stem {
            s.stem_to_path.get(&compact).cloned()
        } else {
            None
        }
    })
}

pub fn resolve_skill(skill_id: &str) -> SkillResolve {
    let Ok(s) = state().lock() else {
        return SkillResolve {
            display_name: skill_id.to_string(),
            sprite_id: None,
        };
    };
    let skill = lookup_by_id(&s.skill_by_id, skill_id);
    let status = lookup_by_id(&s.status_by_id, skill_id);
    let display_name = skill
        .map(|e| e.display_name.clone())
        .or_else(|| status.map(|e| e.display_name.clone()))
        .unwrap_or_else(|| skill_id.to_string());
    let packed = |id: Option<&String>| {
        id.filter(|stem| s.stem_to_path.contains_key(&stem.to_ascii_lowercase()))
            .cloned()
    };
    let sprite_id = packed(status.and_then(|e| e.sprite_id.as_ref()))
        .or_else(|| packed(skill.and_then(|e| e.sprite_id.as_ref())))
        .or_else(|| status.and_then(|e| e.sprite_id.clone()))
        .or_else(|| skill.and_then(|e| e.sprite_id.clone()));
    SkillResolve {
        display_name,
        sprite_id,
    }
}

pub fn resolve_class(archetype_id: i32) -> Option<String> {
    use crate::decode::archetypes;
    let stems = archetypes::class_icon_stems(Some(archetype_id));
    let Ok(s) = state().lock() else {
        return None;
    };
    for stem in &stems {
        if s.stem_to_path.contains_key(&stem.to_ascii_lowercase()) {
            drop(s);
            return resolve_sprite(stem);
        }
    }
    drop(s);
    stems.first().and_then(|stem| resolve_sprite(stem))
}

pub fn resolve_class_name(archetype_id: i32) -> Option<String> {
    crate::decode::archetypes::get_name(Some(archetype_id)).map(|s| s.to_string())
}

/// Infer archetype from damage-weighted skills (C# SpriteCatalog.InferArchetype).
pub fn lookup_skill(skill_id: &str) -> Option<SkillCatalogEntry> {
    let s = state().lock().ok()?;
    lookup_by_id(&s.skill_by_id, skill_id).cloned()
}

pub fn infer_archetype(skills: &[(String, i64)], known_archetype: Option<i32>) -> Option<i32> {
    if known_archetype.is_some() {
        return known_archetype;
    }
    let Ok(s) = state().lock() else {
        return None;
    };
    let mut votes: HashMap<i32, i64> = HashMap::new();
    for (skill_id, damage) in skills {
        if skill_id.trim().is_empty() || *damage <= 0 {
            continue;
        }
        if skill_id.eq_ignore_ascii_case("AutoAttack")
            || skill_id.eq_ignore_ascii_case("Mount")
            || skill_id.to_ascii_uppercase().starts_with("NPC_")
        {
            continue;
        }
        let Some(info) = lookup_by_id(&s.skill_by_id, skill_id) else {
            continue;
        };
        let Some(arch) = info.archetype_id else {
            continue;
        };
        *votes.entry(arch).or_insert(0) += *damage;
    }
    votes
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
        .map(|(arch, _)| arch)
}

pub fn list_skills() -> Vec<SkillCatalogEntry> {
    state()
        .lock()
        .map(|s| s.skills.clone())
        .unwrap_or_default()
}

pub fn is_catalog_skill(id: &str) -> bool {
    state()
        .lock()
        .map(|s| lookup_by_id(&s.skill_by_id, id).is_some())
        .unwrap_or(false)
}

pub fn is_catalog_status(id: &str) -> bool {
    state()
        .lock()
        .map(|s| lookup_by_id(&s.status_by_id, id).is_some())
        .unwrap_or(false)
}

const DEBUFF_HINTS: &[&str] = &[
    "Stun", "Blind", "Silence", "Slow", "Root", "Freeze", "Frozen", "Poison",
    "Bleed", "Bleeding", "Burn", "Burning", "Curse", "Decay", "Sleep", "Fear",
    "Weakness", "ArmorBreak", "Marked", "Anathema",
];

pub fn resolve_status(id: &str) -> StatusInfo {
    if let Ok(s) = state().lock() {
        if let Some(info) = lookup_by_id(&s.status_by_id, id) {
            return info.clone();
        }
    }
    StatusInfo {
        id: id.to_string(),
        display_name: id.to_string(),
        sprite_id: None,
        is_debuff: looks_like_debuff(id),
    }
}

fn looks_like_debuff(id: &str) -> bool {
    DEBUFF_HINTS
        .iter()
        .any(|hint| id.to_ascii_lowercase().contains(&hint.to_ascii_lowercase()))
        || id.to_ascii_lowercase().ends_with("enemy")
}

fn load_status_catalog(s: &mut SpriteState, candidates: &[PathBuf]) {
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let parsed: Result<Vec<StatusInfo>, _> = serde_json::from_str(&text);
        let list = if let Ok(v) = parsed {
            v
        } else {
            continue;
        };
        if list.is_empty() {
            continue;
        }
        s.status_by_id.clear();
        for e in list {
            insert_catalog_alias(&mut s.status_by_id, &e.id.clone(), e);
        }
        return;
    }
}

pub fn handle_svsprites_request(uri: &str) -> Result<Vec<u8>, String> {
    let stem = sprite_stem_from_uri(uri).ok_or_else(|| format!("bad sprite uri: {uri}"))?;
    let disk = resolve_path_on_disk(&stem).ok_or_else(|| format!("sprite not found: {stem}"))?;
    fs::read(&disk).map_err(|e| e.to_string())
}

fn sprite_stem_from_uri(uri: &str) -> Option<String> {
    let mut path = if let Ok(parsed) = url::Url::parse(uri) {
        let host = parsed.host_str().unwrap_or("");
        let mut path = parsed.path().trim_start_matches('/').to_string();
        // Old svsprites://localhost/... URLs rewritten by WebView2.
        if host.eq_ignore_ascii_case("svsprites.localhost") {
            if let Some(rest) = path.strip_prefix("localhost/") {
                path = rest.to_string();
            }
        }
        path
    } else {
        uri.split("://")
            .nth(1)
            .unwrap_or(uri)
            .trim_start_matches("localhost/")
            .trim_start_matches('/')
            .to_string()
    };
    if let Some((before, _)) = path.split_once('?') {
        path = before.to_string();
    }
    let decoded = percent_decode(&path);
    let stem = decoded
        .trim_end_matches(".png")
        .trim_end_matches(".PNG")
        .trim();
    if stem.is_empty() {
        None
    } else {
        Some(stem.to_string())
    }
}

fn percent_decode(s: &str) -> String {
    let mut out = String::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &s[i + 1..i + 3];
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v as char);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::sprite_stem_from_uri;

    #[test]
    fn parses_custom_scheme_and_windows_webview_urls() {
        assert_eq!(
            sprite_stem_from_uri("svsprites://localhost/Priest11.png").as_deref(),
            Some("Priest11")
        );
        assert_eq!(
            sprite_stem_from_uri("http://svsprites.localhost/Barbarian20.png").as_deref(),
            Some("Barbarian20")
        );
        assert_eq!(
            sprite_stem_from_uri("http://svsprites.localhost/localhost/Skills_347.png").as_deref(),
            Some("Skills_347")
        );
    }
}
