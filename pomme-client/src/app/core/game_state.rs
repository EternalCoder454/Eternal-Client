//! The level's chunk, light and position updates on GameState, and light
//! queueing.

#[allow(unused_imports)]
use super::*;

/// The level's chunk, light and position updates, shared by the windowed
/// client and the headless chunk benchmark; the caller does any renderer work.
impl GameState {
    /// The distant mesher tints with the chunk mesher's colours, so it takes
    /// them again whenever the dispatcher or its biomes change.
    pub(super) fn sync_distant_colors(&mut self) {
        self.distant
            .set_colors(self.mesh_dispatcher.distant_colors());
    }

    pub fn select_protocol(&mut self, protocol: i32) {
        let previous_slot = self.block_registry.block_state_table().table_slot();
        self.block_registry.select_protocol(protocol);
        if previous_slot != self.block_registry.block_state_table().table_slot() {
            self.mesh_dispatcher = self
                .mesh_dispatcher
                .recreate_for_version(self.block_registry.owned_render_view());
            self.sync_distant_colors();
            self.set_distant_cache_key();
            self.respawn_light(self.light_engine.has_sky());
        }
    }

    /// A fresh light engine for the chunk store's level, reading the current
    /// block table.
    pub(super) fn respawn_light(&mut self, has_sky: bool) {
        self.light_engine = eternal_world::light::LightWorker::spawn(
            self.chunk_store.height(),
            self.chunk_store.min_y(),
            has_sky,
            self.block_registry.block_state_table(),
        );
    }

    /// Distant terrain stores block states and biomes by id, so it keeps
    /// them apart per block table and biome registry.
    pub(crate) fn set_distant_cache_key(&mut self) {
        if let Some(biomes) = eternal_net_client::net::connection::biome_registry(&self.registries)
        {
            self.distant.set_cache_key(
                self.block_registry.block_state_table().table_slot(),
                biomes.map.keys(),
                &self.world_key.scope(),
            );
        }
    }

    /// Keeps `pos`'s column as distant terrain of the current dimension.
    pub fn keep_column(&self, pos: eternal_world::position::ChunkPos) {
        self.distant
            .capture(&self.dimension, pos, &self.chunk_store);
    }

    /// Keeps the columns edited since the distant terrain took them.
    pub fn keep_edited_columns(&mut self) {
        for pos in std::mem::take(&mut self.edited_columns) {
            self.keep_column(pos);
        }
    }

    /// The server's block tags, for the game and the mesher alike; `None`
    /// clears them.
    pub fn set_block_tags(&mut self, tags: Option<Vec<(String, Vec<i32>)>>) {
        match tags {
            Some(tags) => self.block_registry.replace_tags(tags),
            None => self.block_registry.clear_tags(),
        }
        self.mesh_dispatcher
            .set_block_tags(Arc::clone(self.block_registry.tags()));
    }

    pub fn set_biome_climate(
        &mut self,
        colors: HashMap<u32, eternal_terrain::chunk::mesher::BiomeClimate>,
    ) {
        tracing::info!("Received {} biome climate entries", colors.len());
        self.biome_climate = Arc::new(colors);
        self.mesh_dispatcher
            .set_biome_climate(Arc::clone(&self.biome_climate));
        self.sync_distant_colors();
    }

    /// Drops every entity, as a level going away takes its own with it.
    pub(super) fn clear_entities(&mut self) {
        self.entity_store = eternal_game::entity::EntityStore::new();
        self.item_entity_store = eternal_game::entity::ItemEntityStore::new();
        self.non_living_store.clear();
        self.entity_positions.clear();
        self.entity_kinds.clear();
        self.vehicle_passengers.clear();
        self.silent_entities.clear();
        // Eternal: a leash names entity ids, which the next level reuses.
        self.server.leashes.clear();
    }

