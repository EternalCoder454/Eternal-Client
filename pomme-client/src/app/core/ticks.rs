//! The tick: level load, physics, remote entities, the local player and its
//! packets.

#[allow(unused_imports)]
use super::*;

impl AppCore {
    /// Vanilla `ClientPacketListener.tick`'s level-load half: advance the
    /// tracker, and the first tick the level is ready send `player_loaded`
    /// (`notifyPlayerLoaded`) and drop the tracker. Runs at the start of every
    /// client tick, in the loading phase as well as in game, so a respawn or a
    /// dimension change waits and reports again.
    pub fn tick_level_load(
        camera: glam::DVec3,
        connection: &ConnectionHandle,
        game: &mut GameState,
    ) {
        // Taken for the tick so the readiness inputs can borrow `game`; put
        // back below unless the level is ready, which is vanilla clearing
        // `levelLoadTracker`.
        let Some(mut tracker) = game.level_load.take() else {
            return;
        };
        let now = Instant::now();

        let min_y = game.chunk_store.min_y();
        let max_y = min_y + game.chunk_store.height() as i32 - 1;
        let outside_build_height = |y: i32| y < min_y || y > max_y;
        // Vanilla reads `gameRenderer.mainCamera().blockPosition()`.
        let camera_block = camera.floor().as_ivec3();

        tracker.tick_client_load(
            now,
            &ReadyInputs {
                // 26.3's `isLevelReady` checks only the camera's height.
                player_outside_build_height: eternal_core::version::session_protocol() < 777
                    && outside_build_height(game.player.position.y.floor() as i32),
                camera_outside_build_height: outside_build_height(camera_block.y),
                spectator: eternal_game::player::is_spectator(game.player.game_mode),
                alive: !game.dead,
                // Until the server's first position the camera sits at the
                // origin, whose section says nothing about where we spawn.
                player_section_ready: game.position_set && game.camera_section_ready(camera_block),
            },
        );

        if !tracker.is_level_ready(now) {
            game.level_load = Some(tracker);
            return;
        }

        game.client_loaded = true;
        connection.packet_tx.send(GamePacket::PlayerLoaded);
    }

    pub fn send_pong(connection: &ConnectionHandle, id: u32) {
        connection
            .packet_tx
            .send(GamePacket::Pong { id: id as i32 });
    }

    /// Marks the end of the client tick (1.21.2+). Must be the last packet of
    /// the tick: servers and anti-cheat batch our movement between these to
    /// tick-align it, so omitting it makes them reject/rubber-band movement.
    /// Vanilla `Minecraft.tick` sends it for every tick a level exists,
    /// including the ones spent on the loading screen.
    pub fn send_client_tick_end(connection: &ConnectionHandle) {
        connection.packet_tx.send(GamePacket::ClientTickEnd);
    }

    pub fn tick_physics(
        &mut self,
        renderer: &mut Renderer,
        connection: &ConnectionHandle,
        game: &mut GameState,
    ) {
        // `handleLogin` adds the local player before any remote entity, so
        // `ClientLevel.tickEntities` ticks it first and pushes land in next
        // tick's travel.
        // TODO: a same-dimension `handleRespawn` re-adds it after them.
        // A passenger ticks after its vehicle, so the player waits for the
        // remote entities when riding one it doesn't move itself.
        game.rider_yaw_turn = 0.0;
        if game.riding_vehicle_id.is_some() && game.steered_boat().is_none() {
            self.tick_remote_entities(game);
            self.tick_local_player(renderer, connection, game);
        } else {
            self.tick_local_player(renderer, connection, game);
            self.tick_remote_entities(game);
        }
        game.position_remote_riders();
        crate::app::sniffer::tick(&mut self.audio, game, renderer.camera_render_position());
        crate::app::ender_dragon::tick(&self.audio, game);
        crate::app::illusioner::tick(&self.audio, game);
        crate::app::phantom::tick(&self.audio, game);
        crate::app::guardian::tick(&self.audio, game);
        crate::app::warden::tick(&self.audio, game);
        crate::app::copper_golem::tick(&self.audio, game);
        panda_eating_particles(game, renderer.camera_render_position());
    }

