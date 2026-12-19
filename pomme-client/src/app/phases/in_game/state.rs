//! GameState's methods: world, chunks, entities, light and the frame's
//! housekeeping.

#[allow(unused_imports)]
use super::*;

impl GameState {
    /// The day time is the dimension's default clock.
    pub fn sync_day_time(&mut self) {
        self.sky_state.day_time = self.clocks.total_ticks(self.default_clock.as_deref());
    }

    /// The mob a spectator views the world from, if it's one the client knows.
    pub fn spectated(&self) -> Option<&eternal_game::entity::LivingEntity> {
        self.entity_store.living.get(&self.camera_entity?)
    }

    /// Vanilla `Minecraft.setCameraEntity`; `None` is the local player.
    pub fn set_camera(&mut self, id: Option<i32>) {
        self.camera_entity = id;
        self.check_spectator_effect(self.spectated().map(|e| e.entity_type));
    }

    /// Vanilla `GameRenderer.checkEntityPostEffect`: the effect of viewing
    /// the world as `camera`, `None` for no entity.
    pub fn check_spectator_effect(&mut self, camera: Option<EntityKind>) {
        self.spectator_effect = match camera {
            Some(EntityKind::Creeper) => Some(PostEffect::Creeper),
            Some(EntityKind::Spider | EntityKind::CaveSpider) => Some(PostEffect::Spider),
            Some(EntityKind::Enderman) => Some(PostEffect::Invert),
            _ => None,
        };
        self.spectator_effect_active = self.spectator_effect.is_some();
    }

    /// The spectator effect the frame draws: vanilla requests it only while
    /// it's toggled on.
    pub fn drawn_spectator_effect(&self) -> Option<PostEffect> {
        self.spectator_effect
            .filter(|_| self.spectator_effect_active)
    }

    /// This dimension's `skyDarken` as of the latest tick.
    pub fn sky_darken(&self) -> u8 {
        self.environment_probe.current().sky_darken()
    }

    /// The environment attributes at the current clock, biomes and weather.
    pub fn resolve_environment(&self) -> eternal_game::world::environment::EnvAttributes {
        let sky = &self.sky_state;
        self.environment.resolve(
            sky.day_time as i64,
            &self.biome_weights,
            sky.rain(),
            sky.thunder(),
        )
    }

    /// Vanilla `EnvironmentAttributeProbe.tick`'s biome sampling around the
    /// camera, in quart cells.
    pub(super) fn sample_biomes(&mut self, camera: glam::DVec3) {
        let plains = self.environment.plains;
        let chunks = &self.chunk_store;
        self.biome_weights =
            eternal_game::world::environment::BiomeWeights::sample(camera * 0.25, |x, y, z| {
                chunks.noise_biome(x, y, z).unwrap_or(plains)
            });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        mesh_source: &impl MeshSource,
        resources: &dyn ResourceManager,
        render_distance: u32,
        singleplayer: bool,
        chat_options: eternal_game::client_options::ChatOptions,
        skin_options: eternal_game::client_options::SkinOptions,
        block_definitions: Rc<BlockDefinitions>,
        protocol: i32,
        distant_cache: Option<std::path::PathBuf>,
    ) -> Self {
        let block_registry = BlockRegistry::new(
            block_definitions,
            mesh_source.shared_render_assets(),
            protocol,
        );
        let biome_climate = Arc::new(HashMap::new());
        // The dimension's shade table arrives with `DimensionInfo`, which
        // builds a fresh dispatcher.
        let mesh_dispatcher = mesh_source.create_mesh_dispatcher(
            block_registry.owned_render_view(),
            biome_climate,
            resources,
            Default::default(),
        );

        let chunk_store = ChunkStore::new(render_distance);
        let ring_side = chunk_store.ring_side();
        let distant = eternal_terrain::distant::worker::DistantTerrain::new(
            mesh_dispatcher.distant_colors(),
            distant_cache,
        );
        Self {
            join_started: std::time::Instant::now(),
            light_engine: eternal_world::light::LightWorker::spawn(
                chunk_store.height(),
                chunk_store.min_y(),
                true,
                block_registry.block_state_table(),
            ),
            pending_load_rescan: false,
            world_revision: 0,
            chunk_store,
            entity_store: EntityStore::new(),
            entity_positions: HashMap::new(),
            entity_kinds: HashMap::new(),
            silent_entities: HashSet::new(),
            elytra_winds: Vec::new(),
            minecart_sounds: HashMap::new(),
            riding_minecart_sounds: Vec::new(),
            position_set: false,
            level_load: None,
            client_loaded: false,
            options_from_game: false,
            options_close_to_game: false,
            last_render_distance: render_distance,
            last_chat_visibility: chat_options.visibility,
            last_chat_colors: chat_options.colors,
            last_skin_options: skin_options,
            client_information_sent: false,
            particles_unsent: false,
            client_information_live_at: None,
            server_render_distance: 0,
            server_simulation_distance: 0,
            tick_rate: TickRateManager::default(),
            item_entity_store: ItemEntityStore::new(),
            non_living_store: eternal_game::entity::non_living::NonLivingStore::new(),
            particle_store: {
                let (grass, foliage, dry_foliage) = mesh_dispatcher.colormaps();
                eternal_game::particle::ParticleStore::new(
                    mesh_source.uv_map().clone(),
                    grass,
                    foliage,
                    dry_foliage,
                )
            },
            block_entity_anim: BlockEntityAnimStore::default(),
            block_entity_renders: Default::default(),
            entity_render_scratch: Vec::new(),
            level_runtime: eternal_game::world::level::LevelRuntime::new(),
            player: LocalPlayer::new(),
            last_bubble_pop_sound_played: 0,
            biome_climate: Arc::new(HashMap::new()),
            pack_biome_names: Arc::default(),
            player_walk_pos: 0.0,
            player_walk_speed: 0.0,
            player_prev_walk_speed: 0.0,
            mesh_dispatcher,
            distant,
            world_key: eternal_terrain::distant::world_key::WorldTracker::new(!singleplayer),
            edited_columns: HashSet::new(),
            singleplayer,
            paused: false,
            dead: false,
            death_screen_open: false,
            win_screen: None,
            show_death_screen: true,
            hardcore: false,
            online_mode: false,
            death_message: String::new(),
            death_screen_ticks: 0,
            death_confirm: false,
            death_confirm_ticks: 0,
            respawn_sent: false,
            inventory_open: false,
            creative_inventory_open: false,
            creative_listener_added: false,
            creative_state: eternal_client_core::ui::creative_inventory::CreativeState::new(),
            inventory_state_id: 0,
            cursor_item: pomme_item::ItemStack::Empty,
            open_container: None,
            container_was_open: None,
            inv_drag: None,
            inv_last_click: None,
            screen_pointer: false,
            bundle_selection: None,
            bundle_hovered: None,
            bundle_scroll: (0.0, 0.0),
            registries: Arc::new(eternal_game::net::registry_holder::RegistryHolder::default()),
            block_registry,
            recipe_book: eternal_game::recipe::RecipeBookState::default(),
            placeable_paintings: Vec::new(),
            recipe_book_ui: eternal_client_core::ui::recipe_book::RecipeBookUiState::new(),
            chat: {
                // Eternal: with the last connection's chat.
                let mut chat = ChatState::restored();
                chat.set_options(chat_options);
                chat
            },
            server_dialog: None,
            pack_prompt: None,
            sign_editor: None,
            book_screen: None,
            code_of_conduct: None,
            server_links: Vec::new(),
            dialog_registry: Arc::default(),
            configuring: true,
            stop_sleeping_requested: false,
            command_tree: None,
            tab_list: TabList::new(),
            server_enforces_secure_chat: false,
            waypoints: eternal_game::world::waypoints::WaypointMap::default(),
            tool_highlight_timer: 0,
            last_tool_highlight: pomme_item::ItemStack::Empty,
            action_bar: None,
            title: eternal_client_core::ui::title::TitleState::default(),
            scoreboard: eternal_game::scoreboard::Scoreboard::default(),
            boss_bars: eternal_client_core::ui::boss_bar::BossBarState::default(),
            toasts: eternal_client_core::ui::toast::ToastState::default(),
            progress: Default::default(),
            subtitles: eternal_client_core::ui::subtitles::SubtitleOverlayState::default(),
            tick_count: 0,
            name_tag_memo: Default::default(),
            sign_columns: Default::default(),
            sign_faces: Default::default(),
            saving_indicator_value: 0.0,
            last_saving_indicator_value: 0.0,
            xp_display_start_tick: i64::MIN,
            controlled_vehicle_id: None,
            riding_vehicle_id: None,
            vehicle_passengers: HashMap::new(),
            rider_yaw_turn: 0.0,
            vignette_brightness: 1.0,
            interaction: InteractionState::new(),
            world_border: eternal_game::world::border::WorldBorder::default(),
            maps: Default::default(),
            sky_state: SkyState::default_day(),
            show_debug: false,
            show_chunk_borders: false,
            show_hitboxes: false,
            hide_gui: false,
            world_icon: Default::default(),
            f3_chord_consumed: false,
            debug_overlay_pending: false,
            pending_chunk_reload: false,
            previous_game_mode: None,
            camera_entity: None,
            spectator_effect: None,
            spectator_effect_active: false,
            dimension: String::new(),
            cardinal_light: Default::default(),
            ambient_light: 0.0,
            default_clock: None,
            flat: false,
            clocks: Default::default(),
            environment: Default::default(),
            environment_probe: Default::default(),
            biome_weights: Default::default(),
            block_light_flicker: 0.0,
            boss_darken: [0.0; 2],
            darkness_blend: [0.0; 2],
            water_vision_time: 0,
            dialog_disconnect: None,
            deterministic: false,
            hold_packets: false,
            bundle: Default::default(),
            server: Default::default(),
            game_mode_switcher: None,
            spectator: Default::default(),
            switcher_was_open: false,
            last_sent_input: PlayerInputState::default(),
            last_sent_pos: Position::default(),
            last_sent_look_dir: LookDirection::default(),
            last_sent_on_ground: false,
            last_sent_horizontal_collision: false,
            was_sprinting: false,
            position_send_counter: 0,
            benchmark: None,
            benchmark_result: None,
            benchmark_upload: None,
            pause_screen: PauseScreen::Main,
            pause_focus: Default::default(),
            chunk_load_bench: None,
            chunk_load_result: None,
            chunk_load_abort: false,
            chunk_load_upload: None,
            last_update_phases: eternal_client_core::benchmark::UpdatePhases::default(),
            mesh_columns: MeshColumns::new(ring_side),
            evicted_columns: Vec::new(),
            translucent_sorts: Default::default(),
            pending_upload: Vec::new(),
            in_view_masks: Default::default(),
            entity_culler: Default::default(),
            walker: occlusion_graph::Walker::spawn(),
            compiled: Default::default(),
            section_vis_epoch: Default::default(),
            mesh_gate: MeshGate::default(),
            vis_valid: false,
            last_vis_cam: (i32::MIN, i32::MIN, i32::MIN),
            vis_walk_pending: false,
            vis_generation: 0,
            chunk_occlusion_enabled: true,
        }
    }

