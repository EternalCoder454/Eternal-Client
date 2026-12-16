//! Eternal: the shader keys, as Iris has them. R reloads the active pack
//! from disk, K switches shaders off and on while keeping the pack
//! selected, O opens the pack list (Video Settings, Shaders). Each says
//! what happened in chat. They act with no screen or text field open.

use std::time::{Duration, Instant};

use eternal_client_core::ui::common;
use eternal_input::input::action::Action;
use eternal_render::renderer::pack_status::PackStatus;
use eternal_text::text_span::TextSpan;

use super::Gfx;
use super::in_game::GameState;
use crate::app::core::AppCore;

/// How long a reload may take before it is no longer reported.
const REPORT_WITHIN: Duration = Duration::from_secs(120);

fn say(game: &mut GameState, text: String, ok: bool) {
    let color = if ok {
        common::WHITE
    } else {
        common::rgb(0xff5555)
    };
    game.chat
        .push_message(vec![TextSpan::new(format!("[Shaders] {text}"), color)]);
}

/// Runs once a frame, before the frame picks the pack to draw.
pub fn update(core: &mut AppCore, gfx: &mut Gfx, game: &mut GameState) {
    let keys = &mut core.menu.shader_keys;
    // Choosing another pack ends a pause.
    if keys.paused.is_some() && keys.paused != core.menu.shader_pack {
        keys.paused = None;
    }

    // Say how a reload or switch-on turned out.
    if let Some((since, ok_text)) = core.menu.shader_keys.awaiting.take() {
        match gfx.renderer.pack_status() {
            PackStatus::Ready => say(game, ok_text, true),
            PackStatus::Failed(error) => say(game, error, false),
            PackStatus::Pending if since.elapsed() < REPORT_WITHIN => {
                core.menu.shader_keys.awaiting = Some((since, ok_text));
            }
            PackStatus::Pending => {}
        }
    }

    // Typing in chat, a sign, a book or any screen is not gameplay.
    if !game.input_live() || game.wants_text_input() {
        return;
    }
    let reload = core.input.action_input_just_pressed(Action::ShaderReload);
    let toggle = core.input.action_input_just_pressed(Action::ShaderToggle);
    let select = core.input.action_input_just_pressed(Action::ShaderSelect);

    if select {
        core.menu.open_shader_packs(&core.input.key_bindings);
        game.options_from_game = true;
        game.paused = true;
        core.apply_cursor_grab(&gfx.window, Some(game));
        return;
    }
    if !reload && !toggle {
        return;
    }
    let Some(name) = core.menu.shader_pack.clone() else {
        say(
            game,
            "No shader pack is selected. Press O to choose one.".into(),
            false,
        );
        return;
    };
    let keys = &mut core.menu.shader_keys;
    if toggle && keys.paused.is_none() {
        keys.paused = Some(name);
        keys.awaiting = None;
        say(game, "Shaders turned off".into(), true);
    } else if toggle {
        keys.paused = None;
        keys.awaiting = Some((Instant::now(), format!("Shaders turned on: {name}")));
        gfx.renderer.clear_pack_error();
    } else {
        // Reload: read the pack again from disk, with its saved settings.
        keys.paused = None;
        keys.awaiting = Some((Instant::now(), "Reloaded shaders".into()));
        gfx.renderer.clear_pack_error();
        gfx.renderer.reload_shader_pack();
    }
}