    /// The creaking's and warden's entity `event`, and the sound the creaking
    /// then makes (`Creaking.makeSound`).
    pub(super) fn mob_event(&self, game: &mut GameState, id: i32, event: i8) {
        game.non_living_store.handle_event(id, event);
        let silent = game.silent_entities.contains(&id);
        if let Some((sound, pos)) = game.entity_store.mob_event(id, event, silent) {
            self.audio.play_world_sound(
                &eternal_audio::SoundRef::event(sound),
                eternal_audio::CATEGORY_HOSTILE,
                pos,
                1.0,
                eternal_game::entity::voice_pitch(false),
                fastrand::u64(..),
            );
        }
    }

    /// `LivingEntity.pushEntities` from every remote living entity's tick,
    /// filtered by `EntitySelector.pushableBy` with the local player as target.
    pub(super) fn tick_remote_entities(&self, game: &mut GameState) {
        let push_box = local_push_box(game);
        let local_name = self.user.username.as_str();
        let vehicle = game.riding_vehicle_id;
        let (scoreboard, tab_list) = (&game.scoreboard, &game.tab_list);
        let pusher_allowed = |id: i32, entity: &eternal_game::entity::LivingEntity| {
            // `isPassengerOfSameVehicle`. TODO: co-passengers.
            if Some(id) == vehicle {
                return false;
            }
            // `Player.tick` sets `noPhysics` for spectators, so `Entity.push`
            // returns before any impulse.
            let spectator = entity
                .player_uuid
                .and_then(|uuid| tab_list.players.get(&uuid))
                .is_some_and(|info| eternal_game::player::is_spectator(info.game_mode));
            !spectator && scoreboard.pushable_by(&entity.scoreboard_name(tab_list), local_name)
        };
        // Vanilla `Level.isThundering`.
        game.entity_store.thundering =
            game.environment.has_weather && f64::from(game.sky_state.thunder()) > 0.9;
        *game.player.velocity += game.entity_store.tick_living(
            &game.chunk_store,
            game.block_registry.block_state_table(),
            game.player.position,
            push_box,
            pusher_allowed,
            game.server_simulation_distance,
            game.controlled_vehicle_id,
        );
        let (me, my_eye) = (game.player.entity_id, *game.player.eye_pos());
        let (positions, kinds) = (&game.entity_positions, &game.entity_kinds);
        game.entity_store.tick_wither_heads(|id| {
            if id == me {
                return Some(my_eye);
            }
            // TODO: kinds outside the living store have only their last
            // server position, not the interpolated one vanilla aims at.
            let eye_height =
                eternal_game::entity::dimensions::EntityDimensions::eye_height(*kinds.get(&id)?);
            Some(**positions.get(&id)? + glam::DVec3::Y * f64::from(eye_height))
        });
    }

    /// Vanilla `GameRenderer.tickFov`'s target.
    pub(super) fn update_fov_modifier(
        renderer: &mut Renderer,
        player: &LocalPlayer,
        interaction: &eternal_game::player::interaction::InteractionState,
        effect_scale: f32,
    ) {
        // Eternal: `getFieldOfViewModifier` returns 0.1 while scoping in
        // first person.
        if interaction.is_scoping() && renderer.is_first_person() {
            renderer.update_fov_mod(0.1);
            return;
        }
        renderer.update_fov_mod(compute_fov_modifier(
            player,
            interaction.bow_draw_ticks(),
            effect_scale,
        ));
    }

