//! Eternal: the game's side of random entity textures: what a living
//! entity is to the pack's rules, read as it spawns or changes.

use eternal_game::entity::LivingEntity;
use eternal_models::optifine_entity::random::{EntityProps, Weather};
use eternal_render::renderer::optifine_entity::{KindRules, LiveProps};
use pomme_registry::builtin::EntityKind;

use crate::app::phases::in_game::GameState;

/// Makes every living entity's choices current. Most only compare what the
/// rules read with what they chose by.
pub fn choose(game: &mut GameState, rules: &KindRules) {
    let GameState {
        entity_store,
        chunk_store,
        registries,
        block_registry,
        sky_state,
        ..
    } = game;
    let biomes = eternal_net_client::net::connection::biome_registry(registries);
    let day = sky_state.day_time;
    let weather = if sky_state.thunder_level > 0.9 {
        Weather::Thunder
    } else if sky_state.rain_level > 0.2 {
        Weather::Rain
    } else {
        Weather::Clear
    };
    for e in entity_store.living.values_mut() {
        if !rules.kinds.contains_key(&e.entity_type) {
            continue;
        }
        let mut choices = std::mem::take(&mut e.etf);
        let live = live_props(e);
        let spawn = || {
            let [x, y, z] = [e.position.x, e.position.y, e.position.z].map(|c| c.floor() as i32);
            let biome = biomes
                .and_then(|r| r.map.get_index(chunk_store.biome_id(x, y, z) as usize))
                .map(|(name, _)| name.to_string());
            let below = chunk_store.get_block_state(x, y - 1, z);
            let block =
                (!below.is_air()).then(|| block_registry.block_state_data(below).id().to_string());
            EntityProps {
                uuid: e.uuid,
                biome,
                y,
                health: e.health,
                max_health: e.max_health,
                moon_phase: ((day / 24000) % 8) as u8,
                day_time: (day % 24000) as u32,
                weather,
                block,
                ..Default::default()
            }
        };
        choices.refresh(rules, e.entity_type, live, spawn);
        e.etf = choices;
    }
}

fn live_props(e: &LivingEntity) -> LiveProps<'_> {
    let profession = matches!(
        e.entity_type,
        EntityKind::Villager | EntityKind::ZombieVillager
    )
    .then(|| (profession_name(e.villager_profession), e.villager_level));
    let color = match e.entity_type {
        EntityKind::Sheep => e.wool_color,
        EntityKind::Wolf | EntityKind::Cat if e.is_tame => Some(e.collar_color),
        _ => None,
    };
    let size = match e.entity_type {
        EntityKind::Slime | EntityKind::MagmaCube => Some(u32::from(e.slime_size)),
        EntityKind::Phantom => Some(u32::from(e.phantom_size)),
        _ => None,
    };
    LiveProps {
        name: e.custom_name.as_deref(),
        baby: e.is_baby,
        profession,
        color,
        size,
    }
}

fn profession_name(p: eternal_game::entity::villager::VillagerProfession) -> &'static str {
    use eternal_game::entity::villager::VillagerProfession as P;
    match p {
        P::None => "none",
        P::Armorer => "armorer",
        P::Butcher => "butcher",
        P::Cartographer => "cartographer",
        P::Cleric => "cleric",
        P::Farmer => "farmer",
        P::Fisherman => "fisherman",
        P::Fletcher => "fletcher",
        P::Leatherworker => "leatherworker",
        P::Librarian => "librarian",
        P::Mason => "mason",
        P::Nitwit => "nitwit",
        P::Shepherd => "shepherd",
        P::Toolsmith => "toolsmith",
        P::Weaponsmith => "weaponsmith",
    }
}
