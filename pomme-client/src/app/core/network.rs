//! Draining the connection's events into game state.

#[allow(unused_imports)]
use super::*;

impl AppCore {
    pub fn drain_network_events(
        &mut self,
        connection: &ConnectionHandle,
        mut connect_phase: Option<&mut ConnectionPhase>,
        renderer: &mut Renderer,
        window: &Window,
        game: &mut GameState,
    ) -> Option<String> {
        let rx = &connection.event_rx;

        // Phase timers for the chunk-load benchmark's worst-frame breakdown.
        let t_net = std::time::Instant::now();

        // Block edits go on the priority lane so they apply instantly even
        // while chunks stream in, instead of starving behind the load backlog.
        let mut priority_remesh: Vec<(eternal_world::position::ChunkPos, i32)> = Vec::new();
        let mut disconnect_reason: Option<String> = None;
        self.drain_player_skin_results(renderer);
        // Eternal: columns a chunk grid resize unloaded lose their meshes as
        // a forgotten column's do.
        for pos in std::mem::take(&mut game.evicted_columns) {
            renderer.remove_chunk_mesh(&pos);
            renderer.set_distant_column_sections(pos, 0, game.chunk_store.min_section_y());
        }
        if let Some(prompt) = game.pack_prompt.take_if(|prompt| prompt.answer.is_some()) {
            disconnect_reason = self.answer_pack_prompt(connection, prompt);
        }
        // Eternal: `CodeOfConductScreen`'s answer.
        if let Some(prompt) = game
            .code_of_conduct
            .take_if(|prompt| prompt.answer.is_some())
        {
            disconnect_reason = self.answer_code_of_conduct(connection, prompt);
        }

        // Vanilla `PacketProcessor.processQueuedPackets` drains everything
        // before this frame's ticks. A departure: after `CHUNK_PACKET_BUDGET`
        // of chunk packets the rest wait, in order, for the next frame, so a
        // burst of chunks is a few short frames instead of one long one. Only
        // frames that owe no tick split it (`defer_packets`; callers add the
        // frame's time first), so they render and nothing more.
        // `ChunkBatchReceived` is answered on the network thread as vanilla
        // does, so this doesn't pace the server.
        let mut chunk_work = std::time::Duration::ZERO;
        // Eternal: behind the loading screen there's no play to keep smooth,
        // so chunks get most of the frame and the world loads sooner.
        let scale = if connect_phase.is_some() {
            LOADING_BUDGET_SCALE
        } else {
            1
        };
        // Eternal: a server pack's reload builds on a worker; swap it in once
        // done, and hold packets until then (vanilla's game thread is blocked).
        self.poll_reload(Some(connection), renderer, Some(&mut *game));
        let holding_for_pack = self.server_pack_reload_pending();
        // Eternal: server separators queued by a join or a backend switch.
        game.chat.adopt_late_history();
        for text in eternal_net_client::net::server_separator::drain() {
            game.chat
                .push_message(vec![eternal_text::text_span::TextSpan::new(
                    text,
                    [0.667, 0.667, 0.667, 1.0],
                )]);
        }
        // Vanilla `Connection.disconnect` stops handling at once.
        while disconnect_reason.is_none()
            && !holding_for_pack
            && !game.hold_packets
            // Eternal: the rest of a bundle applies this frame (vanilla's
            // `PacketBundlePacker`), whatever the chunk budget says.
            && (game.bundle.has_ready()
                || !defer_packets(chunk_work / scale, self.tick_accumulator))
            && let Some(event) = game
                .bundle
                .next(|| rx.try_recv().ok(), |e| matches!(e, NetworkEvent::BundleDelimiter))
        {
            let chunk_packet = matches!(
                event,
                NetworkEvent::ChunkLoaded { .. }
                    | NetworkEvent::ChunkUnloaded { .. }
                    | NetworkEvent::LightUpdate { .. }
                    | NetworkEvent::ChunkBiomes { .. }
            )
            .then(std::time::Instant::now);
            // Eternal: the slow-frame log's counts.
            eternal_core::slow_frames::count("packets", 1);
            if eternal_core::slow_frames::on() && matches!(event, NetworkEvent::ChunkLoaded { .. })
            {
                eternal_core::slow_frames::count("chunks_received", 1);
            }
            match event {
                NetworkEvent::ProtocolSelected { protocol } => game.select_protocol(protocol),
                NetworkEvent::LoggedIn => {
                    if let Some(state) = connect_phase.as_deref_mut() {
                        state.login_finished();
                    }
                }
                NetworkEvent::Connected => {
                    if let Some(state) = connect_phase.as_deref_mut() {
                        tracing::info!("Connected to server");
                        // Ticks restart from zero with the play state.
                        self.tick_accumulator = 0.0;
                        self.carried_ticks = 0;
                        *state = ConnectionPhase::Loading;
                    } else {
                        tracing::warn!("Unexpected NetworkEvent::Connected, skipping");
                    }
                }
                NetworkEvent::LevelChunksLoadStart => {
                    if let Some(tracker) = &mut game.level_load {
                        tracker.loading_packets_received();
                    }
                }
                NetworkEvent::WinGame => self.open_win_screen(connection, window, game),
                NetworkEvent::BiomeColors { colors } => game.set_biome_climate(colors),
                NetworkEvent::DimensionInfo(dim) => {
                    game.enter_dimension(
                        dim,
                        self.menu.render_distance,
                        &*renderer,
                        self.resources(),
                    );
                    renderer.clear_chunk_meshes();
                    renderer.reset_distant();
                }
                // Eternal: a new world until its spawn says which.
                NetworkEvent::WorldIdentity {
                    seed,
                    dimension_type,
                    flat,
                    sea_level,
                } => {
                    game.world_key
                        .begin(eternal_terrain::distant::world_key::WorldIdentity {
                            seed,
                            dimension_type,
                            flat,
                            sea_level,
                            ..Default::default()
                        });
                    game.set_distant_cache_key();
                }
                NetworkEvent::DimensionName { name, login } => {
                    if starts_new_level(login, &game.dimension, &name) {
                        // Eternal: through `remove_entities`, so NPC and
                        // mannequin skins go with them; dropped wholesale they
                        // stayed, and after hours the 128-skin cache was full
                        // and new players drew as Steve.
                        let ids: Vec<i32> = game.entity_store.living.keys().copied().collect();
                        self.remove_entities(renderer, game, &ids);
                        game.clear_entities();
                    }
                    game.dimension = name;
                }
                NetworkEvent::ChunkLoaded { pos, chunk, light } => {
                    // Eternal: a server that sent no spawn is named by now.
                    if game.world_key.note_chunk() {
                        game.set_distant_cache_key();
                    }
                    eternal_net_client::net::level_shape::column_taken();
                    game.load_chunk(pos, *chunk, &light);
                }
                NetworkEvent::LightUpdate { pos, light } => game.apply_light_update(pos, &light),
                NetworkEvent::ChunkBiomes { chunks } => game.replace_biomes(&chunks),
                NetworkEvent::ChunkUnloaded { pos } => {
                    game.unload_chunk(pos);
                    renderer.remove_chunk_mesh(&pos);
                    renderer.set_distant_column_sections(pos, 0, game.chunk_store.min_section_y());
                }
                NetworkEvent::ChunkCacheCenter { x, z } => {
                    tracing::debug!("Chunk cache center: [{x}, {z}]");
                    game.chunk_store
                        .set_center(eternal_world::position::ChunkPos::new(x, z));
                }
                NetworkEvent::Ping { id } => AppCore::send_pong(connection, id),
                NetworkEvent::PlayerPosition {
                    id,
                    change,
                    relative,
                } => {
                    // Eternal: counted for the harness's position_corrections.
                    eternal_game::physics::corrections::note();
                    if game.apply_player_position(connection, id, &change, &relative) {
                        // The camera is the eye, as `sync_camera_pos` keeps it
                        // every frame; the feet would seed it a block and a
                        // half low until the first in-game frame.
                        renderer.reset_camera(game.player.eye_pos(), game.player.look_dir);
                    }
                }
                NetworkEvent::PlayerRotation {
                    y_rot,
                    relative_y,
                    x_rot,
                    relative_x,
                } => {
                    let new_look_dir = resolve_corrected_look(
                        game.player.look_dir,
                        y_rot,
                        x_rot,
                        relative_y,
                        relative_x,
                    );

                    // Vanilla `handleRotatePlayer`: set, `setOldRot`, then ack.
                    game.player.look_dir = new_look_dir;
                    game.player.prev_look_dir = new_look_dir;
                    renderer.reset_camera(game.player.eye_pos(), new_look_dir);
                    connection.packet_tx.send(GamePacket::MovePlayerRot {
                        y_rot: new_look_dir.y_rot_deg(),
                        x_rot: new_look_dir.x_rot_deg(),
                        flags: Default::default(),
                    });
                }
                NetworkEvent::PlayerHealth {
                    health,
                    food,
                    saturation,
                } => {
                    game.player.apply_server_health(health);
                    game.player.food = food;
                    game.player.saturation = saturation;
                    if health > 0.0 && game.dead {
                        game.dead = false;
                        game.player.reset_death_time();
                        game.reset_death_screen();
                        self.apply_cursor_grab(window, Some(game));
                    } else if health <= 0.0 && !game.dead {
                        game.dead = true;
                        game.player.reset_death_time();
                        if !game.death_screen_open {
                            game.death_message.clear();
                        }
                        // Vanilla container screens close themselves as soon as
                        // the local player is no longer alive.
                        game.close_menu();
                        game.close_creative_inventory();
                    }
                }
                NetworkEvent::SetPassengers {
                    vehicle,
                    passengers,
                } => {
                    let me = game.player.entity_id;
                    if passengers.contains(&me) {
                        // Vanilla `handleSetEntityPassengersPacket` on
                        // boarding: a boat turns the player its way, and the
                        // dismount hint shows.
                        if game.riding_vehicle_id != Some(vehicle) {
                            if let Some(boat) = game
                                .entity_store
                                .living
                                .get(&vehicle)
                                .filter(|v| eternal_game::entity::is_boat(v.entity_type))
                            {
                                let look = LookDirection::new(
                                    boat.body_y_rot_deg,
                                    game.player.look_dir.x_rot_deg(),
                                );
                                game.player.look_dir = look;
                                game.player.prev_look_dir = look;
                                renderer.set_camera_look_dir(look);
                            }
                            if game
                                .non_living_store
                                .get(vehicle)
                                .is_some_and(|cart| is_minecart(cart.kind))
                            {
                                let pos = game.player.position;
                                game.riding_minecart_sounds.extend(
                                    [true, false].into_iter().filter_map(|underwater| {
                                        RidingMinecartSound::start(
                                            &self.audio,
                                            pos,
                                            vehicle,
                                            underwater,
                                        )
                                    }),
                                );
                            }
                            let key = self.input.key_bindings.key_name(Action::Sneak);
                            let hint = eternal_text::lang::translate("mount.onboard")
                                .unwrap_or("Press %s to Dismount")
                                .replace("%s", &key);
                            game.action_bar = Some((
                                vec![eternal_text::text_span::TextSpan::new(hint, [1.0; 4])],
                                game.tick_count,
                            ));
                        }
                        game.riding_vehicle_id = Some(vehicle);
                        // Only the first passenger controls (vanilla
                        // getControlledVehicle -> null otherwise).
                        game.controlled_vehicle_id =
                            (passengers.first() == Some(&me)).then_some(vehicle);
                    } else {
                        // Removed from this vehicle.
                        if game.riding_vehicle_id == Some(vehicle) {
                            game.riding_vehicle_id = None;
                        }
                        if game.controlled_vehicle_id == Some(vehicle) {
                            game.controlled_vehicle_id = None;
                        }
                    }
                    if let Some(e) = game.entity_store.living.get_mut(&vehicle) {
                        e.is_vehicle = !passengers.is_empty();
                    }
                    game.vehicle_passengers.insert(vehicle, passengers);
                }
                NetworkEvent::EntityEquipment { entity_id, slots } => {
                    if let Some(e) = game.entity_store.living.get_mut(&entity_id) {
                        for (slot, item) in slots {
                            e.set_equipment(slot, item);
                        }
                    }
                }
                NetworkEvent::PlayerExperience { progress, level } => {
                    if progress != game.player.experience_progress {
                        // Vanilla LocalPlayer.setExperienceValues: the first
                        // change after (re)spawn only arms the sentinel and
                        // doesn't yet prioritize the XP bar.
                        game.xp_display_start_tick = if game.xp_display_start_tick == i64::MIN {
                            i64::MIN + 1
                        } else {
                            game.tick_count as i64
                        };
                    }
                    game.player.experience_progress = progress;
                    game.player.experience_level = level;
                }
                // Eternal: `bundle_delimiter` is consumed by `game.bundle`.
                NetworkEvent::BundleDelimiter => {}
                NetworkEvent::Server(event) => {
                    crate::app::phases::server_events::apply(game, renderer, event)
                }
                NetworkEvent::Waypoint {
                    operation,
                    waypoint,
                } => {
                    game.waypoints.apply(operation, waypoint);
                }
                NetworkEvent::EntityAttributesUpdate {
                    entity_id,
                    snapshots,
                } => {
                    let dirty = |kind| snapshots.iter().any(|snapshot| snapshot.attribute == kind);
                    if entity_id == game.player.entity_id {
                        for snapshot in &snapshots {
                            if !game.player.attributes.apply_snapshot(snapshot) {
                                tracing::warn!(
                                    "Server tried to update unsupported player attribute {:?}",
                                    snapshot.attribute
                                );
                            }
                        }
                        sync_player_attribute_mirrors(&mut game.player, dirty);
                    }

                    if let Some(entity) = game.entity_store.living.get_mut(&entity_id) {
                        for snapshot in &snapshots {
                            entity.attributes.apply_snapshot_or_insert(snapshot);
                        }
                        sync_living_attribute_mirrors(
                            &entity.attributes,
                            &mut entity.health,
                            &mut entity.max_health,
                            &mut entity.camera_distance,
                            dirty,
                        );
                    }
                }
                NetworkEvent::UpdateMobEffect { entity_id, effect } => {
                    if entity_id == game.player.entity_id {
                        game.player.effects.update(effect);
                    }
                }
                NetworkEvent::RemoveMobEffect {
                    entity_id,
                    effect_id,
                } => {
                    if entity_id == game.player.entity_id {
                        game.player.effects.remove(effect_id);
                    }
                }
                NetworkEvent::ClearMobEffects => {
                    game.player.effects.clear();
                }
                NetworkEvent::ContainerContent {
                    container_id,
                    items,
                    carried,
                    state_id,
                } => {
                    game.drop_bundle_selection(container_id, None);
                    // Eternal: count the server answering a predicted click.
                    if game.open_menu_id() == Some(container_id) {
                        let differs =
                            game.menu_slots() != items.as_slice() || game.cursor_item != carried;
                        eternal_game::player::click_sync::note_inbound(
                            container_id,
                            "container_set_content",
                            differs,
                        );
                    }
                    // State ids are per-menu (vanilla scopes them to the menu
                    // the packet addresses); the rendered carried stack is the
                    // open menu's, so an inventory sync must not clobber it.
                    if container_id == 0 {
                        game.player.inventory.set_contents(items);
                        game.sync_container_from_inventory();
                        game.inventory_state_id = state_id;
                        if game.open_container.is_none() {
                            game.cursor_item = carried;
                        }
                    } else if game.open_menu_id() == Some(container_id) {
                        for (i, item) in items.into_iter().enumerate() {
                            game.set_menu_slot(i, item);
                        }
                        game.cursor_item = carried;
                        game.set_container_state_id(state_id);
                    }
                }
                NetworkEvent::CursorItem { item } => {
                    // Eternal: count the server answering a predicted click.
                    if let Some(menu) = game.open_menu_id() {
                        eternal_game::player::click_sync::note_inbound(
                            menu,
                            "set_cursor_item",
                            game.cursor_item != item,
                        );
                    }
                    game.cursor_item = item;
                }
                NetworkEvent::Registries(registries) => {
                    game.registries = registries;
                    game.set_distant_cache_key();
                }
                NetworkEvent::DialogRegistry(registry) => {
                    game.dialog_registry = registry;
                }
                NetworkEvent::ItemTags(tags) => {
                    game.recipe_book.set_item_tags(tags);
                }
                NetworkEvent::NoHurtSoundDamage(ids) => {
                    crate::app::combat_sounds::set_no_hurt_sound(ids)
                }
                NetworkEvent::PlaceablePaintings(paintings) => {
                    game.placeable_paintings = paintings;
                }
                NetworkEvent::BlockTags { tags } => {
                    game.set_block_tags(Some(tags));
                }
                NetworkEvent::ContainerSlot {
                    container_id,
                    index,
                    item,
                    state_id,
                } => {
                    game.drop_bundle_selection(container_id, Some(index));
                    // Eternal: count the server answering a predicted click.
                    if game.open_menu_id() == Some(container_id) {
                        let differs = game.menu_slots().get(index as usize) != Some(&item);
                        eternal_game::player::click_sync::note_inbound(
                            container_id,
                            "container_set_slot",
                            differs,
                        );
                    }
                    if container_id == 0 {
                        game.player.inventory.set_slot(index as usize, item);
                        game.sync_container_from_inventory();
                        game.inventory_state_id = state_id;
                    } else if game.open_menu_id() == Some(container_id) {
                        game.set_menu_slot(index as usize, item);
                        game.set_container_state_id(state_id);
                    }
                }
                NetworkEvent::PlayerInventorySlot { index, item } => {
                    if let Some(slot) =
                        eternal_game::player::inventory::menu_slot_for_inventory_index(index)
                    {
                        game.drop_bundle_selection(0, Some(slot as u16));
                        game.player.inventory.set_slot(slot, item);
                        game.sync_container_from_inventory();
                    }
                }
                NetworkEvent::HeldSlot { slot } => {
                    self.input.set_selected_slot(slot);
                }
                NetworkEvent::ContainerData {
                    container_id,
                    id,
                    value,
                } => {
                    if let Some(c) = &mut game.open_container
                        && c.id == container_id
                        && let Some(d) = c.data.get_mut(id as usize)
                    {
                        *d = value as i16;
                    }
                    // Eternal: `LecternMenu`'s data slot 0 is the page.
                    if id == 0
                        && game.book_screen.as_ref().and_then(|s| s.lectern_id())
                            == Some(container_id)
                    {
                        game.set_lectern_page(i32::from(value as i16));
                    }
                }
                NetworkEvent::OpenScreen {
                    container_id,
                    menu_type,
                    title,
                    title_spans,
                } => {
                    eternal_client_core::ui::container::set_styled_title(&title, title_spans); // Eternal
                    use eternal_client_core::ui::furnace::FurnaceVariant;
                    use pomme_item::ItemStack;
                    use pomme_registry::builtin::MenuKind;

                    use crate::app::phases::in_game::ContainerScreen;
                    let screen = match menu_type {
                        MenuKind::Crafting => Some(ContainerScreen::CraftingTable),
                        MenuKind::Furnace => {
                            Some(ContainerScreen::Furnace(FurnaceVariant::Furnace))
                        }
                        MenuKind::BlastFurnace => {
                            Some(ContainerScreen::Furnace(FurnaceVariant::BlastFurnace))
                        }
                        MenuKind::Smoker => Some(ContainerScreen::Furnace(FurnaceVariant::Smoker)),
                        MenuKind::Generic9x1 => Some(ContainerScreen::Chest { rows: 1 }),
                        MenuKind::Generic9x2 => Some(ContainerScreen::Chest { rows: 2 }),
                        MenuKind::Generic9x3 => Some(ContainerScreen::Chest { rows: 3 }),
                        MenuKind::Generic9x4 => Some(ContainerScreen::Chest { rows: 4 }),
                        MenuKind::Generic9x5 => Some(ContainerScreen::Chest { rows: 5 }),
                        MenuKind::Generic9x6 => Some(ContainerScreen::Chest { rows: 6 }),
                        MenuKind::ShulkerBox => Some(ContainerScreen::ShulkerBox),
                        MenuKind::Anvil => Some(ContainerScreen::Anvil),
                        MenuKind::Enchantment => Some(ContainerScreen::Enchantment),
                        MenuKind::Hopper => Some(ContainerScreen::Hopper),
                        MenuKind::Generic3x3 => Some(ContainerScreen::Dispenser),
                        MenuKind::BrewingStand => Some(ContainerScreen::BrewingStand),
                        MenuKind::Crafter3x3 => Some(ContainerScreen::Crafter),
                        MenuKind::Smithing => Some(ContainerScreen::Smithing),
                        MenuKind::Stonecutter => Some(ContainerScreen::Stonecutter),
                        MenuKind::Merchant => Some(ContainerScreen::Merchant),
                        MenuKind::Beacon => Some(ContainerScreen::Beacon),
                        MenuKind::Grindstone => Some(ContainerScreen::Grindstone),
                        MenuKind::Loom => Some(ContainerScreen::Loom),
                        MenuKind::CartographyTable => Some(ContainerScreen::CartographyTable),
                        _ => None,
                    };
                    tracing::info!("The server opened menu {container_id}");
                    if menu_type == MenuKind::Lectern {
                        // Eternal: `LecternScreen`, a book screen.
                        if game.inventory_open || game.recipe_book_ui.captures_typing() {
                            game.recipe_book_ui
                                .reset_for_closed_screen(&mut game.recipe_book);
                        }
                        self.replace_screen(connection, game);
                        game.inventory_open = false;
                        game.inv_drag = None;
                        game.inv_last_click = None;
                        game.open_container = None;
                        game.open_lectern(container_id);
                        game.container_was_open = Some(container_id);
                        self.apply_cursor_grab(window, Some(game));
                    } else if let Some(screen) = screen {
                        if game.inventory_open || game.recipe_book_ui.captures_typing() {
                            game.recipe_book_ui
                                .reset_for_closed_screen(&mut game.recipe_book);
                        }
                        self.replace_screen(connection, game);
                        game.inventory_open = false;
                        game.inv_drag = None;
                        game.inv_last_click = None;
                        game.open_container = Some(crate::app::phases::in_game::OpenContainer {
                            id: container_id,
                            title,
                            #[cfg(feature = "test-harness")]
                            menu: menu_type,
                            screen,
                            slots: vec![ItemStack::Empty; screen.click_kind().slot_count()],
                            data: [0; 10],
                            anvil: (screen == ContainerScreen::Anvil)
                                .then(eternal_client_core::ui::anvil::AnvilState::new),
                            enchant: (screen == ContainerScreen::Enchantment)
                                .then(eternal_client_core::ui::enchantment::EnchantState::new),
                            smithing: (screen == ContainerScreen::Smithing)
                                .then(eternal_client_core::ui::smithing::SmithingState::default),
                            stonecutter: (screen == ContainerScreen::Stonecutter).then(
                                eternal_client_core::ui::stonecutter::StonecutterState::default,
                            ),
                            merchant: (screen == ContainerScreen::Merchant)
                                .then(eternal_game::trade::MerchantState::default),
                            loom: (screen == ContainerScreen::Loom)
                                .then(eternal_client_core::ui::workstation::LoomState::default),
                            beacon: (screen == ContainerScreen::Beacon)
                                .then(eternal_client_core::ui::workstation::BeaconState::default),
                            mount_entity: -1,
                            state_id: 0,
                        });
                        game.sync_container_from_inventory();
                        // The new menu replaces any previous one server-side;
                        // don't send a close for the replaced menu (the server
                        // would apply it to this one).
                        game.container_was_open = Some(container_id);
                        self.apply_cursor_grab(window, Some(game));
                    } else {
                        // TODO: render the remaining menu screens (beacon,
                        // loom, ...). Until then tell the server we
                        // closed the menu so its container state stays
                        // consistent.
                        connection
                            .packet_tx
                            .send(GamePacket::ContainerClose { container_id });
                    }
                }
                // Eternal: `ClientboundMountScreenOpenPacket`: vanilla builds
                // the horse, nautilus... inventory menu locally.
                NetworkEvent::MountScreenOpen {
                    container_id,
                    columns,
                    entity_id,
                } => {
                    use pomme_item::ItemStack;

                    use crate::app::phases::in_game::ContainerScreen;
                    let mount = game.entity_store.living.get(&entity_id);
                    let entity = mount.map(|e| e.entity_type);
                    let Some(entity) = entity else {
                        tracing::debug!("Mount screen for unknown entity {entity_id}");
                        connection
                            .packet_tx
                            .send(GamePacket::ContainerClose { container_id });
                        continue;
                    };
                    let kind = entity.to_string();
                    let kind = kind.strip_prefix("minecraft:").unwrap_or(&kind);
                    let title = eternal_text::lang::translate(&format!("entity.minecraft.{kind}"))
                        .unwrap_or(kind)
                        .to_string();
                    let screen = ContainerScreen::Mount {
                        columns: columns.min(5) as u8,
                        entity,
                    };
                    if game.inventory_open || game.recipe_book_ui.captures_typing() {
                        game.recipe_book_ui
                            .reset_for_closed_screen(&mut game.recipe_book);
                    }
                    self.replace_screen(connection, game);
                    game.inventory_open = false;
                    game.inv_drag = None;
                    game.inv_last_click = None;
                    game.open_container = Some(crate::app::phases::in_game::OpenContainer {
                        id: container_id,
                        title,
                        #[cfg(feature = "test-harness")]
                        menu: pomme_registry::builtin::MenuKind::Generic9x1,
                        screen,
                        slots: vec![ItemStack::Empty; screen.click_kind().slot_count()],
                        data: [0; 10],
                        anvil: None,
                        enchant: None,
                        smithing: None,
                        stonecutter: None,
                        merchant: None,
                        loom: None,
                        beacon: None,
                        mount_entity: entity_id,
                        state_id: 0,
                    });
                    game.sync_container_from_inventory();
                    game.container_was_open = Some(container_id);
                    self.apply_cursor_grab(window, Some(game));
                }
                // Vanilla `handleMoveVehicle`: the vehicle this client moves
                // snaps to the server's correction, which it confirms.
                NetworkEvent::MoveVehicle {
                    position,
                    y_rot_deg,
                    x_rot_deg,
                } => {
                    if let Some(id) = game.steered_boat()
                        && let Some(boat) = game.entity_store.living.get(&id)
                    {
                        let moved =
                            boat.client_position().distance(position) > f64::from(1.0e-5_f32);
                        if moved {
                            game.entity_store.snap_living(
                                id,
                                position.into(),
                                LookDirection::new(y_rot_deg, x_rot_deg),
                                game.entity_store.living[&id].velocity,
                            );
                        }
                        let boat = &game.entity_store.living[&id];
                        connection.packet_tx.send_raw(move_vehicle_packet(boat));
                    }
                }
                // `handleMerchantOffers`: for the open merchant menu only.
                NetworkEvent::MerchantOffers {
                    container_id,
                    offers,
                    level,
                    xp,
                    show_progress,
                    can_restock,
                } => {
                    if let Some(open) = &mut game.open_container
                        && open.id == container_id
                        && let Some(merchant) = &mut open.merchant
                    {
                        merchant.set_offers(offers, level, xp, show_progress, can_restock);
                    }
                }
                // Eternal: `handleOpenBook`.
                NetworkEvent::OpenBook { hand } => {
                    let hand = if hand == 0 {
                        pomme_protocol::serverbound::InteractionHand::MainHand
                    } else {
                        pomme_protocol::serverbound::InteractionHand::OffHand
                    };
                    game.open_held_book(hand, self.input.selected_slot());
                    self.apply_cursor_grab(window, Some(game));
                }
                // Eternal: `handleCodeOfConduct`; a text the server's entry
                // already acknowledged is answered without the screen.
                NetworkEvent::CodeOfConduct { text } => {
                    if self
                        .joined_server
                        .as_ref()
                        .is_some_and(|server| server.has_accepted_code_of_conduct(&text))
                    {
                        connection
                            .packet_tx
                            .send(pomme_protocol::serverbound::GamePacket::AcceptCodeOfConduct);
                    } else {
                        game.code_of_conduct = Some(
                            eternal_client_core::ui::code_of_conduct::CodeOfConduct::new(text),
                        );
                    }
                }
                NetworkEvent::ContainerClosed => {
                    // Vanilla closes whatever menu is open regardless of the
                    // packet's container id, and with it any screen.
                    tracing::info!("The server closed the open menu");
                    game.close_sign_editor(&connection.packet_tx);
                    game.close_menu();
                    // The server initiated the close; don't echo one back.
                    game.container_was_open = None;
                    self.apply_cursor_grab(window, Some(game));
                }
                NetworkEvent::ChatMessage {
                    component,
                    secure_component,
                    missing_profile_component,
                    signature,
                    sender_uuid,
                    signed_body,
                    source,
                    tag,
                } => {
                    use eternal_text::text::format_component_spans_with_bindings;

                    // Eternal: mention highlight and ping (`ui::chat_mention`).
                    game.chat.set_mention_name(&self.user.username);
                    game.chat
                        .mark_next_own(sender_uuid.as_ref() == Some(&self.user.uuid));
                    let only_secure = game.chat.only_secure();
                    let component = if only_secure {
                        secure_component.unwrap_or(component)
                    } else {
                        component
                    };
                    let spans = format_component_spans_with_bindings(
                        &component,
                        [1.0; 4],
                        &self.input.key_bindings,
                    );
                    // Eternal: logged with its colours as `§` codes for the
                    // launcher.
                    tracing::info!(
                        "Chat: {}",
                        eternal_client_core::ui::chat_log::legacy_text(&spans)
                    );
                    // Eternal: "Incompatible client! Please use 26.4" from a
                    // proxy rejoins as that version (`net::protocol_hint`).
                    if sender_uuid.is_none() {
                        eternal_net_client::net::protocol_hint::observe(
                            &eternal_text::text_span::span_text(&spans),
                        );
                        if let Some(notice) =
                            eternal_net_client::net::protocol_hint::rejoin_notice()
                        {
                            game.chat
                                .push_message(vec![eternal_text::text_span::TextSpan::new(
                                    notice,
                                    [1.0, 1.0, 0.33, 1.0],
                                )]);
                        }
                    }
                    let plugin_hidden = !self.plugins.is_empty() && {
                        let text = eternal_text::text_span::span_text(&spans);
                        let mut env = eternal_client_core::plugins::Env {
                            player: Some(crate::app::plugin_hooks::player_info(game)),
                            ..Default::default()
                        };
                        self.plugins.dispatch(
                            eternal_plugin_api::event::CHAT_RECEIVED,
                            &text,
                            &mut env,
                        )
                    };
                    // Eternal: a hidden player's chat is dropped
                    // (`ui::social`).
                    let plugin_hidden = plugin_hidden
                        || eternal_client_core::ui::social::hides_message(
                            sender_uuid,
                            self.user.uuid,
                        );
                    if let (Some(sender_uuid), Some(body)) = (sender_uuid, signed_body) {
                        let now_ms = eternal_net_client::net::chat_security::now_ms();
                        let validation =
                            game.tab_list.players.get_mut(&sender_uuid).map(|player| {
                                player.validate_chat_message(
                                    &body,
                                    signature.as_ref(),
                                    game.server_enforces_secure_chat,
                                    now_ms,
                                )
                            });
                        match validation {
                            None | Some(PlayerChatValidation::Invalid) => {
                                if let Some(component) = missing_profile_component {
                                    let spans = format_component_spans_with_bindings(
                                        &component,
                                        [1.0; 4],
                                        &self.input.key_bindings,
                                    );
                                    game.chat.push_validation_error(spans, signature);
                                }
                            }
                            Some(validation) => {
                                // An accepted unsigned message loses its
                                // signature (vanilla `removeSignature`).
                                let signed = validation == PlayerChatValidation::Signed;
                                let signature = signature.filter(|_| signed);
                                if body.fully_filtered {
                                    game.chat.push_fully_filtered(signature);
                                } else {
                                    let tag = accepted_player_chat_tag(
                                        game.singleplayer && sender_uuid == self.user.uuid,
                                        signed,
                                        &body,
                                        now_ms,
                                        only_secure,
                                        &self.input.key_bindings,
                                    );
                                    if plugin_hidden {
                                        game.chat.push_message_hidden(signature, source, tag);
                                    } else {
                                        game.chat.push_message_with_source(
                                            spans, signature, source, tag,
                                        );
                                    }
                                }
                            }
                        }
                    } else if plugin_hidden {
                        game.chat.push_message_hidden(signature, source, tag);
                    } else {
                        game.chat
                            .push_message_with_source(spans, signature, source, tag);
                    }
                    // Eternal: a mention owes a quiet ping.
                    game.chat.mark_next_own(false);
                    if game.chat.take_mention_ping() {
                        eternal_client_core::ui::chat_mention::ping(&self.audio);
                    }
                }
                NetworkEvent::DeleteChatMessage { signature } => {
                    game.chat.ignore_pending(signature);
                    game.chat.delete_message(signature);
                }
                NetworkEvent::ActionBar { component } => {
                    let spans = eternal_text::text::format_component_spans_with_bindings(
                        &component,
                        [1.0; 4],
                        &self.input.key_bindings,
                    );
                    game.action_bar = Some((spans, game.tick_count));
                }
                NetworkEvent::ServerLinks { links } => {
                    game.server_links = links;
                }
                NetworkEvent::OpenSignEditor { pos, is_front_text } => {
                    if let Some(editor) = game.sign_editor_for(pos, is_front_text) {
                        self.replace_screen(connection, game);
                        game.close_menu();
                        game.sign_editor = Some(editor);
                        self.apply_cursor_grab(window, Some(game));
                    }
                }
                NetworkEvent::ShowDialog { dialog } => {
                    // The screen under the dialog is vanilla's
                    // `previousScreen`: it keeps its state (an open container
                    // included) and comes back when the dialog closes.
                    // TODO: a sign editor under it sends its lines here, as
                    // `setScreen` runs its `removed()`, and again on closing.
                    if game.open_server_dialog(dialog) {
                        self.apply_cursor_grab(window, Some(game));
                    }
                }
                // `clearDialog` closes a dialog screen only; a
                // `WaitingForResponseScreen` stays up for its own Back button.
                NetworkEvent::ClearDialog => {
                    if game
                        .server_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.is_dialog())
                    {
                        game.server_dialog = None;
                        self.apply_cursor_grab(window, Some(game));
                    }
                }
                NetworkEvent::BossBarUpdate { id, op } => {
                    game.boss_bars.apply(id, op);
                }
                // Eternal: for the Statistics screen.
                NetworkEvent::Stats(stats) => {
                    game.progress.apply_stats(stats);
                }
                NetworkEvent::AdvancementsUpdate(update) => {
                    game.toasts.apply_advancements(*update);
                }
                NetworkEvent::RecipeBookAdd { entries, replace } => {
                    game.recipe_book.apply_add(entries, replace);
                }
                NetworkEvent::RecipeBookRemove { ids } => {
                    game.recipe_book.remove(ids);
                }
                NetworkEvent::RecipeBookSettings(settings) => {
                    game.recipe_book.apply_settings(settings);
                }
                NetworkEvent::RecipeData(data) => {
                    game.recipe_book.data = data;
                }
                NetworkEvent::GhostRecipe(ghost) => {
                    use crate::app::phases::in_game::ContainerScreen;

                    let active_recipe_container = if game.inventory_open {
                        Some(0)
                    } else {
                        game.open_container.as_ref().and_then(|container| {
                            matches!(
                                container.screen,
                                ContainerScreen::CraftingTable | ContainerScreen::Furnace(_)
                            )
                            .then_some(container.id)
                        })
                    };
                    if active_recipe_container == Some(ghost.container_id) {
                        game.recipe_book.ghost_recipe = Some(*ghost);
                    }
                }
                NetworkEvent::RecipeToastAdd { entries } => {
                    game.toasts.add_recipes(entries);
                }
                NetworkEvent::TitleText { spans } => {
                    game.title.set_title(spans);
                }
                NetworkEvent::SubtitleText { spans } => {
                    game.title.set_subtitle(spans);
                }
                NetworkEvent::TitlesAnimation {
                    fade_in,
                    stay,
                    fade_out,
                } => {
                    game.title.set_times(fade_in, stay, fade_out);
                }
                NetworkEvent::ClearTitles { reset_times } => {
                    game.title.clear(reset_times);
                }
                NetworkEvent::ScoreboardObjective {
                    name,
                    display,
                    number_format,
                } => {
                    game.scoreboard.set_objective(name, display, number_format);
                }
                NetworkEvent::ScoreboardDisplay { name } => {
                    game.scoreboard.set_display(name);
                }
                NetworkEvent::ScoreboardScore {
                    owner,
                    objective,
                    score,
                    display,
                    number_format,
                } => {
                    game.scoreboard
                        .set_score(owner, objective, score, display, number_format);
                }
                NetworkEvent::ScoreboardReset { owner, objective } => {
                    game.scoreboard.reset_score(&owner, objective.as_deref());
                }
                NetworkEvent::ScoreboardTeam {
                    name,
                    display_name,
                    prefix,
                    suffix,
                    color,
                    fill_color,
                    collision_rule,
                    name_tag_visibility,
                    options,
                    members,
                } => {
                    game.scoreboard.set_team(
                        name,
                        display_name,
                        prefix,
                        suffix,
                        color,
                        fill_color,
                        collision_rule,
                        name_tag_visibility,
                        options,
                        members,
                    );
                }
                NetworkEvent::ScoreboardTeamMembers {
                    name,
                    members,
                    join,
                } => {
                    game.scoreboard.update_team_members(&name, members, join);
                }
                NetworkEvent::ScoreboardTeamRemoved { name } => {
                    game.scoreboard.remove_team(&name);
                }
                NetworkEvent::CommandTree { tree } => {
                    game.command_tree = Some(tree);
                }
                NetworkEvent::CommandSuggestions { id, start, options } => {
                    game.chat.apply_server_suggestions(
                        id,
                        start,
                        options,
                        game.command_tree.as_deref(),
                    );
                }
                NetworkEvent::BlockUpdate { pos, state } => {
                    apply_server_block(game, &self.audio, &mut priority_remesh, pos, state);
                }
                NetworkEvent::SectionBlocksUpdate { updates } => {
                    for (pos, state) in updates {
                        apply_server_block(game, &self.audio, &mut priority_remesh, pos, state);
                    }
                }
                NetworkEvent::BlockEntitySync { chunk_pos, entries } => {
                    game.chunk_store.block_entities.remove_column(chunk_pos);
                    game.block_entity_anim.drop_chunk(chunk_pos.x, chunk_pos.z);
                    for (pos, kind, nbt) in entries {
                        if kind == pomme_registry::builtin::BlockEntityKind::Piston {
                            let piston = eternal_game::world::piston::MovingPiston::from_nbt(
                                &nbt,
                                game.block_registry.block_state_table(),
                            );
                            game.block_entity_anim.pistons.insert(pos, piston);
                        }
                        game.chunk_store.block_entities.insert(
                            pos,
                            eternal_game::world::block_entity::StoredBlockEntity::loaded(
                                kind,
                                nbt,
                                &game.registries,
                            ),
                        );
                    }
                }
                NetworkEvent::BlockEntityUpdate { pos, kind, nbt } => {
                    let chunk_pos = eternal_world::position::ChunkPos::containing(pos);
                    if game.chunk_store.get_chunk(&chunk_pos).is_some() {
                        let entity = eternal_game::world::block_entity::StoredBlockEntity::loaded(
                            kind,
                            nbt,
                            &game.registries,
                        )
                        .load_over(game.chunk_store.block_entities.get(&pos));
                        game.chunk_store.block_entities.insert(pos, entity);
                    }
                }
                NetworkEvent::BlockEvent {
                    pos,
                    action_id,
                    action_parameter,
                } => {
                    // Vanilla `Level.blockEvent` hands the event to the block
                    // the client has there.
                    let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
                    if eternal_game::world::piston::is_piston_base(
                        game.block_registry.block_state_table(),
                        state,
                    ) {
                        let mut level = ClientPistonLevel::new(game, &mut priority_remesh);
                        eternal_game::world::piston::trigger_event(
                            &mut level,
                            pos,
                            action_id,
                            action_parameter,
                        );
                        for (pos, state) in std::mem::take(&mut level.destroyed) {
                            block_break_effect(&self.audio, game, pos, state);
                        }
                    } else if let Some(gateway) = game
                        .chunk_store
                        .block_entities
                        .get_mut(&pos)
                        .and_then(|entity| entity.gateway.as_mut())
                    {
                        gateway.trigger_event(action_id);
                    } else if let Some(spawner) = game
                        .chunk_store
                        .block_entities
                        .get_mut(&pos)
                        .and_then(|entity| entity.spawner.as_mut())
                    {
                        spawner.trigger_event(action_id);
                    } else if let Some(entity) = game
                        .chunk_store
                        .block_entities
                        .get_mut(&pos)
                        .filter(|entity| entity.kind == BlockEntityKind::DecoratedPot)
                    {
                        entity.pot_wobble = PotWobble::from_event(
                            action_id,
                            action_parameter,
                            game.sky_state.game_time as i64,
                        )
                        .or(entity.pot_wobble);
                    } else if let Some(
                        eternal_game::world::block_entity_client::ClientState::Bell(bell),
                    ) = game
                        .chunk_store
                        .block_entities
                        .client_state_mut(&pos)
                        .map(|entity| &mut entity.client)
                    {
                        // Eternal: a rung bell shakes
                        // (`BellBlockEntity.triggerEvent`).
                        bell.trigger_event(action_id, action_parameter);
                    } else if action_id == 1 {
                        // Chest/shulker: the open-viewer count.
                        game.block_entity_anim.set_open_count(pos, action_parameter);
                    }
                }
                NetworkEvent::PlaySound {
                    sound,
                    category,
                    pos,
                    volume,
                    pitch,
                    seed,
                } => {
                    self.audio
                        .play_world_sound(&sound, category, pos, volume, pitch, seed);
                }
                NetworkEvent::PlayEntitySound {
                    sound,
                    category,
                    entity_id,
                    volume,
                    pitch,
                    seed,
                } => {
                    play_entity_sound(
                        &mut self.audio,
                        game,
                        entity_id,
                        &sound,
                        category,
                        volume,
                        pitch,
                        seed,
                    );
                }
                NetworkEvent::StopSound { sound_id, category } => {
                    self.audio.stop_sounds(sound_id.as_deref(), category);
                }
                NetworkEvent::GameModeChanged {
                    game_mode,
                    previous,
                } => {
                    tracing::info!("Game mode changed to {game_mode}");
                    // Vanilla `setLocalMode`: an in-game change records the
                    // replaced mode; login/respawn set it from the packet.
                    match previous {
                        Some(p) => game.previous_game_mode = p,
                        None if game_mode != game.player.game_mode => {
                            game.previous_game_mode = Some(game.player.game_mode);
                        }
                        None => {}
                    }
                    game.player.game_mode = game_mode;
                    // Vanilla GameType.updatePlayerAbilities, applied locally
                    // on setLocalMode (no packet).
                    // TODO: the instabuild/invulnerable/may_build halves
                    match game_mode {
                        // Creative grants flight but leaves `flying` untouched.
                        1 => game.player.may_fly = true,
                        3 => {
                            game.player.may_fly = true;
                            game.player.flying = true;
                        }
                        _ => {
                            game.player.may_fly = false;
                            game.player.flying = false;
                        }
                    }
                    if game.inventory_open || game.creative_inventory_open {
                        // Vanilla's two inventory screens swap on
                        // `hasInfiniteMaterials` alone, so a spectator keeps
                        // the survival one.
                        if game_mode == 1 {
                            if game.inventory_open {
                                game.recipe_book_ui
                                    .reset_for_closed_screen(&mut game.recipe_book);
                            }
                            game.inventory_open = false;
                            if !game.creative_inventory_open {
                                game.open_creative_inventory();
                            }
                        } else {
                            game.inventory_open = true;
                            game.close_creative_inventory();
                        }
                    }
                }
                NetworkEvent::PlayerAbilitiesChanged {
                    flying,
                    can_fly,
                    flying_speed,
                    walking_speed,
                } => {
                    game.player.flying = flying;
                    game.player.may_fly = can_fly;
                    game.player.fly_speed = flying_speed;
                    game.player.walk_speed = walking_speed;
                }
                NetworkEvent::ServerViewDistance { distance } => {
                    game.set_server_view_distance(distance)
                }
                NetworkEvent::TickingState { tick_rate, frozen } => {
                    game.tick_rate.set_state(tick_rate, frozen);
                }
                NetworkEvent::EnabledFeatures {
                    minecart_improvements,
                } => {
                    game.non_living_store
                        .set_experimental_minecarts(minecart_improvements);
                }
                NetworkEvent::MinecartSteps { id, steps } => {
                    game.non_living_store.add_minecart_steps(id, &steps);
                }
                NetworkEvent::TickingStep { ticks } => {
                    game.tick_rate.set_frozen_ticks_to_run(ticks);
                }
                NetworkEvent::ServerSimulationDistance { distance } => {
                    tracing::info!("Server simulation distance: {distance}");
                    game.server_simulation_distance = distance;
                }
                NetworkEvent::BlockChangedAck { seq } => {
                    let mut ack_dirty: Vec<eternal_world::position::BlockPos> = Vec::new();
                    let player_aabb = game.player.bounding_box();
                    let snap = game.interaction.acknowledge(
                        game.block_registry.block_state_table(),
                        seq,
                        &game.chunk_store,
                        player_aabb,
                        &mut ack_dirty,
                    );
                    if let Some(snap) = snap {
                        game.player.position = snap.into();
                        game.player.prev_position = game.player.position;
                    }
                    let min_y = game.chunk_store.min_y();
                    let n = game.chunk_store.section_count();
                    for b in ack_dirty {
                        game.light_engine.block_dirty(b.x, b.y, b.z);
                        dirty_sections_for_block(&mut priority_remesh, b.x, b.y, b.z, min_y, n);
                    }
                }
                NetworkEvent::TimeUpdate { game_time, clocks } => {
                    game.sky_state.game_time = game_time;
                    game.clocks.handle_updates(game_time, clocks);
                    game.sync_day_time();
                }
                NetworkEvent::WeatherUpdate(weather) => {
                    // Mirrors vanilla ClientPacketListener.handleGameEvent: the
                    // server drives the level, the client just applies it.
                    use eternal_net_client::net::Weather;
                    match weather {
                        Weather::StartRaining => game.sky_state.rain_level = 0.0,
                        Weather::StopRaining => game.sky_state.rain_level = 1.0,
                        Weather::RainLevel(level) => game.sky_state.rain_level = level,
                        Weather::ThunderLevel(level) => game.sky_state.thunder_level = level,
                    }
                }
                NetworkEvent::InitializeBorder(init) => {
                    // Eternal: the border tells lobbies and maps apart.
                    game.world_key
                        .note_border(init.center_x, init.center_z, init.new_size);
                    game.world_border.initialize(init)
                }
                // Eternal: filled maps.
                NetworkEvent::MapItemData(update) => game.maps.apply(update),
                NetworkEvent::SetBorderCenter { center_x, center_z } => {
                    game.world_border.set_center(center_x, center_z);
                }
                NetworkEvent::SetBorderLerpSize {
                    old_size,
                    new_size,
                    lerp_ticks,
                } => {
                    game.world_border
                        .lerp_size_between(old_size, new_size, lerp_ticks);
                }
                NetworkEvent::SetBorderSize { size } => game.world_border.set_size(size),
                NetworkEvent::SetBorderWarningDelay { warning_time } => {
                    game.world_border.set_warning_time(warning_time);
                }
                NetworkEvent::SetBorderWarningDistance { warning_blocks } => {
                    game.world_border.set_warning_blocks(warning_blocks);
                }
                NetworkEvent::EntitySpawned {
                    id,
                    uuid,
                    entity_type,
                    position,
                    velocity,
                    x_rot_deg,
                    y_rot_deg,
                    head_y_rot_deg,
                    data,
                } => {
                    // `ClientLevel.addEntity` drops whatever held the id.
                    if game.entity_kinds.contains_key(&id) {
                        self.remove_entities(renderer, game, &[id]);
                    }
                    game.entity_positions.insert(id, position);
                    game.entity_kinds.insert(id, entity_type);
                    game.silent_entities.remove(&id);
                    if eternal_game::entity::is_living_mob(&entity_type) {
                        // A boat isn't living: it has no head yaw, only its
                        // own.
                        let y_rot = if eternal_game::entity::is_boat(entity_type) {
                            y_rot_deg
                        } else {
                            head_y_rot_deg
                        };
                        game.entity_store.spawn_living(
                            id,
                            entity_type,
                            position,
                            LookDirection::new(y_rot, x_rot_deg),
                            uuid,
                        );
                        if entity_type == pomme_registry::builtin::EntityKind::Player {
                            let info = game.tab_list.players.get(&uuid);
                            if let Some(entity) = game.entity_store.living.get_mut(&id) {
                                entity.profile_name = info.map(|p| p.name.clone());
                            }
                            self.queue_player_skin(uuid, info.and_then(|p| p.textures.clone()));
                        }
                        // `Warden.recreateFromPacket`: data 1 spawns it
                        // emerging.
                        if entity_type == pomme_registry::builtin::EntityKind::Warden && data == 1 {
                            game.entity_store
                                .set_pose(id, eternal_game::entity::warden::POSE_EMERGING);
                        }
                    }
                    if entity_type == pomme_registry::builtin::EntityKind::Item {
                        game.item_entity_store
                            .spawn_item(id, uuid, position, velocity);
                    }
                    if eternal_game::entity::non_living::is_non_living(entity_type) {
                        game.non_living_store.spawn(
                            id,
                            entity_type,
                            uuid,
                            position,
                            velocity,
                            y_rot_deg,
                            x_rot_deg,
                            data,
                        );
                        if is_minecart(entity_type)
                            && let Some(sound) = MinecartSound::start(&self.audio, position)
                            && let Some(replaced) = game.minecart_sounds.insert(id, sound)
                        {
                            replaced.stop(&self.audio);
                        }
                        if data == game.player.entity_id
                            || game.entity_store.living.contains_key(&data)
                        {
                            game.non_living_store.set_owner(id, data);
                        }
                        // `Painting.defineSynchedData`'s default, registry
                        // entry 0, which the server never sends.
                        if entity_type == pomme_registry::builtin::EntityKind::Painting {
                            let shape = painting_shape(&game.registries, &DEFAULT_PAINTING);
                            game.non_living_store.set_painting(id, shape);
                        }
                        sync_hanging_position(game, id);
                    }
                }
                NetworkEvent::EntityMoved {
                    id,
                    dx,
                    dy,
                    dz,
                    on_ground,
                } => {
                    // Vanilla `handleMoveEntity`: an entity this client moves
                    // only takes the position as the base later moves decode
                    // against.
                    if game.steered_boat() == Some(id) {
                        game.entity_store.shift_living_base(id, dvec3(dx, dy, dz));
                    } else {
                        game.entity_store
                            .move_living_delta(id, dx, dy, dz, on_ground);
                        game.item_entity_store.move_delta(id, dx, dy, dz, on_ground);
                        self.move_tracked_entity(game, id, dvec3(dx, dy, dz), on_ground);
                    }
                }
                NetworkEvent::EntityMovedRotated {
                    id,
                    dx,
                    dy,
                    dz,
                    y_rot_deg,
                    x_rot_deg,
                    on_ground,
                } => {
                    if game.steered_boat() == Some(id) {
                        game.entity_store.shift_living_base(id, dvec3(dx, dy, dz));
                    } else {
                        game.entity_store
                            .move_living_delta(id, dx, dy, dz, on_ground);
                        game.entity_store
                            .rotate_living(id, y_rot_deg, x_rot_deg, on_ground);
                        game.non_living_store
                            .rotate(id, y_rot_deg, x_rot_deg, on_ground);
                        game.item_entity_store.move_delta(id, dx, dy, dz, on_ground);
                        self.move_tracked_entity(game, id, dvec3(dx, dy, dz), on_ground);
                    }
                }
                NetworkEvent::EntityRotated {
                    id,
                    y_rot_deg,
                    x_rot_deg,
                    on_ground,
                } => {
                    if game.steered_boat() != Some(id) {
                        game.entity_store
                            .rotate_living(id, y_rot_deg, x_rot_deg, on_ground);
                        game.non_living_store
                            .rotate(id, y_rot_deg, x_rot_deg, on_ground);
                    }
                }
                NetworkEvent::EntityMotion { id, velocity } => {
                    // Vanilla `Entity.lerpMotion` sets velocity; the local
                    // player lives outside the entity stores.
                    if id == game.player.entity_id {
                        game.player.velocity = velocity.into();
                    } else {
                        game.item_entity_store.set_motion(id, velocity);
                        game.entity_store.set_living_motion(id, velocity);
                        game.non_living_store.set_motion(id, velocity);
                    }
                }
                NetworkEvent::PlayerKnockback { delta } => {
                    // Vanilla `handleExplosion`:
                    // `LocalPlayer.addDeltaMovement`.
                    *game.player.velocity += delta;
                }
                // 26.4 sends an explosion's knockback this way. Other
                // entities follow the server's positions, so only the local
                // player, whose physics the client runs, takes it.
                NetworkEvent::EntityImpulse { id, impulse } => {
                    if id == game.player.entity_id {
                        *game.player.velocity += impulse;
                    }
                }
                NetworkEvent::ItemCooldown { group, duration } => {
                    game.interaction.item_cooldowns.set(group, duration);
                }
                NetworkEvent::EntityTeleported {
                    id,
                    position,
                    velocity,
                    y_rot_deg,
                    x_rot_deg,
                    on_ground,
                } => {
                    // `handleEntityPositionSync` (no velocity) only moves the
                    // base of an entity this client moves; a teleport still
                    // moves it.
                    if velocity.is_none() && game.steered_boat() == Some(id) {
                        game.entity_store.set_living_base(id, position);
                    } else {
                        game.entity_store.teleport_living(id, position, on_ground);
                        game.entity_store
                            .rotate_living(id, y_rot_deg, x_rot_deg, on_ground);
                        if let Some(velocity) = velocity {
                            game.entity_store.set_living_motion(id, velocity);
                        }
                        game.item_entity_store
                            .teleport(id, position, velocity, on_ground);
                        game.non_living_store.teleport(id, position, velocity);
                        game.non_living_store
                            .rotate(id, y_rot_deg, x_rot_deg, on_ground);
                        game.entity_positions.insert(id, position);
                        sync_hanging_position(game, id);
                        self.audio
                            .update_entity_sound_position(id, game.entity_positions[&id]);
                    }
                }
                NetworkEvent::LevelEvent {
                    event_type,
                    pos,
                    data,
                } => {
                    // Vanilla `LevelEventHandler` case 2001 (block break).
                    // The server excludes the breaking player from the
                    // broadcast; the local break's effects come from
                    // `predict_destroy`. TODO: the other level events.
                    // 1010/1011 (jukebox start/stop) only notify nearby
                    // entities so far. TODO: the song itself and the
                    // now-playing HUD line.
                    if event_type == 1010 || event_type == 1011 {
                        game.entity_store
                            .set_record_playing_nearby(pos, event_type == 1010);
                    }
                    // Eternal: `LevelEventHandler` case 1009, a fire put out.
                    if event_type == 1009 {
                        let c = pos.center();
                        self.audio.play_world_sound(
                            &eternal_audio::SoundRef::event("block.fire.extinguish"),
                            eternal_audio::CATEGORY_BLOCKS,
                            eternal_core::components::Position::new(c.x, c.y, c.z),
                            0.5,
                            2.6 + (fastrand::f32() - fastrand::f32()) * 0.8,
                            fastrand::u64(..),
                        );
                    }
                    if event_type == MOB_SPAWN_PARTICLES_EVENT {
                        for _ in 0..MOB_SPAWN_PARTICLE_PAIRS {
                            let offset = || (fastrand::f64() - 0.5) * 2.0;
                            let at = pos.center() + dvec3(offset(), offset(), offset());
                            game.particle_store
                                .add_spawner_particles(at, renderer.camera_render_position());
                        }
                    }
                    if event_type == 2001
                        && let Some(state) = game.block_registry.block_state_table().try_state(data)
                    {
                        block_break_effect(&self.audio, game, pos, state);
                    }
                }
                NetworkEvent::LevelParticles {
                    kind,
                    override_limiter,
                    pos,
                    x_dist,
                    y_dist,
                    z_dist,
                    max_speed,
                    count,
                } => {
                    game.particle_store.add_particles_from_packet(
                        kind,
                        override_limiter,
                        pos,
                        glam::dvec3(x_dist as f64, y_dist as f64, z_dist as f64),
                        max_speed as f64,
                        count,
                        renderer.camera_render_position(),
                    );
                }
                NetworkEvent::TrackExplosion(explosion) => {
                    game.particle_store.track_explosion(explosion);
                }
                NetworkEvent::EntitiesRemoved { ids } => {
                    self.remove_entities(renderer, game, &ids);
                }
                NetworkEvent::EntityHeadRotation {
                    id,
                    head_y_rot_deg: head_y_rot,
                } => {
                    game.entity_store.update_head_rotation(id, head_y_rot);
                }
                NetworkEvent::EntityItemData {
                    id,
                    index,
                    item_name,
                    item_id,
                    damage,
                    count,
                    stack,
                } => {
                    if game.non_living_store.contains(id) {
                        game.non_living_store.set_item(id, index, Some(stack));
                        sync_hanging_position(game, id);
                    } else if index == 8 {
                        // `ItemEntity.DATA_ITEM`.
                        game.item_entity_store
                            .set_item_data(id, item_name, item_id, damage, count, stack);
                    }
                }
                NetworkEvent::EntityItemCleared { id, index } => {
                    if index == 8 {
                        game.item_entity_store.clear_item(id);
                    }
                    game.non_living_store.set_item(id, index, None);
                    sync_hanging_position(game, id);
                }
                NetworkEvent::PaintingVariant { id, variant } => {
                    let shape = painting_shape(&game.registries, &variant);
                    game.non_living_store.set_painting(id, shape);
                    sync_hanging_position(game, id);
                }
                NetworkEvent::EntityData { id, index, value } => {
                    if index == 4
                        && let eternal_game::entity::MetaValue::Bool(silent) = &value
                    {
                        if *silent {
                            game.silent_entities.insert(id);
                            self.audio.stop_entity_sounds(id);
                        } else {
                            game.silent_entities.remove(&id);
                        }
                    }
                    if id == game.player.entity_id {
                        use eternal_game::entity::MetaValue::{Byte, Int, OptionalUnsignedInt};
                        let player_index = eternal_game::entity::normalize_player_index(
                            pomme_registry::builtin::EntityKind::Player,
                            index,
                        );
                        match (index, &value) {
                            (0, Byte(flags)) => game.player.sync_shared_flags(*flags),
                            (1, Int(air)) => game.player.air_supply = *air,
                            (7, Int(ticks)) => game.player.ticks_frozen = *ticks, // Eternal
                            (8, Byte(flags)) => {
                                game.interaction.sync_using_item_flag(flags & 1 != 0)
                            }
                            (_, Byte(parts)) if player_index == 16 => {
                                game.player.skin_parts = *parts
                            }
                            (_, OptionalUnsignedInt(variant))
                                if matches!(player_index, 19 | 20) =>
                            {
                                game.player.shoulder_parrots[usize::from(player_index == 20)] =
                                    variant.and_then(|v| u8::try_from(v).ok());
                            }
                            _ => {}
                        }
                    }
                    game.item_entity_store.apply_entity_data(id, index, value);
                    game.entity_store.apply_entity_data(id, index, value);
                    game.non_living_store.apply_entity_data(id, index, value);
                    // `HangingEntity.DATA_DIRECTION` moves its centre.
                    sync_hanging_position(game, id);
                }
                NetworkEvent::EntityPose { id, pose } => {
                    game.entity_store.set_pose(id, pose);
                    game.non_living_store.set_pose(id);
                }
                NetworkEvent::SetCamera { id } => {
                    if id == game.player.entity_id {
                        game.set_camera(None);
                    } else if game.entity_store.living.contains_key(&id) {
                        game.set_camera(Some(id));
                    }
                }
                NetworkEvent::EntitySleepingPos { id, pos } => {
                    game.entity_store.set_sleeping_pos(id, pos);
                    if id == game.player.entity_id {
                        game.player.set_sleeping_pos(pos);
                    }
                }
                NetworkEvent::EntityWakeUp { id } => {
                    // TODO: vanilla `stopSleeping` also stands a remote sleeper
                    // up beside the bed, facing it, with pitch 0.
                    game.entity_store.set_sleeping_pos(id, None);
                    if id == game.player.entity_id {
                        game.player.wake_up();
                    }
                }
                NetworkEvent::SheepEatStart { id } => {
                    game.entity_store.start_sheep_eat(id);
                }
                NetworkEvent::FinishUseItem { id } => {
                    // Vanilla sends event 9 only to the eater; remote players'
                    // eating effects come from each client simulating their use
                    // ticks off entity flags (TODO, with third-person items).
                    if id == game.player.entity_id {
                        game.interaction.complete_using(
                            &self.audio,
                            &mut game.particle_store,
                            game.player.position.into(),
                            game.player.eye_pos().into(),
                            game.player.look_dir,
                        );
                    }
                }
                NetworkEvent::EntityVariant { id, kind, variant } => {
                    game.entity_store.set_variant(id, kind, variant);
                }
                NetworkEvent::WolfShaking { id, shaking } => {
                    game.entity_store.set_wolf_shaking(id, shaking);
                }
                NetworkEvent::RabbitJump { id } => {
                    game.entity_store.start_rabbit_jump(id);
                }
                NetworkEvent::SnifferDigging { id } => {
                    crate::app::sniffer::start_digging_sound(&mut self.audio, game, id);
                }
                // `LocalPlayer.handleEntityEvent`.
                NetworkEvent::PermissionLevel { id, level } => {
                    if id == game.player.entity_id {
                        game.player.permission_level = level;
                    }
                }
                NetworkEvent::FoxEat { id } => {
                    if let Some(fox) = game.entity_store.living.get(&id)
                        && let Some(texture) = mouth_item_texture(fox)
                    {
                        game.particle_store.add_fox_eating_particles(
                            &texture,
                            fox.position.into(),
                            fox.look_dir,
                            renderer.camera_render_position(),
                        );
                    }
                }
                // `Armadillo.handleEntityEvent`: a local sound at its position.
                NetworkEvent::ArmadilloPeek { id } => {
                    if let Some(pos) = game.entity_store.armadillo_peek(id) {
                        self.audio.play_world_sound(
                            &eternal_audio::SoundRef::event("entity.armadillo.peek"),
                            eternal_audio::CATEGORY_NEUTRAL,
                            pos,
                            1.0,
                            1.0,
                            fastrand::u64(..),
                        );
                    }
                }
                NetworkEvent::GoatRam { id, lowering } => {
                    game.entity_store.set_goat_lowering_head(id, lowering);
                }
                NetworkEvent::SquidTentacleReset { id } => {
                    game.entity_store.squid_tentacle_reset(id);
                }
                // `ArmorStand.handleEntityEvent` plays it even for a silent
                // stand.
                NetworkEvent::ArmorStandHit { id } => {
                    let game_time = game.sky_state.game_time as i64;
                    if let Some(pos) = game.entity_store.armor_stand_hit(id, game_time) {
                        self.audio.play_world_sound(
                            &eternal_audio::SoundRef::event("entity.armor_stand.hit"),
                            eternal_audio::CATEGORY_NEUTRAL,
                            pos,
                            0.3,
                            1.0,
                            fastrand::u64(..),
                        );
                    }
                }
                NetworkEvent::DisplayText { id, spans } => {
                    game.non_living_store.set_display_text(id, spans);
                }
                NetworkEvent::GolemPunch { id } => {
                    game.entity_store.golem_punch(id);
                    self.mob_event(game, id, 4);
                }
                NetworkEvent::MobEvent { id, event } => self.mob_event(game, id, event),
                NetworkEvent::GolemOfferFlower { id, offering } => {
                    game.entity_store.set_golem_offering_flower(id, offering);
                }
                NetworkEvent::VillagerData {
                    id,
                    kind,
                    profession,
                    level,
                } => {
                    game.entity_store
                        .set_villager_data(id, kind, profession, level);
                }
                NetworkEvent::EntityCustomName { id, name, spans } => {
                    game.entity_store.set_custom_name(id, name, spans);
                }
                // Eternal: `ClientMannequin.updateSkin` on a new profile.
                NetworkEvent::MannequinProfile { id, profile } => {
                    let request = game
                        .entity_store
                        .living
                        .get_mut(&id)
                        .and_then(|entity| entity.mannequin.as_deref_mut())
                        .map(|mannequin| {
                            mannequin.profile = profile;
                            (mannequin.skin_uuid(), mannequin.skin_request())
                        });
                    if let Some((key, Some(request))) = request {
                        self.queue_mannequin_skin(key, request);
                    }
                }
                NetworkEvent::MannequinDescription { id, spans } => {
                    if let Some(mannequin) = game
                        .entity_store
                        .living
                        .get_mut(&id)
                        .and_then(|entity| entity.mannequin.as_deref_mut())
                    {
                        mannequin.description = spans.map(Some);
                    }
                }
                NetworkEvent::EntitySwing { id, hand } => {
                    if id == game.player.entity_id {
                        game.interaction.start_swing(hand);
                    } else {
                        game.entity_store.start_swing(id);
                    }
                }
                // Eternal: a broken tool or armour piece.
                NetworkEvent::EquipmentBreak { id, slot } => {
                    crate::app::equipment_break::handle(
                        &self.audio,
                        game,
                        self.input.selected_slot(),
                        id,
                        slot,
                    );
                }
                NetworkEvent::EntityDamaged { id, damage_type } => {
                    // Eternal: `handleDamageEvent` plays the hurt sound.
                    crate::app::combat_sounds::damaged(&self.audio, game, id, damage_type);
                    hurt_entity(game, id, None)
                }
                NetworkEvent::HurtAnimation { id, yaw } => hurt_entity(game, id, Some(yaw)),
                // Eternal: combat particles.
                NetworkEvent::CombatHit { id, magic } => {
                    crate::app::combat_effects::combat_hit(game, id, magic)
                }
                NetworkEvent::DeathPoof { id } => crate::app::combat_effects::death_poof(
                    game,
                    id,
                    renderer.camera_render_position(),
                ),
                NetworkEvent::FireworkBurst { id } => crate::app::combat_effects::firework_burst(
                    game,
                    &self.audio,
                    id,
                    renderer.camera_render_position(),
                ),
                NetworkEvent::EntityDied { id } => {
                    // Eternal: `getDeathSound`, played client side.
                    crate::app::combat_sounds::died(&self.audio, game, id);
                    game.entity_store.mark_dead(id);
                    thrown_item_break(game, id, renderer.camera_render_position());
                }
                NetworkEvent::ItemPickedUp {
                    item_id,
                    collector_id,
                    amount,
                } => {
                    // No flight when the client lacks the collector.
                    let target_pos = crate::app::phases::in_game::pickup_target(
                        &game.player,
                        &game.entity_store,
                        collector_id,
                    );
                    // An orb or arrow here, else an item entity.
                    let orb = game
                        .non_living_store
                        .get(item_id)
                        .map(|e| e.kind == pomme_registry::builtin::EntityKind::ExperienceOrb);
                    let from = match orb {
                        Some(_) => game
                            .non_living_store
                            .pickup(item_id, target_pos.map(|target| (collector_id, target))),
                        None => game.item_entity_store.pickup(item_id, target_pos, amount),
                    };
                    // `handleTakeItemEntity` plays these client-side: an orb's,
                    // else the item one.
                    if let Some(from) = from
                        && !game.silent_entities.contains(&item_id)
                    {
                        let (sound, volume, spread, pitch) = if orb == Some(true) {
                            ("entity.experience_orb.pickup", 0.1, 0.35, 0.9)
                        } else {
                            ("entity.item.pickup", 0.2, 1.4, 2.0)
                        };
                        let pitch = (fastrand::f32() - fastrand::f32()) * spread + pitch;
                        self.audio.play_world_sound(
                            &eternal_audio::SoundRef::event(sound),
                            eternal_audio::CATEGORY_PLAYERS,
                            from,
                            volume,
                            pitch,
                            fastrand::u64(..),
                        );
                    }
                    // Picking an arrow up removes it; an orb waits for the
                    // server.
                    if orb == Some(false) {
                        self.remove_entities(renderer, game, &[item_id]);
                    }
                }
                NetworkEvent::PlayerLogin {
                    entity_id,
                    hardcore,
                    show_death_screen,
                    online_mode,
                } => {
                    // Marks from before this login were the last session's.
                    game.chat.new_chat_session();
                    connection.packet_tx.chat_login(online_mode);
                    game.recipe_book_ui
                        .reset_for_closed_screen(&mut game.recipe_book);
                    game.recipe_book.reset_for_login();
                    game.player.entity_id = entity_id;
                    game.set_camera(None);
                    game.hardcore = hardcore;
                    game.online_mode = online_mode;
                    game.show_death_screen = show_death_screen;
                    // The fresh LocalPlayer starts from supplier defaults.
                    game.player.attributes = AttributeMap::player();
                    sync_player_attribute_mirrors(&mut game.player, |_| false);
                    // Vanilla `handleLogin` builds a new LocalPlayer on slot 0,
                    // with the server's SetHeldSlot to follow. Ours lives in
                    // the app-wide input state, so a reconnect would otherwise
                    // report the last session's slot.
                    self.input.set_selected_slot(0);
                    game.start_level_load();
                    // `startWaitingForNewLevel` swaps in the level-loading
                    // screen, replacing a configuration-phase dialog.
                    game.configuring = false;
                    game.server_dialog = None;
                    self.apply_cursor_grab(window, Some(game));
                }
                NetworkEvent::SecureChatEnforced { enforced } => {
                    // TODO: the `UNSECURE_SERVER_WARNING` toast, once per
                    // connection when this is false (`handleLogin`; 1.20.x
                    // `handleServerData`). 1.20.x sends a placeholder false
                    // from `login` first, so wait for its `server_data`.
                    game.server_enforces_secure_chat = enforced;
                }
                NetworkEvent::PlayerScore { entity_id, score } => {
                    if entity_id == game.player.entity_id {
                        game.player.score = score;
                    }
                }
                NetworkEvent::PlayerAbsorption {
                    entity_id,
                    absorption,
                } => {
                    if entity_id == game.player.entity_id {
                        game.player.absorption = absorption;
                    }
                }
                NetworkEvent::PlayerRespawned {
                    keep_entity_data,
                    keep_attribute_modifiers,
                } => {
                    if !keep_entity_data {
                        game.player.absorption = 0.0;
                    }
                    game.dead = false;
                    game.set_camera(None);
                    // `startWaitingForNewLevel` replaces an open dialog here
                    // too.
                    game.server_dialog = None;
                    game.start_level_load();
                    game.player.reset_for_respawn(keep_entity_data);
                    // The old player is gone, and its glide's wind with it.
                    for wind in game.elytra_winds.drain(..) {
                        wind.stop(&self.audio);
                    }
                    for sound in game.riding_minecart_sounds.drain(..) {
                        sound.stop(&self.audio);
                    }
                    sync_respawn_attributes(&mut game.player, keep_attribute_modifiers);
                    game.interaction.reset_player_transients_for_respawn();
                    // A fresh LocalPlayer gets a fresh KeyboardInput and packet
                    // baselines even when bit 2 keeps its entity data, so a
                    // kept sprint flag re-sends START_SPRINTING next tick as
                    // vanilla does.
                    game.last_sent_input = PlayerInputState::default();
                    game.was_sprinting = false;
                    game.last_sent_pos = Position::default();
                    game.last_sent_look_dir = LookDirection::default();
                    game.last_sent_on_ground = false;
                    game.last_sent_horizontal_collision = false;
                    game.position_send_counter = 0;
                    game.reset_death_screen();
                    self.apply_cursor_grab(window, Some(game));
                }
                NetworkEvent::PlayerDied { player_id, message } => {
                    if player_id != game.player.entity_id {
                        continue;
                    }
                    // Eternal: where it happened, in chat.
                    let at = *game.player.position;
                    game.chat
                        .push_message(eternal_client_core::ui::chat_extras::death_line(
                            at.x,
                            at.y,
                            at.z,
                            &game.dimension,
                        ));
                    match death_route(game.show_death_screen) {
                        DeathRoute::ShowDeathScreen => {
                            self.open_death_screen(connection, window, game, Some(message));
                        }
                        DeathRoute::Respawn => {
                            game.death_message = message;
                            game.reset_death_screen();
                            self.send_respawn(connection, game);
                        }
                    }
                }
                // Vanilla `ClientCommonPacketListenerImpl.
                // handleResourcePackPush`.
                NetworkEvent::ResourcePackPush {
                    id,
                    url,
                    hash,
                    required,
                    prompt,
                } => {
                    let Some(url) = pack_url(&url) else {
                        send_pack_status(connection, id, ResourcePackAction::InvalidUrl);
                        continue;
                    };
                    let request = ServerPackRequest {
                        id,
                        url: url.to_owned(),
                        hash,
                    };
                    let status = self
                        .joined_server
                        .as_ref()
                        .map_or(ServerPackStatus::Prompt, |server| server.pack_status);
                    if status == ServerPackStatus::Prompt
                        || required && status == ServerPackStatus::Disabled
                    {
                        PackPrompt::add_or_update(&mut game.pack_prompt, request, required, prompt);
                    } else {
                        self.push_server_pack(connection, request);
                    }
                }
                // A server may pop an id it already popped, or never pushed.
                NetworkEvent::ResourcePackPop { id } => self.pop_server_packs(id, game, renderer),
                NetworkEvent::Reconfiguring => {
                    tracing::info!("Server re-entered configuration");
                    game.chat.new_chat_session();
                    game.set_block_tags(None);
                    self.audio.stop_all_sounds();
                    let ids: Vec<i32> = game.entity_store.living.keys().copied().collect();
                    self.remove_entities(renderer, game, &ids);
                    game.clear_entities();
                    // Eternal: a proxy's next server starts a new level:
                    // the last one's maps (whose ids it reuses), rules,
                    // spawn and completions don't carry over.
                    game.maps.clear();
                    // The connection's MOTD and icon stay.
                    let motd = game.server.motd.take();
                    let icon = game.server.icon.take();
                    game.server = Default::default();
                    game.server.motd = motd;
                    game.server.icon = icon;
                    game.action_bar = None;
                    game.waypoints = eternal_game::world::waypoints::WaypointMap::default();
                    // `ServerReconfigScreen` replaces any dialog or pack
                    // prompt, whose packs go unanswered; the server links carry
                    // over.
                    game.server_dialog = None;
                    game.pack_prompt = None;
                    game.code_of_conduct = None;
                    game.configuring = true;
                    // Vanilla `handleConfigurationStart` clears the level and
                    // its player: nothing is moved or ticked until the next
                    // server's login, so its anticheat sees no packets from
                    // the last world.
                    game.client_loaded = false;
                    game.level_load = None;
                    game.reset_sleep_for_level_teardown();
                    self.clear_server_ui(game, renderer);
                    self.apply_cursor_grab(window, Some(game));
                }
                NetworkEvent::Transfer {
                    host,
                    port,
                    cookies,
                } => {
                    // Eternal: vanilla `handleTransfer`; the app leaves this
                    // connection and joins the new address.
                    self.pending_transfer = Some((host, port, cookies));
                    disconnect_reason = Some("Transferring".to_owned());
                    self.clear_server_ui(game, renderer);
                }
                NetworkEvent::Disconnected { reason } => {
                    tracing::warn!("Disconnected: {reason}");
                    // Eternal: a kick naming the version to use rejoins as it.
                    eternal_net_client::net::protocol_hint::observe(&reason);
                    disconnect_reason = Some(reason);
                    self.clear_server_ui(game, renderer);
                }
                NetworkEvent::PlayerInfoUpdate { actions, entries } => {
                    if actions.add_player {
                        for entry in &entries {
                            self.queue_player_skin(entry.uuid, entry.textures.clone());
                        }
                    } else {
                        for entry in entries.iter().filter(|e| e.textures.is_some()) {
                            self.queue_player_skin(entry.uuid, entry.textures.clone());
                        }
                    }
                    game.tab_list.apply_update(&actions, &entries);
                }
                NetworkEvent::PlayerInfoRemove { uuids } => {
                    for uuid in &uuids {
                        if !game.entity_store.draws_skin(uuid) {
                            self.remove_player_skin(renderer, uuid);
                        }
                    }
                    game.tab_list.remove(&uuids);
                }
                NetworkEvent::TabListHeaderFooter { header, footer } => {
                    game.tab_list.set_header_footer(header, footer);
                }
            }
            if let Some(started) = chunk_packet {
                chunk_work += started.elapsed();
            }
        }

