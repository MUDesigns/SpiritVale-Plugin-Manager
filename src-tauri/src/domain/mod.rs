//! In-memory game state mirroring ISpiritValeApi subsystems.

mod actors;
mod character;
mod combat;
mod live;
mod party;
mod types;
mod world;

pub use types::{ApiSnapshot, SkillDpsRow};

use crate::decode::{process_udp, DecodedPacket, FishNetSession, PacketDirection};
use actors::ActorDirectory;
use character::CharacterTracker;
use combat::CombatTracker;
use live::LiveProjection;
use party::PartyTracker;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use types::CharacterSnapshot;
use world::WorldTracker;

struct DomainInner {
    session: FishNetSession,
    actors: ActorDirectory,
    combat: CombatTracker,
    character: CharacterTracker,
    party: PartyTracker,
    world: WorldTracker,
    live: LiveProjection,
    app: Option<AppHandle>,
    capturing: bool,
    capture_status: String,
    game_focused: bool,
    include_raw: bool,
}

static DOMAIN: OnceLock<Mutex<DomainInner>> = OnceLock::new();
static SNAPSHOT_CACHE: OnceLock<Mutex<ApiSnapshot>> = OnceLock::new();
static LAST_IDENTITY_PERSIST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

fn domain() -> &'static Mutex<DomainInner> {
    DOMAIN.get_or_init(|| {
        Mutex::new(DomainInner {
            session: FishNetSession::new(),
            actors: ActorDirectory::default(),
            combat: CombatTracker::default(),
            character: CharacterTracker::default(),
            party: PartyTracker::default(),
            world: WorldTracker::default(),
            live: LiveProjection::default(),
            app: None,
            capturing: false,
            capture_status: "Idle".into(),
            game_focused: true,
            include_raw: false,
        })
    })
}

fn snapshot_cache() -> &'static Mutex<ApiSnapshot> {
    SNAPSHOT_CACHE.get_or_init(|| Mutex::new(ApiSnapshot::default()))
}

fn cache_snapshot(snap: ApiSnapshot) {
    if let Ok(mut cache) = snapshot_cache().lock() {
        *cache = snap;
    }
}

fn cached_snapshot() -> ApiSnapshot {
    snapshot_cache()
        .lock()
        .map(|c| c.clone())
        .unwrap_or_default()
}

pub fn bind_app(app: AppHandle) {
    if let Ok(mut d) = domain().lock() {
        d.app = Some(app);
    }
}

pub fn restore_known_actors(actors: &[crate::manager::CachedActor]) {
    if let Ok(mut d) = domain().lock() {
        d.actors.restore_known(actors);
    }
}

pub fn seed_local_identity(name: &str, class_name: Option<&str>, archetype_id: Option<i32>) {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("You") || name.eq_ignore_ascii_case("Local Player")
    {
        return;
    }
    if let Ok(mut d) = domain().lock() {
        let DomainInner {
            character, actors, ..
        } = &mut *d;
        character.seed_name(name, actors);
        if class_name.is_some() || archetype_id.is_some() {
            // Disk cache is a hint only. A previous skill guess (e.g. Rogue) must not
            // lock out the real packet class (Gunslinger).
            if let Some(class) = class_name.map(str::trim).filter(|s| !s.is_empty()) {
                actors.remember_class(class, archetype_id, false);
            }
            if let Some(local) = character.local().cloned() {
                let mut next = local;
                if next.class_name.is_none() {
                    next.class_name = class_name.map(|s| s.to_string());
                }
                if next.archetype_id.is_none() {
                    next.archetype_id = archetype_id;
                }
                next.class_confirmed = false;
                character.set_local(next, actors);
            }
        }
    }
}

pub fn set_capturing(on: bool, status: impl Into<String>) {
    if let Ok(mut d) = domain().lock() {
        d.capturing = on;
        d.capture_status = status.into();
        let app = d.app.clone();
        let status = d.capture_status.clone();
        drop(d);
        if let Some(app) = app {
            emit(
                &app,
                serde_json::json!({
                    "domain": "host",
                    "event": "capture",
                    "payload": { "capturing": on, "status": status }
                }),
            );
        }
    }
}

pub fn set_focus(focused: bool) {
    if let Ok(mut d) = domain().lock() {
        d.game_focused = focused;
        let app = d.app.clone();
        drop(d);
        if let Some(app) = app {
            emit(
                &app,
                serde_json::json!({
                    "domain": "host",
                    "event": "focus",
                    "payload": { "focused": focused }
                }),
            );
        }
    }
}