    pub(super) fn tick_local_player(
        &mut self,
        renderer: &mut Renderer,
        connection: &ConnectionHandle,
        game: &mut GameState,
    ) {
        if game.death_screen_open {
            if game.death_confirm {
                game.death_confirm_ticks = game.death_confirm_ticks.saturating_add(1);
            } else {
                game.death_screen_ticks = game.death_screen_ticks.saturating_add(1);
            }
        }

        // Vanilla ticks the camera FOV interpolation even while dead.
        renderer.set_base_fov(self.menu.fov as f32);
        let fov_effect_scale = self.menu.fov_effect();
        // A live player's follows its use actions: `handleKeybinds` runs
        // first and can end a draw.
        if !game.client_loaded || game.dead {
            Self::update_fov_modifier(renderer, &game.player, &game.interaction, fov_effect_scale);
        }
        // TODO: lava camera fluid (no eyes_in_lava).
        renderer.set_fluid_fov_factor(if game.player.eyes_in_water {
            1.0_f32.lerp(0.857_142_87, fov_effect_scale)
        } else {
            1.0
        });

        // Vanilla `LocalPlayer.tick` returns immediately until the client has
        // loaded: no physics, no interaction, and no input, sprint or movement
        // packets while the level is still coming in.
        if !game.client_loaded {
            self.input.clear_click_counts();
            self.input.clear_just_pressed_actions();
            return;
        }

        // LocalPlayer.tickDeath removes the client player at tick 20; from then
        // on ClientLevel.tickEntities skips it entirely.
        if game.dead && game.player.death_animation_finished() {
            self.input.clear_click_counts();
            return;
        }

        // Vanilla ClientLevel snapshots old entity transform before every tick,
        // including dead-player ticks up through the removal tick.
        game.player.snapshot_render_state();
        if game.dead {
            game.player.tick_death();
            let removed_this_tick = game.player.death_animation_finished();
            let hand_stacks = game
                .player
                .inventory
                .hand_stacks(self.input.selected_slot())
                .map(Option::<&_>::cloned);
            game.interaction.tick_using_item(
                hand_stacks.each_ref().map(Option::as_ref),
                &connection.packet_tx,
                &self.audio,
                game.player.position.into(),
                game.player.eye_pos().into(),
                game.player.look_dir,
                &mut eternal_game::player::interaction::BreakEffects {
                    particles: &mut game.particle_store,
                    registry: game.block_registry.render_view(),
                    biome_climate: &game.biome_climate,
                },
            );

            // LocalPlayer.tickDeath marks the player removed at exactly tick
            // 20. LivingEntity.tick then skips aiStep for that removal tick,
            // while LocalPlayer.tick still executes its post-super player state
            // and input/position packet tail once.
            if !removed_this_tick {
                let extra_boxes = game.collidable_player_boxes();
                movement::tick_dead(
                    &mut game.player,
                    eternal_game::physics::collision::CollisionWorld::with_block_entities(
                        &game.chunk_store,
                        game.block_registry.block_state_table(),
                        &game.block_entity_anim,
                    )
                    .with_extra_boxes(&extra_boxes),
                    game.block_registry.tags(),
                    game.riding_vehicle_id.is_some(),
                );
                eternal_game::entity::stop_walk_animation(
                    &mut game.player_walk_pos,
                    &mut game.player_walk_speed,
                    &mut game.player_prev_walk_speed,
                );
                let dx = game.player.position.x - game.player.prev_position.x;
                let dz = game.player.position.z - game.player.prev_position.z;
                game.player.tick_bob(dx, dz, true);
                game.player
                    .tick_body_rotation(dx, dz, game.interaction.arm_swinging());
            }
            game.interaction
                .tick_dead_player_state(hand_stacks[0].as_ref(), !removed_this_tick);

            let neutral = InputState::released();
            // Nothing ticks the jump an obstacle started, so it ends here.
            game.player.auto_jump_time = 0;
            game.player.auto_jumping = false;
            Self::send_abilities_packet(connection, game);
            Self::send_input_packet(&neutral, connection, game);
            self.send_sprint_command(connection, game);
            self.send_position_packet(connection, game);

            // Q/F presses queued while dead must not fire on respawn.
            self.input.clear_click_counts();
            return;
        }

        // Open menus only release the keys; the simulation keeps ticking. The
        // chunk-load benchmark also freezes the player so every run measures
        // the same fixed origin.
        let input_live = game.input_live() && game.chunk_load_bench.is_none();

        // Vanilla Minecraft.handleKeybinds: the spectator-effect toggle,
        // offhand-swap then drop consume the queued key presses each tick;
        // spectators consume the last two without acting.
        if input_live {
            let spectator = game.player.game_mode == 3;
            while self
                .input
                .consume_click(Action::ToggleSpectatorShaderEffects)
            {
                game.spectator_effect_active = !game.spectator_effect_active;
            }
            while self.input.consume_click(Action::SwapOffhand) {
                if !spectator {
                    eternal_game::player::interaction::send_swap_offhand(&connection.packet_tx);
                }
            }
            while self.input.consume_click(Action::DropItem) {
                let whole_stack = self.input.ctrl_held();
                // Eternal: a locked hotbar slot doesn't drop.
                let locked =
                    !eternal_client_core::ui::item_extras::may_drop(self.input.selected_slot());
                if !spectator && !locked {
                    // Vanilla `LocalPlayer.drop` always sends the action
                    // packet; only the swing is gated on something actually
                    // dropping.
                    eternal_game::player::interaction::send_drop(
                        &connection.packet_tx,
                        whole_stack,
                    );
                    if game
                        .player
                        .inventory
                        .remove_from_selected(self.input.selected_slot(), whole_stack)
                    {
                        eternal_game::player::interaction::send_use_swing(
                            &connection.packet_tx,
                            pomme_protocol::serverbound::InteractionHand::MainHand,
                        );
                    }
                }
            }
            for slot in self.input.take_spectator_slot_presses() {
                if spectator {
                    game.spectator.on_hotbar_selected(
                        slot,
                        &game.tab_list,
                        &game.scoreboard,
                        &connection.packet_tx,
                    );
                }
            }
            while self.input.consume_click(Action::SpectatorHotbar) {
                if spectator {
                    game.spectator.on_hotbar_action_key(
                        &game.tab_list,
                        &game.scoreboard,
                        &connection.packet_tx,
                    );
                }
            }
        }
        let clicks = if input_live {
            eternal_game::player::interaction::Clicks {
                attack: self.input.take_clicks(Action::Destroy),
                use_item: self.input.take_clicks(Action::Use),
                pick: self.input.take_clicks(Action::PickBlock),
            }
        } else {
            Default::default()
        };
        // A press queued while a menu or chat was open must not fire later.
        self.input.clear_click_counts();

        // A screen takes the keys, not the hotbar selection: a neutral input
        // on slot 0 would tell the server the held item changed.
        let mut neutral = InputState::released();
        neutral.set_selected_slot(self.input.selected_slot());
        // Eternal: InvMove keeps the movement keys in inventory screens.
        if !input_live
            && let Some(moving) = crate::app::input::inv_move::input_for_screen(&self.input, game)
        {
            neutral = moving;
        }
        let input = if input_live { &self.input } else { &neutral };

        // Vanilla LocalPlayer.aiStep ride-jump charge. `was_jump_pressed`
        // still holds last tick's key here (movement::tick overwrites it
        // below), matching vanilla's wasJumping sampled before input.tick().
        // Equine jump cooldown is always 0, so the cooldown gate collapses
        // into the vehicle check.
        let jump_held = input.performing_action(Action::Jump);
        if game.riding_jumpable_vehicle() {
            let p = &mut game.player;
            if p.jump_riding_ticks < 0 {
                p.jump_riding_ticks += 1;
                if p.jump_riding_ticks == 0 {
                    p.jump_riding_scale = 0.0;
                }
            }
            if p.was_jump_pressed && !jump_held {
                p.jump_riding_ticks = -10;
                // Vanilla also calls vehicle.onPlayerJump() for client horse
                // physics; pomme has no vehicle physics, the server moves us.
                connection.packet_tx.send(GamePacket::PlayerCommand {
                    entity: p.entity_id,
                    action: PlayerCommand::StartRidingJump,
                    data: (p.jump_riding_scale * 100.0).floor() as i32,
                });
            } else if !p.was_jump_pressed && jump_held {
                p.jump_riding_ticks = 0;
                p.jump_riding_scale = 0.0;
            } else if p.was_jump_pressed {
                p.jump_riding_ticks += 1;
                p.jump_riding_scale = if p.jump_riding_ticks < 10 {
                    p.jump_riding_ticks as f32 * 0.1
                } else {
                    0.8 + 2.0 / (p.jump_riding_ticks - 9) as f32 * 0.1
                };
            }
        } else {
            // Vanilla keeps jumpRidingTicks; only the scale resets.
            game.player.jump_riding_scale = 0.0;
        }

        let camera_look = renderer.camera_look_dir();
        game.player.look_dir = if game.player.is_sleeping() {
            // `LivingEntity.tick` forces xRot to 0 while sleeping.
            LookDirection::new(camera_look.y_rot_deg(), 0.0)
        } else {
            camera_look
        };

        // Vanilla `Minecraft.tick`: pick and keybinds run before the entity
        // tick, so interaction packets precede the movement packet.
        let hand_stacks = game
            .player
            .inventory
            .hand_stacks(input.selected_slot())
            .map(Option::<&_>::cloned);
        let hand_stacks = hand_stacks.each_ref().map(Option::as_ref);
        let held_stack = hand_stacks[0];
        let creative = eternal_game::player::is_creative(game.player.game_mode);
        let held_item = held_stack
            .as_ref()
            .map(|data| eternal_game::player::inventory::item_resource_name(data.kind));
        let vehicle_of = game.every_rider_vehicle();
        let player_root = root_vehicle(&vehicle_of, game.player.entity_id);
        game.interaction.update_target(
            &game.block_registry,
            game.player.eye_pos(),
            game.player.look_dir,
            &game.chunk_store,
            &game.entity_store,
            &game.non_living_store,
            &|e| game.tab_list.is_spectator(e),
            &|id| root_vehicle(&vehicle_of, id) == player_root,
            &game.player.attributes,
            creative,
            held_item.as_deref(),
        );
        let legacy_mining = eternal_game::tool::legacy_mining(
            held_stack,
            game.player
                .inventory
                .armor_slots()
                .iter()
                .filter_map(|stack| stack.as_present()),
            game.block_registry.protocol(),
        );
        // Only a bow searches for ammo.
        let arrows = hand_stacks
            .iter()
            .flatten()
            .any(|s| s.kind == pomme_registry::builtin::ItemKind::Bow)
            && game
                .player
                .inventory
                .has_arrows(game.recipe_book.item_tags());
        let hands = hand_stacks.map(|stack| eternal_game::player::interaction::HandItem {
            stack,
            projectile: arrows,
            place_block: stack.and_then(|s| {
                game.block_registry.placeable_block_for_item(
                    &eternal_game::player::inventory::item_resource_name(s.kind),
                )
            }),
            // Eternal: see `HandItem::block_item`.
            block_item: stack.and_then(|s| {
                let name = eternal_game::player::inventory::item_resource_name(s.kind);
                (name != "air")
                    .then(|| {
                        game.block_registry
                            .block_state_table()
                            .first_state_of(&name)
                    })
                    .flatten()
            }),
            worn: worn_for(
                stack,
                &game.player.inventory,
                input.selected_slot(),
                creative,
                &game.registries,
            ),
        });
        let player_aabb = game.player.bounding_box();
        let mut effects = eternal_game::player::interaction::BreakEffects {
            particles: &mut game.particle_store,
            registry: game.block_registry.render_view(),
            biome_climate: &game.biome_climate,
        };
        game.interaction.world_border = game.world_border;
        // Eternal: a water bucket evaporates in the nether.
        game.interaction.ultra_warm = game.dimension.ends_with("the_nether");
        // Eternal: Insta-Place removes the 4-tick block-place cooldown, but is
        // always disabled on Hypixel and minigame servers.
        game.interaction.insta_place = self.menu.controls.insta_place
            && (game.singleplayer
                || !crate::app::input::inv_move::is_minigame_server(
                    &eternal_net_client::net::connection::last_server(),
                ));
        let dirty = game.interaction.tick_actions(
            &game.block_registry,
            input,
            clicks,
            &game.chunk_store,
            &connection.packet_tx,
            &self.audio,
            game.player.position.into(),
            player_aabb,
            game.player.eye_pos().into(),
            game.player.look_dir,
            game.player.on_ground,
            creative,
            game.player.food,
            input.selected_slot(),
            hands,
            &game.player.attributes,
            &game.player.effects,
            game.player.eyes_in_water,
            legacy_mining,
            eternal_game::player::interaction::EntityUse {
                spectator: eternal_game::player::is_spectator(game.player.game_mode),
                game_master: game.player.can_use_game_master_blocks(),
                entities: &game.entity_store,
                non_living: &game.non_living_store,
                passengers: &game.vehicle_passengers,
                item_tags: game.recipe_book.item_tags(),
                is_spectator: &|e| game.tab_list.is_spectator(e),
            },
            &mut effects,
        );
        for click in game.interaction.take_fuel_clicks() {
            game.non_living_store.add_fuel(click.entity_id);
            if !creative {
                game.player.inventory.consume_from_hand(
                    input.selected_slot(),
                    click.hand == InteractionHand::OffHand,
                );
            }
        }
        Self::update_fov_modifier(renderer, &game.player, &game.interaction, fov_effect_scale);
        game.interaction.tick_using_item(
            hand_stacks,
            &connection.packet_tx,
            &self.audio,
            game.player.position.into(),
            game.player.eye_pos().into(),
            game.player.look_dir,
            &mut effects,
        );

        if game.chunk_load_bench.is_some() {
            game.player.velocity = eternal_core::components::Velocity::new(0.0, 0.0, 0.0);
        }
        // The vehicle ticks before its passenger.
        Self::tick_steered_boat(game, connection);
        let vehicle = game.riding_vehicle_id.map(|_| movement::Vehicle {
            jumpable: game.riding_jumpable_vehicle(),
        });
        let extra_boxes = game.collidable_player_boxes();
        movement::tick(
            &mut game.player,
            input,
            eternal_game::physics::collision::CollisionWorld::with_block_entities(
                &game.chunk_store,
                game.block_registry.block_state_table(),
                &game.block_entity_anim,
            )
            .with_extra_boxes(&extra_boxes),
            game.block_registry.tags(),
            game.interaction.use_speed_multiplier(),
            game.interaction.slow_due_to_using_item(),
            vehicle,
        );
        let dx = game.player.position.x - game.player.prev_position.x;
        let dz = game.player.position.z - game.player.prev_position.z;
        eternal_game::entity::update_walk_animation(
            pomme_registry::builtin::EntityKind::Player,
            dx,
            0.0,
            dz,
            &mut game.player_walk_pos,
            &mut game.player_walk_speed,
            &mut game.player_prev_walk_speed,
        );
        game.player.tick_bob(dx, dz, false);
        game.player
            .tick_body_rotation(dx, dz, game.interaction.arm_swinging());
        game.player.drop_spam.tick();

        // The rest of `LocalPlayer.rideTick`: seated, turned with a boat, and
        // its keys left for the boat's next tick (`AbstractBoat.setInput`).
        // TODO: `handsBusy`, which the steering keys set.
        game.position_local_rider();
        if game.rider_yaw_turn != 0.0 {
            renderer.set_camera_look_dir(game.player.look_dir);
        }
        if let Some(boat) = game
            .steered_boat()
            .and_then(|id| game.entity_store.living.get_mut(&id))
        {
            boat.boat_sim.input = eternal_game::entity::boat::BoatInput {
                left: input.action_held(Action::StrafeLeft),
                right: input.action_held(Action::StrafeRight),
                up: input.action_held(Action::Forward),
                down: input.action_held(Action::Backward),
            };
        }

        game.interaction
            .tick_player_state(input.is_cursor_captured(), held_stack);
        // Eternal: `FirstPersonHandsAndItems.tick`.
        // TODO: `LocalPlayer.isHandsBusy` (paddling a boat) isn't tracked.
        let attack_delay =
            eternal_game::player::interaction::attack_strength_delay(&game.player.attributes);
        game.interaction
            .hand_heights
            .tick(hand_stacks, attack_delay, false);

        Self::send_abilities_packet(connection, game);
        if std::mem::take(&mut game.player.start_fall_flying) {
            self.send_player_command(connection, game, PlayerCommand::StartFallFlying);
        }
        Self::send_input_packet(input, connection, game);
        if game.riding_vehicle_id.is_some() {
            self.send_passenger_packets(connection, game);
        } else {
            self.send_sprint_command(connection, game);
            self.send_position_packet(connection, game);
        }
        if !dirty.is_empty() {
            let min_y = game.chunk_store.min_y();
            let n = game.chunk_store.section_count();
            let mut sections: Vec<(eternal_world::position::ChunkPos, i32)> = Vec::new();
            for b in dirty {
                // Light lands in this frame's update_light, matching vanilla's
                // prediction timing (setBlockState queues; the per-frame
                // ClientLevel.update drains).
                game.light_engine.block_dirty(b.x, b.y, b.z);
                dirty_sections_for_block(&mut sections, b.x, b.y, b.z, min_y, n);
            }
            // One span per column so each column builds its mesh snapshot
            // once (the sections of an edit are contiguous per column).
            let mut spans: Vec<(eternal_world::position::ChunkPos, i32, i32)> = Vec::new();
            for (col, si) in sections {
                match spans.iter_mut().find(|(c, ..)| *c == col) {
                    Some((_, lo, hi)) => {
                        *lo = (*lo).min(si);
                        *hi = (*hi).max(si);
                    }
                    None => spans.push((col, si, si)),
                }
            }
            for (col, lo, hi) in spans {
                game.mesh_sections_edit_now(renderer, col, lo..hi + 1);
            }
        }

        // Menus consume their own clicks later in the frame, so only clear
        // them when the simulation saw the live input.
        if input_live {
            self.input.clear_just_pressed_actions();
        }
    }