        // Eternal: one reload at a time; a finished download waits for it.
        let reload_busy = self.pending_reload.is_some();
        if let Some(pending) = self
            .pending_pack_download
            .take_if(|pending| !reload_busy && pending.handle.is_finished())
            && !pending.cancelled
            && disconnect_reason.is_none()
        {
            let result = pending.handle.join();
            // A failed required pack is left to the server: vanilla only
            // disconnects when the player declines its prompt.
            let action = match result {
                Err(_) => {
                    tracing::error!("Resource pack {} thread panicked", pending.id);
                    Some(ResourcePackAction::FailedDownload)
                }
                Ok(Err(e)) => {
                    tracing::error!("Resource pack {} failed: {e}", pending.id);
                    Some(ResourcePackAction::FailedDownload)
                }
                Ok(Ok(path)) => {
                    // Vanilla `ServerPackManager.onDownload`.
                    self.report_pack_status(connection, pending.id, ResourcePackAction::Downloaded);
                    // Vanilla acknowledges SuccessfullyLoaded only after the
                    // resources have been applied. Rebuild the live renderer
                    // (including shared-atlas chunk geometry) before replying.
                    // A failed preflight leaves the pack unregistered, as
                    // vanilla's `onFailure` drops it.
                    // Eternal: the models and atlas build on a worker; the
                    // swap and the status follow in `poll_reload`.
                    match self.activate_server_resource_pack(
                        pending.id,
                        &pending.hash,
                        path,
                        Renderer::prepare_resource_inputs,
                    ) {
                        Ok(inputs) => {
                            self.spawn_reload(inputs, ReloadFollowUp::ServerPack(pending.id));
                            None
                        }
                        Err(error) => {
                            tracing::error!(%error, id = %pending.id, "Resource pack reload failed");
                            Some(ResourcePackAction::FailedReload)
                        }
                    }
                }
            };
            if let Some(action) = action {
                self.report_pack_status(connection, pending.id, action);
                // `markExistingPacksAsRemoved`: the pack this one replaced goes
                // even when its replacement fails.
                self.pop_server_packs(Some(pending.id), game, renderer);
            }
        }