    /// Vanilla `LocalPlayer.jumpableVehicle() != null`: controlling a saddled
    /// equine. Equine `getJumpCooldown()` is always 0; camels/nautilus (dash
    /// cooldown) aren't tracked by the entity store yet.
    pub fn riding_jumpable_vehicle(&self) -> bool {
        self.controlled_vehicle_id
            .and_then(|id| self.entity_store.living.get(&id))
            .is_some_and(|e| {
                eternal_game::entity::is_equine(&e.entity_type)
                    && e.equipment(EquipmentSlot::Saddle).is_some()
            })
    }

    /// The ridden vehicle when it is living; the living-store lookup is
    /// vanilla's `instanceof LivingEntity` gate.
    pub(super) fn riding_vehicle(&self) -> Option<&eternal_game::entity::LivingEntity> {
        self.riding_vehicle_id
            .and_then(|id| self.entity_store.living.get(&id))
    }

    /// The boat this client moves (`isLocalInstanceAuthoritative`): the one
    /// the player is the first passenger of.
    // TODO: other vehicles a player steers are its client's to move too;
    // Pomme leaves them to the server.
    pub fn steered_boat(&self) -> Option<i32> {
        self.controlled_vehicle_id.filter(|id| {
            self.entity_store
                .living
                .get(id)
                .is_some_and(|v| eternal_game::entity::is_boat(v.entity_type))
        })
    }

    /// Vanilla `Hud.getPlayerVehicleWithHealth`: (health, max health) of the
    /// ridden vehicle when it is living (`Entity.showVehicleHealth`); boats
    /// share Pomme's living store but aren't living.
    pub fn vehicle_health(&self) -> Option<(f32, f32)> {
        self.riding_vehicle()
            .filter(|e| !eternal_game::entity::is_boat(e.entity_type))
            .map(|e| (e.health, e.max_health))
    }

    /// Where passenger `id` (a `kind`) of `vehicle_id` rides: its feet, for
    /// a rider facing `rider_yaw`, and how a boat turns it.
    // TODO: the vehicles whose `positionRider` adds more (horses rearing,
    // camels, striders, `Minecart.positionRider`'s `rotateWithMinecart` turn).
    pub(super) fn seat(
        &self,
        vehicle_id: i32,
        id: i32,
        kind: EntityKind,
        rider_yaw: f32,
    ) -> Option<Seat> {
        let passengers = self.vehicle_passengers.get(&vehicle_id)?;
        let index = passengers.iter().position(|&p| p == id)?;
        let vehicle = self.entity_store.living.get(&vehicle_id);
        let non_living = self.non_living_store.get(vehicle_id);
        // `getDimensions(getPose())`'s height, which the local player's
        // crouch, swim or glide and a remote player's crouch lower.
        // TODO: a sleeping or dying vehicle's 0.2 (`SLEEPING_DIMENSIONS`,
        // `Avatar.POSES`), and a living vehicle's size, age and `scale`
        // (`living_entity_dimensions`, `getScale() * getAgeScale()`).
        let (position, vehicle_kind, yaw, height) = match (vehicle, non_living) {
            (Some(v), _) => (
                *v.position,
                v.entity_type,
                v.look_dir.y_rot_deg(),
                v.crouched_height()
                    .unwrap_or(EntityDimensions::of(v.entity_type).height),
            ),
            (None, Some(v)) => (*v.position, v.kind, 0.0, 0.0),
            _ if vehicle_id == self.player.entity_id => (
                *self.player.position,
                EntityKind::Player,
                self.player.look_dir.y_rot_deg(),
                self.player.height() as f32,
            ),
            _ => {
                let kind = *self.entity_kinds.get(&vehicle_id)?;
                (
                    glam::DVec3::from(*self.entity_positions.get(&vehicle_id)?),
                    kind,
                    0.0,
                    EntityDimensions::of(kind).height,
                )
            }
        };
        let animal = eternal_game::entity::is_animal(kind);
        let boat = vehicle.filter(|v| eternal_game::entity::is_boat(v.entity_type));
        let point = match (boat, non_living) {
            (Some(v), _) => {
                eternal_game::entity::boat::passenger_attachment(v, index, passengers.len(), animal)
            }
            (None, Some(v)) => v.passenger_attachment(index, kind),
            (None, None) => {
                EntityDimensions::passenger_attachment(vehicle_kind, height, index, yaw)
            }
        };
        let full = passengers.len() == eternal_game::entity::boat::max_passengers(vehicle_kind);
        Some(Seat {
            feet: position + point - EntityDimensions::vehicle_attachment(kind, rider_yaw),
            // `EntityTypeTags.CAN_TURN_IN_BOATS` holds only the breeze.
            boat: boat
                .filter(|_| kind != EntityKind::Breeze)
                .map(|v| BoatSeat {
                    // `AbstractBoat.calculatePassengerBodyYRot`.
                    body: if animal && full {
                        yaw + if id % 2 == 0 { 90.0 } else { 270.0 }
                    } else {
                        yaw
                    },
                    delta_rotation: v.boat_sim.delta_rotation,
                }),
        })
    }

    /// Vanilla `rideTick` for the local player: `positionRider` seats it,
    /// and a boat turns it with itself (it's the authoritative instance)
    /// and holds its yaw within reach (`AbstractBoat.positionRider`).
    pub fn position_local_rider(&mut self) {
        let Some(vehicle_id) = self.riding_vehicle_id else {
            return;
        };
        let yaw = self.player.look_dir.y_rot_deg();
        let Some(seat) = self.seat(vehicle_id, self.player.entity_id, EntityKind::Player, yaw)
        else {
            return;
        };
        self.player.position = seat.feet.into();
        if let Some(boat) = seat.boat {
            let turned = clamp_rider_yaw(yaw + boat.delta_rotation, boat.body);
            self.rider_yaw_turn = turned - yaw;
            self.player.body_y_rot = boat.body;
            self.player.look_dir = LookDirection::new(turned, self.player.look_dir.x_rot_deg());
        }
    }

    /// Each passenger's vehicle.
    pub(super) fn rider_vehicles(&self) -> HashMap<i32, i32> {
        self.vehicle_passengers
            .iter()
            .flat_map(|(&vehicle, riders)| riders.iter().map(move |&rider| (rider, vehicle)))
            .collect()
    }

    /// [`Self::rider_vehicles`] with the local player's vehicle in it.
    pub(crate) fn every_rider_vehicle(&self) -> HashMap<i32, i32> {
        let mut vehicle_of = self.rider_vehicles();
        if let Some(vehicle) = self.riding_vehicle_id {
            vehicle_of.insert(self.player.entity_id, vehicle);
        }
        vehicle_of
    }

    /// The passengers other than the local player, each with its vehicle,
    /// that are or ride on something non-living (`with_non_living`), and so
    /// are seated once the non-living entities have ticked, or not; vehicles
    /// before their riders, as `tickPassenger` recurses.
    pub(super) fn remote_riders(
        &self,
        vehicle_of: &HashMap<i32, i32>,
        with_non_living: bool,
    ) -> Vec<(i32, i32)> {
        let non_living = |id: i32| self.non_living_store.get(id).is_some();
        let mut riders: Vec<(i32, i32)> = vehicle_of
            .iter()
            .filter(|&(&rider, _)| {
                rider != self.player.entity_id
                    && (non_living(rider) || vehicle_chain(vehicle_of, rider).any(non_living))
                        == with_non_living
            })
            .map(|(&rider, &vehicle)| (rider, vehicle))
            .collect();
        riders.sort_by_key(|&(rider, _)| vehicle_chain(vehicle_of, rider).count());
        riders
    }

