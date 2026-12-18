//! Eternal: the light sources for Dynamic Lights (`renderer::dynamic_lights`),
//! gathered each frame: held and offhand items, dropped items, burning,
//! glowing and glowing-by-nature mobs, primed TNT and swelling creepers, lit
//! furnace minecarts, and the local and other players. Our own table of
//! levels, using the block light of the item's block where it has one.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use eternal_game::entity::non_living::{NonLivingEntity, NonLivingStore};
use eternal_render::renderer::dynamic_lights::{DynamicLightMode, Source};
use glam::DVec3;
use pomme_item::ItemStackData;
use pomme_item::components::EquipmentSlot;
use pomme_registry::builtin::{EntityKind, ItemKind};

use super::in_game::GameState;

/// How often Fast mode refreshes other sources.
const FAST_INTERVAL: Duration = Duration::from_millis(500);
/// How often every non-living entity is looked over for light, one game
/// tick: between, only those found able to give any are.
const EMITTER_RESCAN: Duration = Duration::from_millis(50);

/// A burning entity.
const FIRE_LEVEL: f32 = 15.0;
const UNKNOWN: u8 = u8::MAX;

thread_local! {
    /// Light level by `ItemKind as usize`, filled on first sight; `UNKNOWN`
    /// until then.
    static ITEM_LEVELS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// The frame's sources, kept between frames so none allocate.
    static SCRATCH: RefCell<Vec<Source>> = const { RefCell::new(Vec::new()) };
    static FAST: RefCell<Option<(Instant, Vec<Source>)>> = const { RefCell::new(None) };
    static EMITTERS: RefCell<Emitters> = const { RefCell::new(Emitters::new()) };
}

/// The non-living entities that give light or may start to at any moment,
/// found by a scan of them all every [`EMITTER_RESCAN`] or when their count
/// changes. A wall of item frames and paintings gives none, yet was looked
/// over every frame. One that catches fire between scans lights up at most
/// a tick late.
struct Emitters {
    ids: Vec<i32>,
    scanned: Option<(Instant, usize)>,
}

impl Emitters {
    const fn new() -> Self {
        Self {
            ids: Vec::new(),
            scanned: None,
        }
    }

    /// Whether every entity must be looked over again: `count` of them now,
    /// at `now`.
    fn stale(&self, now: Instant, count: usize) -> bool {
        self.scanned.is_none_or(|(at, scanned)| {
            scanned != count || now.saturating_duration_since(at) >= EMITTER_RESCAN
        })
    }
}

/// The light a non-living entity gives: by nature, fire, a primed TNT's
/// fuse or a fuelled furnace minecart.
fn non_living_level(entity: &NonLivingEntity) -> f32 {
    let mut level = natural_level(entity.kind);
    if eternal_game::entity::shared_flags_on_fire(entity.shared_flags) {
        level = level.max(FIRE_LEVEL);
    }
    match entity.kind {
        // A primed TNT brightens as its fuse burns down.
        EntityKind::Tnt if entity.fuse >= 0 => {
            level = level.max(((80 - entity.fuse.min(80)) as f32 / 80.0 * 15.0).max(6.0));
        }
        EntityKind::FurnaceMinecart if entity.minecart.has_fuel => level = level.max(8.0),
        _ => {}
    }
    level
}

/// Whether a non-living entity gives light, or may without catching fire:
/// a TNT's fuse may be lit, a furnace minecart fed.
fn may_emit(entity: &NonLivingEntity) -> bool {
    matches!(entity.kind, EntityKind::Tnt | EntityKind::FurnaceMinecart)
        || non_living_level(entity) >= 1.0
}

/// The light an item gives off held or dropped: its block's light emission,
/// with a few items that have no block.
pub fn item_light_level(game: &GameState, kind: ItemKind) -> u8 {
    let index = kind as usize;
    if let Some(level) = ITEM_LEVELS.with(|c| c.borrow().get(index).copied())
        && level != UNKNOWN
    {
        return level;
    }
    let level = {
        {
            let name = eternal_game::player::inventory::item_resource_name(kind);
            match name.as_str() {
                "lava_bucket" => 15,
                "blaze_rod" => 10,
                "glow_berries" => 14,
                _ => {
                    let table = game.block_registry.block_state_table();
                    table.state_with(&name, &[]).map_or(0, |state| {
                        table.block_state_data(state).light_props().emission
                    })
                }
            }
        }
    };
    ITEM_LEVELS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() <= index {
            c.resize(index + 1, UNKNOWN);
        }
        c[index] = level;
    });
    level
}

fn stack_level(game: &GameState, stack: Option<&ItemStackData>) -> u8 {
    stack.map_or(0, |s| item_light_level(game, s.kind))
}