        if disconnect_reason.is_none() {
            self.start_next_server_pack();
        }

        let player_chunk = game.player_chunk();
        enqueue_edits(game, &priority_remesh);

        // Refresh the frustum tiers (throttled to camera movement / new loads),
        // then enqueue everything that needs meshing — visible-first, with
        // hidden columns backfilled at a bounded rate so the world still
        // completes. New chunk loads mark themselves dirty when their queued
        // light applies (GameState::update_light), which raises this flag.
        let loads_happened = std::mem::take(&mut game.pending_load_rescan);
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f32() * 1000.0;
        game.last_update_phases.net_decode_ms = ms(t_net);
        // Eternal: the slow-frame log's phases; the chunk packets' share
        // (load, unload, light, biomes) of the packets applied.
        eternal_core::slow_frames::add("net/chunk_packets", chunk_work);
        eternal_core::slow_frames::lap("net");

        let t_vis = std::time::Instant::now();
        game.update_visibility(renderer, player_chunk, loads_happened);
        game.last_update_phases.visibility_ms = ms(t_vis);
        eternal_core::slow_frames::lap("visibility");

        let t_rescan = std::time::Instant::now();
        game.apply_leaf_culling(self.menu.leaf_culling);
        // Eternal: More Culling toggles.
        eternal_render::renderer::cull_options::set(
            self.menu.beam_culling,
            self.menu.sign_text_culling,
            self.menu.frame_culling,
            self.menu.weather_culling,
        );
        // Eternal: Async Particles.
        eternal_game::particle::set_async(self.menu.async_particles);
        // Eternal: Connected Textures and Connected Glass remesh on change.
        if eternal_terrain::chunk::ctm::set_options(
            self.menu.connected_textures,
            self.menu.connected_glass,
        ) | eternal_terrain::chunk::ctm::set_emissive(self.menu.emissive_textures)
        {
            game.remesh_all_columns();
        }
        // Eternal: Better Grass remeshes on change.
        if eternal_terrain::chunk::better_grass::set_mode(self.menu.better_grass) {
            game.remesh_all_columns();
        }
        // Eternal: Settings' entity models and textures.
        eternal_models::optifine_entity::set_enabled(
            self.menu.custom_entity_models,
            self.menu.random_entity_textures,
        );
        // Eternal: Settings' custom item textures.
        eternal_bake::cit::set_enabled(self.menu.custom_item_textures);
        // Eternal: Video Settings' other mesh and view options.
        game.apply_mesh_options(
            self.menu.smooth_lighting,
            self.menu.fast_leaves,
            i32::from(self.menu.biome_blend),
        );
        eternal_render::renderer::view_options::set(
            self.menu.entity_distance,
            i32::from(self.menu.weather_radius),
            i32::from(self.menu.cloud_range),
        );
        eternal_core::slow_frames::add("rescan/options", t_rescan.elapsed());
        game.rescan_mesh_jobs(self.menu.chunk_detail, renderer.camera_render_position());
        game.last_update_phases.rescan_ms = ms(t_rescan);
        eternal_core::slow_frames::lap("mesh_rescan");

        disconnect_reason
    }
}