    /// The start of `rideTick` for the non-living passengers, before they
    /// tick.
    pub fn drop_non_living_rider_motion(&mut self) {
        for &rider in self.vehicle_passengers.values().flatten() {
            self.non_living_store.drop_motion(rider);
        }
    }

    /// Vanilla `rideTick` for the passengers that are non-living or ride a
    /// non-living vehicle, after those tick (`ClientLevel.tickPassenger`),
    /// each vehicle seated before its riders.
    // TODO: the local player riding a non-living vehicle is seated with the
    // living riders, before that vehicle ticks.
    pub fn position_non_living_riders(&mut self) {
        for (id, vehicle_id) in self.remote_riders(&self.rider_vehicles(), true) {
            match self.non_living_store.get(id) {
                Some(e) => {
                    if let Some(seat) = self.seat(vehicle_id, id, e.kind, e.y_rot) {
                        self.non_living_store.seat(id, seat.feet);
                    }
                }
                None => self.seat_living_rider(vehicle_id, id),
            }
        }
    }

    /// Vanilla `rideTick` for every other living passenger of a living
    /// vehicle, after the vehicles tick: seated, and in a boat held to it
    /// (`AbstractBoat.clampRotation`).
    pub fn position_remote_riders(&mut self) {
        for (id, vehicle_id) in self.remote_riders(&self.rider_vehicles(), false) {
            self.seat_living_rider(vehicle_id, id);
        }
    }

    /// `rideTick` for a living passenger: seated, and in a boat held to it.
    pub(super) fn seat_living_rider(&mut self, vehicle_id: i32, id: i32) {
        let Some(e) = self.entity_store.living.get(&id) else {
            return;
        };
        let Some(seat) = self.seat(vehicle_id, id, e.entity_type, e.look_dir.y_rot_deg()) else {
            return;
        };
        let Some(e) = self.entity_store.living.get_mut(&id) else {
            return;
        };
        e.position = seat.feet.into();
        let Some(boat) = seat.boat else {
            return;
        };
        e.body_y_rot_deg = boat.body;
        if e.player_uuid.is_some() {
            let yaw = clamp_rider_yaw(e.look_dir.y_rot_deg(), boat.body);
            e.look_dir = LookDirection::new(yaw, e.look_dir.x_rot_deg());
        } else {
            // A mob faces the boat's way and `clampHeadRotationToBody`
            // holds its head within the default 75 degrees.
            e.look_dir = LookDirection::new(boat.body, e.look_dir.x_rot_deg());
            let delta = eternal_core::util::wrap_degrees(boat.body - e.head_y_rot_deg);
            e.head_y_rot_deg += delta - delta.clamp(-75.0, 75.0);
        }
    }

    /// Boxes the player collides with (`Level.getEntityCollisions`): boats
    /// other than its own (`AbstractBoat.canBeCollidedWith`).
    // TODO: shulkers and happy ghasts collide too.
    pub fn collidable_entity_boxes(&self) -> Vec<eternal_game::physics::aabb::Aabb> {
        self.entity_store
            .living
            .iter()
            .filter(|&(&id, e)| {
                Some(id) != self.riding_vehicle_id && eternal_game::entity::is_boat(e.entity_type)
            })
            .map(|(_, e)| eternal_game::entity::boat::boat_aabb(e))
            .collect()
    }

    /// What the player collides with besides blocks
    /// (`Entity.collectAllColliders`): the entities in the way, and the
    /// world border when close to it.
    // TODO: vanilla tests the box stretched along the move, which only
    // differs for a player moving more than 0.4 of a block a tick.
    pub fn collidable_player_boxes(&self) -> Vec<eternal_game::physics::aabb::Aabb> {
        let mut boxes = self.collidable_entity_boxes();
        if !eternal_game::player::is_spectator(self.player.game_mode) {
            boxes.extend(
                self.world_border
                    .collision_boxes(*self.player.position, &self.player.bounding_box())
                    .into_iter()
                    .flatten(),
            );
        }
        boxes
    }

    /// What the boat the player steers collides with
    /// (`AbstractBoat.canVehicleCollide`): other boats and pushable mobs, but
    /// not its own passengers.
    pub fn boat_colliders(&self, boat_id: i32) -> Vec<eternal_game::physics::aabb::Aabb> {
        let passengers = self.vehicle_passengers.get(&boat_id);
        let mut boxes: Vec<eternal_game::physics::aabb::Aabb> = self
            .entity_store
            .living
            .iter()
            .filter(|&(&id, e)| {
                id != boat_id
                    && !passengers.is_some_and(|p| p.contains(&id))
                    && (eternal_game::entity::is_boat(e.entity_type)
                        || eternal_game::entity::is_pushable(e, self.tab_list.is_spectator(e)))
            })
            .map(|(_, e)| {
                if eternal_game::entity::is_boat(e.entity_type) {
                    eternal_game::entity::boat::boat_aabb(e)
                } else {
                    EntityDimensions::of(e.entity_type).make_bounding_box(*e.position)
                }
            })
            .collect();
        // `AbstractMinecart.isPushable`.
        boxes.extend(
            self.non_living_store
                .entities()
                .filter(|&(id, e)| {
                    is_minecart(e.kind) && !passengers.is_some_and(|p| p.contains(&id))
                })
                .map(|(_, e)| EntityDimensions::of(e.kind).make_bounding_box(*e.position)),
        );
        if let Some(boat) = self.entity_store.living.get(&boat_id) {
            let bounding_box = eternal_game::entity::boat::boat_aabb(boat);
            boxes.extend(
                self.world_border
                    .collision_boxes(*boat.position, &bounding_box)
                    .into_iter()
                    .flatten(),
            );
        }
        boxes
    }

    // TODO: vanilla scales each distance by `getScale()` (the `scale`
    // attribute, not read yet) and reads the camera entity's, which differs
    // while spectating a mob.
    pub fn third_person_distance(&self) -> f32 {
        detached_distance(
            self.player.camera_distance,
            self.riding_vehicle().map(|vehicle| vehicle.camera_distance),
        )
    }

    /// The action bar's text and age in ticks while it's up.
    pub fn shown_action_bar(&self) -> Option<(&[eternal_text::text_span::TextSpan], u64)> {
        let (spans, tick) = self.action_bar.as_ref()?;
        let age = self.tick_count.wrapping_sub(*tick);
        (age < eternal_client_core::ui::hud::ACTION_BAR_TICKS).then_some((spans.as_slice(), age))
    }

    /// A server dialog, or the confirm screen one raised, is the top screen.
    /// Vanilla runs no key mapping while a screen is up, and the screens under
    /// it neither draw nor take input.
    pub fn dialog_open(&self) -> bool {
        self.server_dialog.is_some()
            || self.pack_prompt.is_some()
            || self.chat.has_pending_modal_prompt()
            || self.code_of_conduct.is_some()
    }

    /// The world, not a screen, chat or the pause menu, takes pointer input.
    pub fn world_has_pointer(&self) -> bool {
        !self.paused
            && !self.dead
            && !self.full_screen_open()
            && !self.gui_open()
            && !self.chat.is_open()
    }

    /// The open screen's panel when it has vanilla's `EffectsInInventory`
    /// (the inventory and creative screens).
    pub(super) fn effects_screen_panel(
        &self,
        sw: f32,
        sh: f32,
        gs: f32,
    ) -> Option<eternal_client_core::ui::container::Panel> {
        if self.dialog_open() {
            None
        } else if self.creative_inventory_open {
            Some(eternal_client_core::ui::creative_inventory::panel(
                sw, sh, gs,
            ))
        } else if self.inventory_open {
            let x_offset = eternal_client_core::ui::recipe_book::main_x_offset(
                &self.recipe_book,
                eternal_game::recipe::RecipeBookType::Crafting,
                sw,
                gs,
            );
            Some(eternal_client_core::ui::inventory::panel(
                sw, sh, gs, x_offset,
            ))
        } else {
            None
        }
    }

    /// The open screen's `EffectsInInventory` elements, for it to draw over
    /// its panel, and the tooltip to draw last.
    pub(super) fn screen_effects(
        &self,
        sw: f32,
        sh: f32,
        gs: f32,
        cursor: (f32, f32),
        spans_width_fn: eternal_client_core::ui::common::SpansWidthFn<'_>,
    ) -> (Vec<MenuElement>, Option<Vec<TooltipLine>>) {
        let mut effects = Vec::new();
        let tooltip = self.effects_screen_panel(sw, sh, gs).and_then(|panel| {
            eternal_client_core::ui::effects_in_inventory::push(
                &mut effects,
                &panel,
                sw,
                cursor,
                &self.player.effects,
                self.tick_rate.tick_rate(),
                spans_width_fn,
            )
        });
        (effects, tooltip)
    }

    /// The death or win screen, which cover the whole screen and take every
    /// input.
    pub fn full_screen_open(&self) -> bool {
        self.death_screen_open || self.win_screen.is_some()
    }