    // Vanilla onUpdateAbilities: report a locally toggled `flying` to the
    // server, which gates it on mayfly and corrects us via the clientbound
    // abilities packet if rejected.
    pub(super) fn send_abilities_packet(connection: &ConnectionHandle, game: &mut GameState) {
        if game.player.abilities_dirty {
            connection.packet_tx.send(GamePacket::PlayerAbilities {
                flying: game.player.flying,
            });
            game.player.abilities_dirty = false;
        }
    }

    pub(super) fn send_input_packet(
        input: &InputState,
        connection: &ConnectionHandle,
        game: &mut GameState,
    ) {
        let sender = &connection.packet_tx;

        let analog_move = input.analog_movement_axes().unwrap_or(glam::Vec2::ZERO);

        let mut current =
            player_input_state(input, analog_move, input.performing_action(Action::Sprint));
        current.jump |= game.player.auto_jumping;

        if current != game.last_sent_input {
            sender.send(GamePacket::PlayerInput(serverbound_player_input(&current)));
            game.last_sent_input = current;
        }
    }

    /// `ServerboundPlayerCommandPacket(player, action)`.
    pub(super) fn send_player_command(
        &self,
        connection: &ConnectionHandle,
        game: &GameState,
        action: PlayerCommand,
    ) {
        connection.packet_tx.send(GamePacket::PlayerCommand {
            entity: game.player.entity_id,
            action,
            data: 0,
        });
    }