pub fn set_include_raw(include_raw: bool) {
    if let Ok(mut d) = domain().lock() {
        d.include_raw = include_raw;
    }
}

pub fn reset_encounter() {
    if let Ok(mut d) = domain().lock() {
        d.combat.reset();
        let app = d.app.clone();
        let leaderboard = d.combat.leaderboard().to_vec();
        drop(d);
        if let Some(app) = app {
            emit_encounter(&app, None, &leaderboard);
        }
    }
}

pub fn get_skill_breakdown(actor_id: i32, display_name: Option<String>) -> Vec<SkillDpsRow> {
    let Ok(d) = domain().lock() else {
        return Vec::new();
    };
    d.combat
        .skill_breakdown(&d.actors, actor_id, display_name.as_deref())
}

pub fn get_snapshot() -> ApiSnapshot {
    match domain().try_lock() {
        Ok(mut d) => {
            d.live.tick();
            apply_live(&mut d);
            let snap = build_snapshot(&d);
            cache_snapshot(snap.clone());
            snap
        }
        Err(TryLockError::WouldBlock) => cached_snapshot(),
        Err(TryLockError::Poisoned(poisoned)) => {
            let mut d = poisoned.into_inner();
            d.live.tick();
            apply_live(&mut d);
            let snap = build_snapshot(&d);
            cache_snapshot(snap.clone());
            snap
        }
    }
}

pub fn tick_live() {
    let Ok(mut d) = domain().try_lock() else {
        return;
    };
    d.live.tick();
    let app = d.app.clone();
    let delta = d.live.take_delta();
    if delta.vitals || delta.cooldowns {
        apply_live(&mut d);
    }
    let character = d.character.local().cloned();
    let cooldowns = d.live.cooldown_slots();
    cache_snapshot(build_snapshot(&d));
    drop(d);
    let Some(app) = app else {
        return;
    };
    if delta.vitals {
        emit_character(&app, character);
    }
    if delta.cooldowns {
        emit_cooldowns(&app, &cooldowns);
    }
}

pub fn ingest_udp(payload: &[u8], direction: PacketDirection) {
    let Ok(mut d) = domain().lock() else {
        return;
    };
    d.live.tick();
    let app = d.app.clone();
    let direction_label = match direction {
        PacketDirection::Inbound => "inbound",
        PacketDirection::Outbound => "outbound",
        PacketDirection::Unknown => "udp",
    };
    if d.include_raw {
        if let Some(app) = &app {
            emit(
                app,
                serde_json::json!({
                    "domain": "protocol",
                    "event": "raw",
                    "payload": {
                        "timestamp": chrono::Utc::now().to_rfc3339(),
                        "direction": direction_label,
                        "payloadBase64": base64_encode(payload)
                    }
                }),
            );
        }
    }

    let packets = process_udp(&mut d.session, payload);
    let mut persist = false;
    for mut packet in packets {
        packet.direction = direction;
        persist |= apply_packet(&mut d, &app, &packet);
    }
    apply_live(&mut d);
    let snap = build_snapshot(&d);
    let persist_payload = persist.then(|| {
        (
            d.actors.local_display_name().map(|s| s.to_string()),
            d.actors.local_class_name().map(|s| s.to_string()),
            d.actors.local_archetype_id(),
            d.actors.cached_players(),
            d.actors.local_class_confirmed(),
        )
    });
    drop(d);
    cache_snapshot(snap);

    if let (Some(app), Some((name, class, arch, known, class_confirmed))) = (app, persist_payload) {
        maybe_persist_learned_identity(
            &app,
            name.as_deref(),
            if class_confirmed { class.as_deref() } else { None },
            if class_confirmed { arch } else { None },
            known,
        );
    }
}