    pub fn gui_open(&self) -> bool {
        self.in_game_ui() || self.dialog_open() || self.game_mode_switcher.is_some()
    }

    /// Eternal: Advancements or Statistics is open over the pause menu, and
    /// takes the mouse wheel.
    pub fn progress_open(&self) -> bool {
        self.paused
            && matches!(
                self.pause_screen,
                PauseScreen::Advancements | PauseScreen::Statistics
            )
    }

    /// Vanilla `Screen.isInGameUi`: the open screen is a container or a sign.
    pub(super) fn in_game_ui(&self) -> bool {
        self.inventory_open
            || self.creative_inventory_open
            || self.open_container.is_some()
            || self.sign_editor.is_some()
            || self.book_screen.is_some()
    }

    /// The sign block at `pos`, if that's what is there.
    pub(super) fn sign_block_at(
        &self,
        pos: BlockPos,
    ) -> Option<eternal_game::world::block_entity::SignBlock> {
        let data = block_state_data_at(self, pos);
        eternal_game::world::block_entity::SignBlock::of(data.id(), data.properties())
    }

    /// `ClientPacketListener.handleOpenSignEditor`: the editor for the sign
    /// at `pos`, or `None` (and a warning) when there's no sign there.
    pub fn sign_editor_for(
        &self,
        pos: BlockPos,
        is_front_text: bool,
    ) -> Option<eternal_client_core::ui::sign_edit::SignEditState> {
        let texts = self
            .chunk_store
            .block_entities
            .get(&pos)
            .and_then(|be| be.sign.as_deref());
        let (Some(texts), Some(block)) = (texts, self.sign_block_at(pos)) else {
            tracing::warn!("Ignoring openTextEdit on an invalid entity at {pos:?}");
            return None;
        };
        Some(eternal_client_core::ui::sign_edit::SignEditState::new(
            pos,
            is_front_text,
            block,
            texts.face(is_front_text),
        ))
    }

    /// `AbstractSignEditScreen.removed`: the lines go to the server however
    /// the screen closes.
    pub fn close_sign_editor(&mut self, packet_tx: &eternal_game::net::sender::PacketSender) {
        if let Some(editor) = self.sign_editor.take() {
            packet_tx.send(GamePacket::SignUpdate {
                pos: editor.pos.into(),
                is_front_text: editor.is_front_text,
                lines: editor.messages,
            });
        }
    }

    /// `AbstractSignEditScreen.setMessage`: the sign shows the lines as
    /// they're typed.
    pub(super) fn apply_sign_edit(&mut self) {
        let Some(editor) = &self.sign_editor else {
            return;
        };
        let Some(texts) = self
            .chunk_store
            .block_entities
            .get_mut(&editor.pos)
            .and_then(|be| be.sign.as_deref_mut())
        else {
            return;
        };
        let face = texts.face_mut(editor.is_front_text);
        for (message, line) in face.messages.iter_mut().zip(&editor.messages) {
            *message = pomme_text::Component::text(line.as_str());
        }
    }

    /// `AbstractSignEditScreen.isValid`: the sign is still there and within
    /// reach.
    pub(super) fn sign_edit_valid(&self) -> bool {
        self.sign_editor.as_ref().is_none_or(|editor| {
            self.chunk_store
                .block_entities
                .get(&editor.pos)
                .is_some_and(|be| be.sign.is_some())
                && eternal_game::player::interaction::within_block_interaction_range(
                    self.player.eye_pos().into(),
                    editor.pos,
                    &self.player.attributes,
                    eternal_game::player::is_creative(self.player.game_mode),
                    self.block_registry.protocol(),
                    4.0,
                )
        })
    }

    /// The container menu the player currently has open (0 = survival
    /// inventory), if any.
    pub fn open_menu_id(&self) -> Option<i32> {
        if let Some(c) = &self.open_container {
            Some(c.id)
        } else if let Some(id) = self
            .book_screen
            .as_ref()
            .and_then(crate::app::phases::book::BookScreen::lectern_id)
        {
            // Eternal: a lectern's menu.
            Some(id)
        } else if self.inventory_open || self.creative_inventory_open {
            Some(0)
        } else {
            None
        }
    }

    /// The currently open menu's slots: the open container's, else the player
    /// inventory's.
    pub fn menu_slots(&self) -> &[pomme_item::ItemStack] {
        match &self.open_container {
            Some(c) => &c.slots,
            None => self.player.inventory.slots(),
        }
    }

    /// Set a slot of the currently open menu. Container slots backing the
    /// player inventory mirror into it, so the hotbar and a reopened
    /// inventory stay in sync.
    pub fn set_menu_slot(&mut self, index: usize, item: pomme_item::ItemStack) {
        // Eternal: a lectern's menu has the book's slot only.
        if self.open_container.is_none()
            && self
                .book_screen
                .as_ref()
                .is_some_and(|screen| screen.lectern_id().is_some())
        {
            if index == 0 {
                self.set_lectern_book(&item);
            }
            return;
        }
        match &mut self.open_container {
            Some(c) => {
                let Some(s) = c.slots.get_mut(index) else {
                    return;
                };
                *s = item.clone();
                if index == 0
                    && let Some(stonecutter) = &mut c.stonecutter
                {
                    stonecutter.input_set(&mut c.slots, &mut c.data[0], &self.recipe_book);
                }
                if index < 2
                    && let Some(merchant) = &mut c.merchant
                {
                    merchant.update_sell_item(&mut c.slots);
                }
                let inv = c.inv_slots();
                if inv.contains(&index) {
                    self.player.inventory.set_slot(index - inv.start + 9, item);
                }
            }
            None => self.player.inventory.set_slot(index, item),
        }
    }

    /// Re-mirror the inventory-backed slots into the open container after a
    /// direct player-inventory update.
    pub fn sync_container_from_inventory(&mut self) {
        let Some(c) = &mut self.open_container else {
            return;
        };
        let inv = c.inv_slots();
        for i in inv.clone() {
            c.slots[i] = self.player.inventory.slot(i - inv.start + 9).clone();
        }
    }

    /// Record the open container's latest server state id.
    pub fn set_container_state_id(&mut self, state_id: u32) {
        if let Some(c) = &mut self.open_container {
            c.state_id = state_id;
        }
    }

    /// Opens the player's inventory, the creative one in creative mode.
    pub fn open_inventory(&mut self) {
        if eternal_game::player::is_creative(self.player.game_mode) {
            self.open_creative_inventory();
        } else {
            self.inventory_open = true;
        }
    }

    pub fn open_creative_inventory(&mut self) {
        self.creative_inventory_open = true;
        self.creative_listener_added = true;
        self.creative_state.reopen();
    }

    /// Closes whichever inventory or container menu is open.
    pub fn close_inventory(&mut self) {
        if self.creative_inventory_open {
            self.close_creative_inventory();
        } else {
            self.close_menu();
        }
    }

    pub fn close_creative_inventory(&mut self) {
        self.creative_inventory_open = false;
        self.creative_state.reset_interaction();
        self.reset_bundle_hover();
    }

    /// Forgets the hovered bundle and its selection, as a closing screen does.
    pub(super) fn reset_bundle_hover(&mut self) {
        self.bundle_selection = None;
        self.bundle_hovered = None;
        self.bundle_scroll = (0.0, 0.0);
    }

    /// Close whichever container menu is open. Clears the carried stack
    /// (vanilla switches to the inventory menu, whose carried stack is empty;
    /// the server returns the items via inventory sync) and any in-flight
    /// gesture so a stale drag can't commit on reopen.
    pub fn close_menu(&mut self) {
        // Eternal: a container's search ends with it.
        eternal_client_core::ui::item_extras::screen_closed();
        self.inventory_open = false;
        self.open_container = None;
        // Eternal: the server closed the menu a lectern's screen is.
        if self
            .book_screen
            .as_ref()
            .is_some_and(|screen| screen.lectern_id().is_some())
        {
            self.book_screen = None;
        }
        self.cursor_item = pomme_item::ItemStack::Empty;
        self.inv_drag = None;
        self.inv_last_click = None;
        self.reset_bundle_hover();
        self.recipe_book_ui
            .reset_for_closed_screen(&mut self.recipe_book);
    }

    pub fn recipe_book_screen_active(&self) -> bool {
        self.inventory_open
            || matches!(
                self.open_container.as_ref(),
                Some(container)
                    if matches!(
                        container.screen,
                        ContainerScreen::CraftingTable | ContainerScreen::Furnace(_)
                    )
            )
    }

    /// The entry selected in the bundle at `slot` of `menu`.
    pub(super) fn selected_bundle_item(&self, menu: i32, slot: u16) -> i32 {
        self.bundle_selection
            .filter(|(m, s, _)| *m == menu && *s == slot)
            .map_or(eternal_game::player::bundle::NO_SELECTION, |(_, _, i)| i)
    }

    /// What a click in `menu` reads of the hovered bundle's selection.
    pub(super) fn bundle_click(&self, menu: i32) -> BundleClick {
        BundleClick {
            selection: self
                .bundle_selection
                .filter(|(m, _, _)| *m == menu)
                .map(|(_, slot, selected)| (slot, selected)),
            sound: None,
        }
    }

