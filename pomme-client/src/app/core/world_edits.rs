//! Server block changes, pistons, entity sounds and break effects.

#[allow(unused_imports)]
use super::*;

/// Whether vanilla makes a new `ClientLevel`: `handleLogin` always does,
/// `handleRespawn` only when the dimension changes. A server need not remove
/// the old level's entities itself, and a proxy moving the player between
/// servers doesn't.
pub(super) fn starts_new_level(login: bool, old_dimension: &str, dimension: &str) -> bool {
    login || old_dimension != dimension
}

/// Whether the rest of the queue may wait for the next frame: only once the
/// chunk budget is spent and while this frame owes no tick, so every packet
/// received before a tick is handled before it runs.
pub(super) fn defer_packets(chunk_work: std::time::Duration, tick_accumulator: f32) -> bool {
    chunk_work >= CHUNK_PACKET_BUDGET && tick_accumulator < crate::app::TICK_RATE
}

/// Applies a server-driven block change: block-entity sync, prediction
/// absorption, the block + light write, and the remesh cascade. The block
/// entity syncs even when a pending prediction absorbs the update (the state
/// is applied later in `acknowledge`), so e.g. a chest placed where a break
/// was just predicted still gets its entry.
pub(super) fn apply_server_block(
    game: &mut GameState,
    audio: &eternal_audio::AudioEngine,
    priority_remesh: &mut Vec<(eternal_world::position::ChunkPos, i32)>,
    pos: eternal_world::position::BlockPos,
    state: pomme_block::BlockState,
) {
    // Eternal: place sound for a placement the client couldn't predict.
    game.interaction.server_block_changed(
        game.block_registry.block_state_table(),
        audio,
        &game.chunk_store,
        pos,
        state,
    );
    sync_block_entities(game, pos, state);
    if game.interaction.update_known_server_state(&pos, state) {
        return;
    }
    write_block(game, priority_remesh, pos, state);
}

/// Vanilla `Level.setBlock` from the client's own code, which no pending
/// prediction absorbs.
pub(super) fn set_client_block(
    game: &mut GameState,
    priority_remesh: &mut Vec<(eternal_world::position::ChunkPos, i32)>,
    pos: eternal_world::position::BlockPos,
    state: pomme_block::BlockState,
) {
    sync_block_entities(game, pos, state);
    write_block(game, priority_remesh, pos, state);
}

pub(super) fn sync_block_entities(
    game: &mut GameState,
    pos: eternal_world::position::BlockPos,
    state: pomme_block::BlockState,
) {
    let block_state_data = game.block_registry.block_state_data(state);
    // Vanilla drops a moving block's entity once its cell holds anything else.
    if block_state_data.id() != "moving_piston" {
        game.block_entity_anim.pistons.remove(&pos);
    }
    eternal_game::world::block_entity::sync_block_entity(
        &mut game.chunk_store.block_entities,
        pos,
        block_state_data,
    );
}

/// The block + light write and the remesh cascade.
pub(super) fn write_block(
    game: &mut GameState,
    priority_remesh: &mut Vec<(eternal_world::position::ChunkPos, i32)>,
    pos: eternal_world::position::BlockPos,
    state: pomme_block::BlockState,
) {
    eternal_world::light::set_block_and_light(
        &game.chunk_store,
        &mut game.light_engine,
        game.block_registry.block_state_table(),
        pos.x,
        pos.y,
        pos.z,
        state,
    );
    game.edited_columns
        .insert(eternal_world::position::ChunkPos::containing(pos));
    dirty_sections_for_block(
        priority_remesh,
        pos.x,
        pos.y,
        pos.z,
        game.chunk_store.min_y(),
        game.chunk_store.section_count(),
    );
}

/// The client world as the piston code sees it. Destroyed blocks' effects
/// wait for the caller, which owns the audio and the particle registry.
pub(super) struct ClientPistonLevel<'a> {
    pub(super) game: &'a mut GameState,
    pub(super) remesh: &'a mut Vec<(eternal_world::position::ChunkPos, i32)>,
    pub(super) destroyed: Vec<(eternal_world::position::BlockPos, pomme_block::BlockState)>,
}