    /// Resets the level for a new dimension, with a mesh dispatcher for its
    /// shading. The caller clears the old meshes.
    pub fn enter_dimension(
        &mut self,
        dim: DimensionInfo,
        render_distance: u32,
        mesh_source: &impl MeshSource,
        resources: &dyn ResourceManager,
    ) {
        let DimensionInfo {
            height,
            min_y,
            has_skylight,
            cardinal_light,
            ambient_light,
            default_clock,
            flat,
            environment,
        } = dim;
        tracing::info!(
            "Dimension: height={height}, min_y={min_y}, skylight={has_skylight}, cardinal_light={cardinal_light:?}"
        );
        self.cardinal_light = cardinal_light;
        self.ambient_light = ambient_light;
        self.default_clock = default_clock;
        self.flat = flat;
        self.environment = *environment;
        // Eternal: lava's current strength follows the dimension.
        self.player.fast_lava = self.environment.fast_lava;
        // Eternal: what sets the sky, for diagnosing a server's black sky.
        {
            let sky = &self.environment.sky_color;
            tracing::info!(
                "Sky colour layers: dimension={}, biomes with it={}/{}, timeline tracks={}",
                sky.dimension.is_some(),
                sky.biomes.iter().filter(|b| b.is_some()).count(),
                sky.biomes.len(),
                sky.tracks.len(),
            );
        }
        // Vanilla `EnvironmentAttributeProbe.reset`: no biomes until the
        // next tick samples the new level's.
        self.biome_weights = Default::default();
        self.environment_probe = EnvironmentProbe::new(self.resolve_environment());
        // The old level's columns stay as its distant terrain; the name
        // still names it until `DimensionName`.
        self.keep_edited_columns();
        self.chunk_store = ChunkStore::new_with_dimension(render_distance, height, min_y);
        self.respawn_light(has_skylight);
        // The old level's block entities, moving blocks among them.
        self.block_entity_anim = Default::default();
        self.position_set = false;
        // Login/respawn recreate vanilla's LocalPlayer, resetting
        // the XP display sentinel; waypoints persist.
        self.xp_display_start_tick = i64::MIN;
        self.controlled_vehicle_id = None;
        self.riding_vehicle_id = None;
        self.player.jump_riding_ticks = 0;
        self.player.jump_riding_scale = 0.0;
        self.player.reset_hurt_state();
        // The meshes went with the old level, so their bookkeeping
        // has to go too, or the new level's camera section reads as
        // already meshed.
        self.forget_visibility(VisUpdate::Clear);
        self.compiled.clear();
        self.clear_visibility();
        self.mesh_dispatcher = mesh_source.create_mesh_dispatcher(
            self.block_registry.owned_render_view(),
            Arc::clone(&self.biome_climate),
            resources,
            cardinal_light,
        );
        self.sync_distant_colors();
        self.reset_mesh_columns();
        // Eternal: the new store, dispatcher and columns at the grid size
        // the server's view distance needs too.
        self.fit_chunk_grid();
    }

    /// Stores a column the network thread parsed.
    pub fn load_chunk(
        &mut self,
        pos: eternal_world::position::ChunkPos,
        chunk: eternal_world::chunk::Chunk,
        light: &eternal_net_client::net::PacketLightData,
    ) {
        self.chunk_store.insert_parsed(pos, chunk);
        // Eternal: its heightmap and biomes are readable before its light
        // lands and marks it for meshing.
        self.world_revision += 1;
        if let Some(chunk) = self.chunk_store.get_chunk(&pos) {
            self.light_engine.chunk_loaded((pos.x, pos.z), chunk);
        }
        self.walker.update(VisUpdate::Load(pos));
        // The column meshes once its queued light applies (vanilla
        // schedules the rebuild from enableChunkLight, not here).
        queue_light_apply(self, pos, light, true);
    }

    /// Vanilla `handleChunksBiomes`: the columns' new biomes, then every
    /// loaded column around them remeshes, since biome tints blend across
    /// column edges.
    pub fn replace_biomes(&mut self, chunks: &[(eternal_world::position::ChunkPos, Box<[u8]>)]) {
        let biomes = eternal_net_client::net::connection::biome_count(&self.registries);
        for (pos, data) in chunks {
            if let Err(e) = self.chunk_store.replace_biomes(*pos, data, biomes) {
                tracing::error!("Failed to replace biomes in [{}, {}]: {e}", pos.x, pos.z);
            }
        }
        for (pos, _) in chunks {
            for column in eternal_world::chunk::column_neighborhood(*pos) {
                if self.chunk_store.get_chunk(&column).is_some() {
                    self.mark_column_dirty(column);
                }
            }
        }
    }

    pub fn apply_light_update(
        &mut self,
        pos: eternal_world::position::ChunkPos,
        light: &eternal_net_client::net::PacketLightData,
    ) {
        queue_light_apply(self, pos, light, false);
    }

    /// The caller removes the column's mesh.
    pub fn unload_chunk(&mut self, pos: eternal_world::position::ChunkPos) {
        self.keep_column(pos);
        self.edited_columns.remove(&pos);
        self.chunk_store.unload_chunk(&pos);
        self.block_entity_anim.drop_chunk(pos.x, pos.z);
        self.light_engine.chunk_unloaded((pos.x, pos.z));
        self.forget_mesh_column(pos);
        self.compiled.remove(&pos);
        let sections = self.chunk_store.section_count();
        if let Some(mask) = self.in_view_masks.remove(&pos) {
            self.mesh_gate.remove(mask, sections as u32);
        }
        for si in 0..sections {
            self.section_vis_epoch.remove(&(pos, si));
        }
        self.walker.update(VisUpdate::Unload { pos });
        // Eternal: a teleport leaves these maps at their peak size.
        {
            use eternal_core::shrink::ShrinkSparse;
            self.edited_columns.shrink_sparse();
            self.compiled.shrink_sparse();
            self.in_view_masks.shrink_sparse();
            self.section_vis_epoch.shrink_sparse();
        }
    }

