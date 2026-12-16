//! Eternal: where the game hands input and the Plugins page's switches to
//! native plugins.

use super::core::AppCore;

/// The mouse wheel in a world with no screen: Zoom, then a plugin, may take
/// it, else it moves the hotbar.
pub(crate) fn scroll_world(core: &mut AppCore, scroll: f32) {
    if core.zoom.scroll(f64::from(scroll)) {
        return;
    }
    let taken = !core.plugins.is_empty() && scroll != 0.0 && {
        let mut env = eternal_client_core::plugins::Env {
            input: Some(&core.input),
            ..Default::default()
        };
        core.plugins.dispatch_value(
            eternal_plugin_api::event::SCROLL,
            "",
            f64::from(scroll),
            &mut env,
        )
    };
    if !taken {
        core.input.on_scroll(scroll);
    }
}

/// Eternal: applies the switches made on the Plugins page, and keeps its list
/// current while it shows.
pub(crate) fn sync_plugins(core: &mut AppCore) {
    for (key, enabled) in std::mem::take(&mut core.menu.plugin_toggles) {
        core.plugins.set_enabled(&key, enabled);
    }
    if core.menu.showing_plugins() {
        core.menu.plugin_entries = core.plugins.entries();
    }
}

/// The local player as plugins see it.
pub fn player_info(
    game: &crate::app::phases::in_game::GameState,
) -> eternal_plugin_api::PlayerInfo {
    let player = &game.player;
    eternal_plugin_api::PlayerInfo {
        x: player.position.x,
        y: player.position.y,
        z: player.position.z,
        yaw: player.look_dir.y_rot_deg(),
        pitch: player.look_dir.x_rot_deg(),
        health: player.health,
        max_health: player.max_health,
        food: player.food as i32,
        experience_level: player.experience_level,
        entity_id: player.entity_id,
        game_mode: player.game_mode,
        on_ground: player.on_ground,
        singleplayer: game.singleplayer,
        _reserved: 0,
    }
}