fn apply_packet(d: &mut DomainInner, app: &Option<AppHandle>, packet: &DecodedPacket) -> bool {
    // C# SpiritValeApi.OnFishNet order:
    // EnrichFields (already done) → ConsumeIdentity → Character → SyncCharacterFromActors
    // → World → Party → Combat → emit Packet.
    d.actors.consume_identity_packet(packet);
    let character_changed = d.character.consume(packet, &mut d.actors);
    let synced = sync_character_from_actors(d);
    let world_ev = d.world.consume(packet, &mut d.actors);
    // Duplicate seed removed — WorldTracker.consume already handles local character / traverse.
    let party_ev = d.party.consume(packet, &mut d.actors);
    let combat_ev = d.combat.consume(packet, &mut d.actors);
    d.live.consume(packet, &mut d.actors);
    let synced = synced || sync_character_from_actors(d);

    if let Some(hp) = packet.field_f64(&["currentHealth", "sync.currentHealth"]) {
        if let Some(oid) = packet.object_id {
            let max_hp = packet
                .field_f64(&["maxHealth", "sync.maxHealth"])
                .unwrap_or(hp);
            let mana = packet.field_f64(&["currentMana", "sync.currentMana"]).unwrap_or(0.0);
            let max_mana = packet.field_f64(&["maxMana", "sync.maxMana"]).unwrap_or(mana);
            let _ = d.party.update_member_vitals(oid, hp, max_hp, mana, max_mana);
        }
    }

    apply_live(d);
    let live_delta = d.live.take_delta();
    let persist = character_changed || synced;

    let Some(app) = app else {
        return persist;
    };

    emit(
        app,
        serde_json::json!({
            "domain": "protocol",
            "event": "packet",
            "payload": packet_payload(packet)
        }),
    );

    for payload in combat_ev.damage {
        emit(app, serde_json::json!({ "domain": "combat", "event": "damage", "payload": payload }));
    }
    for payload in combat_ev.heals {
        emit(app, serde_json::json!({ "domain": "combat", "event": "heal", "payload": payload }));
    }
    for payload in combat_ev.deaths {
        emit(app, serde_json::json!({ "domain": "combat", "event": "death", "payload": payload }));
    }
    if combat_ev.encounter_changed {
        emit_encounter(
            app,
            d.combat.live_snapshot(),
            d.combat.leaderboard(),
        );
    }

    if character_changed || synced || live_delta.vitals {
        emit_character(app, d.character.local().cloned());
    }
    if party_ev.changed {
        let snap = d.party.snapshot();
        emit(
            app,
            serde_json::json!({
                "domain": "party",
                "event": "changed",
                "payload": snap
            }),
        );
    }
    if let Some(invite) = party_ev.invite {
        emit(
            app,
            serde_json::json!({
                "domain": "party",
                "event": "invite",
                "payload": invite
            }),
        );
    }
    if world_ev.changed {
        let snap = d.world.snapshot();
        emit(
            app,
            serde_json::json!({
                "domain": "world",
                "event": "changed",
                "payload": snap
            }),
        );
    }
    if let Some(entity) = world_ev.entity {
        emit(
            app,
            serde_json::json!({
                "domain": "world",
                "event": "entity",
                "payload": entity
            }),
        );
    }
    if live_delta.cooldowns {
        emit_cooldowns(app, &d.live.cooldown_slots());
    }
    persist
}

fn apply_live(d: &mut DomainInner) {
    d.character.merge_live(
        d.live.vitals_stats(),
        d.live.aura_list(&d.actors),
        d.live.cast_info(),
        d.actors.has_local_objects(),
        d.live.has_local_auras(&d.actors),
    );
}

fn maybe_persist_learned_identity(
    app: &AppHandle,
    name: Option<&str>,
    class_name: Option<&str>,
    archetype_id: Option<i32>,
    known: Vec<crate::manager::CachedActor>,
) {
    let Ok(mut last) = LAST_IDENTITY_PERSIST
        .get_or_init(|| Mutex::new(None))
        .lock()
    else {
        return;
    };
    if last.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
        return;
    }
    *last = Some(Instant::now());
    drop(last);
    persist_learned_identity(app, name, class_name, archetype_id, known);
}

fn persist_learned_identity(
    app: &AppHandle,
    name: Option<&str>,
    class_name: Option<&str>,
    archetype_id: Option<i32>,
    known: Vec<crate::manager::CachedActor>,
) {
    let name = name
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("You") && !s.eq_ignore_ascii_case("Local Player"));
    let Ok(mut settings) = crate::manager::load_settings(app) else {
        return;
    };
    let mut dirty = false;
    if let Some(name) = name {
        if settings.local_character_name != name {
            settings.local_character_name = name.to_string();
            dirty = true;
        }
    }
    if let Some(class) = class_name.map(str::trim).filter(|s| !s.is_empty()) {
        if settings.local_class_name != class {
            settings.local_class_name = class.to_string();
            dirty = true;
        }
    }
    if let Some(arch) = archetype_id {
        if settings.local_archetype_id != Some(arch) {
            settings.local_archetype_id = Some(arch);
            dirty = true;
        }
    }
    if !known.is_empty() && settings.known_actors != known {
        settings.known_actors = known;
        dirty = true;
    }
    if dirty {
        let _ = crate::manager::save_settings(app, settings);
    }
}

