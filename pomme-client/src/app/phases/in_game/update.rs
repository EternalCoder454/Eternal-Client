//! The per-frame update: input, ticks, world and the frame handed to the
//! renderer.

#[allow(unused_imports)]
use super::*;

pub fn update_game(
    core: &mut AppCore,
    dt: f32,
    raw_dt: f32,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
) -> GameUpdateResult {
    // Snapshot last frame's phase timings before this frame overwrites them:
    // they align with `raw_dt`, which measures the previous frame's full
    // duration.
    let frame_start = std::time::Instant::now();
    let prev_phases = game.last_update_phases;

    // Position the audio listener at the player's head and push current
    // volumes before draining sound packets this frame.
    let listener_pos = game.player.eye_pos();
    core.audio.set_listener(
        listener_pos,
        game.player.look_dir.y_rot_deg(),
        game.player.look_dir.x_rot_deg(),
    );
    core.audio
        .update_entity_sound_position(game.player.entity_id, game.player.position);
    core.audio.set_volumes(core.menu.category_volumes());
    core.audio.set_subtitles_enabled(core.menu.show_subtitles);
    // Vanilla `MusicManager.tick`, on the situational track.
    core.audio.set_situational_music(situational_music(game));
    core.audio.update_menu_music(raw_dt);
    // Eternal: proximity voice chat (Simple Voice Chat servers, the integrated
    // server): plugin messages, the UDP session and the microphone.
    {
        let keys = eternal_net_client::voice::poll_keys(&core.input, game.input_live());
        let settings_open = core.menu.voice_tab_open();
        eternal_net_client::voice::with(|voice| {
            if keys.mute_pressed {
                voice.toggle_mute();
            }
            if keys.deafen_pressed {
                voice.toggle_deafen();
            }
            voice.frame(&eternal_net_client::voice::FrameCtx {
                audio: &core.audio,
                sender: &connection.packet_tx,
                entities: &game.entity_store,
                non_living: Some(&game.non_living_store),
                listener: *listener_pos,
                ptt_held: keys.ptt,
                whisper: keys.whisper,
                settings_open,
            });
        });
    }

    // Eternal: the slow-frame log's phases (`ETERNAL_SLOW_FRAMES`); each
    // names the work since the last.
    eternal_core::slow_frames::lap("audio_voice");
    gfx.renderer.set_vsync(core.menu.vsync);
    // Eternal: Render Scale and Upscale Sharpening.
    gfx.renderer
        .set_render_scale(core.menu.render_scale, core.menu.upscale_sharpening);
    gfx.renderer
        .set_menu_blur_radius(core.menu.menu_background_blurriness);
    gfx.renderer.set_chunk_fade_ms(core.menu.chunk_fade_ms());
    // Eternal: the cull's count readback only feeds F3 and the harness report.
    gfx.renderer
        .set_cull_stats(game.show_debug || cfg!(feature = "test-harness") && harness_cull_stats());
    game.chat.set_options(core.menu.chat_options);

    // Eternal Client plugins: JOIN on the first frame in a world, then this
    // frame's key presses, before the game acts on them.
    // Eternal: a middle click resets a zoom (and then does nothing else).
    if game.input_live()
        && core
            .input
            .just_pressed_mouse()
            .contains(&winit::event::MouseButton::Middle)
        && core.zoom.middle_click()
    {
        core.input
            .swallow_input(eternal_input::input::input_key::InputKey::Mouse(
                winit::event::MouseButton::Middle,
            ));
    }
    if !core.plugins.is_empty() {
        let mut env = eternal_client_core::plugins::Env {
            player: Some(crate::app::plugin_hooks::player_info(game)),
            screen: plugin_screen(core, gfx),
            input: Some(&core.input),
            ..Default::default()
        };
        core.plugins.enter_world(&mut env);
        if game.input_live() {
            let keys = core.input.just_pressed_keys();
            let buttons = core.input.just_pressed_mouse();
            let swallowed = core.plugins.key_presses(&mut env, &keys, &buttons);
            for input in swallowed {
                core.input.swallow_input(input);
            }
        }
    }

    core.retry_cursor_grab(&gfx.window);

    // Vanilla pauseIfInactive: losing OS focus for more than half a second
    // with no screen open pauses the game, which also releases the cursor
    // (otherwise a system overlay like Win-key search opens over a still
    // captured cursor). TODO: F3+P toggle (options.pauseOnLostFocus).
    if core.pause_on_lost_focus
        && core
            .unfocused_since
            .is_some_and(|t| t.elapsed().as_millis() > 500)
        && game.input_live()
        && !game.dead
    {
        game.paused = true;
        game.pause_screen = PauseScreen::Main;
        core.apply_cursor_grab(&gfx.window, Some(game));
    }

    // A harness press goes through the debug chords as a key event's press
    // does, then releases.
    #[cfg(feature = "test-harness")]
    if let Some(code) = core.input.take_harness_release() {
        let f3_held = core.input.action_held(Action::DebugModifier);
        if game.handle_debug_key(
            code,
            f3_held,
            &core.input.key_bindings,
            &mut core.menu,
            connection,
        ) {
            core.input.unclick(code);
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        game.on_key_released(code, &core.input, connection);
    }
    #[cfg(feature = "test-harness")]
    if let Some(code) = core.input.take_harness_key_up() {
        game.on_key_released(code, &core.input, connection);
    }

    eternal_core::slow_frames::lap("input_plugins");
    // The ticks the loading screen handed over finish before any packet is
    // handled, as vanilla's join tick does.
    let carried = std::mem::take(&mut core.carried_ticks);
    let mut ticked = carried > 0;
    let ticks_start = std::time::Instant::now();
    run_ticks(core, gfx, connection, game, carried);
    let mut tick_time = ticks_start.elapsed();
    eternal_core::slow_frames::lap("ticks");

    // Added before the drain, which takes every packet when a tick is owed.
    core.tick_accumulator += dt;
    let disconnect_reason =
        core.drain_network_events(connection, None, &mut gfx.renderer, &gfx.window, game);
    crate::app::pack_options::sync_resource_packs(core);
    eternal_core::slow_frames::lap("packs");
    if let Some(reason) = disconnect_reason.or_else(|| game.dialog_disconnect.take()) {
        return GameUpdateResult::Disconnected { reason };
    }

    game.chat.tick();
    // Eternal: a delayed mention's ping (`ui::chat_mention`).
    if game.chat.take_mention_ping() {
        eternal_client_core::ui::chat_mention::ping(&core.audio);
    }
    for mark in game.chat.take_chat_marks() {
        connection.packet_tx.mark_chat(mark);
    }

    eternal_core::slow_frames::lap("chat");
    game.drain_and_upload_meshes(&mut gfx.renderer);

    // Sky time ticks unconditionally so it keeps flowing in menus.
    core.time_tick_accumulator = (core.time_tick_accumulator + dt).min(1.0);
    while core.time_tick_accumulator >= TICK_RATE {
        // `ClientLevel.tick` moves the border before the time.
        game.world_border.tick();
        game.sky_state.game_time = game.sky_state.game_time.wrapping_add(1);
        game.clocks.tick(game.sky_state.game_time);
        game.sync_day_time();
        game.sample_biomes(gfx.renderer.camera_render_position());
        game.environment_probe.tick(game.resolve_environment());
        crate::sky_probe::log(game); // Eternal
        core.time_tick_accumulator -= TICK_RATE;
    }

    if game.input_live() && game.chunk_load_bench.is_none() {
        gfx.renderer.update_camera(
            &mut core.input,
            dt,
            core.menu.sensitivity,
            core.menu.invert_mouse_x,
            core.menu.invert_mouse_y,
        );
        // `Entity.turn` tells the vehicle (`onPassengerTurned`): a boat holds
        // its rider's yaw within reach of its own.
        if let Some(boat) = game
            .riding_vehicle()
            .filter(|v| eternal_game::entity::is_boat(v.entity_type))
        {
            let look = gfx.renderer.camera_look_dir();
            let yaw = clamp_rider_yaw(look.y_rot_deg(), boat.body_y_rot_deg);
            gfx.renderer
                .set_camera_look_dir(LookDirection::new(yaw, look.x_rot_deg()));
        }
    }

    // Menus never pause the simulation; tick_physics substitutes neutral input.
    let ticks = ticks_to_run(&mut core.tick_accumulator);
    ticked |= ticks > 0;
    eternal_core::slow_frames::lap("time_camera");
    let ticks_start = std::time::Instant::now();
    run_ticks(core, gfx, connection, game, ticks);
    tick_time += ticks_start.elapsed();
    eternal_core::slow_frames::lap("ticks");
    // Eternal: 0 on a frame no tick ran, which the benchmark counts.
    game.last_update_phases.tick_ms = if ticked {
        tick_time.as_secs_f32() * 1000.0
    } else {
        0.0
    };

    // Once per frame after the frame's ticks, where vanilla `Minecraft.runTick`
    // calls `level.update()`.
    let light_start = std::time::Instant::now();
    game.update_light();
    game.last_update_phases.light_ms = light_start.elapsed().as_secs_f32() * 1000.0;
    eternal_core::slow_frames::lap("light");

    // F1 (vanilla keyToggleGui); only while no screen or chat is open.
    if core.input.action_input_just_pressed(Action::ToggleGui) && game.input_live() {
        game.hide_gui = !game.hide_gui;
    }
    if std::mem::take(&mut game.stop_sleeping_requested) {
        core.send_stop_sleeping(connection, game);
    }

    // Vanilla `Gui.tick`: the bed chat follows the sleeping state.
    if !game.player.is_sleeping() && game.chat.on_player_woke_up(game.command_tree.as_deref()) {
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
    if game.player.is_sleeping() && game.input_live() {
        game.chat.open_in_bed(game.command_tree.as_deref());
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
    // TODO: remaining vanilla keybinds with no backing feature yet:
    // L advancements, O friends overlay (in-game),
    // G quick actions, C/X creative saved hotbars, spectator hotbar select.

    announce_screenshots(gfx, game);

    // F3+A: drop every mesh and re-enqueue all loaded columns.
    if game.pending_chunk_reload {
        game.pending_chunk_reload = false;
        game.remesh_all_columns();
        gfx.renderer.clear_chunk_meshes();
        game.vis_valid = false;
        game.pending_load_rescan = true;
    }

    let partial_tick = core.tick_accumulator / TICK_RATE;

    // Eternal Client plugins: FRAME, then the view they asked for (zoom).
    // Key binds read as up while a screen has the input.
    if !core.plugins.is_empty() {
        let mut env = eternal_client_core::plugins::Env {
            player: Some(crate::app::plugin_hooks::player_info(game)),
            screen: plugin_screen(core, gfx),
            input: game.input_live().then_some(&core.input),
            ..Default::default()
        };
        core.plugins.dispatch_value(
            eternal_plugin_api::event::FRAME,
            "",
            f64::from(partial_tick.clamp(0.0, 1.0)),
            &mut env,
        );
    }
    // Eternal: Zoom, built in, after the plugins; settings changed on the
    // Zoom tab apply at once.
    if let Some(settings) = core.menu.take_zoom_settings() {
        core.zoom.set_settings(settings);
    }
    core.zoom.frame(
        game.input_live().then_some(&core.input),
        partial_tick.clamp(0.0, 1.0),
    );
    gfx.renderer.set_plugin_view(eternal_input::zoom::combine(
        core.plugins.view(),
        core.zoom.view(),
    ));

    let enter = core.input.enter_pressed();
    let tab = core.input.tab_pressed();
    let shift = core.input.shift_held();
    let up = core.input.up_pressed();
    let down = core.input.down_pressed();
    let page_up = core.input.page_up_pressed();
    let page_down = core.input.page_down_pressed();
    // The ordered key/char stream goes to whichever text consumer owns this
    // frame; menus (in-game options) drain it themselves in build_menu_input.
    let text_events = if game.chat.is_open() || game.wants_text_input() {
        core.input.drain_text_events()
    } else {
        Vec::new()
    };
    let text_sw = gfx.renderer.screen_width() as f32;
    let text_gs = core
        .menu
        .gui_scale(text_sw, gfx.renderer.screen_height() as f32);
    let text_fs = common::FONT_SIZE * text_gs;
    let chat_was_open = game.chat.is_open();
    if game.dialog_open() {
        // The dialog, or the ConfirmScreen over it, replaces ChatScreen and
        // takes its input; `build_server_screens` hands the typing on.
    } else if let Some(msg) = game.chat.handle_key_input(
        &text_events,
        enter,
        tab,
        shift,
        up,
        down,
        page_up,
        page_down,
        text_sw - 4.0 * text_gs,
        &|s| gfx.renderer.menu_text_width(s, text_fs),
        game.command_tree.as_deref(),
    ) {
        let builtin = core.plugins.builtin_command(&msg, &core.data_dirs.game_dir);
        let cancelled = builtin.is_some()
            || !core.plugins.is_empty() && {
                let mut env = eternal_client_core::plugins::Env {
                    player: Some(crate::app::plugin_hooks::player_info(game)),
                    screen: plugin_screen(core, gfx),
                    input: Some(&core.input),
                    ..Default::default()
                };
                core.plugins
                    .dispatch(eternal_plugin_api::event::CHAT_SEND, &msg, &mut env)
            };
        for line in builtin.into_iter().flatten() {
            game.chat
                .push_message(vec![eternal_text::text_span::TextSpan::new(line, [1.0; 4])]);
        }
        if !cancelled {
            core.send_chat_message(connection, msg);
        }
    }
    // Enter closes chat even when there was nothing to send.
    if chat_was_open && !game.chat.is_open() {
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
    if game.server_dialog.is_none() && game.chat.is_open() {
        let scroll = core.input.consume_menu_scroll();
        if scroll != 0.0 {
            game.chat
                .handle_scroll(core.input.cursor_pos(), scroll, shift);
        }
    }
    if let Some((id, command)) = game.chat.take_suggestion_request() {
        connection.packet_tx.send(GamePacket::CommandSuggestion {
            id: id as i32,
            command,
        });
    }

    // Chat counts as text capture too, so digits/E/Q/F type instead of acting
    // as game keys (vanilla suppresses KeyMappings while any screen is open).
    core.input.text_capture = game.wants_text_input() || game.chat.is_open();
    let screen_open = game.paused || game.gui_open() || game.full_screen_open();
    core.input.set_menu_capture(screen_open);
    core.input.controls = core.menu.controls;
    core.input
        .set_screen_open(screen_open || core.input.text_capture);
    game.player.sprint_window = u32::from(core.menu.controls.sprint_window);
    core.input.spectator = eternal_game::player::is_spectator(game.player.game_mode);
    let faces_shown = (core.input.spectator && game.spectator.is_menu_active())
        || (game.online_mode && core.input.performing_action(input::Action::ViewPlayerList))
        // Eternal: the Social Interactions screen's rows have faces too.
        || core.menu.is_social_screen();
    core.sync_game_dynamic_atlas(game, &mut gfx.renderer, faces_shown);

    // The F3+F4 switcher shows the mouse cursor while open.
    let switcher_open = game.game_mode_switcher.is_some();
    if switcher_open != game.switcher_was_open {
        game.switcher_was_open = switcher_open;
        core.apply_cursor_grab(&gfx.window, Some(game));
    }

    let mut close_inventory = false;
    let mut pause_action = PauseAction::None;
    let mut death_action = DeathAction::None;

    let sleeping_direction = bed_orientation(game, game.player.sleeping_pos);
    let is_sleeping = game.player.is_sleeping();
    // `Camera.alignWithEntity`, then the first-person sleeping `move(0, 0.15,
    // 0)`.
    let first_person_lift = if is_sleeping && gfx.renderer.is_first_person() {
        0.15
    } else {
        0.0
    };
    // Vanilla `Camera.setup` follows the camera entity: a spectated mob's
    // eye and view rotation, else the local player's.
    let spectated = game.spectated();
    let camera_pivot = match spectated {
        Some(e) => e.eye_position(partial_tick),
        None => {
            riding_cart_eye(game, partial_tick).unwrap_or_else(|| {
                game.player
                    .prev_eye_pos()
                    .lerp(game.player.eye_pos(), partial_tick as f64)
            }) + glam::dvec3(0.0, first_person_lift, 0.0)
        }
    };
    gfx.renderer.sync_camera_pos(camera_pivot);
    gfx.renderer
        .set_camera_yaw_ease(game.rider_yaw_turn * (1.0 - partial_tick));
    gfx.renderer
        .set_entity_camera_look(spectated.map(|e| e.view_look(partial_tick)));
    gfx.renderer.set_sleeping_camera_look(is_sleeping.then(|| {
        sleeping_direction
            .map(BedDirection::camera_yaw_deg)
            .unwrap_or(0.0)
    }));
    // Per-frame FOV interpolation; set before the frustum/view-projection
    // reads.
    gfx.renderer.set_render_partial_tick(partial_tick);
    gfx.renderer.set_death_time(if game.dead {
        game.player.death_time as f32 + partial_tick
    } else {
        0.0
    });
    gfx.renderer.set_hurt(
        game.player.hurt_time,
        game.player.hurt_dir,
        core.menu.damage_tilt_strength,
    );
    // Plain lerp (vanilla getInterpolatedWalkDistance); the
    // forward-extrapolating camera variant judders across tick boundaries when
    // per-tick speed varies.
    let bob_walk = game
        .player
        .prev_walk_dist
        .lerp(game.player.walk_dist, partial_tick);
    let bob_amount = game.player.prev_bob.lerp(game.player.bob, partial_tick);
    gfx.renderer.set_view_bob(
        bob_walk,
        bob_amount,
        core.menu.view_bobbing && !game.deterministic,
    );
    gfx.renderer.set_post_effect(game.drawn_spectator_effect());
    gfx.renderer.update_third_person_distance(
        game.block_registry.render_view(),
        camera_pivot,
        &game.chunk_store,
        game.third_person_distance(),
    );
    // Esc cancels a running benchmark.
    if std::mem::take(&mut game.chunk_load_abort) && game.chunk_load_bench.take().is_some() {
        end_chunk_load(core, game, connection);
    }
    // Watch the chunk-load benchmark from straight above, framed to its load
    // radius.
    match &game.chunk_load_bench {
        Some(bench) => {
            let radius = bench.effective_rd().max(1) as f32 * 16.0;
            gfx.renderer.set_top_down_radius(radius);
        }
        None => gfx.renderer.clear_top_down(),
    }

    let sw = gfx.renderer.screen_width() as f32;
    let sh = gfx.renderer.screen_height() as f32;
    let gs = core.menu.gui_scale(sw, sh);
    gfx.renderer
        .set_core_gui(gs, game.sky_state.game_time as i64);

    eternal_core::slow_frames::lap("view_input");
    let mut elements: Vec<MenuElement> = Vec::new();
    // Eternal: the frame's surfaces start here (`eternal-gui`).
    {
        let r = &gfx.renderer;
        eternal_gui::frame::begin(&eternal_gui::Metrics {
            gs,
            screen_w: sw,
            screen_h: sh,
            font_size: eternal_text::text::FONT_SIZE,
            line_height: eternal_client_core::ui::common::LINE_HEIGHT as f32,
            text_width: &|t, s| r.menu_text_width(t, s),
        });
    }

    // A player head resolves its profile when its item draws: on the HUD's
    // hotbar and offhand, and in the open screen's slots and cursor.
    let inventory = &game.player.inventory;
    let screen_slots =
        game.inventory_open || game.open_container.is_some() || game.creative_inventory_open;
    let shown = if screen_slots {
        game.menu_slots()
    } else {
        inventory.hotbar_slots()
    };
    for profile in shown
        .iter()
        .chain([inventory.offhand(), &game.cursor_item])
        .filter_map(pomme_item::ItemStack::as_present)
        .filter_map(eternal_game::player::head_profile::HeadProfile::of_stack)
    {
        core.request_head(profile);
    }
    // Eternal: and so does a head an entity wears (`CustomHeadLayer`),
    // checked four times a second: decoding every worn profile each frame
    // copies and hashes its textures, and a head stays cached for minutes.
    thread_local! {
        static WORN_HEADS_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }
    let worn_due = WORN_HEADS_AT
        .get()
        .is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(250));
    if worn_due {
        WORN_HEADS_AT.set(Some(Instant::now()));
    }
    for profile in game
        .entity_store
        .living
        .values()
        .filter(|_| worn_due)
        .filter_map(|entity| entity.equipment(EquipmentSlot::Head))
        .filter_map(pomme_item::ItemStack::as_present)
        .filter_map(eternal_game::player::head_profile::HeadProfile::of_stack)
    {
        core.request_head(profile);
    }

    // Eternal: and a player head placed as a block, within the distance block
    // entities draw at.
    if worn_due {
        for (_, entity) in game
            .chunk_store
            .block_entities
            .near(*game.player.position, 64.0)
        {
            if let eternal_game::world::block_entity_client::ClientState::Skull(skull) =
                &entity.client
                && let Some(profile) = &skull.profile
            {
                core.request_head(profile.clone());
            }
        }
    }

    // TODO: Pomme doesn't track the server's reduced debug info yet.
    let enabled = core
        .menu
        .debug_entries
        .currently_enabled(game.show_debug, false);
    // Eternal: F3 draws its cards instead of vanilla's columns.
    let debug = if enabled.is_empty() || game.show_debug {
        DebugColumns::default()
    } else {
        debug_entries::entry_columns(
            &enabled,
            &DebugEntryInput {
                fps: gfx.fps_counter.display_fps(),
                framerate_limit: core.menu.max_framerate,
                present_mode: gfx.renderer.present_mode(),
                // Eternal: asked of the window system twice a second, not
                // every frame.
                refresh_rate_hz: eternal_client_core::ui::eternal_debug::refresh_rate_hz(
                    &gfx.window,
                ),
                lows: gfx.fps_counter.lows(),
            },
        )
    };
    // The chunk-load benchmark renders a clean top-down view: only terrain, no
    // HUD, entities/player, held item, clouds, or weather — and skipping them
    // also keeps the measured frame times honest.
    let benchmark_running = game.chunk_load_bench.is_some();
    // Underwater overlay (vanilla ScreenEffectRenderer.submitWater): part of
    // the 3D pass in vanilla, so it shows even with the GUI hidden, but not
    // while sleeping.
    if !benchmark_running
        && gfx.renderer.is_first_person()
        && !eternal_game::player::is_spectator(game.player.game_mode)
        && !game.player.is_sleeping()
        && game.player.eyes_in_water
    {
        hud::build_underwater_overlay(
            &mut elements,
            sw,
            sh,
            eye_lightmap_brightness(game),
            game.player.look_dir.y_rot_deg(),
            game.player.look_dir.x_rot_deg(),
        );
    }
    hud(
        core,
        dt,
        raw_dt,
        gfx,
        connection,
        game,
        &mut elements,
        sw,
        sh,
        gs,
        partial_tick,
        benchmark_running,
    );

    // Eternal: Zoom's vignette, then plugins, over the HUD, under the sleep
    // fade, titles and chat.
    if !benchmark_running && !game.hide_gui {
        core.zoom.hud(&mut elements, sw, sh);
    }
    if !core.plugins.is_empty() && !benchmark_running && !game.hide_gui {
        let mut env = eternal_client_core::plugins::Env {
            player: Some(crate::app::plugin_hooks::player_info(game)),
            screen: plugin_screen(core, gfx),
            input: Some(&core.input),
            draw: Some(eternal_client_core::plugins::Draw {
                elements: &mut elements,
                gs: plugin_screen(core, gfx).gui_scale,
                text_width: &|t, s| gfx.renderer.menu_text_width(t, s),
            }),
        };
        core.plugins
            .dispatch(eternal_plugin_api::event::HUD, "", &mut env);
    }
    flush_plugin_outbox(core, connection, game);

    // Vanilla Hud.extractSleepOverlay sits outside the isHidden gate: above
    // the hotbar/effects/boss bar, below chat and the tab list.
    // TODO: vanilla draws the scoreboard sidebar, action bar, and nameplates
    // above the fade; here they dim under it (build_hud bundles the first two).
    if !benchmark_running {
        hud::build_sleep_overlay(&mut elements, sw, sh, game.player.sleep_counter);
    }

    // Before chat so chat draws over it (vanilla extract order).
    if !benchmark_running && !game.hide_gui {
        game.title.build(&mut elements, sw, sh, gs, partial_tick);
    }

    // F1 hides the closed-chat overlay; an open chat is a screen and renders
    // regardless (vanilla Hud.extractChat vs ChatScreen).
    chat_overlay(
        core,
        dt,
        raw_dt,
        gfx,
        connection,
        game,
        &mut elements,
        sw,
        sh,
        gs,
    );

    eternal_gui::mark(&elements, "tab_list");
    if core.input.performing_action(input::Action::ViewPlayerList)
        && !game.hide_gui
        && !game.paused
        && !game.gui_open()
        && !game.chat.is_open()
        && !game.dead
        && !game.full_screen_open()
    {
        let r = &gfx.renderer;
        eternal_client_core::ui::player_tab::build_player_tab_overlay(
            &mut elements,
            sw,
            &game.tab_list,
            &game.scoreboard,
            game.online_mode,
            gs,
            &|spans, s| r.menu_spans_width(spans, s),
        );
    }

    // Vanilla Hud.extractSubtitleOverlay: drawn last when no screen or an
    // in-game one is open (then even with F1), else here under the screen.
    // The queue is empty while the option is off.
    let subtitle_now = std::time::Instant::now();
    for ev in core.audio.take_subtitle_events() {
        game.subtitles
            .on_play_sound(&ev.key, *ev.pos, ev.range, subtitle_now);
    }
    let in_game_ui = game.in_game_ui() && !game.dialog_open();
    let mut subtitles = Vec::new();
    if core.menu.show_subtitles && !benchmark_running && (!game.hide_gui || in_game_ui) {
        let (yaw_deg, pitch_deg) = gfx.renderer.camera_effective_look_deg();
        game.subtitles.build(
            &mut subtitles,
            sw,
            sh,
            gs,
            gfx.renderer.camera_render_position(),
            yaw_deg,
            pitch_deg,
            subtitle_now,
            &|t, s| gfx.renderer.menu_text_width(t, s),
        );
    }
    eternal_gui::mark(&elements, "subtitles");
    if !in_game_ui && !game.input_live() {
        elements.append(&mut subtitles);
    }

    eternal_gui::mark(&elements, "screen.game_mode_switcher");
    if let Some(switcher) = &mut game.game_mode_switcher {
        eternal_client_core::ui::game_mode_switcher::build_game_mode_switcher(
            &mut elements,
            switcher,
            sw,
            sh,
            core.input.cursor_pos(),
            gs,
        );
    }

    if let Some(ref mut bench) = game.benchmark {
        let entity_count = game.entity_store.living.len() as u32;
        let done = bench.record_frame(
            raw_dt * 1000.0,
            gfx.renderer.last_timings(),
            gfx.renderer.loaded_chunk_count(),
            entity_count,
        );
        let progress = bench.progress();
        elements.push(MenuElement::Rect {
            x: sw * 0.25,
            y: 16.0,
            w: sw * 0.5,
            h: 8.0,
            corner_radius: 4.0,
            color: [1.0, 1.0, 1.0, 0.1],
        });
        elements.push(MenuElement::Rect {
            x: sw * 0.25,
            y: 16.0,
            w: sw * 0.5 * progress,
            h: 8.0,
            corner_radius: 4.0,
            color: [0.294, 0.871, 0.498, 0.8],
        });
        elements.push(MenuElement::Text {
            x: sw / 2.0,
            y: 28.0,
            text: format!("Benchmarking... {:.0}%", progress * 100.0),
            scale: 8.0 * gs,
            color: [1.0, 1.0, 1.0, 1.0],
            centered: true,
        });
        if done {
            let bench = game.benchmark.take().unwrap();
            game.benchmark_result = Some(bench.finish(&core.data_dirs.game_dir));
            game.benchmark_upload = None;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
    }

    eternal_gui::mark(&elements, "benchmark");
    if let Some(ref result) = game.benchmark_result {
        let lines = [
            format!("GPU: {}", result.gpu),
            format!(
                "{}x{} / RD {} / {} chunks / {} entities",
                result.resolution[0],
                result.resolution[1],
                result.render_distance,
                result.peak_chunk_count,
                result.peak_entity_count,
            ),
            format!("Avg FPS: {:.0}", result.avg_fps),
            format!("Min: {:.0} / Max: {:.0}", result.min_fps, result.max_fps),
            format!(
                "Frame: {:.2}ms / P1: {:.2}ms / P99: {:.2}ms",
                result.avg_frame_ms, result.p1_frame_ms, result.p99_frame_ms
            ),
            format!(
                "Fence: {:.2}ms / Cull: {:.2}ms / Draw: {:.2}ms",
                result.avg_fence_ms, result.avg_cull_ms, result.avg_draw_ms
            ),
            format!(
                "{} spikes (>{:.0}ms) - Saved to benchmark.json",
                result.spike_count, 8.0
            ),
        ];
        let json = serde_json::to_string_pretty(result).unwrap_or_default();
        let status = game.benchmark_upload.as_ref().map(|h| {
            h.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        });
        let action = common::push_results_overlay(
            &mut elements,
            sw,
            sh,
            gs,
            sh / 2.0 - 90.0,
            "Benchmark Complete",
            &lines,
            status.as_ref(),
            core.input.cursor_pos(),
            core.input.left_just_pressed(),
            core.input.escape_pressed(),
        );
        apply_result_action(action, ResultKind::Fps, status, json, core, gfx, game);
    }

    if let Some(mut bench) = game.chunk_load_bench.take() {
        let count = gfx.renderer.loaded_chunk_count();
        match bench.update(
            count,
            raw_dt * 1000.0,
            gfx.renderer.last_timings(),
            prev_phases,
        ) {
            ChunkLoadStep::Wait => {
                game.chunk_load_bench = Some(bench);
            }
            ChunkLoadStep::Load(rd) => {
                apply_render_distance(core, game, connection, rd);
                game.chunk_load_bench = Some(bench);
            }
            ChunkLoadStep::Done(result) => {
                end_chunk_load(core, game, connection);
                result.save(&core.data_dirs.game_dir);
                game.chunk_load_result = Some(*result);
                game.chunk_load_upload = None;
                core.apply_cursor_grab(&gfx.window, Some(game));
            }
        }
    }

    if let Some(ref bench) = game.chunk_load_bench {
        let progress = format!("run {}/{}", bench.current_run(), bench.total_runs());
        let label = if bench.resetting() {
            format!("Resetting world... ({progress})")
        } else {
            format!(
                "Loading RD {}... {} chunks ({progress})",
                bench.target_rd(),
                bench.loaded()
            )
        };
        elements.push(MenuElement::Text {
            x: sw / 2.0,
            y: 28.0,
            text: label,
            scale: 8.0 * gs,
            color: [1.0, 1.0, 1.0, 1.0],
            centered: true,
        });
    }

    chunk_load_results(
        core,
        dt,
        raw_dt,
        gfx,
        connection,
        game,
        &mut elements,
        sw,
        sh,
        gs,
    );

    // A dialog is the top screen: the screens under it keep their state
    // (vanilla's `previousScreen`) but neither draw nor take input. The Hud
    // still draws, so chat keeps its unfocused backlog.
    let dialog_open = game.dialog_open();
    game_menus(
        core,
        dt,
        raw_dt,
        gfx,
        connection,
        game,
        &mut elements,
        sw,
        sh,
        gs,
        enter,
        tab,
        dialog_open,
        &mut pause_action,
        &mut death_action,
    );

    let mut player_preview = None;
    let mut book_preview = None;
    let mut entity_preview = None;
    // Eternal: a mount screen's portrait box, its panel scale and the mount.
    let mut mount_portrait: Option<([f32; 4], f32, i32)> = None;
    let mut screen_pointer = false;
    container_screens(
        core,
        gfx,
        connection,
        game,
        &mut elements,
        (sw, sh, gs),
        partial_tick,
        &text_events,
        dialog_open,
        &mut player_preview,
        &mut book_preview,
        &mut entity_preview,
        &mut mount_portrait,
        &mut screen_pointer,
        &mut close_inventory,
    );

    creative_screen(
        core,
        dt,
        raw_dt,
        gfx,
        connection,
        game,
        &mut elements,
        sw,
        sh,
        gs,
        &text_events,
        dialog_open,
        &mut player_preview,
    );

    build_server_screens(
        &mut elements,
        sw,
        sh,
        gs,
        core,
        gfx,
        connection,
        game,
        Some(game.tick_count),
        &text_events,
    );

    if let Some(editor) = game.sign_editor.as_mut() {
        eternal_gui::mark(&elements, "screen.sign");
        // `Font.width`, in GUI units.
        let width = |s: &str| gfx.renderer.menu_text_width(s, common::FONT_SIZE).ceil();
        let changed = editor.handle_text_input(&text_events, &width);
        let done = editor.build(
            &mut elements,
            sw,
            sh,
            gs,
            core.input.cursor_pos(),
            core.input.left_just_pressed(),
            &width,
        );
        if changed {
            game.apply_sign_edit();
        }
        let invalid = !game.sign_edit_valid();
        if invalid && !done {
            tracing::info!("Closing the sign editor: its sign is gone or out of reach");
        }
        if done || invalid {
            game.close_sign_editor(&connection.packet_tx);
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        core.input.clear_just_pressed_actions();
    }

    eternal_gui::mark(&elements, "screen.book");
    // Eternal: the book and lectern screens.
    crate::app::phases::book::build_book_screen(
        &mut elements,
        sw,
        sh,
        gs,
        core,
        gfx,
        connection,
        game,
        &text_events,
    );

    eternal_gui::mark(&elements, "hud.autosave");
    // Above screens and under toasts, shown with F1 too.
    if !benchmark_running && !game.deterministic && core.menu.show_autosave_indicator {
        let alpha = game
            .last_saving_indicator_value
            .lerp(game.saving_indicator_value, partial_tick)
            .clamp(0.0, 1.0);
        if (alpha * 255.0).floor() > 0.0 {
            hud::build_saving_indicator(&mut elements, sw, sh, gs, alpha, &|t, s| {
                gfx.renderer.menu_text_width(t, s)
            });
        }
    }

    eternal_gui::mark(&elements, "voice");
    // Eternal: the voice chat icon and the speaking marks over heads.
    if !benchmark_running && !game.hide_gui && game.input_live() {
        let store = &game.entity_store;
        eternal_net_client::voice::build_hud(
            &mut elements,
            sw,
            sh,
            gs,
            Some((
                gfx.renderer.locator_projection(),
                gfx.renderer.camera_render_position(),
            )),
            &|id| {
                store
                    .player_by_uuid(id)
                    .map(|e| glam::DVec3::new(e.position.x, e.position.y + 2.45, e.position.z))
            },
            &|t, s| gfx.renderer.menu_text_width(t, s),
        );
    }

    // Eternal: a settings file that failed to save (a full disk, a folder
    // made read-only) says so, as vanilla's SystemToast does for worlds.
    for what in eternal_client_services::disk_writer::take_failures() {
        let mut first = what.chars();
        let what = first
            .next()
            .map(|c| c.to_uppercase().chain(first).collect::<String>())
            .unwrap_or_default();
        game.toasts.add_system(
            "Couldn't save".to_owned(),
            vec![what, "Is the disk full or read-only?".to_owned()],
        );
    }
    // Vanilla Gui.update() runs the toast manager every frame regardless of
    // screens or F1; only rendering is gated (ToastManager.extractRenderState).
    for event in game.toasts.update() {
        core.audio.play_ui_sound(event, 1.0, 1.0);
    }
    eternal_gui::mark(&elements, "toasts");
    if !benchmark_running && !game.hide_gui {
        game.toasts.build(&mut elements, sw, gs, &|spans, s| {
            gfx.renderer.menu_spans_width(spans, s)
        });
    }

    // Vanilla `DebugScreenOverlay`: above toasts, shown with the GUI hidden
    // (F1) only while a screen is open, and never over Debug Options.
    if !benchmark_running
        && (!game.hide_gui || !game.input_live())
        && !(game.options_from_game && core.menu.is_debug_options())
    {
        debug_entries::push_debug_columns(&mut elements, &debug, sw, sh, gs, &|t, s| {
            gfx.renderer.menu_text_width(t, s)
        });
        // Eternal: with F3 closed, only for the entries set to Always.
        if game.show_debug || core.menu.debug_entries.any_overlay_always_on() {
            let overlay = eternal_debug_overlay(core, game, gfx);
            eternal_gui::mark(&elements, "debug.eternal");
            let shows = |entry| core.menu.debug_entries.shows(entry, game.show_debug, false);
            eternal_client_core::ui::eternal_debug::push(
                &mut elements,
                &overlay,
                &shows,
                sw,
                sh,
                gs,
                &|t, s| gfx.renderer.menu_text_width(t, s),
            );
        }
    }
    eternal_gui::mark(&elements, "subtitles");
    elements.append(&mut subtitles);
    eternal_client_core::ui::common::resolve_item_cooldowns(
        &mut elements,
        &game.interaction.item_cooldowns,
        partial_tick,
    );

    if screen_pointer != game.screen_pointer {
        game.screen_pointer = screen_pointer;
        gfx.window
            .set_cursor(eternal_client_core::ui::common::cursor_icon(screen_pointer));
    }

    if game.chat.is_open() && !dialog_open && core.input.cursor_moved_this_frame() {
        let link = game
            .chat
            .hovering_clickable(core.input.cursor_pos(), core.input.shift_held());
        gfx.window
            .set_cursor(eternal_client_core::ui::common::cursor_icon(link));
    }

    // Chat consumes keys, not clicks; nothing else clears them while only chat
    // is open, so drop them here to keep stray clicks out of the live sim.
    if game.chat.is_open() {
        core.input.clear_just_pressed_actions();
    }

    eternal_core::slow_frames::lap("gui");
    let swing_progress = HANDS.map(|hand| game.interaction.swing_progress(hand, partial_tick));
    let use_anim = HANDS.map(|hand| game.interaction.use_animation(hand, partial_tick));
    // Eternal: the compass item model's view of the spawn and the player.
    eternal_world::compass::set_compass_view(
        game.server.spawn_in(&game.dimension),
        *game.player.position,
        game.player.look_dir.y_rot_deg(),
    );
    // Eternal: other breakers' cracks too (`block_destruction`), as vanilla.
    let destroy_info: Vec<_> = game
        .interaction
        .destroy_stage()
        .into_iter()
        .chain(game.server.destruction())
        .map(|(pos, stage)| {
            let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
            (pos, stage, state)
        })
        .collect();
    let block_outline = block_outline(game, core.input.selected_slot());

    // Eternal: each mob's random textures, chosen as it spawns or changes.
    let etf_rules = gfx.renderer.entity_texture_rules();
    if let Some(rules) = &etf_rules {
        crate::app::entity_texture::choose(game, rules);
    }
    use eternal_game::entity::glowing::{appears_glowing, outline_color, scoreboard_name};
    use eternal_render::renderer::pipelines::entity_renderer::Visibility;
    let spectating = eternal_game::player::is_spectator(game.player.game_mode);
    let spectator_outlines = spectating && core.input.performing_action(Action::SpectatorOutlines);
    let viewer = scoreboard_name(&game.tab_list, core.user.uuid, Some(core.user.uuid));
    // Both take the entity's scoreboard name lazily: it's only needed when the
    // entity glows or is invisible.
    let outline = |glowing: bool, is_player: bool, name: &dyn Fn() -> String| {
        appears_glowing(glowing, is_player, spectator_outlines)
            .then(|| outline_color(&game.scoreboard, &name()))
    };
    // Eternal: off a team that sees its invisible members, no invisible
    // entity is seen, and its name (an entity's formatted uuid; a hub's
    // invisible armor stands each frame) isn't needed to say so.
    let sees_invisible_teammates = game.scoreboard.sees_any_friendly_invisible(&viewer);
    // Vanilla `Entity.isInvisibleTo`, against the local player.
    let visibility = |invisible: bool, name: &dyn Fn() -> String| {
        if !invisible {
            Visibility::Visible
        } else if spectating
            || sees_invisible_teammates && game.scoreboard.sees_friendly_invisible(&viewer, &name())
        {
            Visibility::Seen
        } else {
            Visibility::Hidden
        }
    };

    let world_light = WorldLight {
        chunks: &game.chunk_store,
        table: game.block_registry.block_state_table(),
    };
    // Eternal: entities' light probes read both levels from one column
    // lookup.
    let probe_light = eternal_game::entity::light::ProbeLight(&world_light);
    let player_eye = game
        .player
        .prev_position
        .lerp(game.player.position, partial_tick as f64)
        + glam::dvec3(0.0, f64::from(game.player.target_eye_height()), 0.0);
    let player_light = entity_light(
        &probe_light,
        EntityKind::Player,
        player_eye,
        game.player.on_fire,
        0,
    );
    // Eternal: Dynamic Lights light the first-person hand (and the local
    // player's model), a block short of the eye.
    let player_light = {
        let mode = eternal_render::renderer::dynamic_lights::DynamicLightMode::from_index(
            core.menu.dynamic_lights,
        );
        let own =
            crate::app::phases::dynamic_lights::local_level(game, mode, core.input.selected_slot());
        player_light.max(eternal_terrain::chunk::block_lighter::LightLevels::new(
            0,
            own.saturating_sub(1),
        ))
    };
    // `Minecraft.getCameraEntity().getEyePosition`.
    let camera_eye = match game.camera_entity {
        Some(id) => game
            .entity_store
            .living
            .get(&id)
            .map(|e| *e.eye_position(partial_tick)),
        None => Some(*player_eye),
    };

    eternal_core::slow_frames::lap("hand_outline");
    // Eternal: last frame's list, emptied and filled again: the info is
    // large, and a new list each frame was an allocation the size of all of
    // them.
    let mut entity_renders = std::mem::take(&mut game.entity_render_scratch);
    entity_renders.clear();
    if !benchmark_running {
        // Vanilla `LevelExtractor` skips the camera entity unless the camera
        // is detached.
        let first_person = gfx.renderer.is_first_person();
        let mut images = Vec::new();
        // Eternal: foldhash, as every entity's record asks it.
        let passengers: foldhash::HashSet<i32> = game
            .vehicle_passengers
            .values()
            .flatten()
            .copied()
            .collect();
        // Eternal: who is fishing, for the rods that draw cast.
        let fishers = game.non_living_store.fishing_owners();
        gfx.renderer.set_local_fishing_hand(
            fishers
                .contains(&game.player.entity_id)
                .then(|| {
                    let inventory = &game.player.inventory;
                    let main = &inventory.hotbar_slots()[core.input.selected_slot() as usize];
                    [main, inventory.offhand()]
                        .iter()
                        .position(|stack| stack.kind() == ItemKind::FishingRod)
                })
                .flatten(),
        );
        // Eternal: sized up front; the info is large, and growing the list
        // by doubling copied every one already made, every frame.
        entity_renders.reserve(game.entity_store.living.len() + 1);
        // Eternal: what every entity's record reads from the frame, found
        // once rather than by each of a hub's hundreds of mobs.
        let hidden_camera = game.camera_entity.filter(|_| first_person);
        let game_time = game.sky_state.game_time as i64;
        let item_tags = game.recipe_book.item_tags();
        let state_table = game.block_registry.block_state_table();
        let piglins_zombify = game.environment.piglins_zombify;
        let etf_on = etf_rules.is_some();
        // Eternal: the tab list's spectators, found once: asking the tab
        // list per entity (`TabList::is_spectator`) hashed each player's
        // uuid with SipHash, every frame, where a lobby rarely has one.
        let spectators: foldhash::HashSet<_> = game
            .tab_list
            .players
            .iter()
            .filter(|(_, player)| eternal_game::player::is_spectator(player.game_mode))
            .map(|(uuid, _)| *uuid)
            .collect();
        // Eternal: a plain loop pushing each record, where an iterator
        // handed each through `Option`s and `extend` before it was stored:
        // a record is several hundred bytes, and every copy showed.
        for (&entity_id, e) in &game.entity_store.living {
            if hidden_camera == Some(entity_id) {
                continue;
            }
            let interp_pos = e.prev_position.lerp(e.position, partial_tick as f64);
            let extras = entity_extras(entity_id, e, partial_tick, game_time, item_tags);
            let is_sleeping = e.sleeping_pos.is_some();
            let (radius, strength) = eternal_game::entity::shadow::of_living(e);
            // Eternal: found once; the body yaw and the cape both
            // read it.
            let body_y_rot_lerp = lerp_angle(e.prev_body_y_rot_deg, e.body_y_rot_deg, partial_tick);
            let spectator = !spectators.is_empty()
                && e.player_uuid.is_some_and(|uuid| spectators.contains(&uuid));

            let name = || e.scoreboard_name(&game.tab_list);
            let head_y_rot_deg = lerp_angle(e.prev_head_y_rot_deg, e.head_y_rot_deg, partial_tick);
            let x_rot_deg = e
                .prev_look_dir
                .x_rot_deg()
                .lerp(e.look_dir.x_rot_deg(), partial_tick);
            // Eternal: each found once; the custom model inputs read them
            // as well as the pose.
            let walk_speed = e.walk_speed(partial_tick);
            let swing_progress = e.swing_progress(partial_tick);
            let on_fire_flag = e.on_fire_flag();
            // Eternal: found once; the rod test read a second copy.
            let held = held_items(e);
            let fishing = (!fishers.is_empty() && fishers.contains(&entity_id))
                .then(|| fishing_arm(&held, true))
                .flatten();
            let body = extras.body_layers();
            // `GuardianRenderer.extractRenderState` reads the world
            // as well as the guardian, so it's found here.
            let mut kind_data = if eternal_game::entity::is_guardian(e.entity_type) {
                KindData::Guardian(Box::new(guardian_anims(e, partial_tick, game, camera_eye)))
            } else {
                extras.kind_data
            };
            if let KindData::EnderDragon(dragon) = &mut kind_data {
                dragon.crystal_beam = e.ender_dragon.nearest_crystal.map(|crystal| {
                    crate::app::phases::end_crystal::dragon_beam(
                        *interp_pos,
                        &crystal,
                        &game.non_living_store,
                        partial_tick,
                    )
                });
            }
            entity_renders.push(EntityRenderInfo {
                position: interp_pos + extras.render_offset,
                occluded: false,
                cull_id: Some(entity_id),
                outline_color: outline(e.is_glowing, e.entity_type == EntityKind::Player, &name),
                // `IllusionerRenderer.isBodyVisible`.
                visibility: if e.entity_type == EntityKind::Illusioner {
                    Visibility::Visible
                } else {
                    visibility(e.is_invisible, &name)
                },
                // Eternal: cloned only while ETF rules apply.
                etf_choices: if etf_on { e.etf.choices.clone() } else { None },
                cem_live: eternal_models::optifine_entity::anim::CemLive {
                    health: e.health,
                    max_health: e.max_health,
                    hurt_time: e.hurt_time,
                    on_ground: e.on_ground,
                    // Eternal: Fresh Animations' player reads these.
                    player: (e.entity_type == EntityKind::Player).then(|| {
                        let moving = walk_speed > 0.02;
                        eternal_models::optifine_entity::anim::PlayerLive {
                            age: e.age_in_ticks as f32 + partial_tick,
                            sprinting: e.is_sprinting,
                            in_water: e.is_in_water,
                            jumping: !e.on_ground && e.velocity.y > 0.0,
                            move_forward: f32::from(u8::from(moving)),
                            swing: if e.swing_time > 0 {
                                swing_progress
                            } else {
                                0.0
                            },
                            swing_right: !e.left_handed,
                            right_handed: !e.left_handed,
                            gliding: e.is_fall_flying,
                            ..Default::default()
                        }
                    }),
                },
                pack_shadow: if game.riding_vehicle_id == Some(entity_id) {
                    PackShadow::Player
                } else if spectator {
                    PackShadow::Spectator
                } else {
                    PackShadow::Entity
                },
                light: entity_light(
                    &probe_light,
                    e.entity_type,
                    e.eye_position(partial_tick),
                    on_fire_flag,
                    e.dark_ticks,
                ),
                skin_parts: e.skin_parts,
                head_y_rot_deg,
                head_x_rot_deg: sleeping_head_pitch_deg(is_sleeping, x_rot_deg),
                body_y_rot_deg: extras.body_y_rot_deg.unwrap_or(body_y_rot_lerp),
                is_sleeping,
                sleeping_direction: bed_orientation(game, e.sleeping_pos),
                sleeping_eye_height: standing_eye_height(e.entity_type, e.is_baby),
                is_baby: e.is_baby,
                is_crouching: e.is_crouching,
                flame: (crate::app::phases::flame::displays_fire(e.entity_type, on_fire_flag)
                    && !spectator)
                    .then(|| eternal_game::entity::living_entity_dimensions(e)),
                elytra_rot: e.elytra.rot(partial_tick),
                shoulder_parrots: e.shoulder_parrots,
                // Eternal: only an avatar's cloak is ticked and only a
                // player-drawn model reads the cape
                // (`AvatarRenderer.extractCapeState`); other mobs keep
                // the default.
                cape: if eternal_game::entity::cloak::has_cape(e.entity_type) {
                    e.cloak.cape_state(
                        partial_tick,
                        *e.prev_position,
                        *e.position,
                        body_y_rot_lerp,
                        glide_scale(e.is_fall_flying, e.fall_fly_ticks, partial_tick),
                    )
                } else {
                    Default::default()
                },
                fall_flying: e.is_fall_flying.then(|| {
                    // `LivingEntity.getViewYRot` looks along the head.
                    FallFlyingPose::new(
                        e.fall_fly_ticks,
                        partial_tick,
                        (x_rot_deg, head_y_rot_deg),
                        e.prev_velocity,
                        e.velocity,
                    )
                }),
                walk_anim_pos: e.walk_pos(partial_tick),
                walk_anim_speed: walk_speed,
                // Eternal: a mannequin draws as a player, with its
                // profile's skin (`entity::mannequin`).
                entity_kind: eternal_game::entity::mannequin::render_kind(e.entity_type),
                player_uuid: e
                    .player_uuid
                    .or_else(|| e.mannequin.as_ref().map(|mannequin| mannequin.skin_uuid())),
                // Eternal: `None` reads as no armour (`EntityRenderInfo::
                // armor`); sharing an unarmoured mob's empty set was an
                // atomic count up and down on its own cache line, per mob
                // per frame.
                armor: e.armor.iter().any(Option::is_some).then(|| e.armor.clone()),
                variant_index: extras.variant_index,
                body,
                is_unhappy: e.unhappy_counter > 0,
                // `CreakingRenderer.extractRenderState`'s tearing-down
                // overrides, which leave any other mob's alone.
                has_red_overlay: e
                    .creaking
                    .render_red_overlay(has_red_overlay(e.hurt_time, e.death_time)),
                rowing_time_left: e.boat_sim.rowing_time(0, partial_tick),
                rowing_time_right: e.boat_sim.rowing_time(1, partial_tick),
                death_time: e
                    .creaking
                    .render_death_time(render_death_time(e.death_time, partial_tick)),
                aggressive: e.aggressive,
                is_creepy: e.is_creepy,
                // `isShaking`: `StriderRenderer` adds `isSuffocating`,
                // `HoglinRenderer` and `PiglinRenderer` `isConverting`.
                is_converting: e.is_converting
                    || e.is_suffocating
                    || e.is_zombifying(piglins_zombify),
                main_hand: main_hand_kind(e),
                writing_book: false,
                held_items: held,
                head_item: worn_head_item(e),
                fishing_arm: fishing,
                is_sitting: e.is_sitting,
                is_passenger: !passengers.is_empty() && passengers.contains(&entity_id),
                is_sprinting: e.is_sprinting,
                is_in_water: e.is_in_water,
                bat_resting: e.bat_resting,
                is_ridden: e.is_vehicle,
                kind_data,
                gui_pose: None,
                white_overlay_progress: extras.white_overlay_progress,
                layer_block: layer_block(e, state_table),
                age_in_ticks: e.age_in_ticks as f32 + partial_tick,
                attack_time: swing_progress,
                // `EnderDragonRenderer.affectedByCulling`, and a
                // guardian's beam drawing off screen
                // (`GuardianRenderer.shouldRender`).
                skip_cull: e.entity_type == EntityKind::EnderDragon
                    || e.guardian.attack_target != 0,
                shadow: ShadowCaster {
                    position: *interp_pos,
                    offset: extras.render_offset,
                    radius,
                    strength,
                },
            });
            if e.entity_type == EntityKind::Illusioner && e.is_invisible {
                let info = entity_renders.last_mut().expect("just pushed");
                let [first, rest @ ..] =
                    crate::app::illusioner::images(info, e.illusioner.offsets(partial_tick));
                images.extend(rest);
                *info = first;
            }
        }
        entity_renders.extend(images);
    }

    // Vanilla only extracts the local player while it's the camera entity;
    // Iris's shadow pass draws it in first person too.
    let finished = game.player.death_animation_finished();
    let shown = should_render_local_player(
        benchmark_running,
        gfx.renderer.is_first_person() || gfx.renderer.camera_in_player_head(),
        game.player.is_sleeping(),
        finished,
    );
    if game.camera_entity.is_none() && (shown || !benchmark_running && !finished && !spectating) {
        let interp_pos = game
            .player
            .prev_position
            .lerp(game.player.position, partial_tick as f64);

        let interp_y_rot_deg = lerp_angle(
            game.player.prev_look_dir.y_rot_deg(),
            game.player.look_dir.y_rot_deg(),
            partial_tick,
        );
        let interp_body_y_rot_deg = lerp_angle(
            game.player.prev_body_y_rot,
            game.player.body_y_rot,
            partial_tick,
        );

        let (radius, strength) =
            eternal_game::entity::shadow::of_player(&game.player.attributes, game.player.invisible);
        entity_renders.push(EntityRenderInfo {
            position: interp_pos,
            skin_parts: game.player.skin_parts,
            head_y_rot_deg: interp_y_rot_deg,
            head_x_rot_deg: sleeping_head_pitch_deg(
                game.player.is_sleeping(),
                gfx.renderer.camera_look_dir().x_rot_deg(),
            ),
            body_y_rot_deg: interp_body_y_rot_deg,
            is_sleeping: game.player.is_sleeping(),
            sleeping_direction,
            sleeping_eye_height: eternal_game::player::STANDING_EYE_HEIGHT,
            is_passenger: game.riding_vehicle_id.is_some(),
            is_crouching: game.player.crouching && (!game.dead || game.player.death_time > 0),
            elytra_rot: game.player.elytra.rot(partial_tick),
            shoulder_parrots: game.player.shoulder_parrots,
            cape: game.player.cloak.cape_state(
                partial_tick,
                *game.player.prev_position,
                *game.player.position,
                interp_body_y_rot_deg,
                glide_scale(
                    game.player.fall_flying,
                    game.player.fall_fly_ticks,
                    partial_tick,
                ),
            ),
            fall_flying: game.player.fall_flying.then(|| {
                FallFlyingPose::new(
                    game.player.fall_fly_ticks,
                    partial_tick,
                    (
                        game.player
                            .prev_look_dir
                            .x_rot_deg()
                            .lerp(game.player.look_dir.x_rot_deg(), partial_tick),
                        interp_y_rot_deg,
                    ),
                    *game.player.prev_velocity,
                    *game.player.velocity,
                )
            }),
            walk_anim_pos: game.player_walk_pos - game.player_walk_speed * (1.0 - partial_tick),
            walk_anim_speed: (game.player_prev_walk_speed
                + (game.player_walk_speed - game.player_prev_walk_speed) * partial_tick)
                .min(1.0),
            entity_kind: EntityKind::Player,
            player_uuid: Some(core.user.uuid),
            // By arm, right then left, as other players' are.
            held_items: local_held_items(
                game,
                core.input.selected_slot(),
                core.menu.main_hand_right(),
            )
            .map(|held| held.map(Arc::new)),
            fishing_arm: game
                .non_living_store
                .fishing_owners()
                .contains(&game.player.entity_id)
                .then(|| {
                    let held = local_held_items(
                        game,
                        core.input.selected_slot(),
                        core.menu.main_hand_right(),
                    );
                    fishing_arm(&held, true)
                })
                .flatten(),
            main_hand: game.player.inventory.hotbar_slots()[core.input.selected_slot() as usize]
                .as_present()
                .map(|stack| stack.kind),
            // Eternal: the writing motion in F5.
            writing_book: matches!(
                game.book_screen,
                Some(crate::app::phases::book::BookScreen::Edit(_))
            ),
            outline_color: outline(game.player.glowing, true, &|| viewer.clone()),
            visibility: visibility(game.player.invisible, &|| viewer.clone()),
            pack_shadow: if spectating {
                PackShadow::Spectator
            } else if shown {
                PackShadow::Player
            } else {
                PackShadow::FirstPersonPlayer
            },
            light: player_light,
            flame: (shown
                && !spectating
                && crate::app::phases::flame::displays_fire(
                    EntityKind::Player,
                    game.player.on_fire,
                ))
            .then(|| {
                let bounds = game.player.bounding_box();
                let size = bounds.max - bounds.min;
                eternal_game::entity::dimensions::EntityDimensions::scalable(
                    size.x as f32,
                    size.y as f32,
                )
            }),
            armor: Some(Arc::new(armor_render_infos(
                game.player.inventory.armor_slots(),
            ))),
            has_red_overlay: has_red_overlay(game.player.hurt_time, game.player.death_time),
            death_time: render_death_time(game.player.death_time, partial_tick),
            // Eternal: what Fresh Animations' player reads of the local one.
            cem_live: eternal_models::optifine_entity::anim::CemLive {
                health: game.player.health,
                max_health: game.player.max_health,
                hurt_time: game.player.hurt_time,
                on_ground: game.player.on_ground,
                player: Some(local_player_live(game, core, partial_tick)),
            },
            skip_cull: true,
            // Players drop their render offset before the shadow.
            shadow: ShadowCaster {
                position: *interp_pos,
                radius,
                strength,
                ..Default::default()
            },
            ..Default::default()
        });
    }

    eternal_core::slow_frames::lap("entities");
    let clock_partial_tick = sky_partial_tick(core);
    let min_y = game.chunk_store.min_y();
    // `ClientLevelData.getHorizonHeight`.
    let horizon = if game.flat { f64::from(min_y) } else { 63.0 };
    let sky = eternal_render::renderer::SkyState {
        partial_tick: clock_partial_tick,
        attributes: game.environment_probe.at(clock_partial_tick),
        skybox: game.environment.skybox,
        void_darkness: eternal_render::renderer::fog::void_darkness(
            gfx.renderer.camera_render_position().y,
            min_y,
            game.flat,
        ),
        // `Entity.getEyePosition(partialTicks)`: the position between ticks,
        // the eye height as of now.
        dark_disc: game
            .player
            .prev_position
            .y
            .lerp(game.player.position.y, f64::from(partial_tick))
            + f64::from(game.player.eye_height)
            < horizon
            && !game.player.eyes_in_water,
        cardinal_light: game.cardinal_light,
        fog_effects: fog_effects(game, gfx.renderer.camera_render_position(), partial_tick),
        ..game.sky_state.clone()
    };
    if game.show_chunk_borders {
        gfx.renderer.update_chunk_borders(
            game.chunk_store.min_y(),
            game.chunk_store.min_y() + game.chunk_store.height() as i32,
        );
    }

    // Eternal: F3+B entity hitboxes.
    {
        let mut lines = Vec::new();
        if game.show_hitboxes {
            eternal_game::entity::hitbox_debug::collect(
                &game.entity_store,
                &game.non_living_store,
                gfx.renderer.camera_render_position(),
                partial_tick,
                &mut lines,
            );
        }
        gfx.renderer.set_hitbox_lines(&lines);
    }

    #[cfg(feature = "test-harness")]
    if gfx.renderer.write_gpu_report_if_asked()
        && let Some(path) = std::env::var_os("ETERNAL_GPU_REPORT")
    {
        let mut path = std::path::PathBuf::from(path);
        path.set_extension("world.txt");
        let mut summary = game.chunk_store.memory_summary();
        let mut process = [0usize; 8];
        // SAFETY: mimalloc writes each non-null out-pointer.
        unsafe {
            let [a, b, c, d, e, f, g, h] = &mut process;
            libmimalloc_sys::mi_process_info(a, b, c, d, e, f, g, h);
        }
        summary.push_str(&format!(
            "mimalloc committed {:.1} MiB (peak {:.1})\n",
            process[5] as f64 / 1048576.0,
            process[6] as f64 / 1048576.0
        ));
        std::fs::write(path, summary).ok();
    }
    eternal_core::slow_frames::lap("sky_state");
    let mut item_renders = if benchmark_running {
        Vec::new()
    } else {
        let (camera, anchor) = (
            *gfx.renderer.camera_pivot_position(),
            gfx.renderer.camera_anchor(),
        );
        build_item_render_infos(
            &game.item_entity_store,
            &world_light,
            &mut gfx.renderer,
            camera,
            anchor,
            partial_tick,
            |item| {
                outline(item.is_glowing, false, &|| {
                    scoreboard_name(&game.tab_list, item.uuid, None)
                })
            },
        )
    };

    if !benchmark_running {
        let (eye, anchor) = (
            gfx.renderer.camera_render_position(),
            gfx.renderer.camera_anchor(),
        );
        // Eternal: the items on campfires.
        item_renders.extend(
            crate::app::phases::campfire_items::campfire_item_render_infos(
                &game.chunk_store,
                &game.block_registry,
                &world_light,
                &mut gfx.renderer,
                eye,
                anchor,
            ),
        );
        item_renders.extend(vault_item_render_infos(
            game,
            &world_light,
            &mut gfx.renderer,
            eye,
            anchor,
            partial_tick,
        ));
    }

    let mut moving_block_renders =
        moving_block_renders(game, gfx.renderer.camera_render_position(), partial_tick);

    let flames = crate::app::phases::flame::Flames::new(
        gfx.renderer.uv_map(),
        gfx.renderer.camera_orientation(),
    );
    // Eternal: the first-person view a fishing line runs to the rod in.
    let rod_view = gfx.renderer.is_first_person().then(|| RodView {
        eye: gfx.renderer.camera_render_position(),
        orientation: gfx.renderer.camera_orientation(),
        fov_deg: core.menu.fov as f32,
        aspect: gfx.renderer.screen_width() as f32 / gfx.renderer.screen_height().max(1) as f32,
        swing: (HANDS
            .map(|hand| game.interaction.swing_progress(hand, partial_tick))
            .into_iter()
            .fold(0.0f32, f32::max)
            .sqrt()
            * std::f32::consts::PI)
            .sin(),
    });
    // Eternal: maps new or changed since the last frame, before framed ones
    // ask whether theirs is loaded.
    gfx.renderer.sync_maps(&game.maps);
    eternal_core::slow_frames::lap("item_entities");
    let non_living = if benchmark_running {
        crate::app::phases::non_living::NonLivingRenders::default()
    } else {
        let rod_tip = |owner: i32| {
            rod_tip(
                game,
                owner,
                partial_tick,
                rod_view.as_ref(),
                core.menu.main_hand_right(),
                core.input.selected_slot(),
            )
        };
        let frame = crate::app::phases::non_living::Frame {
            world_light: &world_light,
            camera: gfx.renderer.camera_render_position(),
            frustum: gfx.renderer.frustum_planes(),
            anchor: gfx.renderer.camera_anchor(),
            orientation: gfx.renderer.camera_orientation(),
            camera_rot: gfx.renderer.camera_rotation_deg(),
            partial: partial_tick,
            flames,
            block_render: game.block_registry.render_view(),
            mesh_dispatcher: &game.mesh_dispatcher,
            outline: &|glowing, uuid| {
                outline(glowing, false, &|| {
                    scoreboard_name(&game.tab_list, uuid, None)
                })
            },
            rod_tip: &rod_tip,
        };
        crate::app::phases::non_living::build(&game.non_living_store, &mut gfx.renderer, &frame)
    };
    entity_renders.extend(non_living.entities);
    if !benchmark_running {
        entity_renders.extend(spawner_renders(
            game,
            &world_light,
            partial_tick,
            gfx.renderer.camera_render_position(),
        ));
    }
    // Eternal: skip entities the terrain hides from the camera, first by the
    // occlusion walk's sections, then by rays through solid blocks (the
    // Entity Culling mod's approach). A glowing outline shows through walls,
    // and a skip-cull entity never blinks out.
    if game.chunk_occlusion_enabled && core.menu.entity_culling {
        let min_section_y = game.chunk_store.min_y() >> 4;
        let eye = gfx.renderer.camera_render_position();
        let world = crate::app::phases::entity_culling::StoreOpacity {
            store: &game.chunk_store,
            blocks: game.block_registry.render_view(),
        };
        game.entity_culler.begin_frame(eye);
        let mut budget = crate::app::phases::entity_culling::frame_budget();
        for info in &mut entity_renders {
            if info.outline_color.is_some() || info.skip_cull {
                continue;
            }
            info.occluded = gfx.renderer.entity_occluded(info, min_section_y)
                || info.cull_id.is_some_and(|id| {
                    let (lo, hi) =
                        eternal_render::renderer::pipelines::entity_renderer::culling_box(info);
                    game.entity_culler
                        .hidden(id, lo, hi, eye, &mut budget, &world)
                });
        }
    }
    item_renders.extend(non_living.items);
    moving_block_renders.extend(non_living.moving_blocks);
    let mut custom_quads = non_living.quads;
    gfx.renderer.set_text_displays(non_living.text_displays);
    // Eternal: Dynamic Lights.
    {
        let mode = eternal_render::renderer::dynamic_lights::DynamicLightMode::from_index(
            core.menu.dynamic_lights,
        );
        crate::app::phases::dynamic_lights::update(
            &mut gfx.renderer,
            game,
            mode,
            core.menu.dynamic_light_entities,
            core.user.uuid,
            core.input.selected_slot(),
            partial_tick,
        );
    }
    gfx.renderer.set_map_quads(non_living.maps);
    let anchor = gfx.renderer.camera_anchor();
    // Eternal: leashes (`set_entity_link`).
    if !game.server.leashes.is_empty() {
        crate::app::phases::leash::push_all(
            &mut custom_quads,
            game,
            anchor,
            partial_tick,
            &|kind, at| {
                entity_light(
                    &world_light,
                    kind,
                    eternal_core::components::Position::new(at.x, at.y, at.z),
                    false,
                    0,
                )
            },
        );
    }
    for info in &entity_renders {
        let relative = (*info.position - anchor).as_vec3();
        if let Some(size) = info.flame {
            flames.push(&mut custom_quads, relative, size, info.light);
        }
        if let Some(beam) = info.guardian().beam {
            crate::app::phases::guardian_beam::push_beam(&mut custom_quads, relative, beam);
        }
        if let Some((start, delta)) = info.crystal_beam() {
            crate::app::phases::end_crystal::push_beam(
                &mut custom_quads,
                relative + start,
                delta,
                info.age_in_ticks,
                info.light,
            );
        }
    }
    eternal_core::slow_frames::lap("non_living_entity_cull");
    let mut shadow_casters = if core.menu.entity_shadows && !benchmark_running {
        shadow_casters(
            &entity_renders,
            &game.item_entity_store,
            *gfx.renderer.camera_pivot_position(),
            partial_tick,
        )
    } else {
        Vec::new()
    };
    if core.menu.entity_shadows {
        shadow_casters.extend(non_living.shadows);
    }

    eternal_core::slow_frames::lap("shadows");
    // `BlockEntityRenderer.shouldRender` at the default view distance, 64.
    let sign_renders: Vec<SignRenderInfo> = if benchmark_running {
        Vec::new()
    } else {
        let camera = gfx.renderer.camera_render_position();
        let viewer = game
            .spectated()
            .map_or(*game.player.position, |entity| *entity.position);
        // Eternal: each column's signs are listed again only when its
        // block entities change; scanning every block entity in 81 columns
        // each frame for the few signs was 8% of a Minehut lobby frame.
        let block_entities = &game.chunk_store.block_entities;
        for (column, entities) in block_entities.columns_near(camera, 64.0) {
            let stamp = block_entities.stamp(column);
            let entry = game.sign_columns.entry(column).or_default();
            if entry.0 != stamp || stamp == 0 {
                entry.0 = stamp;
                entry.1.clear();
                entry.1.extend(
                    entities
                        .iter()
                        .filter(|(_, be)| be.sign.is_some())
                        .map(|(&pos, _)| pos),
                );
            }
        }
        if game.sign_columns.len() > 1024 {
            game.sign_columns
                .retain(|column, (stamp, _)| block_entities.stamp(*column) == *stamp);
        }
        let near = |at: f64| ((at - 64.0).floor() as i32 >> 4)..=((at + 64.0).floor() as i32 >> 4);
        let sign_columns = &game.sign_columns;
        if game.sign_faces.len() > 4096 {
            game.sign_faces.retain(|pos, (stamp, _, _)| {
                block_entities.stamp(ChunkPos::containing(*pos)) == *stamp
            });
        }
        let mut faces_kept = std::mem::take(&mut game.sign_faces);
        let sign_faces = std::cell::RefCell::new(&mut faces_kept);
        let signs = near(camera.x)
            .flat_map(|x| near(camera.z).map(move |z| ChunkPos::new(x, z)))
            .filter_map(|column| sign_columns.get(&column))
            .flat_map(|(_, signs)| signs.iter())
            .filter_map(|&pos| {
                let be = block_entities.get(&pos)?;
                let texts = be.sign.as_deref()?;
                let center = pos.center();
                if center.distance_squared(camera) >= 64.0 * 64.0 {
                    return None;
                }
                let block = game.sign_block_at(pos)?;
                // `AbstractSignRenderer.isOutlineVisible`.
                // TODO: also while scoping through a spyglass in first person.
                let outline_visible = center.distance_squared(viewer) < 16.0 * 16.0;
                // Eternal: a sign's styled faces are kept until its column
                // changes or its outline shows or hides; styling every
                // sign's lines each frame was 2% of a Minehut lobby frame.
                let stamp = block_entities.stamp(ChunkPos::containing(pos));
                let faces = match sign_faces.borrow().get(&pos) {
                    Some((at, outline, faces)) if *at == stamp && *outline == outline_visible => {
                        Some(faces.clone())
                    }
                    _ => None,
                };
                let faces = faces.unwrap_or_else(|| {
                    let faces = std::sync::Arc::new(
                        [&texts.front, &texts.back]
                            .map(|text| SignFace::new(text, outline_visible)),
                    );
                    sign_faces
                        .borrow_mut()
                        .insert(pos, (stamp, outline_visible, faces.clone()));
                    faces
                });
                Some(SignRenderInfo {
                    pos,
                    block,
                    light: block_lighter::light_coords(&world_light, [pos.x, pos.y, pos.z]),
                    faces,
                })
            })
            .collect();
        drop(sign_faces);
        game.sign_faces = faces_kept;
        signs
    };

    eternal_core::slow_frames::lap("signs");
    // Vanilla `BlockEntityRenderer.shouldRender` keeps those within their
    // view distance of the camera, and `LevelExtractor` takes them from
    // compiled sections; of those, the camera's pass draws the ones in
    // sections it sees, faded in to 0.3, and the shadow pass all of them.
    // `None` for one left out, else whether the camera sees it.
    let eye = gfx.renderer.camera_render_position();
    let min_section_y = game.chunk_store.min_y() >> 4;
    let block_entity_shown = |pos: &BlockPos, view_distance: f64| {
        if pos.center().distance_squared(eye) >= view_distance * view_distance {
            return None;
        }
        let column = ChunkPos::new(pos.x >> 4, pos.z >> 4);
        let section = (pos.y >> 4) - min_section_y;
        game.compiled
            .get(&column)
            .is_some_and(|mask| mask & section_bit(section) != 0)
            .then(|| {
                gfx.renderer
                    .chunk_section_shows_block_entities(column, section)
            })
    };
    // Eternal: kept per column and built again only when it changes
    // (`world::block_entity_render`).
    if benchmark_running {
        game.block_entity_renders.clear();
    } else {
        game.block_entity_renders.update(
            &eternal_client_core::world::block_entity_render::FrameInput {
                chunks: &game.chunk_store,
                blocks: &game.block_registry,
                registries: &game.registries,
                anim: &game.block_entity_anim,
                light: &world_light,
                eye,
                game_time: game.sky_state.game_time as i64,
                partial_tick,
                frustum: gfx.renderer.frustum_planes(),
                shadow_pass: gfx.renderer.shader_pack_on(),
                still_banners: game.deterministic,
                camera_orientation: gfx.renderer.camera_orientation(),
            },
            |column, section| {
                game.compiled
                    .get(&column)
                    .is_some_and(|mask| mask & section_bit(section) != 0)
                    .then(|| {
                        gfx.renderer
                            .chunk_section_shows_block_entities(column, section)
                    })
            },
        );
    }
    if !benchmark_running {
        let portals = eternal_game::world::block_entity::kind_bit(
            pomme_registry::builtin::BlockEntityKind::EndPortal,
        ) | eternal_game::world::block_entity::kind_bit(
            pomme_registry::builtin::BlockEntityKind::EndGateway,
        );
        for (pos, be) in game
            .chunk_store
            .block_entities
            .near_kinds(eye, 256.0, portals)
        {
            let Some(view_distance) = crate::app::phases::end_portal::view_distance(be.kind) else {
                continue;
            };
            if block_entity_shown(pos, view_distance) != Some(true) {
                continue;
            }
            let state_at = |pos: BlockPos| {
                let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
                game.block_registry.block_state_data(state)
            };
            let block = state_at(*pos);
            if !eternal_world::block::entity_kinds::is_block_entity_block(block.id()) {
                continue;
            }
            let origin = (pos.corner() - anchor).as_vec3();
            if let Some(gateway) = &be.gateway {
                crate::app::phases::end_portal::push_gateway_beam(
                    &mut custom_quads,
                    gateway,
                    origin,
                    partial_tick,
                    game.sky_state.game_time,
                    game.chunk_store.min_y() + game.chunk_store.height() as i32 - 1,
                    // Eternal: More Culling's beam segments outside the view
                    // or behind terrain.
                    &|from, to| {
                        !eternal_render::renderer::cull_options::beam()
                            || crate::app::phases::more_culling::beam_segment_visible(
                                &gfx.renderer,
                                pos,
                                (from, to),
                                eye,
                                min_section_y,
                            )
                    },
                );
            }
            crate::app::phases::end_portal::push_quads(
                &mut custom_quads,
                be.kind,
                origin,
                |direction| {
                    let [dx, dy, dz] = direction.offset();
                    let neighbour = state_at(BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz));
                    eternal_terrain::chunk::mesher::should_render_face(block, neighbour, direction)
                },
            );
        }
        // Vanilla `BeaconRenderer`: out to the render distance and drawn off
        // screen (`shouldRenderOffScreen`), each 16-block run of the beam
        // left out when More Culling finds it hidden.
        let render_distance = if game.server_render_distance > 0 {
            core.menu.render_distance.min(game.server_render_distance)
        } else {
            core.menu.render_distance
        };
        let beacon_distance = f64::from(render_distance) * 16.0;
        let scoping = game.interaction.is_scoping();
        for (pos, be) in game.chunk_store.block_entities.near_kinds(
            eye,
            beacon_distance,
            eternal_game::world::block_entity::kind_bit(
                pomme_registry::builtin::BlockEntityKind::Beacon,
            ),
        ) {
            let eternal_game::world::block_entity_client::ClientState::Beacon(beacon) = &be.client
            else {
                continue;
            };
            let sections = beacon.beam();
            if sections.is_empty()
                || pos.center().distance_squared(eye) >= beacon_distance * beacon_distance
            {
                continue;
            }
            let to_eye = eye - pos.center();
            crate::app::phases::beacon_beam::push_beacon(
                &mut custom_quads,
                sections,
                (pos.corner() - anchor).as_vec3(),
                to_eye.x.hypot(to_eye.z) as f32,
                scoping,
                partial_tick,
                game.sky_state.game_time,
                &|from, to| {
                    !eternal_render::renderer::cull_options::beam()
                        || crate::app::phases::more_culling::beam_segment_visible(
                            &gfx.renderer,
                            pos,
                            (from, to),
                            eye,
                            min_section_y,
                        )
                },
            );
        }
    }
    eternal_core::slow_frames::lap("block_entities");
    gfx.renderer.set_custom_geometry(
        custom_quads,
        ((game.sky_state.game_time % 24000) as f32 + partial_tick) / 24000.0,
    );

    let weather_columns = if benchmark_running {
        Vec::new()
    } else {
        build_weather_columns(
            &world_light,
            &game.biome_climate,
            game.world_revision,
            gfx.renderer.camera_render_position(),
            sky.rain(),
            // Eternal: More Culling's weather columns behind terrain.
            &|lo, hi| {
                game.chunk_occlusion_enabled
                    && eternal_render::renderer::cull_options::weather()
                    && gfx.renderer.box_occluded(
                        lo - glam::DVec3::ONE,
                        hi + glam::DVec3::ONE,
                        game.chunk_store.min_y() >> 4,
                    )
            },
        )
    };

    eternal_core::slow_frames::lap("weather");
    if game.deterministic {
        game.particle_store.clear();
    }
    // Benchmarks and deterministic tests draw neither particles nor clouds.
    let no_ambience = benchmark_running || game.deterministic;
    let particle_quads = if no_ambience {
        Vec::new()
    } else {
        eternal_render::particle_probe::time(eternal_render::particle_probe::Phase::Extract, || {
            // Eternal: out-of-view particles build no quad.
            let anchor = gfx.renderer.camera_anchor();
            // Widened a little: view bobbing and hurt tilt turn the picture
            // after the frustum is cut.
            let planes = gfx.renderer.frustum_planes_dilated(0.12);
            let cull = eternal_game::particle::ViewCull {
                planes: &planes,
                eye: (gfx.renderer.camera_render_position() - anchor).as_vec3(),
            };
            game.particle_store
                .extract(partial_tick, anchor, &world_light, Some(&cull))
        })
    };

    eternal_render::particle_probe::frame(particle_quads.len());
    eternal_core::slow_frames::lap("particles");
    let effective_rd = if game.server_render_distance > 0 {
        core.menu.render_distance.min(game.server_render_distance)
    } else {
        core.menu.render_distance
    };
    // `EntityRenderer.extractNameTags` with the living renderers'
    // `shouldShowName`.
    // TODO: an entity carrying passengers hides its name (Pomme doesn't link
    // passengers yet), the below-name score (`belowNameDisplay`), custom
    // names on entities that aren't living, and an armor stand set to show a
    // name it doesn't have (its type name).
    let nameplate_renders = if benchmark_running {
        Vec::new()
    } else {
        let target = match game.interaction.target {
            Some(eternal_game::player::interaction::HitResult::Entity(e)) => Some(e.entity_id),
            _ => None,
        };
        let camera = gfx.renderer.camera_render_position();
        // Eternal: vanilla extracts a name only for an entity that passes
        // `shouldRender`, its box grown half a block against the frustum.
        let frustum = gfx.renderer.frustum_planes();
        let mut list = Vec::new();
        for (&entity_id, entity) in &game.entity_store.living {
            // The camera entity never shows its own name.
            if entity.player_uuid == Some(core.user.uuid) {
                continue;
            }
            // Eternal: the cheap tests first; the name is formatted (a mob's
            // UUID) and its team looked up only for a tag that may show.
            let dist_sq = (*entity.position - camera).length_squared();
            if dist_sq >= 64.0 * 64.0 || entity.is_crouching && dist_sq >= 32.0 * 32.0 {
                continue;
            }
            // Eternal: an entity off screen shows no name (a sphere around
            // its grown box, so never less than vanilla's box test).
            if !crate::app::phases::nameplate_cull::body_in_view(entity, camera, &frustum) {
                continue;
            }
            // Eternal: the tag's text (team prefix and suffix, the shown
            // name) and whether it shows change only with what the server
            // sends, so they're worked out once a tick per entity and kept,
            // not formatted, cloned and looked up again every frame.
            let targeted = target == Some(entity_id);
            let key = (game.tick_count, targeted, spectating, game.hide_gui);
            let (spans, description) = match game.name_tag_memo.get(&entity_id) {
                Some(memo) if memo.key == key => (memo.spans.clone(), memo.description.clone()),
                _ => {
                    let spans = name_tag_spans(
                        entity,
                        targeted,
                        spectating,
                        game.hide_gui,
                        &viewer,
                        &game.scoreboard,
                        &game.tab_list,
                    );
                    // The same text as last tick keeps its shared copy, so
                    // the renderer's layout for it still applies; a new
                    // copy every tick laid every tag out again at once.
                    let old = game.name_tag_memo.get(&entity_id);
                    let spans = keep_shared(spans, old.and_then(|m| m.spans.clone()));
                    // Eternal: a mannequin's description, kept the same way
                    // (whether it shows depends on the distance, found each
                    // frame below); a new copy each frame laid it out again
                    // each frame and filled the renderer's layout cache.
                    let description = keep_shared(
                        eternal_game::entity::mannequin::below_name(entity, 0.0),
                        old.and_then(|m| m.description.clone()),
                    );
                    game.name_tag_memo.insert(
                        entity_id,
                        super::NameTagMemo {
                            key,
                            spans: spans.clone(),
                            description: description.clone(),
                        },
                    );
                    (spans, description)
                }
            };
            let Some(spans) = spans else {
                continue;
            };
            let position = entity
                .prev_position
                .lerp(entity.position, partial_tick as f64)
                + render_offset(entity)
                // `submitNameTag` lifts the tag half a block over its anchor.
                + glam::DVec3::Y * (f64::from(entity.name_tag_height()) + 0.5);
            let light = entity_light(
                &probe_light,
                entity.entity_type,
                entity.eye_position(partial_tick),
                entity.on_fire_flag(),
                entity.dark_ticks,
            );
            // Eternal: a mannequin's description under its name, within
            // `mannequin::below_name`'s distance.
            let below = description.filter(|_| {
                dist_sq < eternal_game::entity::mannequin::DESCRIPTION_DISTANCE.powi(2)
            });
            let lift = if below.is_some() {
                eternal_game::entity::mannequin::DESCRIPTION_LIFT
            } else {
                0.0
            };
            for (position, spans) in below
                .map(|below| (*position, below))
                .into_iter()
                .chain([(*position + glam::DVec3::Y * lift, spans)])
            {
                list.push(
                    eternal_render::renderer::pipelines::nameplate::NameplateRenderInfo {
                        position,
                        spans,
                        discrete: entity.is_crouching,
                        light,
                    },
                );
            }
        }
        // Entities gone or out of range a few seconds lose their entry.
        if game.name_tag_memo.len() > 64 && game.tick_count % 100 == 0 {
            let tick = game.tick_count;
            game.name_tag_memo
                .retain(|_, memo| tick.saturating_sub(memo.key.0) < 100);
        }
        list
    };
    eternal_core::slow_frames::lap("nameplates");
    // Off without sky light (see `renderer::distant`'s TODO) or under a
    // shader pack; capturing stops with it.
    let distant_terrain = if game.light_engine.has_sky() && gfx.renderer.distant_terrain_path() {
        core.menu.distant_terrain
    } else {
        0
    };
    if game.distant.set_view(
        &game.dimension,
        game.player.position.x,
        game.player.position.z,
        distant_terrain,
    ) {
        for pos in game.chunk_store.loaded_positions() {
            game.keep_column(pos);
        }
    }
    gfx.renderer
        .set_distant_view((distant_terrain > 0).then(|| DistantView {
            dimension: game.dimension.as_str().into(),
            min_y: game.chunk_store.min_y(),
            height: game.chunk_store.height() as i32,
            radius: f64::from(distant_terrain * 16),
        }));
    let inventory = &game.player.inventory;
    let main_stack = &inventory.hotbar_slots()[core.input.selected_slot() as usize];
    let shown_hands = game
        .interaction
        .hands_to_render(main_stack.as_present(), inventory.offhand().as_present());
    // Eternal: the stacks `FirstPersonHandsAndItems` shows, which trail the
    // held ones while a swapped-out item lowers, and how far each hand is
    // lowered.
    let held_items = if benchmark_running {
        [None, None]
    } else {
        game.interaction.hand_heights.visible()
    };
    gfx.renderer.set_inverse_arm_heights(
        game.interaction
            .hand_heights
            .inverse_arm_heights(partial_tick),
    );
    // Recompute after this frame's state changes (a finished benchmark releases
    // the cursor mid-frame), so the renderer doesn't re-hide it from a stale
    // value.
    // Eternal: the shader keys (reload, toggle, pack list), first: the pack
    // list key opens Settings and frees the cursor, which a value read
    // before it would hide again.
    crate::app::phases::shader_keys::update(core, gfx, game);
    let hide_cursor = game.input_live() && !game.dead && core.input.is_cursor_captured();
    let shader_pack = core
        .menu
        .active_shader_pack()
        .map(|name| core.menu.shader_packs_dir.join(name));
    if shader_pack.is_some() {
        gfx.renderer.set_pack_world(pack_world(game));
    }
    // Eternal: shader settings were saved.
    if core.menu.take_shader_reload() {
        gfx.renderer.reload_shader_pack();
    }
    if let Err(e) = gfx.renderer.set_shader_pack(shader_pack.as_deref()) {
        gfx.renderer.note_pack_error(e.clone()); // Eternal
        tracing::error!(
            "Shader pack {}: {e}",
            shader_pack.unwrap_or_default().display()
        );
    }
    // Eternal: a pack's `mc_Entity` per block state, looked up on the GPU by
    // each terrain vertex's block, so turning a pack on, switching packs or
    // a new dimension meshes nothing again.
    if let Some(ids) = gfx.renderer.pack_block_ids() {
        let up_shade = game.mesh_dispatcher.up_shade();
        let current = gfx
            .renderer
            .pack_block_states_source()
            .is_some_and(|states| Arc::ptr_eq(&states.source, &ids) && states.up_shade == up_shade);
        if !current {
            // TODO: rebuild after a datapack reload replaces the block tags.
            let states = Arc::new(eternal_render::shaderpack::block_ids::PackBlockIds::new(
                ids,
                game.block_registry.block_state_table(),
                game.block_registry.tags(),
                up_shade,
            ));
            gfx.renderer.set_pack_block_states(states);
        }
    }
    eternal_core::slow_frames::lap("held_shader_pack");
    gfx.renderer.set_skin_parts(game.player.skin_parts);
    core.input.push_ime_preedit(&mut elements, gs, sh, |t, s| {
        gfx.renderer.menu_text_width(t, s)
    });
    {
        let r = &gfx.renderer;
        eternal_gui::frame::finish(
            &mut elements,
            &eternal_gui::Metrics {
                gs,
                screen_w: sw,
                screen_h: sh,
                font_size: eternal_text::text::FONT_SIZE,
                line_height: eternal_client_core::ui::common::LINE_HEIGHT as f32,
                text_width: &|t, s| r.menu_text_width(t, s),
            },
        );
    }
    eternal_core::slow_frames::count("entities_drawn", entity_renders.len() as u64);
    eternal_core::slow_frames::count("particles_drawn", particle_quads.len() as u64);
    eternal_core::slow_frames::lap("gui_finish");
    if let Err(e) = gfx.renderer.render_world(
        game.block_registry.render_view(),
        &gfx.window,
        hide_cursor,
        elements,
        swing_progress,
        use_anim,
        held_items,
        HANDS.map(|hand| game.interaction.item_use(hand)),
        core.menu.main_hand_right(),
        player_light,
        shown_hands,
        game.scoreboard.member_team_color(&core.user.username),
        renders_first_person_hand(game),
        destroy_info,
        block_outline,
        game.show_chunk_borders,
        sky,
        ShadowScene {
            casters: &shadow_casters,
            chunks: &game.chunk_store,
            block_state_table: game.block_registry.block_state_table(),
            sky_darken: game.sky_darken(),
            ambient_light: game.ambient_light,
        },
        &moving_block_renders,
        &entity_renders,
        &mut item_renders,
        eternal_render::renderer::BlockEntityList {
            items: game.block_entity_renders.renders(),
            camera_len: game.block_entity_renders.camera_len(),
        },
        &particle_quads,
        &nameplate_renders,
        &sign_renders,
        &weather_columns,
        &game.world_border.render_state(sky_partial_tick(core)),
        if no_ambience {
            eternal_render::renderer::CloudMode::Off
        } else {
            core.menu.cloud_mode
        },
        effective_rd,
        distant_terrain,
        player_preview,
        book_preview,
        // Eternal: a mount screen's portrait.
        entity_preview.or_else(|| {
            let (portrait, scale, id) = mount_portrait?;
            let mount = game.entity_store.living.get(&id)?;
            eternal_client_core::ui::mount::portrait_preview(
                &entity_renders,
                mount.entity_type,
                *mount.position,
                portrait,
                scale,
            )
        }),
        game.player.eyes_in_water,
    ) {
        crate::app::note_render_error(&e);
    }
    // Eternal: kept for the next frame's list (see where it's taken).
    game.entity_render_scratch = entity_renders;
    // Whole-frame wall time (incl. render), read next frame to align with
    // `raw_dt`.
    game.last_update_phases.update_ms = frame_start.elapsed().as_secs_f32() * 1000.0;

    // Vanilla `onClose`: `closeContainer`, then `onStopHovering`.
    let stop_hovering = close_inventory
        .then(|| game.bundle_hovered.filter(|(_, _, bundle)| *bundle))
        .flatten();
    if close_inventory {
        game.close_menu();
        game.close_creative_inventory();
        core.apply_cursor_grab(&gfx.window, Some(game));
    }

    // Tell the server when a container menu closes so it returns/drops the
    // cursor stack (and a crafting grid's contents).
    let open_menu = game.open_menu_id();
    if let Some(prev) = game.container_was_open
        && open_menu != Some(prev)
    {
        tracing::info!("Closed menu {prev}");
        connection
            .packet_tx
            .send(GamePacket::ContainerClose { container_id: prev });
    }
    game.container_was_open = open_menu;
    if let Some((_, slot, _)) = stop_hovering {
        send_bundle_selection(
            &connection.packet_tx,
            slot,
            eternal_game::player::bundle::NO_SELECTION,
        );
    }

    match death_action {
        DeathAction::Respawn => {
            game.death_confirm = false;
            core.send_respawn(connection, game);
        }
        DeathAction::TitleScreen => {
            return GameUpdateResult::ExitToTitle;
        }
        DeathAction::ShowConfirm => {
            game.death_confirm = true;
            game.death_confirm_ticks = 0;
        }
        DeathAction::None => {}
    }

    match pause_action {
        PauseAction::Resume => {
            game.paused = false;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        PauseAction::Options => {
            // TODO: back from these options, the pause menu ignores Escape and
            // clicks (tests/ingame/ui/menu_blur.toml stops before it).
            core.menu.open_options(&core.input.key_bindings);
            game.options_from_game = true;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        PauseAction::Disconnect => {
            return GameUpdateResult::ManualDisconnect;
        }
        PauseAction::OpenBenchmark => {
            game.pause_screen = PauseScreen::Benchmark;
        }
        // Eternal: the Advancements and Statistics screens.
        PauseAction::OpenAdvancements => {
            game.pause_screen = PauseScreen::Advancements;
        }
        PauseAction::OpenStatistics => {
            game.progress.request_stats();
            connection.packet_tx.send(GamePacket::ClientCommand(
                pomme_protocol::serverbound::ClientCommand::RequestStats,
            ));
            game.pause_screen = PauseScreen::Statistics;
        }
        PauseAction::OpenChunkLoader => {
            game.pause_screen = PauseScreen::ChunkLoader;
        }
        // Eternal: Friends (the options host shows the screen) and Open to LAN.
        PauseAction::OpenFriends => {
            core.menu.open_friends_in_game(&core.input.key_bindings);
            game.options_from_game = true;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        // Vanilla `PauseScreen` opens the `server_links` dialog type.
        PauseAction::OpenServerLinks => {
            let links = serde_json::json!({
                "type": "minecraft:server_links",
                "title": {"translate": "menu.server_links.title", "fallback": "Links"},
                "exit_action": {"label": {"translate": "gui.back", "fallback": "Back"}},
            });
            // The pause menu shows again when the dialog closes, as its
            // `previousScreen`.
            game.open_server_dialog(eternal_game::dialog::DialogReference::Holder(
                pomme_text::DialogHolder::Json(links),
            ));
        }
        PauseAction::ToggleLan => eternal_client_core::online::request_lan_toggle(),
        PauseAction::ToggleShare => eternal_client_core::online::request_share_toggle(),
        PauseAction::Back => {
            game.pause_screen = match game.pause_screen {
                PauseScreen::ChunkLoader => PauseScreen::Benchmark,
                _ => PauseScreen::Main,
            };
        }
        PauseAction::StartFpsBenchmark => {
            game.benchmark = Some(Benchmark::new(
                gfx.renderer.gpu_name(),
                gfx.renderer.screen_width(),
                gfx.renderer.screen_height(),
                core.menu.render_distance,
            ));
            game.benchmark_result = None;
            game.pause_screen = PauseScreen::Main;
            game.paused = false;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        PauseAction::StartChunkLoad(rd) => {
            start_chunk_load(core, gfx, connection, game, rd);
            game.pause_screen = PauseScreen::Main;
            game.paused = false;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        PauseAction::None => {}
    }

    // Vanilla `Options.broadcastOptions`.
    let (chat_options, skin_options) = (core.menu.chat_options, core.menu.skin_options());
    if eternal_net_client::net::set_particle_status(core.menu.particles) {
        game.particles_unsent = true;
    }
    // Eternal: also while an options screen is open, so the server sees a
    // change at once, not when the screen closes.
    let live = core.menu.is_options_screen()
        && game
            .client_information_live_at
            .is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(250));
    if (core.menu.take_options_saved() || live)
        && game.client_information_outdated(core.menu.render_distance, chat_options, skin_options)
    {
        game.client_information_live_at = Some(std::time::Instant::now());
        game.sync_client_information(
            connection,
            core.menu.render_distance,
            chat_options,
            skin_options,
        );
    }
    if game.options_from_game {
        crate::app::pack_options::apply_resource_pack_options(core, &mut gfx.renderer, Some(game));
        core.apply_font_options(&mut gfx.renderer);
        if !core.menu.is_options_screen() {
            game.options_from_game = false;
            // Chat Settings opened from chat return to it, unpaused.
            let to_chat = game.chat.return_from_settings(game.command_tree.as_deref());
            game.paused = !to_chat && !std::mem::take(&mut game.options_close_to_game);
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
    }

    GameUpdateResult::None
}

/// `LivingEntityRenderState.fallFlyingScale`: 0 unless gliding.
fn glide_scale(fall_flying: bool, ticks: u32, partial_tick: f32) -> f32 {
    if fall_flying {
        eternal_game::entity::cloak::fall_flying_scale(ticks as f32 + partial_tick)
    } else {
        0.0
    }
}

/// `LivingEntityRenderer.shouldShowName` and `getDisplayName` for one
/// entity's tag: its text, or `None` when it shows none.
/// Eternal: `new` text as a shared copy, `old`'s when it's the same, so the
/// renderer's layout for it (cached by the copy) still applies.
pub(super) fn keep_shared<T: PartialEq>(
    new: Option<Vec<T>>,
    old: Option<std::sync::Arc<[T]>>,
) -> Option<std::sync::Arc<[T]>> {
    match (new, old) {
        (Some(new), Some(old)) if *old == new[..] => Some(old),
        (new, _) => new.map(std::sync::Arc::<[T]>::from),
    }
}

fn name_tag_spans(
    entity: &eternal_game::entity::LivingEntity,
    targeted: bool,
    spectating: bool,
    hide_gui: bool,
    viewer: &str,
    scoreboard: &eternal_game::scoreboard::Scoreboard,
    tab_list: &eternal_game::player::tab_list::TabList,
) -> Option<Vec<eternal_text::text_span::TextSpan>> {
    // `ArmorStandRenderer.shouldShowName`: exactly when its name is set to
    // show, with no crosshair, invisibility or team rule.
    let stand = entity.entity_type == EntityKind::ArmorStand;
    // `getDisplayName`: a player's account name, or a mob's custom name
    // when it shows it or is under the crosshair.
    let custom = match entity.player_uuid {
        Some(_) => None,
        None => match &entity.custom_name_spans {
            Some(custom) if entity.custom_name_visible || !stand && targeted => Some(&custom[..]),
            _ => return None,
        },
    };
    let name = entity.scoreboard_name(tab_list);
    let spans = scoreboard.line(&name, custom);
    if !stand {
        let visible =
            !entity.is_invisible || spectating || scoreboard.sees_friendly_invisible(viewer, &name);
        let shown = scoreboard
            .name_tag_shown(viewer, &name, visible)
            .unwrap_or(!hide_gui && visible);
        if !shown {
            return None;
        }
    }
    Some(spans)
}
