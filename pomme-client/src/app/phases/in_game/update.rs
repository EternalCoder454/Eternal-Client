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
    // Eternal: proximity voice chat (Simple Voice Chat servers, the integrated
    // server): plugin messages, the UDP session and the microphone.
    {
        let keys = crate::voice::poll_keys(&core.input, game.input_live());
        let settings_open = core.menu.voice_tab_open();
        crate::voice::with(|voice| {
            if keys.mute_pressed {
                voice.toggle_mute();
            }
            if keys.deafen_pressed {
                voice.toggle_deafen();
            }
            voice.frame(&crate::voice::FrameCtx {
                audio: &core.audio,
                sender: &connection.packet_tx,
                entities: &game.entity_store,
                listener: *listener_pos,
                ptt_held: keys.ptt,
                whisper: keys.whisper,
                settings_open,
            });
        });
    }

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
        core.input.swallow_input(crate::app::input::InputKey::Mouse(
            winit::event::MouseButton::Middle,
        ));
    }
    if !core.plugins.is_empty() {
        let mut env = crate::plugins::Env {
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

    // The ticks the loading screen handed over finish before any packet is
    // handled, as vanilla's join tick does.
    let carried = std::mem::take(&mut core.carried_ticks);
    run_ticks(core, gfx, connection, game, carried);

    // Added before the drain, which takes every packet when a tick is owed.
    core.tick_accumulator += dt;
    let disconnect_reason =
        core.drain_network_events(connection, None, &mut gfx.renderer, &gfx.window, game);
    crate::app::pack_options::sync_resource_packs(core);
    if let Some(reason) = disconnect_reason {
        return GameUpdateResult::Disconnected { reason };
    }

    game.chat.tick();
    // Eternal: a delayed mention's ping (`ui::chat_mention`).
    if game.chat.take_mention_ping() {
        crate::ui::chat_mention::ping(&core.audio);
    }
    for mark in game.chat.take_chat_marks() {
        connection.packet_tx.mark_chat(mark);
    }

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
            .filter(|v| crate::entity::is_boat(v.entity_type))
        {
            let look = gfx.renderer.camera_look_dir();
            let yaw = clamp_rider_yaw(look.y_rot_deg(), boat.body_y_rot_deg);
            gfx.renderer
                .set_camera_look_dir(LookDirection::new(yaw, look.x_rot_deg()));
        }
    }

    // Menus never pause the simulation; tick_physics substitutes neutral input.
    let ticks = ticks_to_run(&mut core.tick_accumulator);
    run_ticks(core, gfx, connection, game, ticks);

    // Once per frame after the frame's ticks, where vanilla `Minecraft.runTick`
    // calls `level.update()`.
    game.update_light();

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
        let mut env = crate::plugins::Env {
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
    gfx.renderer
        .set_plugin_view(crate::zoom::combine(core.plugins.view(), core.zoom.view()));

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
                let mut env = crate::plugins::Env {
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
                .push_message(vec![crate::ui::text::TextSpan::new(line, [1.0; 4])]);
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
    core.input.spectator = crate::player::is_spectator(game.player.game_mode);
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

    let mut elements: Vec<MenuElement> = Vec::new();
    // Eternal: the frame's surfaces start here (`eternal-gui`).
    {
        let r = &gfx.renderer;
        eternal_gui::frame::begin(&eternal_gui::Metrics {
            gs,
            screen_w: sw,
            screen_h: sh,
            font_size: crate::ui::common::FONT_SIZE,
            line_height: crate::ui::common::LINE_HEIGHT as f32,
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
        .filter_map(crate::ui::common::HeadProfile::of_stack)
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
        .filter_map(crate::ui::common::HeadProfile::of_stack)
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
            if let crate::world::block_entity_client::ClientState::Skull(skull) = &entity.client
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
                refresh_rate_hz: crate::ui::eternal_debug::refresh_rate_hz(&gfx.window),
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
        && !crate::player::is_spectator(game.player.game_mode)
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
    if !benchmark_running && !game.hide_gui {
        // Vanilla Hud.extractCameraOverlays: vignette, pumpkin, and portal
        // draw under everything else in the HUD.
        let portal_intensity = game
            .player
            .prev_portal_effect_intensity
            .lerp(game.player.portal_effect_intensity, partial_tick);
        let border_warning = game
            .world_border
            .warning_strength(game.player.position.x, game.player.position.z);
        hud::build_camera_overlays(
            &mut elements,
            sw,
            sh,
            core.menu.vignette.then_some(game.vignette_brightness),
            gfx.renderer.is_first_person() && head_is_carved_pumpkin(&game.player),
            portal_intensity,
            border_warning,
            // Eternal: the spyglass scope and the powder snow outline.
            {
                let scoping = gfx.renderer.is_first_person() && game.interaction.is_scoping();
                let scale = crate::ui::camera_overlays::scope_scale(scoping);
                scoping.then_some(scale)
            },
            crate::ui::camera_overlays::percent_frozen(game.player.ticks_frozen),
            crate::ui::camera_overlays::nausea_strength(game.player.effects.duration("nausea")),
            crate::ui::camera_overlays::low_health_strength(
                core.menu.low_health_warning,
                game.player.health,
                game.player.max_health,
            ),
        );
        let is_survival = crate::player::is_survival(game.player.game_mode);
        let air_bubbles = hud::air_bubbles(game.player.air_supply, game.player.eyes_in_water)
            .filter(|_| is_survival);
        // The pop sound only plays while the bubbles render (HUD visible).
        if let Some(bubbles) = &air_bubbles {
            if !game.player.eyes_in_water {
                game.last_bubble_pop_sound_played = 0;
            } else if bubbles.is_popping && game.last_bubble_pop_sound_played != bubbles.popping_pos
            {
                let volume = 0.5 + 0.1 * (bubbles.empty - 3 + 1).max(0) as f32;
                let pitch = 1.0 + 0.1 * (bubbles.empty - 5 + 1).max(0) as f32;
                core.audio.play_world_sound(
                    &SoundRef::event("ui.hud.bubble_pop"),
                    CATEGORY_PLAYERS,
                    game.player.position,
                    volume,
                    pitch,
                    fastrand::u64(..),
                );
                game.last_bubble_pop_sound_played = bubbles.popping_pos;
            }
        }
        // Contextual bar choice (vanilla Hud.nextContextualInfoState): the
        // jump bar takes the slot while controlling a saddled mount, the
        // locator bar while waypoints are tracked; an active jump charge or
        // an XP change within 100 ticks outprioritizes the locator.
        enum BarChoice {
            Jump,
            Xp,
            Locator,
            Empty,
        }
        let can_jump_bar = game.riding_jumpable_vehicle();
        let jump_charge = game.player.jump_riding_scale;
        let xp_prioritized =
            is_survival && game.xp_display_start_tick + 100 > game.tick_count as i64;
        let bar_choice = if game.waypoints.has_waypoints() {
            if can_jump_bar && jump_charge > 0.0 {
                BarChoice::Jump
            } else if xp_prioritized {
                BarChoice::Xp
            } else {
                BarChoice::Locator
            }
        } else if can_jump_bar {
            BarChoice::Jump
        } else if is_survival {
            BarChoice::Xp
        } else {
            BarChoice::Empty
        };
        let show_locator = matches!(bar_choice, BarChoice::Locator);
        let locator_dots = if show_locator {
            let (yaw_deg, pitch_deg) = gfx.renderer.camera_effective_look_deg();
            let cam = crate::world::waypoints::WaypointCamera {
                position: gfx.renderer.camera_render_position(),
                yaw_deg,
                pitch_deg,
                view_rot_proj: gfx.renderer.locator_projection(),
                fov_y_deg: gfx.renderer.camera_fov_degrees(),
            };
            let store = &game.entity_store;
            let entity_eye_pos = |uuid: &uuid::Uuid| {
                store.player_by_uuid(uuid).map(|e| {
                    let block_pos = glam::IVec3::new(
                        e.position.x.floor() as i32,
                        e.position.y.floor() as i32,
                        e.position.z.floor() as i32,
                    );
                    (block_pos, *e.eye_position(partial_tick))
                })
            };
            game.waypoints.extract_dots(
                &cam,
                *game.player.position,
                core.user.uuid,
                &entity_eye_pos,
            )
        } else {
            Vec::new()
        };
        let bar = match bar_choice {
            BarChoice::Jump => hud::ContextualBarKind::JumpableVehicle {
                charge: jump_charge,
            },
            BarChoice::Xp => hud::ContextualBarKind::Experience,
            BarChoice::Locator => hud::ContextualBarKind::Locator {
                dots: &locator_dots,
                arrow_frame_1: game.tick_count % 14 >= 10,
            },
            BarChoice::Empty => hud::ContextualBarKind::Empty,
        };
        // Vanilla `renderMaxAttackIndicator`: the picked entity is living
        // (the `living` lookup, as frames and fireballs are picked too, less
        // a boat, which that store keeps), alive, at full charge, and the
        // weapon is slow enough to matter (delay > 5).
        // TODO: vanilla also skips it when the active item's ATTACK_RANGE
        // component says the hit is out of range (spears).
        let delay = crate::player::interaction::attack_strength_delay(&game.player.attributes);
        let scale = game.interaction.attack_strength_scale(delay);
        let show_full = scale >= 1.0
            && delay > 5.0
            && matches!(game.interaction.target, Some(HitResult::Entity(hit))
                if game
                    .entity_store
                    .living
                    .get(&hit.entity_id)
                    .is_some_and(|e| !crate::entity::is_boat(e.entity_type) && e.health > 0.0));
        let attack = hud::AttackIndicatorState {
            mode: core.menu.attack_indicator,
            scale,
            show_full,
        };
        eternal_gui::mark(&elements, "hud");
        if crate::player::is_spectator(game.player.game_mode) {
            crate::ui::spectator_menu::build_spectator_menu(
                &mut elements,
                &mut game.spectator,
                &game.tab_list,
                sw,
                sh,
                gs,
                &|t, s| gfx.renderer.menu_text_width(t, s),
            );
        }
        // Eternal: Hotbar Height, read by the HUD and chat.
        crate::ui::raised::set(core.menu.hotbar_height);
        hud::build_hud(
            &mut elements,
            sw,
            sh,
            core.input.selected_slot(),
            game.player.health,
            game.player.absorption,
            game.player.max_health,
            game.hardcore,
            game.player.food,
            game.player.armor,
            air_bubbles,
            game.player.eyes_in_water,
            game.vehicle_health(),
            game.tick_count,
            game.player.experience_level,
            game.player.experience_progress,
            bar,
            game.player.game_mode,
            spectator_crosshair(game),
            game.player.inventory.hotbar_slots(),
            game.player.inventory.offhand(),
            HANDS.map(|hand| game.interaction.item_use(hand)),
            core.menu.main_hand_right(),
            game.tool_highlight_timer,
            game.shown_action_bar(),
            &|spans, s| gfx.renderer.menu_spans_width(spans, s),
            &game.scoreboard,
            &game.player.effects,
            game.effects_screen_panel(sw, sh, gs)
                .is_some_and(|panel| crate::ui::effects_in_inventory::can_see_effects(&panel, sw)),
            &game.boss_bars,
            game.show_debug,
            // Eternal: "first person" here only gates the crosshair,
            // which Zoom or a plugin may hide.
            gfx.renderer.is_first_person()
                && !core.plugins.view().hide_crosshair
                && !core.zoom.view().hide_crosshair,
            gs,
            &attack,
            &|t, s| gfx.renderer.menu_text_width(t, s),
        );
        // Eternal: the book under the crosshair on a lectern or shelf.
        if core.menu.controls.book_tooltip && game.world_has_pointer() {
            crate::app::phases::book_hover::build(game, &mut elements, sw, sh, gs);
        }
        if core.input.touch().seen() && game.world_has_pointer() {
            let layout = input::touch::TouchLayout {
                width: sw,
                height: sh,
                gs,
            };
            crate::ui::touch_controls::build_touch_controls(
                &mut elements,
                &layout,
                core.input.touch(),
            );
        }
    }

    // Eternal: Zoom's vignette, then plugins, over the HUD, under the sleep
    // fade, titles and chat.
    if !benchmark_running && !game.hide_gui {
        core.zoom.hud(&mut elements, sw, sh);
    }
    if !core.plugins.is_empty() && !benchmark_running && !game.hide_gui {
        let mut env = crate::plugins::Env {
            player: Some(crate::app::plugin_hooks::player_info(game)),
            screen: plugin_screen(core, gfx),
            input: Some(&core.input),
            draw: Some(crate::plugins::Draw {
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
    if !game.hide_gui || game.chat.is_focused() {
        let dialog_open = game.dialog_open();
        let command_tree = game.command_tree.clone();
        // Vanilla `ChatScreen.mouseClicked` offers the click to the chat's own
        // targets before its widgets.
        let chat_takes_click = game
            .chat
            .hovering_clickable(core.input.cursor_pos(), core.input.shift_held());
        // Eternal: faces for the lines that arrived since last frame.
        if core.menu.chat_options.heads {
            let tab_list = &game.tab_list;
            game.chat.resolve_heads(|name| {
                tab_list
                    .players
                    .values()
                    .find(|player| player.name == name)
                    .map(|player| player.uuid.to_string())
            });
        }
        eternal_gui::mark(&elements, "chat");
        let chat_action = game.chat.build(
            &mut elements,
            crate::ui::chat::ChatBuildContext {
                screen_w: sw,
                screen_h: sh,
                gui_scale: gs,
                cursor: core.input.cursor_pos(),
                covered: dialog_open,
                clicked: core.input.left_just_pressed(),
                // Eternal: right-click copies a chat line.
                right_clicked: core.input.right_just_pressed(),
                shift: core.input.shift_held(),
                command_tree: command_tree.as_deref(),
                advanced_item_tooltips: core.menu.advanced_item_tooltips,
                key_bindings: &core.input.key_bindings,
                text_width_fn: &|t, s| gfx.renderer.menu_text_width(t, s),
                spans_width_fn: &|spans, s| gfx.renderer.menu_spans_width(spans, s),
            },
        );
        if let Some(action) = chat_action {
            handle_chat_ui_action(action, core, connection, game);
        }
        if game.chat.is_in_bed() && !dialog_open && !game.chat.has_pending_modal_prompt() {
            let hovered = common::push_button(
                &mut elements,
                core.input.cursor_pos(),
                sw / 2.0 - 100.0 * gs,
                sh - 40.0 * gs,
                200.0 * gs,
                20.0 * gs,
                gs,
                common::FONT_SIZE * gs,
                crate::lang::translate("multiplayer.stopSleeping").unwrap_or("Leave Bed"),
                true,
            );
            if hovered && core.input.left_just_pressed() && !chat_takes_click {
                core.audio.play_ui_click();
                game.stop_sleeping_requested = true;
            }
        }
    }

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
        crate::ui::player_tab::build_player_tab_overlay(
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
        crate::ui::game_mode_switcher::build_game_mode_switcher(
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
        let status = game
            .benchmark_upload
            .as_ref()
            .map(|h| h.lock().unwrap().clone());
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

    if let Some(ref result) = game.chunk_load_result {
        let rd_line = if result.effective_rd != result.target_rd {
            format!(
                "Render Distance: {} (server-capped to {})",
                result.target_rd, result.effective_rd
            )
        } else if result.achieved_rd < result.target_rd {
            format!(
                "Render Distance: {} (server loaded ~{})",
                result.target_rd, result.achieved_rd
            )
        } else {
            format!("Render Distance: {}", result.target_rd)
        };
        let mut lines = vec![
            rd_line,
            format!(
                "Loaded {} chunks in {:.2}s (avg of {} runs)",
                result.chunk_count, result.load_secs, result.runs
            ),
            format!(
                "{:.0} chunks/sec - first chunk in {:.2}s",
                result.chunks_per_sec, result.time_to_first_secs
            ),
            format!(
                "Frame while loading: avg {:.1}ms / worst {:.1}ms",
                result.avg_frame_ms, result.worst_frame_ms
            ),
            format!("GPU: {} / Vulkan {}", result.gpu, result.vulkan),
            format!(
                "{} {} / {} threads / v{} / {}x{}",
                result.os,
                result.arch,
                result.cpu_threads,
                result.version,
                result.resolution[0],
                result.resolution[1],
            ),
            "Saved to chunk_load.json".to_string(),
        ];
        if crate::benchmark::is_debug_build() {
            lines.push("Debug build - frame times are not representative".to_string());
        }
        let json = serde_json::to_string_pretty(result).unwrap_or_default();
        let status = game
            .chunk_load_upload
            .as_ref()
            .map(|h| h.lock().unwrap().clone());
        let action = common::push_results_overlay(
            &mut elements,
            sw,
            sh,
            gs,
            sh / 2.0 - 100.0,
            "Chunk Load Complete",
            &lines,
            status.as_ref(),
            core.input.cursor_pos(),
            core.input.left_just_pressed(),
            core.input.escape_pressed(),
        );
        apply_result_action(action, ResultKind::ChunkLoad, status, json, core, gfx, game);
    }

    // A dialog is the top screen: the screens under it keep their state
    // (vanilla's `previousScreen`) but neither draw nor take input. The Hud
    // still draws, so chat keeps its unfocused backlog.
    let dialog_open = game.dialog_open();
    if game.options_from_game && !dialog_open {
        eternal_gui::mark(&elements, &core.menu.surface_name());
        core.menu.server_render_distance = game.server_render_distance;
        // Eternal: the Social Interactions screen lists the tab list's players.
        if core.menu.is_social_screen() {
            core.menu.set_social_players(
                crate::ui::social::online_players(&game.tab_list),
                core.user.uuid,
            );
        }
        let mut menu_input = core.build_menu_input(dt);
        // Chat consumed the enter/tab latches earlier this frame; hand them on.
        if !menu_input.binding_capture {
            menu_input.enter = enter;
            menu_input.tab = tab;
        }
        let r = &gfx.renderer;
        let result = core
            .menu
            .build(sw, sh, &menu_input, &mut core.input.key_bindings, |t, s| {
                r.menu_text_width(t, s)
            });
        elements.extend(result.elements);
        // Eternal: the Modrinth screens' pictures, uploaded from the pause menu
        // too.
        if let Some(images) = core.menu.menu_atlas_images() {
            gfx.renderer.update_favicon_atlas(&images);
        }
        core.input.clear_just_pressed_actions();
        core.sync_display_mode(&gfx.window);
    } else if let Some(win) = game.win_screen.as_mut() {
        // Its end portal covers everything drawn before it.
        elements.clear();
        eternal_gui::mark(&elements, "screen.credits");
        let r = &gfx.renderer;
        let finished = win.build(
            &mut elements,
            sw,
            sh,
            gs,
            dt,
            credits_key_mask(|code| core.input.key_pressed(code)),
            credits_key_mask(|code| core.input.key_just_pressed(code)),
            &|spans| r.menu_spans_width(spans, common::FONT_SIZE),
        );
        if finished {
            // The `onFinished` `ClientPacketListener` gave it.
            game.win_screen = None;
            core.send_respawn(connection, game);
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
    } else if game.death_screen_open && !dialog_open {
        eternal_gui::mark(&elements, "screen.death");
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed() && !game.respawn_sent;
        death_action = if game.death_confirm {
            death::build_death_confirm(
                &mut elements,
                sw,
                sh,
                cursor,
                clicked,
                gs,
                death::buttons_ready(game.death_confirm_ticks),
            )
        } else {
            let buttons_enabled =
                !game.respawn_sent && death::buttons_ready(game.death_screen_ticks);
            let r = &gfx.renderer;
            death::build_death_screen(
                &mut elements,
                sw,
                sh,
                cursor,
                clicked,
                gs,
                &game.death_message,
                game.player.score,
                game.hardcore,
                buttons_enabled,
                &|t, s| r.menu_text_width(t, s),
            )
        };
        core.input.clear_just_pressed_actions();
    } else if game.paused && !matches!(game.pause_screen, PauseScreen::Hidden) && !dialog_open {
        eternal_gui::mark(&elements, "screen.pause");
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed();
        // Vanilla `PauseScreen.extractBackground`: blurred while the menu
        // shows; F3+Esc's hidden pause draws nothing.
        elements.push(MenuElement::BlurBackground);
        // Eternal: Advancements and Statistics draw over the pause menu.
        if matches!(
            game.pause_screen,
            PauseScreen::Advancements | PauseScreen::Statistics
        ) {
            let (_, scroll) = core.input.consume_menu_scroll_xy();
            let input = crate::ui::progress::ProgressInput {
                cursor,
                clicked,
                held: core.input.left_held(),
                scroll,
                text_width: &|t, s| gfx.renderer.menu_text_width(t, s),
            };
            let action = if game.pause_screen == PauseScreen::Advancements {
                // Eternal: `select_advancements_tab`.
                if let Some(tab) = game.server.pending_tab.take()
                    && !game.progress.select_root(game.toasts.advancements(), &tab)
                {
                    game.server.pending_tab = Some(tab);
                }
                crate::ui::progress::build_advancements(
                    &mut elements,
                    sw,
                    sh,
                    gs,
                    &input,
                    game.toasts.advancements(),
                    &mut game.progress,
                )
            } else {
                crate::ui::progress::build_statistics(
                    &mut elements,
                    sw,
                    sh,
                    gs,
                    &input,
                    &mut game.progress,
                )
            };
            if action == crate::ui::progress::ProgressAction::Back {
                pause_action = PauseAction::Back;
            }
        } else {
            pause_action = pause::build_pause_menu(
                &mut elements,
                sw,
                sh,
                cursor,
                clicked,
                gs,
                game.pause_screen,
                game.server_render_distance,
                game.singleplayer,
                // Eternal: Benchmark only with developer tools on.
                core.menu.dev_tools,
                crate::online::lan_port() != 0,
            );
        }
        core.input.clear_just_pressed_actions();
    }

    let mut player_preview = None;
    let mut book_preview = None;
    let mut entity_preview = None;
    // Eternal: a mount screen's portrait box, its panel scale and the mount.
    let mut mount_portrait: Option<([f32; 4], f32, i32)> = None;
    let mut screen_pointer = false;
    if (game.inventory_open || game.open_container.is_some()) && !dialog_open {
        eternal_gui::mark(
            &elements,
            if game.open_container.is_some() {
                "screen.container"
            } else {
                "screen.inventory"
            },
        );
        let cursor = core.input.cursor_pos();
        let raw_left = core.input.left_just_pressed();
        let raw_right = core.input.right_just_pressed();
        // Eternal: Mouse Tweaks' options for this frame (`ui/mouse_tweaks.rs`).
        {
            use crate::ui::mouse_tweaks;
            let c = &core.menu.controls;
            let on_hypixel = !game.singleplayer
                && crate::app::input::inv_move::is_hypixel(&crate::ui::eternal_debug::server());
            mouse_tweaks::configure(mouse_tweaks::Settings {
                rmb_drag: c.mt_rmb_drag,
                lmb_drag: c.mt_lmb_drag,
                shift_drag: c.mt_shift_drag,
                wheel: c.mt_wheel,
                wheel_direction: mouse_tweaks::WheelDirection::from_index(c.mt_wheel_direction),
                last_first: c.mt_last_first,
                alt_drop: c.mt_alt_drop,
                alt_held: core.input.alt_held(),
                blocked: on_hypixel && !c.mt_hypixel,
            });
        }
        let recipe_context = if game.inventory_open {
            Some((
                crate::ui::recipe_book::RecipeBookScreenSpec::player(0),
                game.player.inventory.slots().to_vec(),
            ))
        } else {
            game.open_container
                .as_ref()
                .and_then(|container| match container.screen {
                    ContainerScreen::CraftingTable => Some((
                        crate::ui::recipe_book::RecipeBookScreenSpec::crafting_table(container.id),
                        container.slots.clone(),
                    )),
                    ContainerScreen::Furnace(variant) => Some((
                        crate::ui::recipe_book::RecipeBookScreenSpec::furnace(
                            container.id,
                            variant.recipe_book_type(),
                        ),
                        container.slots.clone(),
                    )),
                    _ => None,
                })
        };
        if recipe_context.is_none() && game.recipe_book_ui.has_screen() {
            game.recipe_book_ui
                .reset_for_closed_screen(&mut game.recipe_book);
        }
        let recipe_selection_key = !game.recipe_book_ui.captures_typing()
            && (core.input.key_just_pressed(winit::keyboard::KeyCode::Space)
                || core.input.key_just_pressed(winit::keyboard::KeyCode::Enter)
                || core
                    .input
                    .key_just_pressed(winit::keyboard::KeyCode::NumpadEnter));
        let recipe_frame = recipe_context.as_ref().map(|(spec, slots)| {
            crate::ui::recipe_book::handle_input(
                &mut game.recipe_book_ui,
                &mut game.recipe_book,
                &connection.packet_tx,
                *spec,
                sw,
                sh,
                gs,
                cursor,
                raw_left,
                raw_right,
                core.input.shift_held(),
                recipe_selection_key,
                &text_events,
                slots,
                &|t, s| gfx.renderer.menu_text_width(t, s),
            )
        });
        let book_blocks_pointer = recipe_context
            .as_ref()
            .zip(recipe_frame.as_ref())
            .is_some_and(|((spec, _), frame)| {
                frame.consumed_left_click
                    || frame.consumed_right_click
                    || crate::ui::recipe_book::click_hits_book(
                        &game.recipe_book,
                        spec.kind,
                        sw,
                        sh,
                        gs,
                        cursor,
                    )
            });
        // Key shortcuts stay quiet while a text field (anvil rename or recipe
        // search) types.
        let keys_live = !game.wants_text_input();
        let menu_scroll = core.input.consume_menu_scroll_xy();
        let bundle_scrolls = bundle_takes_scroll(game);
        let input = crate::ui::container::ContainerInput {
            left_pressed: raw_left && !book_blocks_pointer,
            right_pressed: raw_right && !book_blocks_pointer,
            mouse_pressed: core.input.mouse_just_pressed() && !book_blocks_pointer,
            mouse_released: core.input.mouse_just_released(),
            left_held: core.input.left_held() && !book_blocks_pointer,
            right_held: core.input.right_held() && !book_blocks_pointer,
            middle_held: core.input.action_held(Action::PickBlock) && !book_blocks_pointer,
            creative: crate::player::is_creative(game.player.game_mode),
            cursor_moved: core.input.cursor_moved_this_frame(),
            middle_pressed: core
                .input
                .key_bindings
                .inputs_for_action(Action::PickBlock)
                .any(|key| {
                    (keys_live || !matches!(key, InputKey::Keyboard(_)))
                        && core.input.input_just_pressed(key)
                })
                && !book_blocks_pointer,
            shift: core.input.shift_held(),
            hotbar_swap: keys_live
                .then(|| core.input.hotbar_key_just_pressed())
                .flatten(),
            swap_offhand: keys_live && core.input.action_input_just_pressed(Action::SwapOffhand),
            throw: keys_live && core.input.action_input_just_pressed(Action::DropItem),
            throw_all: core.input.ctrl_held(),
        };
        // The anvil rename field consumes this frame's typing; a changed
        // accepted name goes to the server (vanilla `onNameChanged`).
        if let Some(c) = &mut game.open_container
            && let Some(state) = &mut c.anvil
            && let Some(name) =
                crate::ui::anvil::update_rename(state, &c.slots, &text_events, &|s| {
                    gfx.renderer.menu_text_width(s, common::FONT_SIZE)
                })
        {
            connection.packet_tx.send(GamePacket::RenameItem { name });
        }
        let main_x_offset = recipe_frame.map_or(0.0, |frame| frame.main_x_offset);
        let (mut effects, effect_tooltip) = game.screen_effects(sw, sh, gs, cursor, &|spans, s| {
            gfx.renderer.menu_spans_width(spans, s)
        });
        let recipe_book_visible = recipe_frame.is_some_and(|frame| frame.visible);
        let hide_main_for_book = recipe_frame.is_some_and(|frame| frame.visible && frame.narrow);
        let mut deferred_recipe_cursor = pomme_item::ItemStack::Empty;
        let (clicked_outside, ops, hovered, pointer) = if hide_main_for_book {
            // `AbstractRecipeBookScreen`: a narrow screen with the book open
            // shows only the screen's background behind it, and the book
            // takes every click.
            let cursor = core.input.cursor_pos();
            match game.open_container.as_ref().map(|c| (c.screen, &c.data)) {
                Some((ContainerScreen::CraftingTable, _)) => {
                    crate::ui::crafting_table::push_crafting_table_background(
                        &mut elements,
                        sw,
                        sh,
                        gs,
                        0.0,
                    );
                }
                Some((ContainerScreen::Furnace(variant), data)) => {
                    crate::ui::furnace::push_furnace_background(
                        &mut elements,
                        sw,
                        sh,
                        gs,
                        variant,
                        data,
                        0.0,
                    );
                }
                _ => {
                    let (_, preview) = crate::ui::inventory::push_inventory_background(
                        &mut elements,
                        sw,
                        sh,
                        gs,
                        0.0,
                        cursor,
                        &game.player.inventory,
                    );
                    elements.append(&mut effects);
                    player_preview = Some(preview);
                }
            }
            (false, Vec::new(), None, false)
        } else if let Some(container) = &mut game.open_container {
            let result = match container.screen {
                ContainerScreen::CraftingTable => crate::ui::crafting_table::build_crafting_table(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    main_x_offset,
                    recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                ),
                ContainerScreen::Furnace(variant) => crate::ui::furnace::build_furnace(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    variant,
                    &container.slots,
                    &container.data,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    main_x_offset,
                    recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Chest { rows } => crate::ui::chest::build_chest(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    rows,
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                ),
                ContainerScreen::ShulkerBox
                | ContainerScreen::Hopper
                | ContainerScreen::Dispenser => crate::ui::chest::build_grid_screen(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.screen.click_kind(),
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::BrewingStand => crate::ui::brewing_stand::build_brewing_stand(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    &container.slots,
                    &container.data,
                    // 26.3 added the total fuel and brew time data slots.
                    crate::version::session_protocol() >= 777,
                    container.click_kind(&game.recipe_book),
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Crafter => crate::ui::crafter::build_crafter(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.click_kind(&game.recipe_book),
                    &container.slots,
                    &container.data,
                    crate::player::is_spectator(game.player.game_mode),
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Anvil => crate::ui::anvil::build_anvil(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    &container.slots,
                    &container.data,
                    &container.title,
                    container.anvil.as_ref().expect("anvil screen has state"),
                    game.player.experience_level,
                    crate::player::is_creative(game.player.game_mode),
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Smithing => {
                    let result = crate::ui::smithing::build_smithing(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        container.click_kind(&game.recipe_book),
                        &container.slots,
                        &container.data,
                        &container.title,
                        container
                            .smithing
                            .as_ref()
                            .expect("smithing screen has state"),
                        partial_tick,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    );
                    entity_preview = Some(result.armor_stand);
                    result.container
                }
                ContainerScreen::Stonecutter => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let kind = container.click_kind(&game.recipe_book);
                    let result = crate::ui::stonecutter::build_stonecutter(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        kind,
                        &mut container.slots,
                        &mut container.data,
                        &container.title,
                        container
                            .stonecutter
                            .as_mut()
                            .expect("stonecutter screen has state"),
                        &game.registries,
                        core.menu.advanced_item_tooltips,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    // `SimpleSoundInstance.forUI`, at its 0.25 volume.
                    if result.button.is_some() {
                        core.audio
                            .play_ui_sound("ui.stonecutter.select_recipe", 0.25, 1.0);
                    }
                    result
                }
                ContainerScreen::Merchant => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let kind = container.click_kind(&game.recipe_book);
                    let merchant = container
                        .merchant
                        .as_mut()
                        .expect("merchant screen has state");
                    let keys = {
                        use winit::keyboard::KeyCode as Key;
                        crate::ui::merchant::Keys {
                            tab: core.input.key_just_pressed(Key::Tab),
                            shift: core.input.shift_held(),
                            up: core.input.key_just_pressed(Key::ArrowUp),
                            down: core.input.key_just_pressed(Key::ArrowDown),
                            left: core.input.key_just_pressed(Key::ArrowLeft),
                            right: core.input.key_just_pressed(Key::ArrowRight),
                            select: [Key::Enter, Key::Space, Key::NumpadEnter]
                                .into_iter()
                                .any(|key| core.input.key_just_pressed(key)),
                        }
                    };
                    let frame = crate::ui::merchant::build_merchant(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        keys,
                        kind,
                        &container.slots,
                        &container.title,
                        merchant,
                        &game.registries,
                        core.menu.advanced_item_tooltips,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    );
                    if let Some(index) = frame.select_trade {
                        core.audio.play_ui_sound("ui.button.click", 1.0, 1.0);
                        // `MerchantScreen.postButtonClick`: the payments move
                        // locally, then the server is told the trade.
                        merchant.select_trade(&mut container.slots, index);
                        let server_index = merchant.offers[index as usize].index;
                        let inv = container.inv_slots();
                        for (slot, stack) in container.slots[inv].iter().enumerate() {
                            game.player.inventory.set_slot(slot + 9, stack.clone());
                        }
                        connection.packet_tx.send(GamePacket::SelectTrade {
                            index: server_index,
                        });
                    }
                    frame.container
                }
                ContainerScreen::Grindstone => crate::ui::workstation::build_grindstone(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.click_kind(&game.recipe_book),
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                ),
                ContainerScreen::CartographyTable => crate::ui::workstation::build_cartography(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.click_kind(&game.recipe_book),
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                ),
                ContainerScreen::Loom => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let kind = container.click_kind(&game.recipe_book);
                    let frame = crate::ui::workstation::build_loom(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        kind,
                        &container.slots,
                        &mut container.data,
                        &container.title,
                        container.loom.as_mut().expect("loom screen has state"),
                        &game.registries,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    let mut result = frame.container;
                    result.button = frame.pattern;
                    if frame.pattern.is_some() {
                        core.audio.play_ui_sound("ui.loom.select_pattern", 1.0, 1.0);
                    }
                    result
                }
                ContainerScreen::Beacon => {
                    let kind = container.click_kind(&game.recipe_book);
                    let frame = crate::ui::workstation::build_beacon(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        kind,
                        &container.slots,
                        &container.data,
                        container.beacon.as_mut().expect("beacon screen has state"),
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    let mut result = frame.container;
                    if let Some((primary, secondary)) = frame.confirm {
                        connection
                            .packet_tx
                            .send(GamePacket::SetBeacon { primary, secondary });
                    }
                    if frame.confirm.is_some() || frame.cancel {
                        core.audio.play_ui_sound("ui.button.click", 1.0, 1.0);
                        // `LocalPlayer.closeContainer`.
                        result.clicked_outside = true;
                    }
                    result
                }
                ContainerScreen::Mount { columns, entity } => {
                    let kind = container.click_kind(&game.recipe_book);
                    let frame = crate::ui::mount::build_mount(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        kind,
                        columns,
                        entity,
                        &container.slots,
                        &container.title,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    mount_portrait = Some((frame.portrait, frame.scale, container.mount_entity));
                    frame.container
                }
                ContainerScreen::Enchantment => {
                    let result = crate::ui::enchantment::build_enchantment(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        &container.slots,
                        &container.data,
                        &container.title,
                        container
                            .enchant
                            .as_ref()
                            .expect("enchantment screen has state"),
                        partial_tick,
                        &game.registries,
                        game.player.experience_level,
                        crate::player::is_creative(game.player.game_mode),
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                        &|t, s| gfx.renderer.menu_text_width_sga(t, s),
                    );
                    book_preview = Some(result.book);
                    result.container
                }
            };
            if let Some(button_id) = result.button {
                connection.packet_tx.send(GamePacket::ContainerButtonClick {
                    container_id: container.id,
                    button_id: button_id as i32,
                });
            }
            (
                result.clicked_outside,
                result.ops,
                result.hovered,
                result.pointer,
            )
        } else {
            let result = crate::ui::inventory::build_inventory(
                &mut elements,
                sw,
                sh,
                core.input.cursor_pos(),
                &input,
                &game.player.inventory,
                &game.cursor_item,
                &mut game.inv_drag,
                &mut game.inv_last_click,
                gs,
                main_x_offset,
                recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                effects,
            );
            player_preview = Some(result.player_preview);
            (result.clicked_outside, result.ops, result.hovered, false)
        };

        if let Some((spec, _)) = recipe_context.as_ref()
            && ops
                .iter()
                .filter_map(|op| op.slot_num())
                .any(|slot| spec.crafting_slots.contains(&(slot as usize)))
        {
            game.recipe_book_ui
                .crafting_slot_clicked(&mut game.recipe_book);
        }

        if let (Some((spec, _)), Some(frame)) = (recipe_context.as_ref(), recipe_frame) {
            crate::ui::recipe_book::render(
                &mut elements,
                &mut game.recipe_book_ui,
                &game.recipe_book,
                *spec,
                frame,
                sw,
                sh,
                gs,
                cursor,
                core.input.ctrl_held(),
                &|t, s| gfx.renderer.menu_text_width(t, s),
            );
            if frame.visible {
                let shown_cursor = if hide_main_for_book {
                    &game.cursor_item
                } else {
                    &deferred_recipe_cursor
                };
                crate::ui::container::push_cursor_stack(
                    &mut elements,
                    cursor,
                    frame.panel_scale,
                    shown_cursor,
                );
            }
        }

        // Eternal: the search box, sorting and hotbar locks
        // (`ui/item_extras.rs`).
        let (clicked_outside, ops) = {
            use crate::ui::item_extras;
            let mut ops = ops;
            let mut clicked_outside = clicked_outside;
            let search = item_extras::SearchInput {
                cursor: core.input.cursor_pos(),
                clicked: raw_left,
                enter: core.input.key_just_pressed(winit::keyboard::KeyCode::Enter),
                text_events: &text_events,
                width_fn: &|t, s| gfx.renderer.menu_text_width(t, s),
            };
            if item_extras::search_frame(&mut elements, search) {
                ops.clear();
                clicked_outside = false;
            }
            if input.middle_pressed
                && !crate::player::is_creative(game.player.game_mode)
                && let Some(slot) = hovered
            {
                let slots = game.menu_slots();
                let n = slots.len() as u16;
                let storage = matches!(
                    game.open_container.as_ref().map(|c| c.screen),
                    Some(
                        ContainerScreen::Chest { .. }
                            | ContainerScreen::ShulkerBox
                            | ContainerScreen::Hopper
                            | ContainerScreen::Dispenser
                    )
                );
                let (container, main) = match &game.open_container {
                    None => (None, 9..36),
                    Some(_) => (
                        storage.then_some(0..n.saturating_sub(36)),
                        n.saturating_sub(36)..n.saturating_sub(9),
                    ),
                };
                let kind = game
                    .open_container
                    .as_ref()
                    .map_or(ContainerKind::Player, |c| c.click_kind(&game.recipe_book));
                if item_extras::middle_click(slot, kind, slots, &game.cursor_item, container, main)
                {
                    ops.retain(|op| !matches!(op, crate::player::click::ClickOperation::Clone(_)));
                }
            }
            item_extras::filter_locked(&mut ops);
            // Eternal: a sort's next click, between Controls' Sort Delay Min
            // and Max.
            let controls = &core.menu.controls;
            let sort_click = item_extras::next_sort_click(
                Instant::now(),
                controls.sort_delay_ms.into()..=controls.sort_delay_max_ms.into(),
                game.menu_slots(),
                &game.cursor_item,
                !ops.is_empty(),
            );
            let sorting = sort_click.is_some();
            ops.extend(sort_click);
            // Eternal: Mouse Tweaks' wheel over a slot, with the cursor
            // empty and no click, sort or bundle scroll in the way.
            if ops.is_empty()
                && !sorting
                && menu_scroll.1 != 0.0
                && !bundle_scrolls
                && !item_extras::search_focused()
                && let Some(slot) = hovered
            {
                let slots = game.menu_slots();
                let n = slots.len() as u16;
                let storage = matches!(
                    game.open_container.as_ref().map(|c| c.screen),
                    Some(
                        ContainerScreen::Chest { .. }
                            | ContainerScreen::ShulkerBox
                            | ContainerScreen::Hopper
                            | ContainerScreen::Dispenser
                    )
                );
                let sides = match &game.open_container {
                    None => Some(crate::ui::mouse_tweaks::Sides {
                        above: 9..36,
                        below: 36..45,
                    }),
                    Some(_) if storage => Some(crate::ui::mouse_tweaks::Sides {
                        above: 0..n.saturating_sub(36),
                        below: n.saturating_sub(36)..n,
                    }),
                    Some(_) => None,
                };
                if let Some(sides) = sides
                    && !crate::player::is_creative(game.player.game_mode)
                {
                    let kind = game
                        .open_container
                        .as_ref()
                        .map_or(ContainerKind::Player, |c| c.click_kind(&game.recipe_book));
                    ops.extend(crate::ui::mouse_tweaks::wheel(
                        kind,
                        slots,
                        &game.cursor_item,
                        slot,
                        menu_scroll.1,
                        &sides,
                    ));
                }
            }
            (clicked_outside, ops)
        };
        close_inventory = clicked_outside;
        screen_pointer = pointer;

        let menu_id = game.open_container.as_ref().map_or(0, |c| c.id);
        // Vanilla `onMouseClickAction`: a shift-click or number-key swap on a
        // bundle unselects it before the click goes out.
        for op in &ops {
            use crate::player::click::{ClickOperation, QuickMoveClick};
            let slot = match op {
                ClickOperation::QuickMove(
                    QuickMoveClick::Left { slot } | QuickMoveClick::Right { slot },
                ) => *slot,
                ClickOperation::Swap(click) => click.source_slot,
                _ => continue,
            };
            if is_bundle_slot(game, slot) {
                toggle_bundle_selection(
                    game,
                    &connection.packet_tx,
                    menu_id,
                    slot,
                    0,
                    crate::ui::bundle::NO_SELECTION,
                );
            }
        }
        send_container_clicks(game, connection, &core.audio, ops);

        let bundle_tooltip = bundle_slot_hover(
            &mut elements,
            game,
            &connection.packet_tx,
            gfx.renderer.render_assets(),
            menu_id,
            hovered,
            0,
            false,
            menu_scroll,
            (core.input.cursor_pos(), sw, sh, gs),
        );
        if !bundle_tooltip
            && let Some(slot) = hovered
            && game.cursor_item.is_empty()
            && let Some(stack) = game
                .menu_slots()
                .get(usize::from(slot))
                .and_then(pomme_item::ItemStack::as_present)
        {
            crate::ui::common::push_stack_tooltip(
                &mut elements,
                stack,
                &game.registries,
                core.menu.advanced_item_tooltips,
                core.input.cursor_pos(),
                sw,
                sh,
                gs,
            );
        }
        if let Some(lines) = effect_tooltip {
            crate::ui::common::push_tooltip_lines(&mut elements, cursor, sw, sh, gs, lines);
        }
        core.input.clear_just_pressed_actions();
    }

    if game.creative_inventory_open && !dialog_open {
        eternal_gui::mark(&elements, "screen.creative");
        // Vanilla `addSlotListener` broadcasts as the screen opens.
        if std::mem::take(&mut game.creative_listener_added) {
            broadcast_creative_slots(game, connection);
        }
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed();
        let middle_clicked = core
            .input
            .key_bindings
            .inputs_for_action(Action::PickBlock)
            .any(|key| {
                (!game.wants_text_input() || !matches!(key, InputKey::Keyboard(_)))
                    && core.input.input_just_pressed(key)
            });
        let right_clicked = core.input.right_just_pressed();
        let scroll = core.input.consume_menu_scroll_xy();
        let (scroll_delta, bundle_scroll) = if bundle_takes_scroll(game) {
            (0.0, scroll)
        } else {
            (scroll.1, (0.0, 0.0))
        };
        let mut bundle = game.bundle_click(0);
        // `typed`/`backspace` come from the frame's single drain up top; a
        // second drain here would always read empty.
        // Vanilla's focused search box takes every key, the drop key included.
        let drop = (!game.wants_text_input() && core.input.drop_key_just_pressed())
            .then(|| core.input.ctrl_held());
        let (effects, effect_tooltip) = game.screen_effects(sw, sh, gs, cursor, &|spans, s| {
            gfx.renderer.menu_spans_width(spans, s)
        });
        let operator_tab =
            core.menu.controls.operator_items_tab && game.player.can_use_game_master_blocks();
        game.creative_state.set_operator_tab(operator_tab.then(|| {
            crate::ui::creative_inventory::operator_stacks(
                &game.registries,
                &game.placeable_paintings,
            )
        }));
        let action = crate::ui::creative_inventory::build_creative_inventory(
            &mut elements,
            &mut game.creative_state,
            sw,
            sh,
            cursor,
            clicked,
            middle_clicked,
            right_clicked,
            scroll_delta,
            &text_events,
            core.input.action_input_just_pressed(Action::OpenChat),
            core.input.hotbar_key_just_pressed(),
            core.input.action_input_just_pressed(Action::SwapOffhand),
            drop,
            game.player.drop_spam.can_drop(),
            &game.player.inventory,
            &game.registries,
            gs,
            core.menu.advanced_item_tooltips,
            core.input.left_held(),
            core.input.right_held(),
            core.input.action_held(Action::PickBlock),
            core.input.cursor_moved_this_frame(),
            core.input.shift_held(),
            &|t, s| gfx.renderer.menu_text_width(t, s),
            effects,
            &mut bundle,
        );
        game.finish_bundle_click(0, bundle, &core.audio);
        if let Some(lines) = effect_tooltip {
            crate::ui::common::push_tooltip_lines(&mut elements, cursor, sw, sh, gs, lines);
        }
        player_preview = crate::ui::creative_inventory::player_preview(
            &game.creative_state,
            sw,
            sh,
            cursor,
            &game.player.inventory,
            gs,
        );
        match action {
            crate::ui::creative_inventory::CreativeAction::SetSlot(slot_num, item) => {
                set_creative_slot(game, connection, slot_num, item);
                broadcast_creative_slots(game, connection);
            }
            crate::ui::creative_inventory::CreativeAction::SetSlots(items) => {
                for (slot_num, item) in items {
                    set_creative_slot(game, connection, slot_num, item);
                }
                broadcast_creative_slots(game, connection);
            }
            // The swing of `player.drop` goes first, then the dropped stack,
            // then the slot it left.
            // TODO: vanilla's client `LivingEntity.drop` also starts the local
            // arm swing; only the packet is sent here, as for the world drop.
            crate::ui::creative_inventory::CreativeAction::DropItem(item) => {
                send_use_swing(&connection.packet_tx, InteractionHand::MainHand);
                drop_creative_item(game, connection, item);
            }
            crate::ui::creative_inventory::CreativeAction::DropSlot {
                slot,
                dropped,
                remaining,
            } => {
                send_use_swing(&connection.packet_tx, InteractionHand::MainHand);
                drop_creative_item(game, connection, dropped);
                set_creative_slot(game, connection, slot, remaining);
            }
            crate::ui::creative_inventory::CreativeAction::None => {}
        }
        bundle_slot_hover(
            &mut elements,
            game,
            &connection.packet_tx,
            gfx.renderer.render_assets(),
            0,
            game.creative_state.hovered_slot,
            game.creative_state.bundle_packet_offset(),
            true,
            bundle_scroll,
            (cursor, sw, sh, gs),
        );
        core.input.clear_just_pressed_actions();
    }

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
        crate::voice::build_hud(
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
        if game.show_debug {
            let overlay = eternal_debug_overlay(core, game, gfx);
            eternal_gui::mark(&elements, "debug.eternal");
            crate::ui::eternal_debug::push(&mut elements, &overlay, sw, sh, gs, &|t, s| {
                gfx.renderer.menu_text_width(t, s)
            });
        }
    }
    eternal_gui::mark(&elements, "subtitles");
    elements.append(&mut subtitles);
    crate::ui::common::resolve_item_cooldowns(
        &mut elements,
        &game.interaction.item_cooldowns,
        partial_tick,
    );

    if screen_pointer != game.screen_pointer {
        game.screen_pointer = screen_pointer;
        gfx.window
            .set_cursor(crate::ui::common::cursor_icon(screen_pointer));
    }

    if game.chat.is_open() && !dialog_open && core.input.cursor_moved_this_frame() {
        let link = game
            .chat
            .hovering_clickable(core.input.cursor_pos(), core.input.shift_held());
        gfx.window.set_cursor(crate::ui::common::cursor_icon(link));
    }

    // Chat consumes keys, not clicks; nothing else clears them while only chat
    // is open, so drop them here to keep stray clicks out of the live sim.
    if game.chat.is_open() {
        core.input.clear_just_pressed_actions();
    }

    let swing_progress = HANDS.map(|hand| game.interaction.swing_progress(hand, partial_tick));
    let use_anim = HANDS.map(|hand| game.interaction.use_animation(hand, partial_tick));
    // Eternal: the compass item model's view of the spawn and the player.
    crate::world::server_state::set_compass_view(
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
    use crate::entity::glowing::{appears_glowing, outline_color, scoreboard_name};
    use crate::renderer::pipelines::entity_renderer::Visibility;
    let spectating = crate::player::is_spectator(game.player.game_mode);
    let spectator_outlines = spectating && core.input.performing_action(Action::SpectatorOutlines);
    let viewer = scoreboard_name(&game.tab_list, core.user.uuid, Some(core.user.uuid));
    // Both take the entity's scoreboard name lazily: it's only needed when the
    // entity glows or is invisible.
    let outline = |glowing: bool, is_player: bool, name: &dyn Fn() -> String| {
        appears_glowing(glowing, is_player, spectator_outlines)
            .then(|| outline_color(&game.scoreboard, &name()))
    };
    // Vanilla `Entity.isInvisibleTo`, against the local player.
    let visibility = |invisible: bool, name: &dyn Fn() -> String| {
        if !invisible {
            Visibility::Visible
        } else if spectating || game.scoreboard.sees_friendly_invisible(&viewer, &name()) {
            Visibility::Seen
        } else {
            Visibility::Hidden
        }
    };

    let world_light = WorldLight {
        chunks: &game.chunk_store,
        table: game.block_registry.block_state_table(),
    };
    let player_eye = game
        .player
        .prev_position
        .lerp(game.player.position, partial_tick as f64)
        + glam::dvec3(0.0, f64::from(game.player.target_eye_height()), 0.0);
    let player_light = entity_light(
        &world_light,
        EntityKind::Player,
        player_eye,
        game.player.on_fire,
        0,
    );
    // Eternal: Dynamic Lights light the first-person hand (and the local
    // player's model), a block short of the eye.
    let player_light = {
        let mode =
            crate::renderer::dynamic_lights::DynamicLightMode::from_index(core.menu.dynamic_lights);
        let own =
            crate::app::phases::dynamic_lights::local_level(game, mode, core.input.selected_slot());
        player_light.max(crate::renderer::chunk::block_lighter::LightLevels::new(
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

    let mut entity_renders: Vec<EntityRenderInfo> = if benchmark_running {
        Vec::new()
    } else {
        // Vanilla `LevelExtractor` skips the camera entity unless the camera
        // is detached.
        let first_person = gfx.renderer.is_first_person();
        let mut images = Vec::new();
        let passengers: HashSet<i32> = game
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
        let mut renders = Vec::with_capacity(game.entity_store.living.len() + 1);
        renders.extend(
            game.entity_store
                .living
                .iter()
                .filter(|&(&id, _)| !(first_person && game.camera_entity == Some(id)))
                .map(|(&entity_id, e)| {
                    let interp_pos = e.prev_position.lerp(e.position, partial_tick as f64);
                    let extras = entity_extras(
                        entity_id,
                        e,
                        partial_tick,
                        game.sky_state.game_time as i64,
                        game.recipe_book.item_tags(),
                    );
                    let is_sleeping = e.sleeping_pos.is_some();
                    let (radius, strength) = crate::entity::shadow::of_living(e);

                    let name = || e.scoreboard_name(&game.tab_list);
                    let head_y_rot_deg =
                        lerp_angle(e.prev_head_y_rot_deg, e.head_y_rot_deg, partial_tick);
                    let x_rot_deg = e
                        .prev_look_dir
                        .x_rot_deg()
                        .lerp(e.look_dir.x_rot_deg(), partial_tick);
                    let info = EntityRenderInfo {
                        position: interp_pos + extras.render_offset,
                        occluded: false,
                        cull_id: Some(entity_id),
                        outline_color: outline(
                            e.is_glowing,
                            e.entity_type == EntityKind::Player,
                            &name,
                        ),
                        // `IllusionerRenderer.isBodyVisible`.
                        visibility: if e.entity_type == EntityKind::Illusioner {
                            Visibility::Visible
                        } else {
                            visibility(e.is_invisible, &name)
                        },
                        etf_choices: etf_rules.as_ref().and(e.etf.choices.clone()),
                        cem_live: crate::renderer::optifine_entity::anim::CemLive {
                            health: e.health,
                            max_health: e.max_health,
                            hurt_time: e.hurt_time,
                            on_ground: e.on_ground,
                            // Eternal: Fresh Animations' player reads these.
                            player: (e.entity_type == EntityKind::Player).then(|| {
                                let moving = e.walk_speed(partial_tick) > 0.02;
                                crate::renderer::optifine_entity::anim::PlayerLive {
                                    age: e.age_in_ticks as f32 + partial_tick,
                                    sprinting: e.is_sprinting,
                                    in_water: e.is_in_water,
                                    jumping: !e.on_ground && e.velocity.y > 0.0,
                                    move_forward: f32::from(u8::from(moving)),
                                    swing: if e.swing_time > 0 {
                                        e.swing_progress(partial_tick)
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
                        } else if game.tab_list.is_spectator(e) {
                            PackShadow::Spectator
                        } else {
                            PackShadow::Entity
                        },
                        light: entity_light(
                            &world_light,
                            e.entity_type,
                            e.eye_position(partial_tick),
                            e.on_fire_flag(),
                            e.dark_ticks,
                        ),
                        skin_parts: e.skin_parts,
                        head_y_rot_deg,
                        head_x_rot_deg: sleeping_head_pitch_deg(is_sleeping, x_rot_deg),
                        body_y_rot_deg: extras.body_y_rot_deg.unwrap_or_else(|| {
                            lerp_angle(e.prev_body_y_rot_deg, e.body_y_rot_deg, partial_tick)
                        }),
                        is_sleeping,
                        sleeping_direction: bed_orientation(game, e.sleeping_pos),
                        sleeping_eye_height: standing_eye_height(e.entity_type, e.is_baby),
                        is_baby: e.is_baby,
                        is_crouching: e.is_crouching,
                        flame: (crate::app::phases::flame::displays_fire(
                            e.entity_type,
                            e.on_fire_flag(),
                        ) && !game.tab_list.is_spectator(e))
                        .then(|| crate::entity::living_entity_dimensions(e)),
                        elytra_rot: e.elytra.rot(partial_tick),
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
                        walk_anim_speed: e.walk_speed(partial_tick),
                        // Eternal: a mannequin draws as a player, with its
                        // profile's skin (`entity::mannequin`).
                        entity_kind: crate::entity::mannequin::render_kind(e.entity_type),
                        player_uuid: e.player_uuid.or_else(|| {
                            e.mannequin.as_ref().map(|mannequin| mannequin.skin_uuid())
                        }),
                        armor: e.armor.clone(),
                        variant_index: extras.variant_index,
                        overlay_tints: extras.overlay_tints,
                        overlay_variants: extras.overlay_variants,
                        is_unhappy: e.unhappy_counter > 0,
                        head_y_offset: extras.head_y_offset,
                        head_x_rot_deg_override: extras.head_x_rot_deg_override,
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
                        flap: extras.flap,
                        flap_speed: extras.flap_speed,
                        is_creepy: e.is_creepy,
                        // `isShaking`: `StriderRenderer` adds `isSuffocating`,
                        // `HoglinRenderer` and `PiglinRenderer` `isConverting`.
                        is_converting: e.is_converting
                            || e.is_suffocating
                            || e.is_zombifying(game.environment.piglins_zombify),
                        main_hand: main_hand_kind(e),
                        writing_book: false,
                        held_items: held_items(e),
                        head_item: worn_head_item(e),
                        fishing_arm: fishers
                            .contains(&entity_id)
                            .then(|| fishing_arm(&held_items(e), true))
                            .flatten(),
                        nose_wobble_speed: extras.nose_wobble_speed,
                        is_sitting: e.is_sitting,
                        is_passenger: passengers.contains(&entity_id),
                        is_sprinting: e.is_sprinting,
                        is_angry: extras.is_angry,
                        tail_angle: extras.tail_angle,
                        head_roll_angle: extras.head_roll_angle,
                        shake_anim: extras.shake_anim,
                        lie_down_amount: extras.lie_down_amount,
                        lie_down_amount_tail: extras.lie_down_amount_tail,
                        relax_state_one_amount: extras.relax_state_one_amount,
                        hop_elapsed_secs: extras.hop_elapsed_secs,
                        base_tint: extras.base_tint.unwrap_or(WHITE_TINT),
                        eat_anim: extras.eat_anim,
                        stand_anim: extras.stand_anim,
                        feeding_anim: extras.feeding_anim,
                        animate_tail: extras.animate_tail,
                        is_in_water: e.is_in_water,
                        tentacle_angle: extras.tentacle_angle,
                        squish: extras.squish,
                        bat_resting: e.bat_resting,
                        bat_elapsed_secs: extras.bat_elapsed_secs,
                        sniffer: extras.sniffer,
                        allay: extras.allay,
                        copper_golem: extras.copper_golem,
                        llama_decor: extras.llama_decor,
                        happy_ghast_harness: extras.happy_ghast_harness,
                        happy_ghast: extras.happy_ghast,
                        saddle: extras.saddle,
                        is_ridden: e.is_vehicle,
                        bee: extras.bee,
                        fox: extras.fox,
                        axolotl: extras.axolotl,
                        panda: extras.panda,
                        armadillo: extras.armadillo,
                        goat: extras.goat,
                        ender_dragon: extras.ender_dragon,
                        wither: extras.wither,
                        parrot: extras.parrot,
                        dolphin_moving: extras.dolphin_moving,
                        turtle: extras.turtle,
                        piglin: extras.piglin,
                        illager: extras.illager,
                        guardian: guardian_anims(e, partial_tick, game, camera_eye),
                        creaking: extras.creaking,
                        warden: extras.warden,
                        arrow_shake: 0.0,
                        crystal_shows_bottom: true,
                        crystal_beam: e.ender_dragon.nearest_crystal.map(|crystal| {
                            crate::app::phases::end_crystal::dragon_beam(
                                *interp_pos,
                                &crystal,
                                &game.non_living_store,
                                partial_tick,
                            )
                        }),
                        armor_stand: extras.armor_stand,
                        golem_attack_ticks: extras.golem_attack_ticks,
                        golem_offer_flower_ticks: extras.golem_offer_flower_ticks,
                        body_transform: extras.body_transform,
                        gui_pose: None,
                        white_overlay_progress: extras.white_overlay_progress,
                        layer_block: layer_block(e, game.block_registry.block_state_table()),
                        age_in_ticks: e.age_in_ticks as f32 + partial_tick,
                        attack_time: e.swing_progress(partial_tick),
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
                    };
                    if e.entity_type == EntityKind::Illusioner && e.is_invisible {
                        let [first, rest @ ..] = crate::app::illusioner::images(
                            &info,
                            e.illusioner.offsets(partial_tick),
                        );
                        images.extend(rest);
                        return first;
                    }
                    info
                }),
        );
        renders.extend(images);
        renders
    };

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
            crate::entity::shadow::of_player(&game.player.attributes, game.player.invisible);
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
            sleeping_eye_height: crate::player::STANDING_EYE_HEIGHT,
            is_passenger: game.riding_vehicle_id.is_some(),
            is_crouching: game.player.crouching && (!game.dead || game.player.death_time > 0),
            elytra_rot: game.player.elytra.rot(partial_tick),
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
            ),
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
                crate::entity::dimensions::EntityDimensions::scalable(size.x as f32, size.y as f32)
            }),
            armor: armor_render_infos(game.player.inventory.armor_slots()),
            has_red_overlay: has_red_overlay(game.player.hurt_time, game.player.death_time),
            death_time: render_death_time(game.player.death_time, partial_tick),
            // Eternal: what Fresh Animations' player reads of the local one.
            cem_live: crate::renderer::optifine_entity::anim::CemLive {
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

    let clock_partial_tick = sky_partial_tick(core);
    let min_y = game.chunk_store.min_y();
    // `ClientLevelData.getHorizonHeight`.
    let horizon = if game.flat { f64::from(min_y) } else { 63.0 };
    let sky = crate::renderer::SkyState {
        partial_tick: clock_partial_tick,
        attributes: game.environment_probe.at(clock_partial_tick),
        skybox: game.environment.skybox,
        void_darkness: crate::renderer::fog::void_darkness(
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
            crate::entity::hitbox_debug::collect(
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
                    let (lo, hi) = crate::renderer::pipelines::entity_renderer::culling_box(info);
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
        let mode =
            crate::renderer::dynamic_lights::DynamicLightMode::from_index(core.menu.dynamic_lights);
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
                    crate::entity::components::Position::new(at.x, at.y, at.z),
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
        if let Some(beam) = info.guardian.beam {
            crate::app::phases::guardian_beam::push_beam(&mut custom_quads, relative, beam);
        }
        if let Some((start, delta)) = info.crystal_beam {
            crate::app::phases::end_crystal::push_beam(
                &mut custom_quads,
                relative + start,
                delta,
                info.age_in_ticks,
                info.light,
            );
        }
    }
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

    // `BlockEntityRenderer.shouldRender` at the default view distance, 64.
    let sign_renders: Vec<SignRenderInfo> = if benchmark_running {
        Vec::new()
    } else {
        let camera = gfx.renderer.camera_render_position();
        let viewer = game
            .spectated()
            .map_or(*game.player.position, |entity| *entity.position);
        game.chunk_store
            .block_entities
            .near(camera, 64.0)
            .filter_map(|(&pos, be)| {
                let texts = be.sign.as_deref()?;
                let center = pos.center();
                if center.distance_squared(camera) >= 64.0 * 64.0 {
                    return None;
                }
                let block = game.sign_block_at(pos)?;
                // `AbstractSignRenderer.isOutlineVisible`.
                // TODO: also while scoping through a spyglass in first person.
                let outline_visible = center.distance_squared(viewer) < 16.0 * 16.0;
                Some(SignRenderInfo {
                    pos,
                    block,
                    light: block_lighter::light_coords(&world_light, [pos.x, pos.y, pos.z]),
                    faces: [&texts.front, &texts.back]
                        .map(|text| SignFace::new(text, outline_visible)),
                })
            })
            .collect()
    };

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
            &crate::world::block_entity_render::FrameInput {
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
        for (pos, be) in game.chunk_store.block_entities.near(eye, 256.0) {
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
            if !crate::world::block_entity::is_block_entity_block(block.id()) {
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
                        !crate::renderer::cull_options::beam()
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
                    crate::renderer::chunk::mesher::should_render_face(block, neighbour, direction)
                },
            );
        }
    }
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
            gfx.renderer.camera_render_position(),
            sky.rain(),
            // Eternal: More Culling's weather columns behind terrain.
            &|lo, hi| {
                game.chunk_occlusion_enabled
                    && crate::renderer::cull_options::weather()
                    && gfx.renderer.box_occluded(
                        lo - glam::DVec3::ONE,
                        hi + glam::DVec3::ONE,
                        game.chunk_store.min_y() >> 4,
                    )
            },
        )
    };

    if game.deterministic {
        game.particle_store.clear();
    }
    // Benchmarks and deterministic tests draw neither particles nor clouds.
    let no_ambience = benchmark_running || game.deterministic;
    let particle_quads = if no_ambience {
        Vec::new()
    } else {
        crate::particle_probe::time(crate::particle_probe::Phase::Extract, || {
            // Eternal: out-of-view particles build no quad.
            let anchor = gfx.renderer.camera_anchor();
            // Widened a little: view bobbing and hurt tilt turn the picture
            // after the frustum is cut.
            let planes = gfx.renderer.frustum_planes_dilated(0.12);
            let cull = crate::particle::ViewCull {
                planes: &planes,
                eye: (gfx.renderer.camera_render_position() - anchor).as_vec3(),
            };
            game.particle_store
                .extract(partial_tick, anchor, &world_light, Some(&cull))
        })
    };

    crate::particle_probe::frame(particle_quads.len());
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
            Some(crate::player::interaction::HitResult::Entity(e)) => Some(e.entity_id),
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
            // `ArmorStandRenderer.shouldShowName`: exactly when its name is
            // set to show, with no crosshair, invisibility or team rule.
            let stand = entity.entity_type == EntityKind::ArmorStand;
            // `getDisplayName`: a player's account name, or a mob's custom
            // name when it shows it or is under the crosshair.
            let custom = match entity.player_uuid {
                Some(_) => None,
                None => match &entity.custom_name_spans {
                    Some(custom)
                        if entity.custom_name_visible || !stand && target == Some(entity_id) =>
                    {
                        Some(&custom[..])
                    }
                    _ => continue,
                },
            };
            let name = entity.scoreboard_name(&game.tab_list);
            let spans = game.scoreboard.line(&name, custom);
            if !stand {
                let visible = !entity.is_invisible
                    || spectating
                    || game.scoreboard.sees_friendly_invisible(&viewer, &name);
                let shown = game
                    .scoreboard
                    .name_tag_shown(&viewer, &name, visible)
                    .unwrap_or(!game.hide_gui && visible);
                if !shown {
                    continue;
                }
            }
            let position = entity
                .prev_position
                .lerp(entity.position, partial_tick as f64)
                + entity_extras(
                    entity_id,
                    entity,
                    partial_tick,
                    game.sky_state.game_time as i64,
                    game.recipe_book.item_tags(),
                )
                    .render_offset
                // `submitNameTag` lifts the tag half a block over its anchor.
                + glam::DVec3::Y * (f64::from(entity.name_tag_height()) + 0.5);
            let light = entity_light(
                &world_light,
                entity.entity_type,
                entity.eye_position(partial_tick),
                entity.on_fire_flag(),
                entity.dark_ticks,
            );
            // Eternal: a mannequin's description under its name.
            let below = crate::entity::mannequin::below_name(entity, dist_sq);
            let lift = if below.is_some() {
                crate::entity::mannequin::DESCRIPTION_LIFT
            } else {
                0.0
            };
            for (position, spans) in below
                .map(|below| (*position, below))
                .into_iter()
                .chain([(*position + glam::DVec3::Y * lift, spans)])
            {
                list.push(crate::renderer::pipelines::nameplate::NameplateRenderInfo {
                    position,
                    spans,
                    discrete: entity.is_crouching,
                    light,
                });
            }
        }
        list
    };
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
            let states = Arc::new(crate::shaderpack::block_ids::PackBlockIds::new(
                ids,
                game.block_registry.block_state_table(),
                game.block_registry.tags(),
                up_shade,
            ));
            gfx.renderer.set_pack_block_states(states);
        }
    }
    gfx.renderer.set_skin_parts(game.player.skin_parts);
    {
        let r = &gfx.renderer;
        eternal_gui::frame::finish(
            &mut elements,
            &eternal_gui::Metrics {
                gs,
                screen_w: sw,
                screen_h: sh,
                font_size: crate::ui::common::FONT_SIZE,
                line_height: crate::ui::common::LINE_HEIGHT as f32,
                text_width: &|t, s| r.menu_text_width(t, s),
            },
        );
    }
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
        &item_renders,
        crate::renderer::BlockEntityList {
            items: game.block_entity_renders.renders(),
            camera_len: game.block_entity_renders.camera_len(),
        },
        &particle_quads,
        &nameplate_renders,
        &sign_renders,
        &weather_columns,
        &game.world_border.render_state(sky_partial_tick(core)),
        if no_ambience {
            crate::renderer::CloudMode::Off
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
            crate::ui::mount::portrait_preview(
                &entity_renders,
                mount.entity_type,
                *mount.position,
                portrait,
                scale,
            )
        }),
        game.player.eyes_in_water,
    ) {
        tracing::error!("Render error: {e}");
    }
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
        send_bundle_selection(&connection.packet_tx, slot, crate::ui::bundle::NO_SELECTION);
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
        PauseAction::ToggleLan => crate::online::request_lan_toggle(),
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