    pub fn send_sprint_command(&self, connection: &ConnectionHandle, game: &mut GameState) {
        let sprinting = game.player.sprinting;
        if sprinting != game.was_sprinting {
            let action = if sprinting {
                PlayerCommand::StartSprinting
            } else {
                PlayerCommand::StopSprinting
            };
            self.send_player_command(connection, game, action);
            game.was_sprinting = sprinting;
        }
    }

    /// Vanilla InBedChatScreen: leaving bed sends PlayerCommand STOP_SLEEPING.
    pub fn send_stop_sleeping(&self, connection: &ConnectionHandle, game: &GameState) {
        self.send_player_command(connection, game, PlayerCommand::StopSleeping);
    }

    /// Vanilla `AbstractBoat.tick` for the boat the player steers, which
    /// sends `PaddleBoat` from its tick.
    pub(super) fn tick_steered_boat(game: &mut GameState, connection: &ConnectionHandle) {
        let Some(id) = game.steered_boat() else {
            return;
        };
        let colliders = game.boat_colliders(id);
        let Some(boat) = game.entity_store.living.get_mut(&id) else {
            return;
        };
        let [left, right] = eternal_game::entity::boat::tick_controlled(
            boat,
            &colliders,
            &game.chunk_store,
            game.block_registry.block_state_table(),
            game.block_registry.tags(),
        );
        connection
            .packet_tx
            .send_raw(pomme_protocol::wire::encode_paddle_boat(left, right));
    }