    /// A click's side of [`Self::bundle_click`]: the selection it reset and
    /// the sound it made.
    pub(super) fn finish_bundle_click(
        &mut self,
        menu: i32,
        bundle: BundleClick,
        audio: &eternal_audio::AudioEngine,
    ) {
        if bundle.selection.is_none() && self.bundle_selection.is_some_and(|(m, _, _)| m == menu) {
            self.bundle_selection = None;
        }
        if let Some(sound) = bundle.sound {
            sound.play(audio, self.player.position);
        }
    }

    /// A server update replaced the stack in `slot` of `menu` (every slot when
    /// `None`), dropping any bundle selection it carried.
    pub fn drop_bundle_selection(&mut self, menu: i32, slot: Option<u16>) {
        if self
            .bundle_selection
            .is_some_and(|(m, s, _)| m == menu && slot.is_none_or(|slot| slot == s))
        {
            self.bundle_selection = None;
        }
    }

    /// Replaces any open server dialog; false (logged) when `reference`
    /// doesn't resolve to a dialog.
    pub fn open_server_dialog(&mut self, reference: eternal_game::dialog::DialogReference) -> bool {
        match eternal_client_core::ui::server_dialog::ServerDialogState::open(
            reference,
            &self.dialog_registry,
            &self.server_links,
        ) {
            Ok(dialog) => {
                self.server_dialog = Some(dialog);
                true
            }
            Err(error) => {
                tracing::warn!("Could not open server dialog: {error}");
                false
            }
        }
    }

