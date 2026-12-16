//! Eternal: applies the packets pomme used to skip (see `net::misc_wire`).

use eternal_core::components::LookDirection;
use eternal_game::world::server_state::look_at_angles;
use eternal_net_client::net::misc_wire::{LookTarget, ServerEvent};
use eternal_render::renderer::Renderer;
use glam::DVec3;

use crate::app::phases::in_game::GameState;

/// Applies `event` to the game; `LookAt` turns the camera, the rest is
/// [`eternal_game::world::server_state::ServerState`]'s.
pub fn apply(game: &mut GameState, renderer: &mut Renderer, event: ServerEvent) {
    let ServerEvent::LookAt { from_eyes, target } = &event else {
        let tick = game.tick_count;
        // Eternal: the default spawn names the world for the distant cache.
        if let ServerEvent::DefaultSpawn(spawn) = &event
            && game
                .world_key
                .note_spawn(&spawn.dimension, [spawn.pos.x, spawn.pos.y, spawn.pos.z])
        {
            game.set_distant_cache_key();
        }
        game.server.apply(&event, tick);
        if matches!(event, ServerEvent::CustomCompletions { .. }) {
            game.chat
                .set_custom_completions(game.server.completions.clone());
        }
        return;
    };
    let target = match target {
        LookTarget::Position(p) => DVec3::from_array(*p),
        LookTarget::Entity { id, eyes, fallback } => {
            entity_anchor(game, *id, *eyes).unwrap_or(DVec3::from_array(*fallback))
        }
    };
    let from = if *from_eyes {
        *game.player.eye_pos()
    } else {
        *game.player.position
    };
    let (y_rot, x_rot) = look_at_angles(from, target);
    // Vanilla `Entity.lookAt`: rotation and its previous value both set.
    let look = LookDirection::new(y_rot, x_rot);
    game.player.look_dir = look;
    game.player.prev_look_dir = look;
    renderer.reset_camera(game.player.eye_pos(), look);
}

/// `EntityAnchorArgument.Anchor.apply` for a known entity.
fn entity_anchor(game: &GameState, id: i32, eyes: bool) -> Option<DVec3> {
    if let Some(entity) = game.entity_store.living.get(&id) {
        return Some(if eyes {
            *entity.eye_position(1.0)
        } else {
            *entity.position
        });
    }
    game.non_living_store.get(id).map(|e| *e.position)
}