    /// `LocalPlayer.sendChanges` for a passenger: its look, then the vehicle
    /// it moves and its sprint.
    pub(super) fn send_passenger_packets(
        &self,
        connection: &ConnectionHandle,
        game: &mut GameState,
    ) {
        connection.packet_tx.send(GamePacket::MovePlayerRot {
            y_rot: game.player.look_dir.y_rot_deg(),
            x_rot: game.player.look_dir.x_rot_deg(),
            flags: MoveFlags {
                on_ground: game.player.on_ground,
                horizontal_collision: game.player.horizontal_collision,
            },
        });
        if let Some(boat) = game
            .steered_boat()
            .and_then(|id| game.entity_store.living.get(&id))
        {
            connection.packet_tx.send_raw(move_vehicle_packet(boat));
            self.send_sprint_command(connection, game);
        }
    }

    pub fn send_position_packet(&self, connection: &ConnectionHandle, game: &mut GameState) {
        let sender = &connection.packet_tx;

        let pos = game.player.position;
        let look_dir = game.player.look_dir;

        let dx = pos.x - game.last_sent_pos.x;
        let dy = pos.y - game.last_sent_pos.y;
        let dz = pos.z - game.last_sent_pos.z;
        game.position_send_counter += 1;
        let pos_changed = dx * dx + dy * dy + dz * dz > POSITION_THRESHOLD_SQ
            || game.position_send_counter >= POSITION_SEND_INTERVAL;
        let rot_changed = (look_dir.y_rot_deg() - game.last_sent_look_dir.y_rot_deg()) != 0.0
            || (look_dir.x_rot_deg() - game.last_sent_look_dir.x_rot_deg()) != 0.0;

        let flags = MoveFlags {
            on_ground: game.player.on_ground,
            horizontal_collision: game.player.horizontal_collision,
        };

        if pos_changed && rot_changed {
            sender.send(GamePacket::MovePlayerPosRot {
                pos: pos.into(),
                y_rot: look_dir.y_rot_deg(),
                x_rot: look_dir.x_rot_deg(),
                flags,
            });
        } else if pos_changed {
            sender.send(GamePacket::MovePlayerPos {
                pos: pos.into(),
                flags,
            });
        } else if rot_changed {
            sender.send(GamePacket::MovePlayerRot {
                y_rot: look_dir.y_rot_deg(),
                x_rot: look_dir.x_rot_deg(),
                flags,
            });
        } else if game.player.on_ground != game.last_sent_on_ground
            || game.player.horizontal_collision != game.last_sent_horizontal_collision
        {
            sender.send(GamePacket::MovePlayerStatusOnly { flags });
        }

        if pos_changed {
            game.last_sent_pos = pos;
            game.position_send_counter = 0;
        }
        if rot_changed {
            game.last_sent_look_dir = look_dir;
        }
        game.last_sent_on_ground = game.player.on_ground;
        game.last_sent_horizontal_collision = game.player.horizontal_collision;
        game.player.auto_jump_enabled = self.menu.controls.auto_jump;
    }
}