/// What a kind of mob gives off by nature.
fn natural_level(kind: EntityKind) -> f32 {
    match kind {
        EntityKind::Blaze => 10.0,
        EntityKind::MagmaCube => 8.0,
        EntityKind::GlowSquid => 10.0,
        EntityKind::Fireball | EntityKind::DragonFireball => 15.0,
        EntityKind::SmallFireball => 12.0,
        _ => 0.0,
    }
}

fn push(out: &mut Vec<Source>, position: DVec3, level: f32) {
    if level >= 1.0 {
        out.push(Source { position, level });
    }
}

/// The light the local player gives off: its hands' items, or fire.
pub fn local_level(game: &GameState, mode: DynamicLightMode, selected_slot: u8) -> u8 {
    if mode == DynamicLightMode::Off {
        return 0;
    }
    if game.player.on_fire {
        return FIRE_LEVEL as u8;
    }
    let [main, off] = game.player.inventory.hand_stacks(selected_slot);
    stack_level(game, main).max(stack_level(game, off))
}

/// Gathers this frame's sources and hands them to the renderer, reusing one
/// buffer. `local_uuid` is the local player, lit from its own inventory.
pub fn update(
    renderer: &mut eternal_render::renderer::Renderer,
    game: &GameState,
    mode: DynamicLightMode,
    entities: bool,
    local_uuid: uuid::Uuid,
    selected_slot: u8,
    partial_tick: f32,
) {
    let mut out = SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
    out.clear();
    gather(
        &mut out,
        game,
        mode,
        entities,
        local_uuid,
        selected_slot,
        partial_tick,
    );
    renderer.set_dynamic_lights(&out);
    SCRATCH.with(|s| *s.borrow_mut() = out);
}

fn gather(
    out: &mut Vec<Source>,
    game: &GameState,
    mode: DynamicLightMode,
    entities: bool,
    local_uuid: uuid::Uuid,
    selected_slot: u8,
    partial_tick: f32,
) {
    if mode == DynamicLightMode::Off {
        return;
    }
    // The local player, always followed every frame.
    {
        let player = &game.player;
        let level = f32::from(local_level(game, mode, selected_slot));
        let at = player
            .prev_eye_pos()
            .lerp(player.eye_pos(), f64::from(partial_tick));
        push(out, *at, level);
    }
    if !entities {
        return;
    }
    if mode == DynamicLightMode::Fast {
        let stale = FAST.with(|f| match &*f.borrow() {
            Some((at, _)) => at.elapsed() >= FAST_INTERVAL,
            None => true,
        });
        if stale {
            let mut held = FAST
                .with(|f| f.borrow_mut().take())
                .map(|(_, v)| v)
                .unwrap_or_default();
            held.clear();
            gather_entities(&mut held, game, local_uuid, partial_tick);
            FAST.with(|f| *f.borrow_mut() = Some((Instant::now(), held)));
        }
        FAST.with(|f| {
            if let Some((_, sources)) = &*f.borrow() {
                out.extend_from_slice(sources);
            }
        });
    } else {
        gather_entities(out, game, local_uuid, partial_tick);
    }
}

fn gather_entities(
    out: &mut Vec<Source>,
    game: &GameState,
    local_uuid: uuid::Uuid,
    partial_tick: f32,
) {
    let t = f64::from(partial_tick);
    for entity in game.entity_store.living.values() {
        if entity.player_uuid == Some(local_uuid) {
            continue;
        }
        // Most mobs hold nothing, burn nothing and glow nothing: skip them
        // before any lookup.
        let kind = entity.entity_type;
        if !entity.is_on_fire
            && !entity.is_glowing
            && entity.equipment.is_empty()
            && kind != EntityKind::Creeper
            && natural_level(kind) == 0.0
        {
            continue;
        }
        let mut level = natural_level(kind);
        if eternal_game::entity::light::is_on_fire(kind, entity.is_on_fire) {
            level = level.max(FIRE_LEVEL);
        }
        if entity.is_glowing {
            level = level.max(8.0);
        }
        if kind == EntityKind::Creeper {
            level = level.max((entity.creeper.swelling(partial_tick) * 15.0).clamp(0.0, 15.0));
        }
        for slot in [EquipmentSlot::Mainhand, EquipmentSlot::Offhand] {
            let held = entity.equipment(slot).and_then(|s| s.as_present());
            level = level.max(f32::from(stack_level(game, held)));
        }
        if level >= 1.0 {
            let at = entity.prev_position.lerp(entity.position, t);
            let lift = if kind == EntityKind::Player { 1.0 } else { 0.5 };
            push(out, *at + DVec3::Y * lift, level);
        }
    }
    for item in game.item_entity_store.iter() {
        let mut level = f32::from(stack_level(game, item.stack.as_ref()));
        if item.is_glowing {
            level = level.max(8.0);
        }
        if level >= 1.0 {
            let at = item.prev_position.lerp(item.position, t);
            push(out, *at + DVec3::Y * 0.25, level);
        }
    }
    EMITTERS.with_borrow_mut(|emitters| {
        gather_non_living(out, &game.non_living_store, emitters, Instant::now(), t);
    });
}

