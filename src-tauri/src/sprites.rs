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

struct SpriteState {
    shipped_dir: PathBuf,
    dump_dir: Option<PathBuf>,
    stem_to_path: HashMap<String, PathBuf>,
    skills: Vec<SkillCatalogEntry>,
    skill_by_id: HashMap<String, SkillCatalogEntry>,
    archetype_to_class: HashMap<i32, (String, String)>, // id -> (name, stem)
}

static SPRITES: OnceLock<Mutex<SpriteState>> = OnceLock::new();

fn state() -> &'static Mutex<SpriteState> {
    SPRITES.get_or_init(|| {
        Mutex::new(SpriteState {
            shipped_dir: PathBuf::new(),
            dump_dir: None,
            stem_to_path: HashMap::new(),
            skills: Vec::new(),
            skill_by_id: HashMap::new(),
            archetype_to_class: default_archetypes(),
        })
    })
}

fn default_archetypes() -> HashMap<i32, (String, String)> {
    let pairs = [
        (1, ("Warrior", "class-warrior")),
        (2, ("Mage", "class-mage")),
        (3, ("Rogue", "class-rogue")),
        (4, ("Acolyte", "class-acolyte")),
        (5, ("Scout", "class-scout")),
        (6, ("Summoner", "class-summoner")),
        (7, ("Knight", "class-knight")),
        (8, ("Paladin", "class-paladin-2")),
        (9, ("Berserker", "class-berserker-2")),
    ];
    pairs
        .into_iter()
        .map(|(id, (n, s))| (id, (n.to_string(), s.to_string())))
        .collect()
}

pub fn init(app: &AppHandle, dump_path: Option<&str>) {
    let resource = resource_sprites_dir(app);
    let shipped = if resource.is_dir() {
        resource
    } else {
        // Dev fallback: overlay host assets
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

    if let Ok(mut s) = state().lock() {
        s.shipped_dir = shipped;
        s.dump_dir = dump_path
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        reindex(&mut s);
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
    }
}

fn resource_sprites_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .resource_dir()
        .map(|p| p.join("sprites"))
        .unwrap_or_else(|_| PathBuf::from("sprites"))
}

pub fn set_dump_path(path: Option<&str>) {
    if let Ok(mut s) = state().lock() {
        s.dump_dir = path
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        reindex(&mut s);
    }
}

fn reindex(s: &mut SpriteState) {
    s.stem_to_path.clear();
    index_dir(&s.shipped_dir, &mut s.stem_to_path, false);
    if let Some(dump) = s.dump_dir.clone() {
        index_dir(&dump, &mut s.stem_to_path, true);
    }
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
        s.skill_by_id = s
            .skills
            .iter()
            .map(|e| (e.id.to_ascii_lowercase(), e.clone()))
            .collect();
        return;
    }
}

fn url_for_stem(stem: &str) -> String {
    format!("svsprites://localhost/{}.png", urlencoding_stem(stem))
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
    // Still return URL; protocol 404s if missing — helps CSS layout.
    Some(url_for_stem(stem))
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
    s.stem_to_path.get(&stem).cloned()
}

pub fn resolve_skill(skill_id: &str) -> SkillResolve {
    let Ok(s) = state().lock() else {
        return SkillResolve {
            display_name: skill_id.to_string(),
            sprite_id: None,
        };
    };
    if let Some(e) = s.skill_by_id.get(&skill_id.to_ascii_lowercase()) {
        return SkillResolve {
            display_name: e.display_name.clone(),
            sprite_id: e.sprite_id.clone(),
        };
    }
    SkillResolve {
        display_name: skill_id.to_string(),
        sprite_id: None,
    }
}

pub fn resolve_class(archetype_id: i32) -> Option<String> {
    let Ok(s) = state().lock() else {
        return None;
    };
    let stem = s.archetype_to_class.get(&archetype_id)?.1.clone();
    drop(s);
    resolve_sprite(&stem)
}

pub fn resolve_class_name(archetype_id: i32) -> Option<String> {
    let Ok(s) = state().lock() else {
        return None;
    };
    s.archetype_to_class
        .get(&archetype_id)
        .map(|(n, _)| n.clone())
}

pub fn list_skills() -> Vec<SkillCatalogEntry> {
    state()
        .lock()
        .map(|s| s.skills.clone())
        .unwrap_or_default()
}

pub fn handle_svsprites_request(uri: &str) -> Result<Vec<u8>, String> {
    // svsprites://localhost/{stem}.png
    let path = uri
        .split("://")
        .nth(1)
        .unwrap_or(uri)
        .trim_start_matches("localhost/")
        .trim_start_matches('/');
    let decoded = percent_decode(path);
    let stem = decoded.trim_end_matches(".png").trim_end_matches(".PNG");
    let disk = resolve_path_on_disk(stem).ok_or_else(|| format!("sprite not found: {stem}"))?;
    fs::read(&disk).map_err(|e| e.to_string())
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