impl<'a> ClientPistonLevel<'a> {
    pub(super) fn new(
        game: &'a mut GameState,
        remesh: &'a mut Vec<(eternal_world::position::ChunkPos, i32)>,
    ) -> Self {
        Self {
            game,
            remesh,
            destroyed: Vec::new(),
        }
    }
}

impl eternal_game::world::piston::PistonLevel for ClientPistonLevel<'_> {
    fn block_registry(&self) -> &eternal_game::world::block::block_registry::BlockRegistry {
        &self.game.block_registry
    }

    fn block(&self, pos: eternal_world::position::BlockPos) -> pomme_block::BlockState {
        self.game.chunk_store.get_block_state(pos.x, pos.y, pos.z)
    }

    fn set_block(
        &mut self,
        pos: eternal_world::position::BlockPos,
        state: pomme_block::BlockState,
    ) {
        set_client_block(self.game, self.remesh, pos, state);
    }

    fn is_loaded(&self, pos: eternal_world::position::BlockPos) -> bool {
        let chunk = eternal_world::position::ChunkPos::containing(pos);
        self.game.chunk_store.get_chunk(&chunk).is_some()
    }

    fn min_y(&self) -> i32 {
        self.game.chunk_store.min_y()
    }

    fn max_y(&self) -> i32 {
        self.game.chunk_store.min_y() + self.game.chunk_store.height() as i32 - 1
    }

    fn pistons(&mut self) -> &mut eternal_game::world::piston::MovingPistons {
        &mut self.game.block_entity_anim.pistons
    }

    fn destroy_effect(
        &mut self,
        pos: eternal_world::position::BlockPos,
        state: pomme_block::BlockState,
    ) {
        self.destroyed.push((pos, state));
    }
}

/// Vanilla `PistonMovingBlockEntity.tick` for the client's moving blocks, at
/// the block-entity point of the game tick; their landings remesh at once.
pub(crate) fn tick_moving_pistons(game: &mut GameState) {
    let mut remesh = Vec::new();
    let mut level = ClientPistonLevel::new(game, &mut remesh);
    let tick = level.game.tick_count;
    eternal_game::world::piston::tick(&mut level, |level, pos, piston, new_progress| {
        let game = &mut *level.game;
        // A passenger moves with its vehicle, which the server moves.
        if game.position_set && game.riding_vehicle_id.is_none() {
            // TODO: vanilla's client also moves other entities in the way;
            // the server's position updates do it here.
            let extra_boxes = game.collidable_player_boxes();
            let world = eternal_game::physics::collision::CollisionWorld::with_block_entities(
                &game.chunk_store,
                game.block_registry.block_state_table(),
                &game.block_entity_anim,
            )
            .with_extra_boxes(&extra_boxes);
            movement::push_by_moving_piston(
                &mut game.player,
                world,
                game.block_registry.tags(),
                pos,
                piston,
                new_progress,
                tick,
            );
        }
    });
    enqueue_edits(game, &remesh);
}

/// Marks edited sections for remeshing as recompiles, ungated by visibility.
pub(super) fn enqueue_edits(
    game: &mut GameState,
    sections: &[(eternal_world::position::ChunkPos, i32)],
) {
    for &(col, si) in sections {
        game.enqueue_section_edit(col, si);
    }
}

/// The texture of what `e` holds in its main hand, for its eating crumbs.
pub(super) fn mouth_item_texture(e: &eternal_game::entity::LivingEntity) -> Option<String> {
    let pomme_item::ItemStack::Present(held) =
        e.equipment(pomme_item::components::EquipmentSlot::Mainhand)?
    else {
        return None;
    };
    Some(eternal_game::particle::item_particle_texture(held.kind))
}

