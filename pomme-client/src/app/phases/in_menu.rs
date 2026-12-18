use eternal_client_core::singleplayer::{self, World};
use eternal_client_core::ui::menu::{Disconnection, MenuAction};
use eternal_net_client::net::connection::{ConnectArgs, Transport};

use crate::app::QuickPlay;
use crate::app::core::AppCore;
use crate::app::pack_options::{apply_resource_pack_options, sync_resource_packs};
use crate::app::phases::{Gfx, Panorama};

pub enum MenuUpdateResult {
    None,
    Connect {
        connect_args: Box<ConnectArgs>,
        world: Option<World>,
    },
    Quit,
}

/// Starts the integrated server for save folder `folder` and connects to it;
/// on failure the menu shows why.
pub fn open_world(core: &mut AppCore, folder: &str, quick_play: bool) -> MenuUpdateResult {
    // Vanilla `quickplay.error.invalid_identifier`.
    let mut world_name = String::new();
    let opened = core
        .menu
        .world_to_launch(folder)
        .ok_or_else(|| "Could not find a world with the provided identifier".to_owned())
        .and_then(|(summary, dir)| {
            world_name = summary.name.clone();
            // Eternal: a world on a downloaded server starts it in its own
            // process and joins it once it listens.
            if eternal_client_core::local_server::is_local_server(&dir) {
                let (world, ready) = eternal_client_core::local_server::LocalWorld::open(
                    &summary,
                    &dir,
                    eternal_client_core::local_server::cache(&core.data_dirs.game_dir),
                    core.view_distance(),
                    core.simulation_distance(),
                    eternal_client_core::local_server::LocalPlayer {
                        name: core.user.username.clone(),
                        uuid: core.user.uuid,
                        signed_in: core.user.access_token.is_some(),
                    },
                );
                return Ok((World::Local(world), Err(ready)));
            }
            singleplayer::open(
                &summary,
                &dir,
                core.view_distance(),
                core.simulation_distance(),
            )
            .map(|(world, end)| (world, Ok(end)))
        });
    let (world, client_end) = match opened {
        Ok(opened) => opened,
        Err(reason) => {
            tracing::error!("Failed to open {folder}: {reason}");
            core.menu.show_disconnect(
                Disconnection::world(reason, quick_play),
                &core.input.key_bindings,
            );
            return MenuUpdateResult::None;
        }
    };
    core.menu.world_played(folder);
    core.presence_world = world_name;
    core.audio.stop_menu_music();
    core.begin_server_packs(None);
    let username = core.user.username.clone();
    MenuUpdateResult::Connect {
        connect_args: Box::new(connect_args(
            core,
            match client_end {
                Ok(end) => Transport::Memory {
                    end,
                    protocol: singleplayer::PROTOCOL,
                },
                Err(ready) => Transport::Local { ready },
            },
            username,
        )),
        world: Some(world),
    }
}

/// Starts `--quick-access-multiplayer` or `--quick-access-singleplayer`.
pub fn quick_play(core: &mut AppCore, play: QuickPlay) -> MenuUpdateResult {
    match play {
        QuickPlay::Multiplayer(server) => {
            core.begin_server_packs(Some(core.menu.saved_server(&server)));
            // Eternal: the saved list's protocol for this address skips the
            // join-time probe.
            let protocol = core
                .menu
                .saved_entry(&server)
                .and_then(|entry| entry.protocol);
            // Eternal: for the Disconnected screen's Reconnect.
            let joined = core.menu.saved_server(&server);
            let username = core.user.username.clone();
            core.menu.remember_join(&joined, &username, protocol);
            MenuUpdateResult::Connect {
                connect_args: Box::new(connect_args(
                    core,
                    Transport::Remote { server, protocol },
                    core.user.username.clone(),
                )),
                world: None,
            }
        }
        QuickPlay::Singleplayer(folder) => open_world(core, &folder, true),
    }
}

pub fn connect_args(core: &AppCore, transport: Transport, username: String) -> ConnectArgs {
    // Eternal: the configuration phase's client information carries it.
    eternal_net_client::net::set_particle_status(core.menu.particles);
    ConnectArgs {
        transport,
        username,
        uuid: core.user.uuid,
        access_token: core.user.access_token.clone(),
        view_distance: core.view_distance(),
        chat_options: core.menu.chat_options,
        skin_options: core.menu.skin_options(),
        // Eternal: a fresh connect carries no cookies.
        cookies: Default::default(),
        transferred: false,
    }
}