/// The non-living entities' sources, looking over only [`Emitters`]'
/// between scans.
fn gather_non_living(
    out: &mut Vec<Source>,
    store: &NonLivingStore,
    emitters: &mut Emitters,
    now: Instant,
    t: f64,
) {
    if emitters.stale(now, store.len()) {
        emitters.ids.clear();
        emitters.ids.extend(
            store
                .entities()
                .filter(|(_, entity)| may_emit(entity))
                .map(|(id, _)| id),
        );
        emitters.scanned = Some((now, store.len()));
    }
    for entity in emitters.ids.iter().filter_map(|&id| store.get(id)) {
        let level = non_living_level(entity);
        if level >= 1.0 {
            let at = entity.prev_position.lerp(entity.position, t);
            push(out, *at + DVec3::Y * 0.5, level);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobs_light_by_nature() {
        assert_eq!(natural_level(EntityKind::Blaze), 10.0);
        assert_eq!(natural_level(EntityKind::Cow), 0.0);
    }

    fn spawn(store: &mut NonLivingStore, id: i32, kind: EntityKind) {
        store.spawn(
            id,
            kind,
            uuid::Uuid::from_u128(id as u128),
            eternal_core::components::Position::new(f64::from(id), 64.0, 0.0),
            DVec3::ZERO,
            0.0,
            0.0,
            0,
        );
    }

    /// Shared flag 0 bit 0: on fire.
    fn set_on_fire(store: &mut NonLivingStore, id: i32) {
        store.apply_entity_data(id, 0, eternal_game::entity::MetaValue::Byte(1));
    }

    #[test]
    fn only_possible_emitters_are_kept_between_scans() {
        let mut store = NonLivingStore::new();
        spawn(&mut store, 1, EntityKind::ItemFrame);
        spawn(&mut store, 2, EntityKind::Painting);
        spawn(&mut store, 3, EntityKind::Fireball);
        spawn(&mut store, 4, EntityKind::FurnaceMinecart);
        spawn(&mut store, 5, EntityKind::Tnt);
        let mut emitters = Emitters::new();
        let now = Instant::now();
        let mut out = Vec::new();
        gather_non_living(&mut out, &store, &mut emitters, now, 1.0);
        let mut ids = emitters.ids.clone();
        ids.sort_unstable();
        // The frame and painting give nothing and can't, short of fire; the
        // unfed cart may start.
        assert_eq!(ids, [3, 4, 5]);
        let mut levels: Vec<f32> = out.iter().map(|source| source.level).collect();
        levels.sort_by(f32::total_cmp);
        // The TNT, primed at its 80-tick fuse, and the fireball.
        assert_eq!(levels, [6.0, natural_level(EntityKind::Fireball)]);
    }

    #[test]
    fn an_entity_catching_fire_lights_by_the_next_scan() {
        let mut store = NonLivingStore::new();
        spawn(&mut store, 1, EntityKind::Arrow);
        let mut emitters = Emitters::new();
        let now = Instant::now();
        let mut out = Vec::new();
        gather_non_living(&mut out, &store, &mut emitters, now, 1.0);
        assert!(out.is_empty());
        set_on_fire(&mut store, 1);
        // Within the tick: not yet looked at.
        gather_non_living(&mut out, &store, &mut emitters, now, 1.0);
        assert!(out.is_empty());
        gather_non_living(&mut out, &store, &mut emitters, now + EMITTER_RESCAN, 1.0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].level, FIRE_LEVEL);
    }

    #[test]
    fn a_new_entity_is_found_at_once() {
        let mut store = NonLivingStore::new();
        let mut emitters = Emitters::new();
        let now = Instant::now();
        let mut out = Vec::new();
        gather_non_living(&mut out, &store, &mut emitters, now, 1.0);
        spawn(&mut store, 7, EntityKind::SmallFireball);
        gather_non_living(&mut out, &store, &mut emitters, now, 1.0);
        assert_eq!(out.len(), 1);
        // And one removed is dropped, its id no longer found.
        out.clear();
        store.remove(&[7]);
        gather_non_living(&mut out, &store, &mut emitters, now, 1.0);
        assert!(out.is_empty());
    }

    #[test]
    fn drops_sources_below_one_level() {
        let mut out = Vec::new();
        push(&mut out, DVec3::ZERO, 0.4);
        push(&mut out, DVec3::ZERO, 14.0);
        assert_eq!(out.len(), 1);
    }
}
