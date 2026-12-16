//! The camera and first-person view: seats, crosshair, hand, overlays, bed and
//! death.

#[allow(unused_imports)]
use super::*;

pub(super) fn sleeping_head_pitch_deg(is_sleeping: bool, head_x_rot_deg: f32) -> f32 {
    if is_sleeping { 0.0 } else { head_x_rot_deg }
}

/// What a shader pack reads about the player's surroundings (Iris's
/// `BiomeUniforms` and `blindness`).
pub(super) fn pack_world(game: &mut GameState) -> PackWorld {
    use eternal_render::renderer::pipelines::weather::{Precip, precipitation_for};
    let registry = eternal_net_client::net::connection::biome_registry(&game.registries);
    if registry.is_some_and(|r| r.map.len() != game.pack_biome_names.len()) {
        game.pack_biome_names = registry
            .into_iter()
            .flat_map(|r| r.map.keys())
            .map(ToString::to_string)
            .collect();
    }
    // Iris reads them at `blockPosition()`, the feet.
    let feet = game.player.position;
    let [x, y, z] = [feet.x, feet.y, feet.z].map(|c| c.floor() as i32);
    let biome = game.chunk_store.biome_id(x, y, z);
    let climate = game.biome_climate.get(&biome).copied().unwrap_or_default();
    // Iris: a second of fade-out at the end, full while infinite.
    let blindness = game.player.effects.duration("blindness").map_or(0.0, |d| {
        if d < 0 {
            1.0
        } else {
            (d as f32 / 20.0).clamp(0.0, 1.0)
        }
    });
    PackWorld {
        biome: biome as i32,
        biome_names: Arc::clone(&game.pack_biome_names),
        precipitation: match precipitation_for(&climate, y) {
            Precip::None => 0,
            Precip::Rain => 1,
            Precip::Snow => 2,
        },
        temperature: climate.temperature,
        rainfall: climate.downfall,
        blindness,
    }
}

/// Vanilla `GameRenderer.renderItemInHand`: not while asleep, with the HUD
/// hidden (F1), or in spectator.
pub(crate) fn renders_first_person_hand(game: &GameState) -> bool {
    hand_visible(
        game.player.is_sleeping(),
        game.hide_gui,
        game.player.game_mode,
    )
}

/// Vanilla `LevelExtractor.extractBlockOutline` under
/// `GameRenderer.shouldRenderBlockOutline`: the targeted block's outline
/// shape and its origin, unless the HUD is hidden or the player can't build
/// there.
pub(super) fn block_outline(
    game: &GameState,
    selected_slot: u8,
) -> Option<(glam::DVec3, &'static [eternal_world::block_shape::LocalBox])> {
    let Some(HitResult::Block(hit)) = camera_target(game) else {
        return None;
    };
    if game.hide_gui {
        return None;
    }
    let pos = hit.block_pos;
    let block_state_data = block_state_data_at(game, pos);
    if !game.world_border.contains_block(pos) {
        return None;
    }
    if block_state_data.is_air() {
        return None;
    }
    // TODO: gate on `abilities.mayBuild` rather than the game mode once it's
    // tracked.
    match game.player.game_mode {
        3 if !eternal_game::player::interaction::interactable_in_spectator(block_state_data) => {
            return None;
        }
        // TODO: shown while the held item's `can_break` or `can_place_on`
        // matches the block.
        2 => return None,
        _ => {}
    }
    let held_item = game.player.inventory.hand_stacks(selected_slot)[0]
        .map(|data| eternal_game::player::inventory::item_resource_name(data.kind));
    let boxes = eternal_world::block_shape::outline_shape_holding_data(
        block_state_data,
        held_item.as_deref(),
    );
    Some((
        block_state_data.outline_shape_position(pos.x, pos.y, pos.z),
        boxes,
    ))
}

/// A rider's place, from [`GameState::seat`].
pub(super) struct Seat {
    pub(super) feet: glam::DVec3,
    pub(super) boat: Option<BoatSeat>,
}

/// How a boat holds its rider: the body yaw it gives it and the turn it
/// passes on this tick.
pub(super) struct BoatSeat {
    pub(super) body: f32,
    pub(super) delta_rotation: f32,
}

/// Vanilla `AbstractBoat.clampRotation` for a passenger that isn't a mob:
/// `yaw` held within 105 degrees of the boat's `body` yaw.
pub(crate) fn clamp_rider_yaw(yaw: f32, body: f32) -> f32 {
    let delta = eternal_core::util::wrap_degrees(yaw - body);
    yaw + delta.clamp(-105.0, 105.0) - delta
}

