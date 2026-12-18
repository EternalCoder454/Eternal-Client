//! Game ticks: the held-item tooltip, plugin screens and running the ticks due.

#[allow(unused_imports)]
use super::*;

/// Vanilla `Hud.tick`: the held-item tooltip timer resets to 40 when the
/// selected item's type or hover name changes, clears when the slot empties,
/// and otherwise counts down.
pub(super) fn tick_tool_highlight(core: &AppCore, game: &mut GameState) {
    use pomme_item::ItemStack;
    let selected = game
        .player
        .inventory
        .hotbar_slots()
        .get(core.input.selected_slot() as usize)
        .cloned()
        .unwrap_or(ItemStack::Empty);
    match (&selected, &game.last_tool_highlight) {
        (ItemStack::Empty, _) => game.tool_highlight_timer = 0,
        (ItemStack::Present(new), ItemStack::Present(old))
            if new.kind == old.kind
                && eternal_client_core::ui::common::item_display_name(new)
                    == eternal_client_core::ui::common::item_display_name(old) =>
        {
            game.tool_highlight_timer = game.tool_highlight_timer.saturating_sub(1);
        }
        _ => game.tool_highlight_timer = 40,
    }
    game.last_tool_highlight = selected;
}

/// Vanilla `DeltaTracker.Timer.advanceGameTime` and `runTick`'s
/// `min(10, ticksToDo)`: every whole tick owed leaves the accumulator and at
/// most ten run.
/// The screen as plugins see it, in GUI pixels.
pub(super) fn plugin_screen(core: &AppCore, gfx: &Gfx) -> eternal_plugin_api::ScreenInfo {
    let (sw, sh) = (
        gfx.renderer.screen_width() as f32,
        gfx.renderer.screen_height() as f32,
    );
    let gs = core.menu.gui_scale(sw, sh);
    eternal_plugin_api::ScreenInfo {
        width: sw / gs,
        height: sh / gs,
        gui_scale: gs,
        fps: gfx.fps_counter.display_fps(),
    }
}

/// Shows and sends the chat lines plugins queued.
pub(super) fn flush_plugin_outbox(
    core: &mut AppCore,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    if core.plugins.is_empty() {
        return;
    }
    let out = core.plugins.take_outbox();
    for line in out.show {
        game.chat
            .push_message(vec![eternal_text::text_span::TextSpan::new(line, [1.0; 4])]);
    }
    for line in out.send {
        match game.chat.plugin_line(&line) {
            Some(line) => core.send_chat_message(connection, line),
            None => tracing::debug!("A plugin's chat line wasn't sendable: {line:?}"),
        }
    }
}

pub(crate) fn ticks_to_run(accumulator: &mut f32) -> u32 {
    let mut owed = 0;
    while *accumulator >= TICK_RATE {
        *accumulator -= TICK_RATE;
        owed += 1;
    }
    owed.min(10)
}