/// `ThrownEgg` and `Snowball`'s `handleEntityEvent(3)`: the item-break puff.
/// An egg without an item draws none; a snowball without one draws
/// `ITEM_SNOWBALL`.
pub(super) fn thrown_item_break(game: &mut GameState, id: i32, camera_pos: glam::DVec3) {
    use eternal_game::particle::{EGG_BREAK_SPREAD, ItemBreak, item_particle_texture};

    let Some(e) = game.non_living_store.get(id) else {
        return;
    };
    let held = e.item.as_ref().map(|item| item.kind);
    let (item, kind) = match (e.kind, held) {
        (EntityKind::Egg, Some(item)) => (item, ItemBreak::Item(EGG_BREAK_SPREAD)),
        (EntityKind::Snowball, Some(item)) => (item, ItemBreak::Item(0.0)),
        (EntityKind::Snowball, None) => (ItemKind::Snowball, ItemBreak::Snowball),
        _ => return,
    };
    game.particle_store.add_thrown_item_break_particles(
        &item_particle_texture(item),
        e.position.into(),
        kind,
        camera_pos,
    );
}

/// The client half of `Panda.addEatingParticles`, flagged by the entity tick
/// (the sound is the server's broadcast).
pub(super) fn panda_eating_particles(game: &mut GameState, camera_pos: glam::DVec3) {
    for e in game.entity_store.living.values() {
        if e.entity_type != pomme_registry::builtin::EntityKind::Panda || !e.panda.eat_particles {
            continue;
        }
        let Some(texture) = mouth_item_texture(e) else {
            continue;
        };
        game.particle_store.add_panda_eating_particles(
            &texture,
            e.position.into(),
            glam::DVec3::from(e.eye_position(1.0)).y,
            e.look_dir.x_rot_deg(),
            e.look_dir.y_rot_deg(),
            e.body_y_rot_deg,
            camera_pos,
        );
    }
}

/// A sound following an entity, skipped while it's silent (vanilla
/// `EntityBoundSoundInstance.canPlaySound`); the playing instance's id.
#[allow(clippy::too_many_arguments)]
pub(crate) fn play_entity_sound(
    audio: &mut eternal_audio::AudioEngine,
    game: &mut GameState,
    entity_id: i32,
    sound: &eternal_audio::SoundRef,
    category: u8,
    volume: f32,
    pitch: f32,
    seed: u64,
) -> Option<u64> {
    if game.silent_entities.contains(&entity_id) {
        return None;
    }
    let pos = (entity_id == game.player.entity_id)
        .then_some(game.player.position)
        .or_else(|| game.entity_positions.get(&entity_id).copied())?;
    audio.play_entity_sound(
        sound,
        category,
        eternal_audio::EntitySoundTarget { id: entity_id, pos },
        volume,
        pitch,
        seed,
    )
}

/// Plays the sounds the player's moves queued this tick, its own and the
/// pistons' pushes alike, where it stands: vanilla `LocalPlayer.playSound`,
/// which plays them locally while the server sends them only to other
/// players.
pub(crate) fn play_movement_sounds(audio: &eternal_audio::AudioEngine, game: &mut GameState) {
    let silent = game.silent_entities.contains(&game.player.entity_id);
    for queued in std::mem::take(&mut game.player.movement_sounds.pending) {
        if queued.unless_silent && silent {
            continue;
        }
        audio.play_world_sound(
            &eternal_audio::SoundRef::event(queued.event),
            eternal_audio::CATEGORY_PLAYERS,
            game.player.position,
            queued.volume,
            queued.pitch,
            fastrand::u64(..),
        );
    }
}

/// Starts the wind of a glide that began since the last tick, then ticks
/// every wind playing (`SoundEngine.tick`).
pub(crate) fn tick_elytra_winds(audio: &eternal_audio::AudioEngine, game: &mut GameState) {
    let player = &mut game.player;
    if std::mem::take(&mut player.start_elytra_wind)
        && let Some(wind) = eternal_audio::elytra_wind::ElytraWind::start(audio, player.position)
    {
        game.elytra_winds.push(wind);
    }
    let (pos, fall_flying, velocity) = (player.position, player.fall_flying, *player.velocity);
    game.elytra_winds
        .retain_mut(|wind| wind.tick(audio, pos, fall_flying, velocity));
}