/// Vanilla `Minecraft.hitResult`.
// TODO: pick from a spectated entity; the target is cast from the player's
// own body, so nothing counts as targeted while spectating one.
pub(super) fn camera_target(game: &GameState) -> Option<HitResult> {
    game.camera_entity
        .is_none()
        .then_some(game.interaction.target)?
}

pub(super) fn block_state_data_at(
    game: &GameState,
    pos: eternal_world::position::BlockPos,
) -> &eternal_world::block::BlockStateData {
    game.block_registry
        .block_state_data(game.chunk_store.get_block_state(pos.x, pos.y, pos.z))
}

/// Vanilla `Hud.canRenderCrosshairForSpectator`: the target is a block shown
/// as interactable in spectator mode, or a menu-providing entity.
pub(super) fn spectator_crosshair(game: &GameState) -> bool {
    match camera_target(game) {
        Some(HitResult::Block(hit)) => {
            eternal_game::player::interaction::interactable_in_spectator(block_state_data_at(
                game,
                hit.block_pos,
            ))
        }
        // `MenuProvider`: the `ContainerEntity`s.
        Some(HitResult::Entity(hit)) => game
            .entity_kinds
            .get(&hit.entity_id)
            .is_some_and(|&kind| is_container_entity(kind)),
        _ => false,
    }
}

pub(super) fn hand_visible(sleeping: bool, hide_gui: bool, game_mode: u8) -> bool {
    !sleeping && !hide_gui && game_mode != 3
}

pub(super) fn should_render_local_player(
    benchmark_running: bool,
    first_person: bool,
    sleeping: bool,
    death_animation_finished: bool,
) -> bool {
    !benchmark_running && (!first_person || sleeping) && !death_animation_finished
}

pub(super) fn eye_lightmap_brightness(game: &GameState) -> f32 {
    let eye = game.player.eye_pos();
    let level = game.chunk_store.max_local_raw_brightness(
        eye.x.floor() as i32,
        eye.y.floor() as i32,
        eye.z.floor() as i32,
        game.sky_darken(),
    );
    eternal_world::light::lightmap_brightness(level, game.ambient_light)
}

/// Approximates vanilla's data-driven `equippable.camera_overlay` component
/// check (item components aren't tracked): a carved pumpkin in the head slot.
pub(super) fn head_is_carved_pumpkin(player: &LocalPlayer) -> bool {
    match player
        .inventory
        .slot(eternal_game::player::inventory::ARMOR_START)
    {
        pomme_item::ItemStack::Present(d) => {
            eternal_game::player::inventory::item_resource_name(d.kind) == "carved_pumpkin"
        }
        _ => false,
    }
}

/// Vanilla `Camera.setup`: the third-person camera backs off by the larger of
/// the player's and a living mount's `camera_distance`.
pub(super) fn detached_distance(own: f32, mount: Option<f32>) -> f32 {
    mount.map_or(own, |mount| own.max(mount))
}

/// `Camera.alignWithEntity` for a rider of a `Minecart` under the new
/// behaviour: the eye is carried by the cart's lerped position rather than
/// by the player's own.
pub(super) fn riding_cart_eye(game: &GameState, partial_tick: f32) -> Option<Position> {
    let cart = game.non_living_store.get(game.riding_vehicle_id?)?;
    let lerp = cart.minecart.lerp.as_ref().filter(|lerp| lerp.has_lerp())?;
    (cart.kind == EntityKind::Minecart).then(|| {
        let player = &game.player;
        let eye_height =
            player.prev_eye_height + (player.eye_height - player.prev_eye_height) * partial_tick;
        Position::from(
            lerp.at(partial_tick).position
                + (*player.position - *cart.position)
                + glam::dvec3(0.0, f64::from(eye_height), 0.0),
        )
    })
}

/// Vanilla `LivingEntity.getBedOrientation` for a sleeper's bed.
pub(super) fn bed_orientation(
    game: &GameState,
    sleeping_pos: Option<eternal_world::position::BlockPos>,
) -> Option<BedDirection> {
    block_state_data_at(game, sleeping_pos?).bed_direction()
}

/// Vanilla `LivingEntityRenderer`: hurt or dying entities take the red overlay.
pub(super) fn has_red_overlay(hurt_time: u8, death_time: u32) -> bool {
    hurt_time > 0 || death_time > 0
}

/// Vanilla `LivingEntityRenderState.deathTime`: the clock plus the partial
/// tick, or zero while alive.
pub(super) fn render_death_time(death_time: u32, partial_tick: f32) -> f32 {
    if death_time > 0 {
        death_time as f32 + partial_tick
    } else {
        0.0
    }
}