    /// A focused text field (anvil rename, creative search) is capturing
    /// keyboard input: letter/digit keys must type instead of acting as
    /// hotkeys. The anvil field is editable only while its input slot is
    /// filled, matching vanilla.
    pub fn wants_text_input(&self) -> bool {
        if self.sign_editor.is_some() {
            return true;
        }
        // Eternal: a viewer's search box takes typing too.
        if self
            .book_screen
            .as_ref()
            .is_some_and(crate::app::phases::book::BookScreen::wants_text)
        {
            return true;
        }
        if self
            .server_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.wants_text_input())
        {
            return true;
        }
        if self.creative_inventory_open {
            return self.creative_state.tab.captures_typing();
        }
        if self.recipe_book_screen_active() && self.recipe_book_ui.captures_typing() {
            return true;
        }
        // Eternal: a container's search box.
        if (self.inventory_open || self.open_container.is_some())
            && eternal_client_core::ui::item_extras::search_focused()
        {
            return true;
        }
        matches!(
            &self.open_container,
            Some(c) if c.screen == ContainerScreen::Anvil
                && c.slots.first().is_some_and(|s| s.is_present())
        )
    }

    /// Escape on the chat screen; true when it closed chat and the cursor
    /// should be recaptured.
    pub fn escape_chat(&mut self) -> bool {
        use eternal_client_core::ui::chat::ChatEscape;
        match self.chat.handle_escape() {
            ChatEscape::Closed => true,
            ChatEscape::WakeUp => {
                self.stop_sleeping_requested = true;
                false
            }
            ChatEscape::Handled => false,
        }
    }

    /// Clears the bed state and screen a reconfiguration would destroy.
    pub(crate) fn reset_sleep_for_level_teardown(&mut self) {
        self.player.reset_sleep_for_level_teardown();
        self.stop_sleeping_requested = false;
        if self.chat.is_in_bed() {
            self.chat
                .close(eternal_client_core::ui::chat::ChatExitReason::Interrupted);
        }
    }

    /// Closes the death screen and its confirm, and re-arms the respawn send.
    pub fn reset_death_screen(&mut self) {
        self.death_screen_open = false;
        self.death_screen_ticks = 0;
        self.death_confirm = false;
        self.death_confirm_ticks = 0;
        self.respawn_sent = false;
    }

    /// No menu (pause, inventory, chat) is capturing input.
    pub fn input_live(&self) -> bool {
        !self.paused
            && !self.full_screen_open()
            && !self.gui_open()
            && !self.chat.is_open()
            && self.benchmark_result.is_none()
            && self.chunk_load_result.is_none()
    }

    /// F3-family debug chords; these fire even while a menu is open, matching
    /// vanilla KeyboardHandler. Returns true if handled. The overlay itself
    /// toggles in [`Self::handle_f3_release`], not here.
    // TODO: vanilla gates hitbox/border/copy chords on the server's
    // reducedDebugInfo flag, which pomme doesn't track yet.
    pub fn handle_debug_key(
        &mut self,
        code: winit::keyboard::KeyCode,
        f3_held: bool,
        bindings: &KeyBindings,
        menu: &mut eternal_client_core::ui::menu::MainMenu,
        connection: &ConnectionHandle,
    ) -> bool {
        let input = InputKey::Keyboard(code);
        if bindings.matches(Action::DebugModifier, &input)
            || bindings.matches(Action::ToggleOverlay, &input)
        {
            // Consumed, but acts on release so chords can suppress it.
            return true;
        }
        if !f3_held {
            return false;
        }
        let handled = match code {
            _ if bindings.matches(Action::DebugReloadChunks, &input) => {
                self.pending_chunk_reload = true;
                self.debug_feedback("Reloading all chunks");
                true
            }
            // Eternal: F3+B entity hitboxes.
            _ if bindings.matches(Action::DebugHitboxes, &input) => {
                self.show_hitboxes = !self.show_hitboxes;
                self.debug_feedback(if self.show_hitboxes {
                    "Hitboxes: shown"
                } else {
                    "Hitboxes: hidden"
                });
                true
            }
            _ if bindings.matches(Action::DebugCopyLocation, &input) => {
                // Vanilla also crashes the game when held for 10s; not ported.
                let p = &self.player;
                let cmd = format!(
                    "/execute in {} run tp @s {:.2} {:.2} {:.2} {:.2} {:.2}",
                    self.dimension,
                    p.position.x,
                    p.position.y,
                    p.position.z,
                    p.look_dir.y_rot_deg(),
                    p.look_dir.x_rot_deg(),
                );
                if common::set_clipboard(&cmd) {
                    self.debug_feedback("Copied location to clipboard");
                }
                true
            }
            _ if bindings.matches(Action::DebugClearChat, &input) => {
                self.chat.clear_messages();
                true
            }
            _ if bindings.matches(Action::DebugChunkBorders, &input) => {
                self.show_chunk_borders = !self.show_chunk_borders;
                self.debug_feedback(if self.show_chunk_borders {
                    "Chunk borders: shown"
                } else {
                    "Chunk borders: hidden"
                });
                true
            }
            _ if bindings.matches(Action::DebugAdvancedTooltips, &input) => {
                self.debug_feedback(if menu.toggle_advanced_item_tooltips(bindings) {
                    "Advanced tooltips: shown"
                } else {
                    "Advanced tooltips: hidden"
                });
                true
            }
            _ if bindings.matches(Action::DebugCopyData, &input) => {
                // TODO: entity variant and server-side NBT query (vanilla
                // copyRecreateCommand with addNbt/pullFromServer)
                if let Some(HitResult::Block(t)) = self.interaction.target {
                    let state = self.chunk_store.get_block_state(
                        t.block_pos.x,
                        t.block_pos.y,
                        t.block_pos.z,
                    );
                    let block_state_data = self.block_registry.block_state_data(state);
                    let props = block_state_data
                        .properties()
                        .entries()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(",");
                    let block = block_state_data.id();
                    let desc = if props.is_empty() {
                        block.to_string()
                    } else {
                        format!("{block}[{props}]")
                    };
                    let cmd = format!(
                        "/setblock {} {} {} {desc}",
                        t.block_pos.x, t.block_pos.y, t.block_pos.z
                    );
                    if common::set_clipboard(&cmd) {
                        self.debug_feedback("Copied client-side block data to clipboard");
                    }
                }
                true
            }
            _ if bindings.matches(Action::DebugGameModeSwitcher, &input) => {
                if let Some(switcher) = &mut self.game_mode_switcher {
                    switcher.cycle();
                } else if self.input_live() {
                    // Sent unconditionally on apply; the server refuses
                    // without permission.
                    // TODO: gate on permission level once pomme tracks it
                    // (vanilla canSwitchGameMode / debug.gamemodes.error).
                    self.game_mode_switcher = Some(
                        eternal_client_core::ui::game_mode_switcher::GameModeSwitcherState::open(
                            self.player.game_mode,
                            self.previous_game_mode,
                        ),
                    );
                }
                true
            }
            _ if bindings.matches(Action::DebugSpectate, &input) => {
                // Sent unconditionally; the server refuses without permission.
                let target = if self.player.game_mode != eternal_game::player::SPECTATOR {
                    eternal_game::player::SPECTATOR
                } else {
                    self.previous_game_mode
                        .filter(|mode| *mode <= eternal_game::player::SPECTATOR)
                        .unwrap_or(eternal_game::player::CREATIVE)
                };
                connection.packet_tx.send(GamePacket::ChangeGameMode {
                    mode: u32::from(target),
                });
                true
            }
            _ if bindings.matches(Action::DebugDebugOptions, &input) => {
                if self.options_from_game && menu.is_debug_options() {
                    menu.close_debug_options(bindings);
                } else if self.options_from_game || self.input_live() {
                    // TODO: vanilla also closes the pause menu, chat or a
                    // container screen to open it (`canInterruptScreen`).
                    menu.open_debug_options(bindings);
                    self.options_from_game = true;
                    self.options_close_to_game = true;
                    self.paused = true;
                }
                true
            }
            _ if bindings.matches(Action::DebugChunkOcclusion, &input) => {
                // Pomme-specific: chunk occlusion culling toggle.
                self.chunk_occlusion_enabled = !self.chunk_occlusion_enabled;
                // Force the throttled recompute to run next frame so the
                // toggle takes effect.
                self.vis_valid = false;
                tracing::info!("Chunk occlusion: {}", self.chunk_occlusion_enabled);
                true
            }
            _ if bindings.matches(Action::DebugDumpVersion, &input) => {
                self.debug_feedback("Client version info:");
                self.chat
                    .push_message(vec![eternal_text::text_span::TextSpan::new(
                        format!(
                            "{} {} (Pomme)",
                            eternal_client_core::APP_NAME,
                            env!("CARGO_PKG_VERSION")
                        ),
                        [1.0, 1.0, 1.0, 1.0],
                    )]);
                true
            }
            // TODO: F3+P pause-on-lost-focus,
            // F3+S dump dynamic textures, F3+T resource pack reload,
            // F3+L profiler, F3+1..4 debug charts (no backing features)
            _ => false,
        };
        self.f3_chord_consumed |= handled;
        handled
    }

    /// A key's release in game: the overlay toggles on F3 release, unless a
    /// chord consumed it, in every in-game sub-state.
    pub fn on_key_released(
        &mut self,
        code: winit::keyboard::KeyCode,
        input: &crate::app::input::InputState,
        connection: &ConnectionHandle,
    ) {
        let overlay = input.key_bindings.matches_key(Action::ToggleOverlay, code);
        let modifier = input.key_bindings.matches_key(Action::DebugModifier, code);
        if overlay || modifier {
            let f3_held = input.action_held(Action::DebugModifier);
            self.handle_f3_release(overlay, modifier, f3_held, connection);
        }
    }

    /// Settle debug releases once all modifiers are up. Chords suppress the
    /// overlay toggle; releasing a modifier applies an open game-mode switcher.
    pub fn handle_f3_release(
        &mut self,
        overlay: bool,
        modifier: bool,
        modifier_held: bool,
        connection: &ConnectionHandle,
    ) {
        let Some(overlay) =
            debug_overlay_release(&mut self.debug_overlay_pending, overlay, modifier_held)
        else {
            return;
        };
        if modifier && let Some(switcher) = self.game_mode_switcher.take() {
            if switcher.selected != self.player.game_mode
                && switcher.selected <= eternal_game::player::SPECTATOR
            {
                connection.packet_tx.send(GamePacket::ChangeGameMode {
                    mode: u32::from(switcher.selected),
                });
            }
            self.f3_chord_consumed = false;
            return;
        }
        if overlay && !self.f3_chord_consumed {
            self.show_debug = !self.show_debug;
        }
        if modifier {
            self.f3_chord_consumed = false;
        }
    }

    /// Yellow bold "[Debug]:" prefix plus a plain message, vanilla
    /// `debugFeedback`.
    pub(super) fn debug_feedback(&mut self, message: &str) {
        use eternal_text::text_span::TextSpan;
        let yellow = [1.0, 1.0, 85.0 / 255.0, 1.0];
        let mut prefix = TextSpan::new("[Debug]:".into(), yellow);
        prefix.bold = true;
        self.chat.push_message(vec![
            prefix,
            TextSpan::new(" ".into(), [1.0, 1.0, 1.0, 1.0]),
            TextSpan::new(message.into(), [1.0, 1.0, 1.0, 1.0]),
        ]);
    }

    /// Vanilla `broadcastClientInformation`'s test on saving the options:
    /// what `ClientInformation` carries differs from the last one sent, or
    /// none has gone out in the game phase yet.
    pub(super) fn client_information_outdated(
        &self,
        render_distance: u32,
        chat_options: eternal_game::client_options::ChatOptions,
        skin_options: eternal_game::client_options::SkinOptions,
    ) -> bool {
        !self.client_information_sent
            // Eternal: a new language.
            || eternal_text::lang::take_unsent()
            || self.particles_unsent
            || self.last_render_distance != render_distance
            || self.client_options_changed(chat_options, skin_options)
    }

    /// Whether the chat or skin options `ClientInformation` carries differ
    /// from the last ones sent.
    pub(super) fn client_options_changed(
        &self,
        chat_options: eternal_game::client_options::ChatOptions,
        skin_options: eternal_game::client_options::SkinOptions,
    ) -> bool {
        self.last_chat_visibility != chat_options.visibility
            || self.last_chat_colors != chat_options.colors
            || self.last_skin_options != skin_options
    }

    pub fn sync_client_information(
        &mut self,
        connection: &ConnectionHandle,
        render_distance: u32,
        chat_options: eternal_game::client_options::ChatOptions,
        skin_options: eternal_game::client_options::SkinOptions,
    ) {
        let render_changed = self.last_render_distance != render_distance;
        let options_changed = self.client_options_changed(chat_options, skin_options);
        self.last_render_distance = render_distance;
        if render_changed {
            self.fit_chunk_grid();
        }
        self.last_chat_visibility = chat_options.visibility;
        self.last_chat_colors = chat_options.colors;
        self.last_skin_options = skin_options;
        self.client_information_sent = true;
        self.particles_unsent = false;
        if render_changed {
            tracing::info!("Render distance changed to {render_distance}");
        }
        if options_changed {
            tracing::info!(
                visibility = ?chat_options.visibility,
                colors = chat_options.colors,
                skin = ?skin_options,
                "Client information options changed"
            );
        }

        connection.packet_tx.send(GamePacket::ClientInformation(
            eternal_net_client::net::client_information(
                render_distance as u8,
                chat_options,
                skin_options,
            ),
        ));
    }

    /// Marks a whole column for remeshing as new content.
    pub(crate) fn mark_column_dirty(&mut self, pos: ChunkPos) {
        let full = section_mask(self.chunk_store.section_count());
        self.mesh_columns.mark(pos, full, false);
        self.world_revision += 1;
    }

    /// Drops `pos`'s scheduling state when it unloads, retiring its queued
    /// work.
    pub fn forget_mesh_column(&mut self, pos: ChunkPos) {
        self.world_revision += 1;
        if let Some(retired) = self.mesh_columns.forget(pos) {
            self.mesh_dispatcher.cancel(pos, retired);
        }
        self.translucent_sorts
            .forget(pos, self.chunk_store.section_count());
    }

    /// Eternal: how many columns are loaded, for the harness.
    #[cfg(feature = "test-harness")]
    pub fn loaded_column_count(&self) -> usize {
        self.chunk_store.loaded_positions().count()
    }

    /// [`MeshColumns::first_unmeshed`] over the loaded columns.
    #[cfg(feature = "test-harness")]
    pub fn first_unmeshed_column(&self) -> Option<ChunkPos> {
        self.mesh_columns
            .first_unmeshed(self.chunk_store.loaded_positions(), |pos| {
                neighbourhood_lit(&self.chunk_store, &self.light_engine, pos)
            })
    }

    /// Eternal: sizes the chunk grid, and the rings kept per column of it,
    /// for the larger of the server's view distance and the render distance
    /// last sent to it. Vanilla sizes it from the server's alone
    /// (`handleSetChunkCacheRadius`), but a server that sends out to the
    /// client's distance would then lose the columns past its own. The grid
    /// keeps every column within the server's distance of the center, so
    /// those it leaves out are ones the server has forgotten or soon will;
    /// they unload as if it had.
    pub(crate) fn fit_chunk_grid(&mut self) {
        let view_distance = self.server_render_distance.max(self.last_render_distance);
        let mut dropped = self.chunk_store.columns_outside(view_distance);
        for &pos in &dropped {
            self.unload_chunk(pos);
        }
        // Nothing should be left out now; anything that is goes the same way.
        let rest = self.chunk_store.set_view_distance(view_distance);
        for &pos in &rest {
            self.unload_chunk(pos);
        }
        dropped.extend(rest);
        self.evicted_columns.extend(dropped);

        let side = self.chunk_store.ring_side();
        let store = &self.chunk_store;
        let held = |pos: ChunkPos| store.borrow_chunk(&pos).is_some();
        if self.mesh_dispatcher.ring_side() != side {
            self.mesh_dispatcher
                .resize_claims(side, store.loaded_positions().filter(|&pos| held(pos)));
            // The dispatcher dropped its queue, so the columns ask again.
            self.mesh_columns.resize(side, held);
        } else if self.mesh_columns.ring_side() != side {
            self.mesh_columns.resize(side, held);
        }
    }

    /// Forgets every column's scheduling state, for a new level or dispatcher.
    pub fn reset_mesh_columns(&mut self) {
        self.world_revision += 1;
        self.mesh_columns.reset();
        self.translucent_sorts.reset();
    }

    /// Meshes every loaded column again from scratch, after the renderer
    /// dropped its meshes.
    pub fn rebuild_meshes(&mut self) {
        self.reset_mesh_columns();
        self.remesh_all_columns();
        self.pending_upload.clear();
        self.forget_visibility(occlusion_graph::Update::ClearSections);
        self.pending_load_rescan = true;
    }

    /// Drops every section's visibility and the last walk's result, as when
    /// the meshes go; `clear` says whether the walker keeps the columns.
    pub fn forget_visibility(&mut self, clear: occlusion_graph::Update) {
        self.walker.update(clear);
        self.vis_generation += 1;
        self.vis_walk_pending = false;
        self.section_vis_epoch.clear();
        self.clear_visibility();
        self.vis_valid = false;
    }

    /// Eternal: Leaf Culling's setting; every column meshes again when it
    /// changes.
    pub fn apply_leaf_culling(&mut self, mode: eternal_terrain::chunk::leaf_culling::LeafCulling) {
        if self.mesh_dispatcher.set_leaf_culling(mode) {
            self.remesh_all_columns();
        }
    }

    /// Eternal: Smooth Lighting, Fast leaves and Biome Blend; every column
    /// meshes again when one changes.
    pub fn apply_mesh_options(
        &mut self,
        smooth_lighting: bool,
        fast_leaves: bool,
        biome_blend: i32,
    ) {
        if eternal_terrain::chunk::mesh_options::set(smooth_lighting, fast_leaves, biome_blend) {
            self.remesh_all_columns();
        }
    }

    /// Marks every loaded column for remeshing (F3+A).
    pub fn remesh_all_columns(&mut self) {
        MESH_REBUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let loaded: Vec<ChunkPos> = self.chunk_store.loaded_positions().collect();
        for pos in loaded {
            self.mark_column_dirty(pos);
        }
    }

    /// The chunk column the player stands in.
    pub fn player_chunk(&self) -> ChunkPos {
        ChunkPos::containing(BlockPos::containing(*self.player.position))
    }

    /// Runs one light update (vanilla `ClientLevel.update`, called per frame
    /// from `Minecraft.runTick`: drain queued light tasks, then
    /// `runLightUpdates`) and turns the resulting dirty scope into remesh
    /// work: columns whose chunk-load light applied remesh whole like chunk
    /// loads, individual lit sections remesh as edits. Eternal: the light
    /// thread lights; this takes its frame's share of the remesh work (see
    /// `LightWorker::poll`), a handful of columns, so a burst of chunk loads
    /// spreads over frames.
    pub fn update_light(&mut self) {
        let mut remesh = eternal_world::light::LightRemesh::default();
        self.light_engine.poll(&mut self.chunk_store, &mut remesh);
        // Eternal: the slow-frame log's counts of what the light changed.
        eternal_core::slow_frames::count("lit_columns", remesh.columns.len() as u64);
        let lit_sections: u32 = remesh
            .sections
            .iter()
            .map(|(_, bits)| bits.count_ones())
            .sum();
        eternal_core::slow_frames::count("lit_sections", u64::from(lit_sections));
        if remesh.columns.is_empty() && remesh.sections.is_empty() {
            return;
        }
        // Eternal: a quick-hashed set, and loaded checks that borrow the
        // column instead of cloning its Arc.
        let mut bumped: eternal_world::light::fast_hash::Set<ChunkPos> = Default::default();
        for &(x, z) in &remesh.columns {
            self.keep_column(ChunkPos::new(x, z));
            for p in eternal_world::chunk::column_neighborhood(ChunkPos::new(x, z)) {
                if self.chunk_store.borrow_chunk(&p).is_some() {
                    bumped.insert(p);
                }
            }
        }
        for &pos in &bumped {
            self.mark_column_dirty(pos);
        }
        if !bumped.is_empty() {
            self.pending_load_rescan = true;
        }
        // One mark a column: the light thread grouped its sections as mesh
        // bits, padding sections dropped.
        for &((x, z), sections) in &remesh.sections {
            let col = ChunkPos::new(x, z);
            // Columns already bumped above remesh wholesale anyway.
            if bumped.contains(&col) || self.chunk_store.borrow_chunk(&col).is_none() {
                continue;
            }
            self.world_revision += 1;
            self.mesh_columns.mark(col, sections, true);
        }
    }

    /// Mark an edited section for remeshing as a recompile, ungated by
    /// visibility.
    pub fn enqueue_section_edit(&mut self, col: ChunkPos, si: i32) {
        self.world_revision += 1;
        self.mesh_columns.mark(col, section_bit(si), true);
    }

    /// Vanilla `compileSync` under `PrioritizeChunkUpdates.PLAYER_AFFECTED`:
    /// mesh and upload a column's player-edited sections on the spot so the
    /// edit shows the same frame. (Vanilla defaults to NONE/async, but
    /// pomme's async round-trip is several frames, which leaves a broken
    /// block visibly lingering after its crack overlay completes.) A section
    /// never compiled waits for its neighbours with the async meshes.
    // TODO: vanilla's edit lights before it compiles; here the light lands
    // in the next `update_light` and remeshes the sections again.
    pub fn mesh_sections_edit_now(
        &mut self,
        renderer: &mut Renderer,
        col: ChunkPos,
        sections: std::ops::Range<i32>,
    ) {
        // The edit is in the store already, whichever way it meshes.
        self.world_revision += 1;
        let may_mesh_now =
            self.mesh_columns
                .may_mesh_edit_now(col, section_bits(sections.clone()), || {
                    neighbourhood_lit(&self.chunk_store, &self.light_engine, col)
                });
        if !may_mesh_now {
            for si in sections {
                self.enqueue_section_edit(col, si);
            }
            return;
        }
        // Older async results for these sections are rejected by the
        // buffer's per-section epoch gate (`ChunkMeshData::upload_epoch`).
        let mesh = self
            .mesh_dispatcher
            .mesh_sections_now(&self.chunk_store, col, sections, 0);
        self.apply_mesh_upload(renderer, mesh);
    }

    /// Collect the frame's ready meshes, upload as many as fit the frame's
    /// staging buffer in one coalesced GPU transfer (one fence wait, not one
    /// per mesh) and apply their CPU-side bookkeeping; the rest go first next
    /// frame. Shared with the loading phase, which streams the spawn chunks
    /// in before the game phase takes over.
    pub fn drain_and_upload_meshes(&mut self, renderer: &mut Renderer) {
        let mut batch = self.drain_meshes();
        // Eternal: the slow-frame log's phases, and the meshes the workers
        // had ready (the ones held back from last frame included).
        eternal_core::slow_frames::count("meshes_ready", batch.len() as u64);
        eternal_core::slow_frames::lap("mesh_drain");
        let upload_start = std::time::Instant::now();
        renderer.upload_distant(self.distant.drain());
        let (wanted, gone) = renderer.take_distant_requests();
        self.distant.request(wanted, gone);
        eternal_core::slow_frames::lap("distant_upload");
        let uploads = renderer.upload_chunk_meshes(&batch);
        self.pending_upload = batch.split_off(uploads.taken);
        for mesh in &mut batch {
            self.apply_mesh_bookkeeping(mesh);
        }
        self.last_update_phases.upload_ms = upload_start.elapsed().as_secs_f32() * 1000.0;
        eternal_core::slow_frames::lap("mesh_upload");
        self.apply_uploads(uploads);
        // Distant terrain gives way once a column's sections draw, not once
        // they load: the ring loaded around the view waits on its
        // neighbours to compile.
        let min_section = self.chunk_store.min_section_y();
        for mesh in &batch {
            let sections = self.compiled.get(&mesh.pos).copied().unwrap_or(0);
            renderer.set_distant_column_sections(mesh.pos, sections, min_section);
        }
        eternal_core::slow_frames::lap("mesh_apply");
    }

    /// The meshes still waiting to upload and then the frame's ready ones,
    /// stale ones dropped.
    pub fn drain_meshes(&mut self) -> Vec<ChunkMeshData> {
        let drain_start = std::time::Instant::now();
        let mut batch = std::mem::take(&mut self.pending_upload);
        for mesh in self.mesh_dispatcher.drain_results(batch.len()) {
            // Stale meshes count too: worker time spent is worker time spent.
            if let Some(bench) = &mut self.chunk_load_bench {
                bench.record_mesh(mesh.queue_ms, mesh.mesh_ms);
            }
            batch.push(mesh);
        }
        // Drop a mesh for a load of the chunk that has since unloaded
        // (uploading it would resurrect a column nothing cleans up). One
        // from an older generation still uploads: the buffer's epoch gate
        // keeps it from replacing anything newer, and its sections stay
        // dirty for the newer job.
        batch.retain(|mesh| {
            self.chunk_store.get_chunk(&mesh.pos).is_some()
                && self.mesh_columns.incarnation(mesh.pos) == Some(mesh.incarnation)
        });
        self.last_update_phases.mesh_drain_ms = drain_start.elapsed().as_secs_f32() * 1000.0;
        batch
    }

    /// Vanilla `SectionUpdateTracker.hasAllNeighbors` plus
    /// `LevelRenderer.isSectionCompiledAndVisible`: the section holding
    /// `camera_block` may only have compiled once its column's whole 3x3
    /// neighbourhood was loaded and lit, and it must have a mesh — an empty one
    /// counts, as vanilla's empty `CompiledSectionMesh` does.
    pub fn camera_section_ready(&self, camera_block: glam::IVec3) -> bool {
        let column = ChunkPos::containing(BlockPos::new(
            camera_block.x,
            camera_block.y,
            camera_block.z,
        ));
        let section = (camera_block.y - self.chunk_store.min_y()) >> 4;
        let compiled = self
            .compiled
            .get(&column)
            .is_some_and(|mask| mask & section_bit(section) != 0);
        neighbourhood_lit(&self.chunk_store, &self.light_engine, column) && compiled
    }

    /// Vanilla `ClientPacketListener.handleLogin`/`handleRespawn`: clear the
    /// loaded flag and start waiting for the new level.
    pub fn start_level_load(&mut self) {
        self.client_loaded = false;
        // TODO: vanilla gives a newly created singleplayer world a 500ms close
        // delay (`Minecraft.doWorldLoad`); Pomme can't tell a fresh world from
        // an opened one yet.
        let mut tracker = LevelLoadTracker::start_client_load(
            std::time::Duration::ZERO,
            std::time::Instant::now(),
        );
        // 1.20.1 and 1.20.2 have no LEVEL_CHUNKS_LOAD_START game event (1.20.4
        // added it), so nothing would ever move the tracker on; those clients
        // had the level from the login packet.
        if eternal_core::version::session_protocol() < 765 {
            tracker.loading_packets_received();
        }
        self.level_load = Some(tracker);
    }

    /// Adopt a finished mesh's CPU-side state: its per-section visibility sets,
    /// epoch-guarded so a stale result can't overwrite a newer edit's
    /// visibility, and the sections it compiled. The upload can still starve
    /// a section afterwards, which `apply_uploads` takes back out.
    pub(crate) fn apply_mesh_bookkeeping(&mut self, mesh: &mut ChunkMeshData) {
        if let Some(t) = &mesh.timing {
            let ms = |d: std::time::Duration| d.as_secs_f32() * 1000.0;
            tracing::trace!(
                "edit remesh [{}, {}]: queue {:.1}ms + mesh {:.1}ms + drain {:.1}ms = {:.1}ms",
                mesh.pos.x,
                mesh.pos.z,
                ms(t.started_at - t.enqueued_at),
                ms(t.meshed_at - t.started_at),
                ms(t.meshed_at.elapsed()),
                ms(t.enqueued_at.elapsed()),
            );
        }
        let pos = mesh.pos;
        for (si, vis) in std::mem::take(&mut mesh.visibility) {
            let e = self.section_vis_epoch.entry((pos, si)).or_insert(0);
            if mesh.upload_epoch >= *e {
                *e = mesh.upload_epoch;
                self.walker
                    .update(occlusion_graph::Update::Section { pos, si, vis });
            }
        }
        let meshed = section_bits(mesh.replaced.clone());
        self.mesh_columns.meshed(pos, mesh.content_gen, meshed);
        self.translucent_sorts.meshed(
            pos,
            mesh.min_y,
            mesh.replaced.clone(),
            &mesh.sections,
            mesh.sorted_for,
        );
        *self.compiled.entry(pos).or_default() |= meshed;
    }

    /// Starved sections aren't drawn, so they aren't compiled; those with
    /// room come free for them are marked dirty again so the next rescan
    /// re-enqueues them.
    pub(super) fn apply_uploads(&mut self, uploads: eternal_terrain::chunk::buffer::ChunkUploads) {
        for (pos, sections) in uploads.starved {
            self.uncompile(pos, section_bits(sections));
        }
        for (pos, sections) in uploads.remesh {
            let bits = section_bits(sections);
            self.uncompile(pos, bits);
            self.mesh_columns.remark(pos, bits);
        }
    }

    pub(super) fn uncompile(&mut self, pos: ChunkPos, bits: u32) {
        if let Some(mask) = self.compiled.get_mut(&pos) {
            *mask &= !bits;
        }
    }

    /// Upload a finished mesh and apply its bookkeeping. The sync edit path;
    /// the frame drain batches uploads instead.
    pub(super) fn apply_mesh_upload(&mut self, renderer: &mut Renderer, mut mesh: ChunkMeshData) {
        self.apply_mesh_bookkeeping(&mut mesh);
        let uploads = renderer.upload_chunk_meshes(std::slice::from_ref(&mesh));
        self.apply_uploads(uploads);
    }

    /// Drive the cave-cull occlusion walk: apply a finished async walk to the
    /// per-column draw masks, then schedule the next one on 8-block camera
    /// movement or chunk loads (one at a time, off the main thread — vanilla's
    /// async, movement-gated cadence). The walk is rotation-independent;
    /// frustum culling runs per-frame on the GPU.
    pub fn update_visibility(
        &mut self,
        renderer: &mut Renderer,
        player_chunk: ChunkPos,
        loads_happened: bool,
    ) {
        // Before the camera is placed the frustum is meaningless, so trust
        // nothing and let the queue mesh everything nearest-first.
        if !self.position_set {
            if self.vis_valid {
                self.vis_valid = false;
                self.clear_visibility();
            }
            return;
        }

        // Apply a finished walk (its result lags a few frames, like vanilla's).
        if let Some(result) = self.walker.try_result()
            && result.generation == self.vis_generation
        {
            self.vis_walk_pending = false;
            let sections = self.chunk_store.section_count() as u32;
            self.mesh_gate = MeshGate::default();
            for &mask in result.in_view.values() {
                self.mesh_gate.add(mask, sections);
            }
            self.in_view_masks = result.in_view;
            self.vis_valid = true;
            renderer.set_chunk_visibility(result.draw);
        }

        // Schedule the next walk on 8-block movement, chunk loads, or an
        // invalidated result (`!vis_valid`, e.g. the F3+O toggle forcing a
        // recompute while stationary), one in flight.
        let eye = renderer.camera_render_position();
        let cam_bucket = (
            (eye.x / 8.0).floor() as i32,
            (eye.y / 8.0).floor() as i32,
            (eye.z / 8.0).floor() as i32,
        );
        if !self.vis_walk_pending
            && (!self.vis_valid || cam_bucket != self.last_vis_cam || loads_happened)
        {
            self.last_vis_cam = cam_bucket;
            self.vis_walk_pending = true;
            self.walker.walk(occlusion_graph::Walk {
                generation: self.vis_generation,
                cam_col: player_chunk,
                eye,
                planes: renderer.frustum_planes(),
                planes_wide: renderer.frustum_planes_dilated(occlusion_graph::VIS_MARGIN_RADIANS),
                min_y: self.chunk_store.min_y(),
                section_count: self.chunk_store.section_count(),
                occlusion: self.chunk_occlusion_enabled,
            });
        }
    }

    /// Drops the last walk's in-view masks and the totals made from them.
    pub(crate) fn clear_visibility(&mut self) {
        self.in_view_masks.clear();
        self.mesh_gate = MeshGate::default();
    }

    /// Publishes every loaded column's dirty sections to the mesh workers,
    /// re-meshing a whole column when the player's movement changes its LOD.
    /// Like vanilla, every section in render distance meshes regardless of
    /// visibility (occlusion gates only drawing), once its neighbour columns
    /// are loaded and lit, and the queue orders the backlog nearest-first.
    /// Runs every frame, publishing only when the work or the camera's
    /// 8-block bucket changed.
    pub fn rescan_mesh_jobs(&mut self, chunk_detail: u32, eye: glam::DVec3) {
        // Eternal: a dispatcher built since the last fit (a pack reload or a
        // new protocol) starts at the smallest side.
        if self.mesh_dispatcher.ring_side() != self.chunk_store.ring_side() {
            self.fit_chunk_grid();
        }
        let player_chunk = self.player_chunk();
        let camera = *self.player.position;
        // Eternal: sections the camera has moved around mesh again, their
        // translucent quads sorted from here.
        let t_sorts = std::time::Instant::now();
        self.mesh_dispatcher.set_camera(eye);
        for (pos, si) in self.translucent_sorts.due(eye) {
            self.mesh_columns.remark(pos, section_bit(si));
        }
        eternal_core::slow_frames::add("rescan/sorts", t_sorts.elapsed());
        // Eternal: most frames change nothing the scan would act on.
        if self.mesh_columns.idle((player_chunk, chunk_detail), camera) {
            return;
        }
        let t0 = std::time::Instant::now();
        let loaded: Vec<ChunkPos> = self.chunk_store.loaded_positions().collect();
        let dispatcher = &self.mesh_dispatcher;
        let requests = self.mesh_columns.requests(
            &loaded,
            camera,
            section_mask(self.chunk_store.section_count()),
            |pos| crate::app::core::chunk_lod(pos, player_chunk, chunk_detail),
            |pos| dispatcher.claimed_generation(pos),
            |pos| neighbourhood_lit(&self.chunk_store, &self.light_engine, pos),
        );
        let t1 = std::time::Instant::now();
        eternal_core::slow_frames::add("rescan/requests", t1 - t0);
        eternal_core::slow_frames::count("rescan_loaded", loaded.len() as u64);
        if let Some(requests) = requests {
            eternal_core::slow_frames::count("rescan_jobs", requests.len() as u64);
            self.mesh_dispatcher
                .publish(&self.chunk_store, camera, requests);
        }
        eternal_core::slow_frames::add("rescan/publish", t1.elapsed());
    }
}