/// Ticks every minecart's rumble and the inside ones of the cart the local
/// player rides (`SoundEngine.tick`), stopping those whose cart is gone or
/// silent (`canPlaySound`) or whose rider left.
pub(crate) fn tick_minecart_sounds(audio: &eternal_audio::AudioEngine, game: &mut GameState) {
    // A cart off its rails is silent under `NewMinecartBehavior`.
    let speed_of = |id: i32| {
        let silent = game.silent_entities.contains(&id);
        game.non_living_store
            .get(id)
            .filter(|_| !silent)
            .map(|cart| {
                let plays = cart.minecart.on_rails || cart.minecart.lerp.is_none();
                (
                    cart.position,
                    cart.velocity.x.hypot(cart.velocity.z) as f32,
                    plays,
                )
            })
    };
    let runs_normally = game.tick_rate.runs_normally();
    game.minecart_sounds.retain(|&id, sound| {
        let Some((pos, speed, plays)) = speed_of(id) else {
            sound.stop(audio);
            return false;
        };
        sound.tick(audio, pos, speed, runs_normally && plays);
        true
    });
    let (riding, underwater) = (game.riding_vehicle_id, game.player.eyes_in_water);
    game.riding_minecart_sounds.retain(|sound| {
        let Some((pos, speed, plays)) =
            speed_of(sound.vehicle).filter(|_| riding == Some(sound.vehicle))
        else {
            sound.stop(audio);
            return false;
        };
        sound.tick(audio, pos, if plays { speed } else { 0.0 }, underwater);
        true
    });
}

/// `LevelEventHandler` case 2004, a spawner's spawn.
pub(super) const MOB_SPAWN_PARTICLES_EVENT: u32 = 2004;
pub(super) const MOB_SPAWN_PARTICLE_PAIRS: usize = 20;

/// Vanilla `LevelEventHandler` case 2001: a broken block's sound and
/// particles.
pub(super) fn block_break_effect(
    audio: &eternal_audio::AudioEngine,
    game: &mut GameState,
    pos: eternal_world::position::BlockPos,
    state: pomme_block::BlockState,
) {
    let block_state_data = game.block_registry.block_state_data(state);
    if !block_state_data.is_air() {
        eternal_game::player::interaction::play_break_sound_for_id(
            audio,
            game.block_registry.block_state_table(),
            block_state_data.id(),
            pos,
        );
    }
    game.particle_store.add_destroy_block_effect(
        pos,
        state,
        game.block_registry.render_view(),
        &game.chunk_store,
        &game.biome_climate,
    );
}

/// The local player's box as a push target, gated on `LivingEntity.isPushable`
/// and `EntitySelector.NO_SPECTATORS`.
pub(super) fn local_push_box(game: &GameState) -> Option<eternal_game::physics::aabb::Aabb> {
    (game.player.health > 0.0
        && !eternal_game::player::is_spectator(game.player.game_mode)
        && !movement::on_climbable(
            &game.player,
            &game.chunk_store,
            game.block_registry.block_state_table(),
            game.block_registry.tags(),
        ))
    .then(|| game.player.bounding_box())
}

/// Starts an entity's hurt animation, with a direction for the packets that
/// carry one. The local player lives outside the entity store.
pub(super) fn hurt_entity(game: &mut GameState, id: i32, dir: Option<f32>) {
    if id != game.player.entity_id {
        game.entity_store.mark_hurt(id);
        if dir.is_some() {
            game.non_living_store.animate_hurt(id);
        }
    } else if let Some(yaw) = dir {
        game.player.animate_hurt(yaw);
    } else {
        game.player.mark_hurt();
    }
}
