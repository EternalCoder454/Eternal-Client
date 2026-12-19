use eternal_client_core::singleplayer::World;
use eternal_net_client::net::connection::ConnectionHandle;
use eternal_render::renderer::pipelines::menu_overlay::MenuElement;

use crate::app::core::AppCore;
use crate::app::phases::in_game::{GameState, build_server_screens};
use crate::app::phases::{ConnectionPhase, Gfx, Panorama, draw_status};

pub enum ConnectingUpdateResult {
    None,
    ManualDisconnect,
    Disconnected { reason: String },
    JoinGame,
}

#[expect(
    clippy::too_many_arguments,
    reason = "one parameter per field of the phase it updates"
)]
pub fn update_connecting(
    core: &mut AppCore,
    dt: f32,
    gfx: &mut Gfx,
    panorama: &mut Panorama,
    connect_phase: &mut ConnectionPhase,
    connection: &ConnectionHandle,
    game: &mut GameState,
    world: Option<&mut World>,
) -> ConnectingUpdateResult {
    // Polled before the network, so a server that failed to start reports its
    // own reason rather than the end of file its death also causes. The phase
    // stays `StartingWorld` until the connection reports in; vanilla shows one
    // screen from server start until terrain appears.
    let mut local_status = None;
    let mut local_progress = None;
    if let Some(world) = world {
        if let Err(reason) = world.poll() {
            return ConnectingUpdateResult::Disconnected { reason };
        }
        if let Some(mods) = world.take_notice() {
            game.toasts.add_system(
                "Server mod turned off".to_owned(),
                vec![mods, "It stopped the world from starting.".to_owned()],
            );
        }
        // Eternal: a downloaded server says what its start is doing
        // (downloads, Java, spawn preparation).
        if matches!(connect_phase, ConnectionPhase::StartingWorld) {
            local_status = world.status();
            local_progress = world.progress();
        }
    }

    // Added before the drain, which takes everything once a tick is owed.
    if matches!(connect_phase, ConnectionPhase::Loading) && game.level_load.is_some() {
        core.tick_accumulator += dt;
    }
    let disconnect_reason = core.drain_network_events(
        connection,
        Some(connect_phase),
        &mut gfx.renderer,
        &gfx.window,
        game,
    );
    crate::app::pack_options::sync_resource_packs(core);
    if let Some(reason) = disconnect_reason {
        return ConnectingUpdateResult::Disconnected { reason };
    }

    if matches!(connect_phase, ConnectionPhase::Loading) {
        game.drain_and_upload_meshes(&mut gfx.renderer);
        // Vanilla runs `ClientLevel.update()` every frame, loading screen
        // included; the load gate waits on the light this applies.
        game.update_light();

        // Vanilla keeps ticking behind the loading screen: the tracker advances
        // and every tick is still marked with `client_tick_end`, while
        // `LocalPlayer.tick` stays parked. Those ticks need a level, which
        // arrives with the login that also starts the tracker.
        if game.level_load.is_some() {
            let ticks = super::in_game::ticks_to_run(&mut core.tick_accumulator);
            for done in 0..ticks {
                AppCore::tick_level_load(gfx.renderer.camera_render_position(), connection, game);
                if game.client_loaded {
                    // Vanilla closes `LevelLoadingScreen` on the same tick that
                    // sends `player_loaded`, and the local player then ticks
                    // (and moves) later in it. Hand this tick and the rest to
                    // the game phase, which runs them before handling packets.
                    core.carried_ticks = ticks - done;
                    tracing::info!("Joined in {} ms", game.join_started.elapsed().as_millis());
                    return ConnectingUpdateResult::JoinGame;
                }
                AppCore::send_client_tick_end(connection);
            }
        } else {
            core.tick_accumulator = 0.0;
        }
    }

    let status_text = match connect_phase {
        _ if local_status.is_some() => local_status.as_deref().unwrap_or_default(),
        // A world keeps one status until its terrain appears.
        ConnectionPhase::StartingWorld
        | ConnectionPhase::Configuring { world: true }
        | ConnectionPhase::Loading => "Loading terrain...",
        ConnectionPhase::Connecting => "Connecting to the server...",
        // Vanilla `connect.joining`: logged in, the server is sending its
        // registries and packs.
        ConnectionPhase::Configuring { world: false } => "Joining world...",
    };

    super::in_game::announce_screenshots(gfx, game);
    if game.dialog_open() {
        draw_server_dialog(core, dt, gfx, panorama, connection, game);
    } else if draw_status(
        core,
        dt,
        gfx,
        panorama,
        status_text,
        Some("Cancel"),
        local_progress,
    ) {
        return ConnectingUpdateResult::ManualDisconnect;
    }

    ConnectingUpdateResult::None
}

/// A configuration-phase dialog, shown in place of the connect screen with
/// the confirm screen its links can open.
fn draw_server_dialog(
    core: &mut AppCore,
    dt: f32,
    gfx: &mut Gfx,
    panorama: &mut Panorama,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    panorama.update(dt);

    let sw = gfx.renderer.screen_width() as f32;
    let sh = gfx.renderer.screen_height() as f32;
    let gs = core.menu.gui_scale(sw, sh);
    gfx.renderer.set_core_gui(gs, 0);

    // A configuration-phase dialog can carry object glyphs, which load into
    // the same atlas the in-game text uses.
    core.sync_game_dynamic_atlas(game, &mut gfx.renderer, false);

    let mut elements = vec![MenuElement::BlurBackground];
    let text_events = core.input.drain_text_events();
    // The connecting screen runs no client ticks, so the dialog's own
    // timers fall back to wall time.
    build_server_screens(
        &mut elements,
        sw,
        sh,
        gs,
        core,
        gfx,
        connection,
        game,
        None,
        &text_events,
    );

    let cursor = core.input.cursor_pos();
    if let Err(e) = gfx
        .renderer
        .render_menu(&gfx.window, panorama.scroll(), elements, cursor, None)
    {
        crate::app::note_render_error(&e);
    }
}