pub fn update_menu(
    core: &mut AppCore,
    dt: f32,
    gfx: &mut Gfx,
    panorama: &mut Panorama,
) -> MenuUpdateResult {
    panorama.update(dt);

    // Eternal: a friend's shared world is ready to join: its relay bridge
    // listens on a loopback port (`friends::sharing`).
    if let Some(port) = eternal_client_core::friends::sharing::take_join_port() {
        core.audio.stop_menu_music();
        core.begin_server_packs(None);
        let username = core.user.username.clone();
        return MenuUpdateResult::Connect {
            connect_args: Box::new(connect_args(
                core,
                Transport::Remote {
                    server: format!("127.0.0.1:{port}"),
                    protocol: None,
                },
                username,
            )),
            world: None,
        };
    }

    core.audio.start_menu_music();
    core.update_menu_music(dt);

    let sw = gfx.renderer.screen_width() as f32;
    let sh = gfx.renderer.screen_height() as f32;

    // No chat in the menus; F2 results just log.
    for result in gfx.renderer.take_screenshot_messages() {
        match result {
            Ok(path) => tracing::info!("Saved screenshot as {path}"),
            Err(err) => tracing::warn!("Couldn't save screenshot: {err}"),
        }
    }

    let menu_input = core.build_menu_input(dt);
    sync_resource_packs(core);

    let result = core
        .menu
        .build(sw, sh, &menu_input, &mut core.input.key_bindings, |t, s| {
            gfx.renderer.menu_text_width(t, s)
        });
    core.audio.set_volumes(core.menu.category_volumes());
    let action = result.action;

    if core.input.cursor_moved_this_frame() {
        gfx.window
            .set_cursor(eternal_client_core::ui::common::cursor_icon(
                result.cursor_pointer,
            ));
    }

    if let Some(images) = core.menu.menu_atlas_images() {
        gfx.renderer.update_favicon_atlas(&images);
    }

    // TODO: menu screens (a server MOTD, say) draw object glyphs as their
    // fallback sprite; dropping what they drew keeps those keys out of the
    // next session's atlas.
    gfx.renderer.drain_drawn_inline_objects();

    let gs = core.menu.gui_scale(
        gfx.renderer.screen_width() as f32,
        gfx.renderer.screen_height() as f32,
    );
    gfx.renderer.set_core_gui(gs, 0);
    // Eternal: the screen is one surface, `screen.<name>`, for UI edits.
    let mut elements = result.elements;
    core.input.push_ime_preedit(
        &mut elements,
        gs,
        gfx.renderer.screen_height() as f32,
        |t, s| gfx.renderer.menu_text_width(t, s),
    );
    {
        let r = &gfx.renderer;
        let metrics = eternal_gui::Metrics {
            gs,
            screen_w: r.screen_width() as f32,
            screen_h: r.screen_height() as f32,
            font_size: eternal_text::text::FONT_SIZE,
            line_height: eternal_client_core::ui::common::LINE_HEIGHT as f32,
            text_width: &|t, s| r.menu_text_width(t, s),
        };
        eternal_gui::frame::begin(&metrics);
        eternal_gui::mark(&[], &core.menu.surface_name());
        eternal_gui::frame::finish(&mut elements, &metrics);
    }
    if let Err(e) = gfx.renderer.render_menu(
        &gfx.window,
        panorama.scroll(),
        elements,
        core.input.cursor_pos(),
        core.menu.skin_preview(),
    ) {
        crate::app::note_render_error(&e);
    }

    core.input.clear_just_pressed_actions();

    core.sync_display_mode(&gfx.window);

    gfx.renderer.set_vsync(core.menu.vsync);
    gfx.renderer
        .set_menu_blur_radius(core.menu.menu_background_blurriness);
    gfx.renderer.set_chunk_fade_ms(core.menu.chunk_fade_ms());

    // Eternal: swaps in a pack reload a worker has finished building.
    core.poll_reload(None, &mut gfx.renderer, None);
    apply_resource_pack_options(core, &mut gfx.renderer, None);
    core.apply_font_options(&mut gfx.renderer);

    if result.clicked_button {
        gfx.renderer.trigger_skin_swing();
        core.audio.play_ui_click();
    }

    match action {
        MenuAction::Connect {
            server,
            username,
            protocol,
        } => {
            core.audio.stop_menu_music();
            // Eternal: for the Disconnected screen's Reconnect.
            core.menu.remember_join(&server, &username, protocol);
            let address = server.address.clone();
            core.begin_server_packs(Some(server));

            return MenuUpdateResult::Connect {
                connect_args: Box::new(connect_args(
                    core,
                    Transport::Remote {
                        server: address,
                        protocol,
                    },
                    username,
                )),
                world: None,
            };
        }
        MenuAction::PlayWorld { folder } => return open_world(core, &folder, false),
        MenuAction::ChangeTheme(theme) => {
            core.reload_resource_theme(theme, &mut gfx.renderer);
            core.menu.commit_theme(theme, &core.input.key_bindings);
            sync_resource_packs(core);
            core.menu.start_transition_open();
        }
        MenuAction::Account { account, by_player } => {
            if account.is_none() {
                core.menu.forget_account(&core.user.uuid);
            }
            core.user = match &account {
                Some(account) => eternal_game::user::UserData::from_account(account),
                None => eternal_game::user::UserData::from_args(
                    Some(core.user.username.clone()),
                    None,
                    None,
                ),
            };
            core.menu.set_account(
                core.user.username.clone(),
                core.user.access_token.clone(),
                &core.input.key_bindings,
            );
            gfx.renderer
                .load_player_skin(&core.user, core.resources(), &core.tokio_rt);
            core.menu
                .set_player_face(core.user.has_profile.then_some(&core.user.uuid));
            // Back from the browser the player signed in through. Windows may
            // refuse the focus to a background window; the taskbar flash then
            // points the player back.
            if account.is_some() && by_player {
                gfx.window.focus_window();
                gfx.window
                    .request_user_attention(Some(winit::window::UserAttentionType::Informational));
            }
            if account.is_some()
                && let Some(play) = core.deferred_quick_play.take()
            {
                return quick_play(core, play);
            }
        }
        MenuAction::Quit => {
            return MenuUpdateResult::Quit;
        }
        MenuAction::None => {}
    }

    MenuUpdateResult::None
}