fn sync_character_from_actors(d: &mut DomainInner) -> bool {
    let Some(name) = d.actors.local_display_name().map(|s| s.to_string()) else {
        return false;
    };
    let local_id = d.actors.local_actor_id();
    if let Some(mut next) = d.character.local().cloned() {
        let class = d.actors.local_class_name().map(|s| s.to_string());
        let arch = d.actors.local_archetype_id();
        let level = d.actors.local_level();
        let confirmed = d.actors.local_class_confirmed();
        let unchanged = next.display_name.as_deref() == Some(name.as_str())
            && next.actor_id == local_id
            && next.class_name == class
            && next.archetype_id == arch
            && next.level == level.or(next.level)
            && next.class_confirmed == confirmed;
        if unchanged {
            return false;
        }
        next.display_name = Some(name);
        next.actor_id = local_id.or(next.actor_id);
        next.level = level.or(next.level);
        next.class_name = class.or(next.class_name.clone());
        next.archetype_id = arch.or(next.archetype_id);
        next.class_confirmed = confirmed || next.class_confirmed;
        d.character.set_local(next, &mut d.actors);
        true
    } else {
        d.character.set_local(
            CharacterSnapshot {
                display_name: Some(name),
                actor_id: local_id,
                level: d.actors.local_level(),
                class_name: d.actors.local_class_name().map(|s| s.to_string()),
                archetype_id: d.actors.local_archetype_id(),
                class_confirmed: d.actors.local_class_confirmed(),
                ..Default::default()
            },
            &mut d.actors,
        );
        true
    }
}

fn build_snapshot(d: &DomainInner) -> ApiSnapshot {
    ApiSnapshot {
        capturing: d.capturing,
        capture_status: Some(d.capture_status.clone()),
        game_focused: d.game_focused,
        encounter: d.combat.live_snapshot(),
        leaderboard: d.combat.leaderboard().to_vec(),
        character: d.character.local().cloned(),
        party: d.party.snapshot(),
        world: d.world.snapshot(),
        cooldowns: d.live.cooldown_slots(),
        known_actors: d.actors.cached_players(),
    }
}

fn packet_payload(packet: &DecodedPacket) -> serde_json::Value {
    serde_json::json!({
        "tick": packet.tick,
        "packetName": packet.packet_name,
        "packetId": packet.packet_id,
        "objectId": packet.object_id,
        "rpcName": packet.rpc_name,
        "networkBehaviourType": packet.network_behaviour_type,
        "rpcHash": packet.rpc_hash,
        "broadcastName": packet.broadcast_name,
        "syncName": packet.sync_name,
        "fields": packet.fields,
        "componentIndex": packet.network_behaviour_index
    })
}

fn emit_encounter(
    app: &AppHandle,
    snap: Option<types::CombatEncounterSnapshot>,
    leaderboard: &[types::DpsRow],
) {
    emit(
        app,
        serde_json::json!({
            "domain": "combat",
            "event": "encounterChanged",
            "payload": snap,
            "leaderboard": leaderboard
        }),
    );
}

fn emit_character(app: &AppHandle, snap: Option<CharacterSnapshot>) {
    emit(
        app,
        serde_json::json!({
            "domain": "character",
            "event": "changed",
            "payload": snap
        }),
    );
}

fn emit_cooldowns(app: &AppHandle, skills: &[types::CooldownSlot]) {
    emit(
        app,
        serde_json::json!({
            "domain": "cooldowns",
            "event": "changed",
            "payload": { "skills": skills }
        }),
    );
}

fn emit(app: &AppHandle, payload: serde_json::Value) {
    let _ = app.emit("sv://api", &payload);
    let _ = app.emit("__sv_game_state", &payload);
}

fn base64_encode(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i + 3 <= bytes.len() {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | bytes[i + 2] as u32;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
        out.push(T[(n & 63) as usize] as char);
        i += 3;
    }
    match bytes.len() - i {
        1 => {
            let n = (bytes[i] as u32) << 16;
            out.push(T[((n >> 18) & 63) as usize] as char);
            out.push(T[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8);
            out.push(T[((n >> 18) & 63) as usize] as char);
            out.push(T[((n >> 12) & 63) as usize] as char);
            out.push(T[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}