    /// Vanilla `handleMovePlayer`. Returns whether the player moved, for the
    /// caller to reset the camera.
    pub fn apply_player_position(
        &mut self,
        connection: &ConnectionHandle,
        id: u32,
        change: &pomme_protocol::entity::PositionMoveRotation,
        relative: &pomme_protocol::entity::Relative,
    ) -> bool {
        let is_passenger = self.riding_vehicle_id.is_some();
        let correction =
            resolve_player_position_correction(&self.player, change, relative, is_passenger);
        if let Some(correction) = &correction {
            self.player.position = correction.position;
            self.player.prev_position = correction.prev_position;
            self.player.velocity = correction.velocity;
            self.player.look_dir = correction.look_dir;
            self.player.prev_look_dir = correction.prev_look_dir;

            let to_chunk_coord = |v: f64| (v.floor() as i32).div_euclid(16);
            self.chunk_store
                .set_center(eternal_world::position::ChunkPos::new(
                    to_chunk_coord(correction.position.x),
                    to_chunk_coord(correction.position.z),
                ));

            if !self.position_set {
                self.position_set = true;
                tracing::info!(
                    "Player position set to ({:.1}, {:.1}, {:.1})",
                    correction.position.x,
                    correction.position.y,
                    correction.position.z
                );
            }
        }

        // Vanilla `handleMovePlayer` accepts with the pose it took, even
        // when mounted, and sends no move packet after it.
        connection.packet_tx.send(GamePacket::AcceptTeleportation {
            id: id as i32,
            position: self.player.position.into(),
            y_rot: self.player.look_dir.y_rot_deg(),
            x_rot: self.player.look_dir.x_rot_deg(),
        });
        self.interaction.on_teleport();
        correction.is_some()
    }

    /// Vanilla `Options.setServerRenderDistance`, from the login and
    /// `SetChunkCacheRadius`; clamped to the chunk grid's largest size, which
    /// vanilla `handleSetChunkCacheRadius` resizes the grid for.
    pub fn set_server_view_distance(&mut self, distance: u32) {
        tracing::info!("Server view distance: {distance}");
        self.server_render_distance = distance.min(eternal_world::chunk::MAX_VIEW_DISTANCE);
        self.fit_chunk_grid();
    }
}

/// Queues a column's packet light for the per-tick apply. Chunk loads enable
/// the column, standalone light updates are corrections.
pub(super) fn queue_light_apply(
    game: &mut GameState,
    pos: eternal_world::position::ChunkPos,
    light: &eternal_net_client::net::PacketLightData,
    enable: bool,
) {
    let count = game.light_engine.light_section_count();
    game.light_engine
        .queue_task(eternal_world::light::LightTask::ApplyLight {
            pos: (pos.x, pos.z),
            sky: eternal_world::light::section_entries(
                count,
                &light.sky_y_mask,
                &light.empty_sky_y_mask,
                &light.sky_updates[..],
            ),
            block: eternal_world::light::section_entries(
                count,
                &light.block_y_mask,
                &light.empty_block_y_mask,
                &light.block_updates[..],
            ),
            enable,
        });
}

/// Mirror of vanilla `LevelExtractor.setBlockDirty`: a block at (x,y,z) dirties
/// its own 16³ section plus any neighbour section it touches when on a boundary
/// (the 3×3×3-block cascade → up to a few sections). Pushes deduped
/// `(column, section_index)` keys.
pub(super) fn dirty_sections_for_block(
    out: &mut Vec<(eternal_world::position::ChunkPos, i32)>,
    x: i32,
    y: i32,
    z: i32,
    min_y: i32,
    section_count: i32,
) {
    for bz in (z - 1)..=(z + 1) {
        for bx in (x - 1)..=(x + 1) {
            for by in (y - 1)..=(y + 1) {
                let si = (by - min_y).div_euclid(16);
                if si < 0 || si >= section_count {
                    continue;
                }
                let col =
                    eternal_world::position::ChunkPos::new(bx.div_euclid(16), bz.div_euclid(16));
                let key = (col, si);
                if !out.contains(&key) {
                    out.push(key);
                }
            }
        }
    }
}