/// Runs a frame's client ticks, between vanilla `Minecraft.runTick`'s packet
/// processing and its `level.update()`.
pub(super) fn run_ticks(
    core: &mut AppCore,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    ticks: u32,
) {
    // Vanilla `Minecraft.runTick` ticks textures once per frame that runs any
    // ticks, before them.
    // TODO: vanilla also skips this while singleplayer is paused and under
    // `/tick freeze` (`isLevelRunningNormally`); pomme tracks neither yet.
    if ticks == 0 {
        return;
    }
    let started = eternal_core::slow_frames::start();
    if game.deterministic {
        gfx.renderer.hold_texture_animations();
    } else {
        gfx.renderer.tick_texture_animations();
    }
    // Eternal: the slow-frame log's parts of the ticks.
    eternal_core::slow_frames::add_since("ticks/texture_animations", started);
    for _ in 0..ticks {
        game.tick_count = game.tick_count.wrapping_add(1);
        game.server.tick(game.tick_count); // Eternal
        // `Minecraft.tick`: first, unless a singleplayer game is paused.
        if !(game.singleplayer && game.paused) {
            game.tick_rate.tick();
        }
        if !game.deterministic {
            game.block_light_flicker = tick_block_light_flicker(game.block_light_flicker);
        }
        tick_screen_effects(game);
        // Vanilla `Minecraft.tick` order: `gameMode.tick` drives the connection
        // tick (and so the level load tracker) before the level's entities,
        // i.e. before the local player moves or sends anything.
        AppCore::tick_level_load(gfx.renderer.camera_render_position(), connection, game);
        // Vanilla Gui.tick falls back from dead health alone when no screen is
        // open, so death UI/auto-respawn must not depend on PlayerCombatKill.
        let has_screen = game.full_screen_open()
            || game.paused
            || game.options_from_game
            || game.gui_open()
            || game.chat.is_open();
        if game.dead && !has_screen {
            match crate::app::core::death_route(game.show_death_screen) {
                crate::app::core::DeathRoute::ShowDeathScreen => {
                    core.open_death_screen(connection, &gfx.window, game, None);
                }
                crate::app::core::DeathRoute::Respawn => core.send_respawn(connection, game),
            }
        }
        let local_player_was_removed = game.dead && game.player.death_animation_finished();
        let started = eternal_core::slow_frames::start();
        core.tick_physics(&mut gfx.renderer, connection, game);
        eternal_core::slow_frames::add_since("ticks/physics_entities", started);
        // `LocalPlayer.tick` returns before `super.tick()` until the client has
        // loaded, so the player's own baseTick state waits with it.
        if game.client_loaded && !local_player_was_removed {
            // LivingEntity.baseTick hurt/effects and Player.tick sleep state
            // still run on the tick-20 removal tick, then stop with future
            // entity ticks.
            game.player.tick_hurt();
            game.player.effects.tick();
            game.player.tick_sleep();
        }
        let started = eternal_core::slow_frames::start();
        game.item_entity_store
            .tick(&game.chunk_store, game.block_registry.block_state_table());
        game.drop_non_living_rider_motion();
        let discarded = tick_non_living(game, core.user.uuid);
        core.remove_entities(&mut gfx.renderer, game, &discarded);
        game.position_non_living_riders();
        eternal_core::slow_frames::add_since("ticks/items_non_living", started);
        let camera_pos = gfx.renderer.camera_render_position();
        // `PrimedTnt.tick`'s `SMOKE`, added during `tickEntities`.
        for pos in game.non_living_store.take_smoke() {
            game.particle_store.add_server_particle(
                ServerParticleKind::Smoke,
                false,
                pos,
                glam::DVec3::ZERO,
                camera_pos,
            );
        }
        for pos in game.non_living_store.take_large_smoke() {
            game.particle_store.add_server_particle(
                ServerParticleKind::LargeSmoke,
                false,
                pos,
                glam::DVec3::ZERO,
                camera_pos,
            );
        }
        // `ShulkerBullet.tick`'s `END_ROD`.
        for pos in game.non_living_store.take_end_rod() {
            game.particle_store.add_server_particle(
                ServerParticleKind::EndRod,
                false,
                pos,
                glam::DVec3::ZERO,
                camera_pos,
            );
        }
        // `ClientLevel.tick`'s explosion tracker, after the entities.
        game.particle_store.tick_explosions(
            &game.chunk_store,
            game.block_registry.block_state_table(),
            camera_pos,
        );
        if !game.deterministic {
            // Eternal: fire, torches, lava and flowing water make their
            // sounds and particles.
            let effects = game.level_runtime.animate_tick(
                &game.block_registry,
                &game.chunk_store,
                *game.player.position,
            );
            for effect in effects {
                effect.apply(&core.audio, &mut game.particle_store, camera_pos);
            }
        }
        // Eternal: the local player's water entries throw splash and bubble
        // particles (`Entity.doWaterSplashEffect`).
        for velocity in std::mem::take(&mut game.player.movement_sounds.splashes) {
            if game.deterministic {
                continue;
            }
            let at = *game.player.position;
            let surface = at.y + game.player.fluid_height;
            for (bubble, pos, vel) in
                eternal_game::particle::water_entry_particles(at.x, at.z, surface, 0.6, velocity)
            {
                let kind = if bubble {
                    ServerParticleKind::Bubble
                } else {
                    ServerParticleKind::Splash
                };
                game.particle_store
                    .add_server_particle(kind, false, pos, vel, camera_pos);
            }
        }
        // `Entity.doWaterSplashEffect` for the other entities touching
        // water this tick; their sound comes from the server.
        for (at, width, movement) in std::mem::take(&mut game.entity_store.splashes) {
            if game.deterministic {
                continue;
            }
            let surface = at.y.floor() + 1.0;
            for (bubble, pos, vel) in
                eternal_game::particle::water_entry_particles(at.x, at.z, surface, width, movement)
            {
                let kind = if bubble {
                    ServerParticleKind::Bubble
                } else {
                    ServerParticleKind::Splash
                };
                game.particle_store
                    .add_server_particle(kind, false, pos, vel, camera_pos);
            }
        }
        let started = eternal_core::slow_frames::start();
        eternal_render::particle_probe::time(eternal_render::particle_probe::Phase::Tick, || {
            game.particle_store
                .tick(&game.chunk_store, game.block_registry.block_state_table())
        });
        eternal_core::slow_frames::add_since("ticks/particles", started);
        let started = eternal_core::slow_frames::start();
        game.block_entity_anim.tick();
        game.chunk_store.block_entities.tick_client();
        tick_spawners(game, gfx.renderer.camera_render_position());
        // Eternal: skulls, bells, books and conduits.
        let players = spawner_players(game);
        let nautilus = eternal_game::world::block_entity_client::tick(
            &mut game.chunk_store,
            &game.block_registry,
            &players,
            game.sky_state.game_time as i64,
            &|id| conduit_target(&game.entity_store, id),
        );
        let camera = gfx.renderer.camera_render_position();
        if !game.deterministic {
            for (kind, pos, vel) in eternal_game::world::block_entity_client::campfire_particles(
                &game.chunk_store,
                &game.block_registry,
            ) {
                game.particle_store
                    .add_server_particle(kind, false, pos, vel, camera);
            }
        }
        for (pos, offset) in nautilus {
            game.particle_store.add_server_particle(
                ServerParticleKind::Nautilus,
                false,
                pos,
                offset,
                camera,
            );
        }
        eternal_core::slow_frames::add_since("ticks/block_entities", started);
        crate::app::core::tick_moving_pistons(game);
        crate::app::core::play_movement_sounds(&core.audio, game);
        core.audio.tick_in_game();
        crate::app::core::tick_elytra_winds(&core.audio, game);
        crate::app::core::tick_minecart_sounds(&core.audio, game);
        game.title.tick();
        tick_tool_highlight(core, game);
        // LocalPlayer.handlePortalTransitionEffect belongs to aiStep, which is
        // skipped once tickDeath removes the player at exactly death tick 20.
        let local_player_ai_step_ran = !game.dead || !game.player.death_animation_finished();
        let inside_portal = game
            .player
            .is_inside_nether_portal(&game.chunk_store, game.block_registry.block_state_table());
        if local_player_ai_step_ran && game.player.tick_portal_effect(inside_portal) {
            // Vanilla forLocalAmbience: AMBIENT category at the listener,
            // volume 0.25, pitch 0.8..1.2.
            core.audio.play_world_sound(
                &SoundRef::event("block.portal.trigger"),
                CATEGORY_AMBIENT,
                game.player.position,
                0.25,
                fastrand::f32() * 0.4 + 0.8,
                fastrand::u64(..),
            );
        }
        // Vanilla Hud.updateVignetteBrightness: 1%-per-tick smoothing toward
        // the darkness of the eye block's light level; the harness's
        // deterministic step sets it outright, so shots don't depend on time
        // in game.
        let target = (1.0 - eye_lightmap_brightness(game)).clamp(0.0, 1.0);
        let rate = if game.deterministic { 1.0 } else { 0.01 };
        game.vignette_brightness += (target - game.vignette_brightness) * rate;
        // Vanilla `Hud.tickAutosaveIndicator`.
        game.last_saving_indicator_value = game.saving_indicator_value;
        let target = if gfx.renderer.screenshot_saving() {
            1.0
        } else {
            0.0
        };
        game.saving_indicator_value = game.saving_indicator_value.lerp(target, 0.2);
        if let Some(c) = &mut game.open_container
            && let Some(state) = &mut c.enchant
        {
            state.tick(&c.slots, &c.data);
            // Vanilla `EnchantmentScreen.containerTick` keeps the XP bar
            // prioritized while the screen is open.
            game.xp_display_start_tick = game.tick_count as i64;
        }
        if let Some(c) = &mut game.open_container
            && let Some(state) = &mut c.smithing
        {
            state.tick(&c.slots);
        }
        // Eternal: none while the server reconfigures (vanilla has no level
        // then, so `Minecraft.tick` sends none).
        if !game.configuring {
            AppCore::send_client_tick_end(connection);
        }
        if !core.plugins.is_empty() {
            let mut env = eternal_client_core::plugins::Env {
                player: Some(crate::app::plugin_hooks::player_info(game)),
                screen: plugin_screen(core, gfx),
                input: Some(&core.input),
                ..Default::default()
            };
            core.plugins
                .dispatch(eternal_plugin_api::event::TICK, "", &mut env);
        }
        core.zoom.tick();
    }
    gfx.renderer.tick_lightmap(lightmap_info(
        game,
        core.menu.brightness,
        sky_partial_tick(core),
    ));
}
