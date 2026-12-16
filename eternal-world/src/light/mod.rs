//! Client-side light engine: a port of vanilla's `LevelLightEngine` stack
//! (26.2 `net/minecraft/world/level/lighting/`). Server light packets are
//! queued as tasks and applied per tick, block changes trigger local
//! relights, and changed sections publish into the per-column
//! [`ChunkLightData`] the mesher already snapshots.
//!
//! The engine runs on its own thread ([`worker::LightWorker`]), which hands
//! it the game's calls in order and reports the lit columns back. Each run
//! applies the queued tasks, then runs each engine's update passes,
//! publishing between the decrease and increase passes exactly where
//! vanilla's `swapSectionMap` sits.

mod block;
mod data;
mod engine;
pub mod fast_hash; // Eternal: shared with the occlusion walk and glyph caches
mod queue;
mod sky;
mod sources;
mod storage;
pub mod worker;
mod world;

use std::collections::VecDeque;
use std::sync::Arc;

use block::BlockLightEngine;
pub use data::DataLayer;
use data::LAYER_BYTES;
use engine::LightEngine;
use pomme_block::BlockState;
use sky::SkyLightEngine;
use sources::ChunkSkyLightSources;
use storage::StorageCore;
pub use storage::{LightPos, SectionKey};
use worker::LightMap;
pub use worker::LightWorker;
use world::{LightBlockGetter, LightWorld};

use crate::block::{BlockStateData, BlockStateTable};
use crate::chunk::{ChunkLightData, ChunkStore};

/// Vanilla `Lightmap.getBrightness`: a 0..15 light level on the lightmap
/// curve, lifted by the dimension's ambient light.
pub fn lightmap_brightness(level: u8, ambient_light: f32) -> f32 {
    let v = f32::from(level) / 15.0;
    let curved = v / (4.0 - 3.0 * v);
    curved + (1.0 - curved) * ambient_light
}

/// Vanilla `LightEngine.getOpacity`: light always attenuates by at least 1.
pub fn opacity(block_state_data: &BlockStateData) -> u8 {
    block_state_data.light_props().dampening.max(1)
}

/// Vanilla `LightEngine.hasDifferentLightProperties`: whether a block change
/// requires a relight.
pub fn has_different_light_properties(
    old: BlockState,
    new: BlockState,
    block_state_table: BlockStateTable,
) -> bool {
    if old == new {
        return false;
    }
    let (o, n) = (
        block_state_table.block_state_data(old).light_props(),
        block_state_table.block_state_data(new).light_props(),
    );
    n.dampening != o.dampening
        || n.emission != o.emission
        || n.use_shape_for_light_occlusion
        || o.use_shape_for_light_occlusion
}

/// One light section's payload from a chunk-load or light-update packet,
/// mirroring vanilla `readSectionList`: present bytes, explicitly empty, or
/// untouched.
#[derive(Clone)]
pub enum SectionEntry {
    Data(Arc<[u8; LAYER_BYTES]>),
    /// Eternal: bytes all one light level, kept as that level alone. The
    /// server sends every open-sky section as 2 KB of 15s; held as bytes
    /// they came to tens of megabytes at a long render distance.
    Filled(u8),
    Empty,
    Skip,
}

impl SectionEntry {
    /// The layer to queue, or `None` for untouched sections.
    fn to_layer(&self) -> Option<DataLayer> {
        match self {
            SectionEntry::Data(bytes) => Some(DataLayer::from_bytes(Arc::clone(bytes))),
            SectionEntry::Filled(level) => Some(DataLayer::filled(*level)),
            SectionEntry::Empty => Some(DataLayer::new()),
            SectionEntry::Skip => None,
        }
    }
}

/// Eternal: the light level every nibble of `bytes` holds, if they agree.
fn uniform_level(bytes: &[u8]) -> Option<u8> {
    let first = *bytes.first()?;
    (first >> 4 == first & 0xF && bytes.iter().all(|&b| b == first)).then_some(first & 0xF)
}

/// A light packet's section mask, as the `java.util.BitSet` vanilla reads
/// it into: bit `i` is bit `i % 64` of long `i / 64`, and bits past the last
/// long are clear.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BitSet(Box<[u64]>);

impl BitSet {
    pub fn get(&self, i: usize) -> bool {
        self.0
            .get(i / 64)
            .is_some_and(|long| long >> (i % 64) & 1 != 0)
    }
}

impl From<Vec<u64>> for BitSet {
    fn from(longs: Vec<u64>) -> Self {
        Self(longs.into())
    }
}

/// Vanilla `readSectionList`: expands a packet's y-mask pair into one entry
/// per light section. Malformed (non-2048-byte) payloads are skipped rather
/// than disconnecting.
pub fn section_entries(
    light_section_count: usize,
    y_mask: &BitSet,
    empty_y_mask: &BitSet,
    updates: &[Box<[u8]>],
) -> Vec<SectionEntry> {
    let mut next = 0usize;
    (0..light_section_count)
        .map(|i| {
            if y_mask.get(i) {
                let entry = match updates.get(next) {
                    Some(bytes) if bytes.len() == LAYER_BYTES => match uniform_level(bytes) {
                        Some(level) => SectionEntry::Filled(level),
                        None => {
                            let mut data = [0u8; LAYER_BYTES];
                            data.copy_from_slice(bytes);
                            SectionEntry::Data(Arc::new(data))
                        }
                    },
                    _ => SectionEntry::Skip,
                };
                next += 1;
                entry
            } else if empty_y_mask.get(i) {
                SectionEntry::Empty
            } else {
                SectionEntry::Skip
            }
        })
        .collect()
}

/// The block-mutation sites' shared path: vanilla `LevelChunk.setBlockState`'s
/// write plus its light hooks. Returns the previous state.
pub fn set_block_and_light<E: crate::chunk::ColumnExtra>(
    store: &ChunkStore<E>,
    light: &mut LightWorker,
    block_state_table: BlockStateTable,
    x: i32,
    y: i32,
    z: i32,
    state: BlockState,
) -> BlockState {
    let (old, empty_flip) = store.set_block_state_tracked(x, y, z, state, block_state_table);
    light.block_changed(LightPos::new(x, y, z), old, state, empty_flip);
    old
}

/// A queued light task (vanilla `ClientLevel.lightUpdateQueue` runnables).
pub enum LightTask {
    /// Server light for a column: chunk-load light (`enable: true`, vanilla
    /// `handleLevelChunkWithLight` + `enableChunkLight`) or a standalone
    /// light-update packet (`enable: false`).
    ApplyLight {
        pos: (i32, i32),
        sky: Vec<SectionEntry>,
        block: Vec<SectionEntry>,
        enable: bool,
    },
    /// Chunk unload (vanilla `queueLightRemoval`).
    Remove { pos: (i32, i32) },
}

/// What a light run changed for the game: remesh requests, and the columns
/// whose light came on or went off.
#[derive(Default)]
pub struct LightDirty {
    /// World-space light sections whose rendered light may have changed.
    pub sections: fast_hash::Set<SectionKey>,
    /// Columns whose chunk-load light applied: remesh column + neighbors.
    pub columns: Vec<(i32, i32)>,
    /// Vanilla `setLightEnabled` calls, in order.
    pub enabled: Vec<((i32, i32), bool)>,
}

#[derive(Clone, Copy)]
enum LayerKind {
    Block,
    Sky,
}

pub struct LevelLightEngine {
    block: BlockLightEngine,
    /// `None` in dimensions without skylight (vanilla constructs the sky
    /// engine only when `dimensionType().hasSkyLight()`).
    sky: Option<SkyLightEngine>,
    tasks: VecDeque<LightTask>,
    /// Lowest block section y (`min_y >> 4`); light sections span one extra
    /// section below and above.
    min_section_y: i32,
    section_count: i32,
}

impl LevelLightEngine {
    pub fn new(height: u32, min_y: i32, has_sky: bool) -> Self {
        Self {
            block: BlockLightEngine::new(),
            sky: has_sky.then(SkyLightEngine::new),
            tasks: VecDeque::new(),
            min_section_y: min_y >> 4,
            section_count: (height / 16) as i32,
        }
    }

    /// Eternal: hands back the room the engine's maps and queues kept from
    /// a bigger world; the thread calls it after unloads.
    pub fn shrink(&mut self) {
        use eternal_core::shrink::ShrinkSparse;
        self.block.shrink();
        if let Some(sky) = &mut self.sky {
            sky.shrink();
        }
        self.tasks.shrink_sparse();
    }

    pub fn light_section_count(&self) -> usize {
        (self.section_count + 2) as usize
    }

    fn light_section_key(&self, pos: (i32, i32), index: usize) -> SectionKey {
        SectionKey::new(pos.0, self.min_section_y - 1 + index as i32, pos.1)
    }

    pub fn queue_task(&mut self, task: LightTask) {
        self.tasks.push_back(task);
    }

    /// Vanilla `LevelChunk.setBlockState`'s light lines: section empty-status
    /// first, then (when the light properties changed) the sky-source
    /// heightmap update followed by a relight check. Call with the block
    /// already written to the chunk.
    pub fn on_block_changed(
        &mut self,
        world: &LightWorld,
        pos: LightPos,
        old: BlockState,
        new: BlockState,
        empty_flip: Option<bool>,
    ) {
        if let Some(empty) = empty_flip {
            self.update_section_status(pos.section(), empty);
        }
        if has_different_light_properties(old, new, world.block_state_table()) {
            self.relight(world, pos);
        }
    }

    /// Relight hook for positions mutated without old-state tracking (the
    /// player-prediction paths, which apply and roll back edits internally):
    /// the same hooks as [`Self::on_block_changed`] with the
    /// `hasDifferentLightProperties` work-skip dropped — section status
    /// dedups and `checkNode` recomputes idempotently, so results match at a
    /// small recompute cost.
    pub fn on_block_dirty(&mut self, world: &LightWorld, pos: LightPos) {
        let empty = world.section_is_empty((pos.x >> 4, pos.z >> 4), pos.y >> 4);
        self.update_section_status(pos.section(), empty);
        self.relight(world, pos);
    }

    /// Both layers' section empty-status (vanilla `updateSectionStatus`).
    fn update_section_status(&mut self, key: SectionKey, empty: bool) {
        self.block.update_section_status(key, empty);
        if let Some(sky) = &mut self.sky {
            sky.update_section_status(key, empty);
        }
    }

    /// The sky-source heightmap update and both layers' relight check for a
    /// changed block.
    fn relight(&mut self, world: &LightWorld, pos: LightPos) {
        if let Some(sky) = &mut self.sky
            && let Some(sources) = sky.sources.get_mut(&(pos.x >> 4, pos.z >> 4))
        {
            sources.update(
                world.block_state_table(),
                &|column_y| world.state(LightPos::new(pos.x, column_y, pos.z)),
                pos.x & 15,
                pos.y,
                pos.z & 15,
            );
        }
        self.block.check_block(pos);
        if let Some(sky) = &mut self.sky {
            sky.check_block(pos);
        }
    }

    /// Registers a freshly loaded chunk column: builds its sky-source
    /// heightmap (vanilla fills sources at chunk-data apply, before the
    /// queued light task) and creates its light column from any layers the
    /// engine already stores (border sections lit by loaded neighbors), so
    /// later publishes only need to touch changed sections.
    pub fn on_chunk_loaded(
        &mut self,
        world: &LightWorld,
        pos: (i32, i32),
        light_data: &mut LightMap,
    ) {
        let count = self.light_section_count();
        let min_section_y = self.min_section_y;
        let key_at = |index: usize| SectionKey::new(pos.0, min_section_y - 1 + index as i32, pos.1);
        let mut sky_sections = vec![None; count];
        let mut block_sections = vec![None; count];
        for (index, slot) in block_sections.iter_mut().enumerate() {
            *slot = self.block.storage.layer(key_at(index)).cloned();
        }
        let mut sky_top_section = None;
        if let Some(sky) = &mut self.sky {
            for (index, slot) in sky_sections.iter_mut().enumerate() {
                *slot = sky.storage.layer(key_at(index)).cloned();
            }
            sky_top_section = sky
                .sky
                .column_top(pos)
                .map(|top| top - (self.min_section_y - 1));
            if let Some(chunk) = world.chunk(pos) {
                sky.sources.insert(
                    pos,
                    ChunkSkyLightSources::fill_from(
                        world.min_y(),
                        &chunk.read(),
                        world.block_state_table(),
                    ),
                );
            }
        }
        light_data.insert(
            pos,
            ChunkLightData {
                sky_sections,
                block_sections,
                min_y: world.min_y(),
                has_sky: self.sky.is_some(),
                sky_top_section,
            },
        );
    }

    /// Forgets a column's sky sources; vanilla's live on the chunk object and
    /// vanish when it drops. The stored light tears down via
    /// [`LightTask::Remove`].
    pub fn on_chunk_unloaded(&mut self, pos: (i32, i32)) {
        if let Some(sky) = &mut self.sky {
            sky.sources.remove(&pos);
        }
    }

    /// Applies every queued light task, then runs the light updates. Vanilla
    /// `ClientLevel.pollLightUpdates` meters the tasks per tick to spare its
    /// render thread; off it, all of them apply at once, as vanilla's do once
    /// a thousand are queued.
    pub fn run(&mut self, world: &LightWorld, light_data: &mut LightMap, out: &mut LightDirty) {
        while let Some(task) = self.tasks.pop_front() {
            self.apply_task(task, world, out);
        }
        self.run_light_updates(world, light_data, out);
        // Vanilla publishes before its increase pass and runs every frame, so
        // the increases go out the next frame. This thread runs only when told
        // something, so it runs again now rather than hold them until then.
        if self.has_unpublished() {
            self.run_light_updates(world, light_data, out);
        }
    }

    /// Whether the last run changed sections after publishing them.
    fn has_unpublished(&self) -> bool {
        !self.block.storage.changed_sections.is_empty()
            || self
                .sky
                .as_ref()
                .is_some_and(|sky| !sky.storage.changed_sections.is_empty())
    }

    fn apply_task(&mut self, task: LightTask, world: &LightWorld, out: &mut LightDirty) {
        match task {
            LightTask::ApplyLight {
                pos,
                sky,
                block,
                enable,
            } => {
                // Vanilla readSectionList order: sky layer first, then block.
                for (index, entry) in sky.iter().enumerate() {
                    let key = self.light_section_key(pos, index);
                    if let Some(engine) = &mut self.sky
                        && let Some(layer) = entry.to_layer()
                    {
                        engine.queue_section_data(key, Some(layer));
                    }
                    if !enable && !matches!(entry, SectionEntry::Skip) {
                        // Vanilla `setSectionDirtyWithNeighbors`.
                        out.sections.extend(key.with_neighbors());
                    }
                }
                for (index, entry) in block.iter().enumerate() {
                    let key = self.light_section_key(pos, index);
                    if let Some(layer) = entry.to_layer() {
                        self.block.queue_section_data(key, Some(layer));
                    }
                    if !enable && !matches!(entry, SectionEntry::Skip) {
                        // Vanilla `setSectionDirtyWithNeighbors`.
                        out.sections.extend(key.with_neighbors());
                    }
                }
                // Vanilla applyLightData tail: sources on for both task kinds.
                // The enable-before-status order is load-bearing: fresh
                // above-terrain sky sections initialize to 15 only while the
                // column's light is already on.
                self.block.set_light_enabled(pos, true);
                if let Some(engine) = &mut self.sky {
                    engine.set_light_enabled(pos, true);
                }
                out.enabled.push((pos, true));
                if enable {
                    // Vanilla enableChunkLight: report each block section's
                    // emptiness, then schedule the column's meshes.
                    for section_y in self.min_section_y..self.min_section_y + self.section_count {
                        let key = SectionKey::new(pos.0, section_y, pos.1);
                        self.update_section_status(key, world.section_is_empty(pos, section_y));
                    }
                    out.columns.push(pos);
                }
            }
            LightTask::Remove { pos } => {
                // Vanilla queueLightRemoval order: sources off, null out every
                // light section, then mark every block section empty.
                self.block.set_light_enabled(pos, false);
                if let Some(engine) = &mut self.sky {
                    engine.set_light_enabled(pos, false);
                }
                out.enabled.push((pos, false));
                for index in 0..self.light_section_count() {
                    let key = self.light_section_key(pos, index);
                    self.block.queue_section_data(key, None);
                    if let Some(engine) = &mut self.sky {
                        engine.queue_section_data(key, None);
                    }
                }
                for section_y in self.min_section_y..self.min_section_y + self.section_count {
                    self.update_section_status(SectionKey::new(pos.0, section_y, pos.1), true);
                }
            }
        }
    }

    /// Vanilla `runLightUpdates` per engine (block first, then sky), with the
    /// publish step sitting where `swapSectionMap` does: after the decrease
    /// pass, before the increase pass.
    fn run_light_updates(
        &mut self,
        world: &LightWorld,
        light_data: &mut LightMap,
        out: &mut LightDirty,
    ) {
        let (min_section_y, section_count) = (self.min_section_y, self.section_count);
        self.block.begin_updates(world);
        Self::publish(
            &mut self.block.storage,
            None,
            light_data,
            LayerKind::Block,
            min_section_y,
            section_count,
            out,
        );
        self.block.finish_updates(world);
        if let Some(sky) = &mut self.sky {
            sky.begin_updates(world);
            Self::publish(
                &mut sky.storage,
                Some(&sky.sky),
                light_data,
                LayerKind::Sky,
                min_section_y,
                section_count,
                out,
            );
            sky.finish_updates(world);
        }
    }

    /// Writes changed sections into their columns' [`ChunkLightData`]
    /// (vanilla `swapSectionMap`) and drains the remesh scope (vanilla
    /// `onLightUpdate` fan-out).
    fn publish(
        storage: &mut StorageCore,
        sky: Option<&sky::SkyStorage>,
        light_data: &mut LightMap,
        layer: LayerKind,
        min_section_y: i32,
        section_count: i32,
        out: &mut LightDirty,
    ) {
        let count = (section_count + 2) as usize;
        let changed: Vec<SectionKey> = storage.changed_sections.drain().collect();
        for key in changed {
            // Columns without chunk data have no ChunkLightData; their layers
            // republish via on_chunk_loaded when the chunk arrives.
            let Some(column) = light_data.get_mut(key.column()) else {
                continue;
            };
            let index = key.y - (min_section_y - 1);
            debug_assert!(
                (0..count as i32).contains(&index),
                "light section {index} outside 0..{count}"
            );
            if !(0..count as i32).contains(&index) {
                continue;
            }
            let column = Arc::make_mut(column);
            let slot = match layer {
                LayerKind::Block => &mut column.block_sections[index as usize],
                LayerKind::Sky => &mut column.sky_sections[index as usize],
            };
            *slot = storage.layer(key).cloned();
            // A column's top only moves when one of its own sections
            // changed, so refreshing it per changed key keeps it current.
            if let Some(sky) = sky {
                column.sky_top_section = sky
                    .column_top(key.column())
                    .map(|top| top - (min_section_y - 1));
            }
        }
        out.sections.extend(storage.affected_sections.drain());
    }
}

/// Eternal: a join's burst of chunk loads for `cpu-bench`: `store`'s light
/// as a server would send it, then every column loaded and lit at once, as
/// the light thread takes them.
#[cfg(feature = "cpu-bench")]
pub mod bench {
    use super::*;

    /// Each column's sky light as the packets' entries, block light none.
    pub fn server_light<E: crate::chunk::ColumnExtra>(
        store: &ChunkStore<E>,
    ) -> Vec<((i32, i32), Vec<SectionEntry>)> {
        store
            .light_data
            .iter()
            .map(|(&pos, light)| {
                let sky = light
                    .sky_sections
                    .iter()
                    .map(|layer| match layer {
                        None => SectionEntry::Empty,
                        Some(layer) => match layer.as_bytes() {
                            Some(bytes) => match uniform_level(&bytes[..]) {
                                Some(level) => SectionEntry::Filled(level),
                                None => SectionEntry::Data(Arc::new(*bytes)),
                            },
                            None => SectionEntry::Filled(layer.get(0, 0, 0)),
                        },
                    })
                    .collect();
                (pos, sky)
            })
            .collect()
    }

    /// Loads and lights every column of `light`; returns the columns lit.
    pub fn load_burst<E: crate::chunk::ColumnExtra>(
        store: &ChunkStore<E>,
        block_state_table: BlockStateTable,
        light: &[((i32, i32), Vec<SectionEntry>)],
    ) -> usize {
        let mut engine =
            LevelLightEngine::new(store.section_count() as u32 * 16, store.min_y(), true);
        let mut world = LightWorld::new(block_state_table, store.min_y());
        let mut light_data = LightMap::default();
        for (pos, sky) in light {
            let chunk = store
                .get_chunk(&crate::position::ChunkPos::new(pos.0, pos.1))
                .expect("the scene's columns are loaded");
            world.insert(*pos, chunk);
            engine.on_chunk_loaded(&world, *pos, &mut light_data);
            engine.queue_task(LightTask::ApplyLight {
                pos: *pos,
                block: vec![SectionEntry::Empty; sky.len()],
                sky: sky.clone(),
                enable: true,
            });
        }
        let mut out = LightDirty::default();
        engine.run(&world, &mut light_data, &mut out);
        out.columns.len()
    }

    /// Eternal: a lit world to edit: the burst loaded, run once.
    pub struct Edits<'a, E = ()> {
        store: &'a ChunkStore<E>,
        engine: LevelLightEngine,
        world: LightWorld,
        light_data: LightMap,
        table: BlockStateTable,
    }

    impl<'a, E: crate::chunk::ColumnExtra> Edits<'a, E> {
        pub fn new(
            store: &'a ChunkStore<E>,
            table: BlockStateTable,
            light: &[((i32, i32), Vec<SectionEntry>)],
        ) -> Self {
            let mut engine =
                LevelLightEngine::new(store.section_count() as u32 * 16, store.min_y(), true);
            let mut world = LightWorld::new(table, store.min_y());
            let mut light_data = LightMap::default();
            for (pos, sky) in light {
                let chunk = store
                    .get_chunk(&crate::position::ChunkPos::new(pos.0, pos.1))
                    .expect("the scene's columns are loaded");
                world.insert(*pos, chunk);
                engine.on_chunk_loaded(&world, *pos, &mut light_data);
                engine.queue_task(LightTask::ApplyLight {
                    pos: *pos,
                    block: vec![SectionEntry::Empty; sky.len()],
                    sky: sky.clone(),
                    enable: true,
                });
            }
            let mut out = LightDirty::default();
            engine.run(&world, &mut light_data, &mut out);
            Self {
                store,
                engine,
                world,
                light_data,
                table,
            }
        }

        /// The first air block above ground in the column at (x, z).
        pub fn surface(&self, x: i32, z: i32) -> i32 {
            let top = self.store.min_y() + self.store.section_count() as i32 * 16;
            (self.store.min_y()..top)
                .rev()
                .find(|&y| self.store.get_block_state(x, y, z) != BlockState::AIR)
                .map_or(self.store.min_y(), |y| y + 1)
        }

        /// Sets a block named `name` (or air) and relights, as the light
        /// thread does for an edit.
        pub fn set(&mut self, x: i32, y: i32, z: i32, name: Option<&str>) {
            let state = name.map_or(BlockState::AIR, |n| {
                self.table.first_state_of(n).expect("block exists")
            });
            let (old, flip) = self
                .store
                .set_block_state_tracked(x, y, z, state, self.table);
            self.engine
                .on_block_changed(&self.world, LightPos::new(x, y, z), old, state, flip);
            let mut out = LightDirty::default();
            self.engine.run(&self.world, &mut self.light_data, &mut out);
            std::hint::black_box(&out);
        }

        /// Every published light byte of every column, for tests.
        #[cfg(any(test, feature = "test-util"))]
        pub fn digest(&self) -> u64 {
            use std::hash::{Hash, Hasher};
            let mut cols: Vec<_> = self.light_data.columns.iter().collect();
            cols.sort_by_key(|(k, _)| **k);
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (k, d) in cols {
                k.hash(&mut h);
                for l in d.sky_sections.iter().chain(d.block_sections.iter()) {
                    for (x, y, z) in [(0, 0, 0)] {
                        l.as_ref().map(|l| l.get(x, y, z)).hash(&mut h);
                    }
                    if let Some(l) = l {
                        for i in 0..4096i32 {
                            l.get(i & 15, (i >> 8) & 15, (i >> 4) & 15).hash(&mut h);
                        }
                    }
                }
            }
            h.finish()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::world::LightBlockGetter;
    use super::*;
    use crate::chunk::Chunk;

    #[test]
    fn uniform_light_arrives_as_its_level_alone() {
        assert_eq!(uniform_level(&[0xFF; LAYER_BYTES]), Some(15));
        assert_eq!(uniform_level(&[0x00; LAYER_BYTES]), Some(0));
        assert_eq!(uniform_level(&[0x77; LAYER_BYTES]), Some(7));
        // Two levels in one byte, or one byte off, keeps the bytes.
        assert_eq!(uniform_level(&[0xF0; LAYER_BYTES]), None);
        let mut bytes = [0xFF; LAYER_BYTES];
        bytes[2047] = 0xEF;
        assert_eq!(uniform_level(&bytes), None);
    }

    fn find_state(name: &str, props: &[(&str, &str)]) -> BlockState {
        BlockStateTable::native().find_state(name, props)
    }

    struct TestWorld {
        block_state_table: BlockStateTable,
        blocks: HashMap<LightPos, BlockState>,
    }

    impl TestWorld {
        fn new() -> Self {
            Self {
                block_state_table: BlockStateTable::native(),
                blocks: HashMap::new(),
            }
        }

        fn set(&mut self, x: i32, y: i32, z: i32, state: BlockState) {
            self.blocks.insert(LightPos::new(x, y, z), state);
        }

        fn clear(&mut self, x: i32, y: i32, z: i32) {
            self.blocks.remove(&LightPos::new(x, y, z));
        }
    }

    impl LightBlockGetter for TestWorld {
        fn block_state_table(&self) -> BlockStateTable {
            self.block_state_table
        }

        fn state(&self, pos: LightPos) -> BlockState {
            self.blocks.get(&pos).copied().unwrap_or(BlockState::AIR)
        }
    }

    /// Engine storing light for section (0,0,0) and its 26 neighbors, with
    /// sources enabled in the center column.
    fn block_engine() -> BlockLightEngine {
        let mut engine = BlockLightEngine::new();
        engine.update_section_status(SectionKey::new(0, 0, 0), false);
        engine.set_light_enabled((0, 0), true);
        engine
    }

    fn run(engine: &mut impl LightEngine, world: &TestWorld) {
        engine.begin_updates(world);
        engine.finish_updates(world);
    }

    fn level(engine: &BlockLightEngine, x: i32, y: i32, z: i32) -> u8 {
        engine.storage.get_stored_level(LightPos::new(x, y, z))
    }

    #[test]
    fn torch_diamond() {
        let mut world = TestWorld::new();
        let mut engine = block_engine();
        world.set(8, 8, 8, find_state("torch", &[]));
        engine.check_block(LightPos::new(8, 8, 8));
        run(&mut engine, &world);

        // Level = 14 - manhattan distance in open air.
        assert_eq!(level(&engine, 8, 8, 8), 14);
        assert_eq!(level(&engine, 9, 8, 8), 13);
        assert_eq!(level(&engine, 8, 8, 4), 10);
        assert_eq!(level(&engine, 12, 10, 9), 7);
        // The diamond's edge crosses into the neighbor section.
        assert_eq!(level(&engine, 21, 8, 8), 1);
        assert_eq!(level(&engine, 22, 8, 8), 0);
    }

    #[test]
    fn torch_against_wall() {
        let mut world = TestWorld::new();
        let mut engine = block_engine();
        world.set(8, 8, 8, find_state("torch", &[]));
        world.set(9, 8, 8, find_state("stone", &[]));
        engine.check_block(LightPos::new(8, 8, 8));
        engine.check_block(LightPos::new(9, 8, 8));
        run(&mut engine, &world);

        // Opaque cells stay dark; light reaches behind them the long way.
        assert_eq!(level(&engine, 9, 8, 8), 0);
        assert_eq!(level(&engine, 10, 8, 8), 10);
    }

    #[test]
    fn torch_removal_clears_light() {
        let mut world = TestWorld::new();
        let mut engine = block_engine();
        world.set(8, 8, 8, find_state("torch", &[]));
        engine.check_block(LightPos::new(8, 8, 8));
        run(&mut engine, &world);
        assert_eq!(level(&engine, 12, 8, 8), 10);

        world.clear(8, 8, 8);
        engine.check_block(LightPos::new(8, 8, 8));
        run(&mut engine, &world);
        for (x, y, z) in [(8, 8, 8), (9, 8, 8), (12, 8, 8), (8, 12, 8)] {
            assert_eq!(level(&engine, x, y, z), 0, "at {x} {y} {z}");
        }
    }

    #[test]
    fn overlapping_sources_keep_brighter() {
        let mut world = TestWorld::new();
        let mut engine = block_engine();
        let torch = find_state("torch", &[]);
        world.set(4, 8, 8, torch);
        world.set(12, 8, 8, torch);
        engine.check_block(LightPos::new(4, 8, 8));
        engine.check_block(LightPos::new(12, 8, 8));
        run(&mut engine, &world);
        assert_eq!(level(&engine, 8, 8, 8), 10);
        assert_eq!(level(&engine, 6, 8, 8), 12);

        // Removing one source re-floods from the survivor (the decrease
        // pass's brighter-neighbor re-injection).
        world.clear(4, 8, 8);
        engine.check_block(LightPos::new(4, 8, 8));
        run(&mut engine, &world);
        assert_eq!(level(&engine, 6, 8, 8), 8);
        assert_eq!(level(&engine, 4, 8, 8), 6);
        assert_eq!(level(&engine, 12, 8, 8), 14);
    }

    #[test]
    fn emission_off_in_disabled_column() {
        let mut world = TestWorld::new();
        let mut engine = BlockLightEngine::new();
        engine.update_section_status(SectionKey::new(0, 0, 0), false);
        // No set_light_enabled: vanilla getEmission returns 0.
        world.set(8, 8, 8, find_state("torch", &[]));
        engine.check_block(LightPos::new(8, 8, 8));
        run(&mut engine, &world);
        assert_eq!(level(&engine, 8, 8, 8), 0);
        assert_eq!(level(&engine, 9, 8, 8), 0);
    }

    #[test]
    fn queued_packet_data_installs_without_propagating() {
        let world = TestWorld::new();
        let mut engine = BlockLightEngine::new();
        let mut layer = DataLayer::new();
        layer.set(1, 1, 1, 9);
        engine.queue_section_data(SectionKey::new(0, 0, 0), Some(layer));
        engine.update_section_status(SectionKey::new(0, 0, 0), false);
        run(&mut engine, &world);

        // Server data lands verbatim; nothing spreads without a checkBlock.
        assert_eq!(level(&engine, 1, 1, 1), 9);
        assert_eq!(level(&engine, 2, 1, 1), 0);

        // Marking the section empty tears the whole neighborhood down.
        engine.update_section_status(SectionKey::new(0, 0, 0), true);
        run(&mut engine, &world);
        for key in SectionKey::new(0, 0, 0).with_neighbors() {
            assert!(!engine.storage.storing_light_for_section(key), "{key:?}");
        }
    }

    #[test]
    fn slab_occludes_directionally() {
        let mut world = TestWorld::new();
        let mut engine = block_engine();
        let slab = find_state("oak_slab", &[("type", "top"), ("waterlogged", "false")]);
        world.set(8, 8, 8, find_state("torch", &[]));
        world.set(8, 9, 8, slab);
        engine.check_block(LightPos::new(8, 8, 8));
        engine.check_block(LightPos::new(8, 9, 8));
        run(&mut engine, &world);

        // Light enters the slab's own cell from below (its DOWN face is
        // open), but its full UP face blocks the straight path; above the
        // slab arrives the long way around.
        assert_eq!(level(&engine, 8, 9, 8), 13);
        assert_eq!(level(&engine, 9, 9, 8), 12);
        assert_eq!(level(&engine, 8, 10, 8), 10);
    }

    fn sky_level(engine: &SkyLightEngine, x: i32, y: i32, z: i32) -> u8 {
        engine.storage.get_stored_level(LightPos::new(x, y, z))
    }

    /// Sky engine storing light around section (0,0,0), with chunk (0,0)'s
    /// sources built from the world by updating each column at `source_ys`.
    fn sky_engine(world: &TestWorld, source_ys: &[(i32, i32, i32)]) -> SkyLightEngine {
        let mut engine = SkyLightEngine::new();
        engine.update_section_status(SectionKey::new(0, 0, 0), false);
        let mut sources = ChunkSkyLightSources::new(-64);
        for &(x, y, z) in source_ys {
            sources.update(
                world.block_state_table(),
                &|sy| world.state(LightPos::new(x, sy, z)),
                x,
                y,
                z,
            );
        }
        engine.sources.insert((0, 0), sources);
        engine.set_light_enabled((0, 0), true);
        engine
    }

    #[test]
    fn digging_through_a_floor_lets_sky_under_it() {
        let mut world = TestWorld::new();
        let stone = find_state("stone", &[]);
        for x in 0..16 {
            for z in 0..16 {
                world.set(x, 0, z, stone);
            }
        }
        let floor: Vec<(i32, i32, i32)> = (0..16)
            .flat_map(|x| (0..16).map(move |z| (x, 0, z)))
            .collect();
        let mut engine = sky_engine(&world, &floor);
        run(&mut engine, &world);
        // Enabling pre-filled the fully-above-terrain section with 15.
        assert_eq!(sky_level(&engine, 8, 20, 8), 15);
        assert_eq!(sky_level(&engine, 8, -1, 8), 0);

        // Dig one floor block: its column becomes open sky and light floods
        // sideways under the floor.
        world.clear(8, 0, 8);
        engine.sources.get_mut(&(0, 0)).unwrap().update(
            world.block_state_table(),
            &|y| world.state(LightPos::new(8, y, 8)),
            8,
            0,
            8,
        );
        engine.check_block(LightPos::new(8, 0, 8));
        run(&mut engine, &world);
        assert_eq!(sky_level(&engine, 8, 0, 8), 15);
        assert_eq!(sky_level(&engine, 8, -10, 8), 15);
        assert_eq!(sky_level(&engine, 9, 0, 8), 0); // stone floor
        assert_eq!(sky_level(&engine, 9, -1, 8), 14);
        assert_eq!(sky_level(&engine, 12, -1, 8), 11);

        // Cover it again: the source column tears down and the decrease wave
        // re-darkens everything under the floor.
        world.set(8, 0, 8, stone);
        engine.sources.get_mut(&(0, 0)).unwrap().update(
            world.block_state_table(),
            &|y| world.state(LightPos::new(8, y, 8)),
            8,
            0,
            8,
        );
        engine.check_block(LightPos::new(8, 0, 8));
        run(&mut engine, &world);
        for (x, y, z) in [(8, 0, 8), (8, -10, 8), (9, -1, 8), (12, -1, 8)] {
            assert_eq!(sky_level(&engine, x, y, z), 0, "at {x} {y} {z}");
        }
        assert_eq!(sky_level(&engine, 8, 20, 8), 15);
    }

    #[test]
    fn leaves_attenuate_falling_sky_light() {
        let mut world = TestWorld::new();
        world.set(8, 10, 8, find_state("oak_leaves", &[]));
        let mut engine = sky_engine(&world, &[(8, 10, 8)]);
        engine.check_block(LightPos::new(8, 10, 8));
        run(&mut engine, &world);

        // Sources stop above the leaf; below it the light falls with the
        // leaf's opacity of 1 and then keeps losing 1 per non-source step.
        assert_eq!(sky_level(&engine, 8, 12, 8), 15);
        assert_eq!(sky_level(&engine, 9, 11, 8), 14);
        assert_eq!(sky_level(&engine, 8, 10, 8), 14);
        assert_eq!(sky_level(&engine, 8, 9, 8), 13);
        assert_eq!(sky_level(&engine, 8, 5, 8), 9);
    }

    #[test]
    fn a_dug_block_publishes_its_light_in_the_same_run() {
        let table = BlockStateTable::native();
        let chunks = ChunkStore::<()>::with_origin_chunk();
        let origin = crate::position::ChunkPos::new(0, 0);
        let mut world = LightWorld::new(table, chunks.min_y());
        world.insert((0, 0), chunks.get_chunk(&origin).unwrap());
        let mut engine =
            LevelLightEngine::new(chunks.section_count() as u32 * 16, chunks.min_y(), false);
        let mut light_data = LightMap::default();
        engine.on_chunk_loaded(&world, (0, 0), &mut light_data);
        engine.queue_task(LightTask::ApplyLight {
            pos: (0, 0),
            sky: Vec::new(),
            block: Vec::new(),
            enable: true,
        });
        let mut set = |x, state| {
            let (old, empty_flip) = chunks.set_block_state_tracked(x, 8, 8, state, table);
            engine.on_block_changed(&world, LightPos::new(x, 8, 8), old, state, empty_flip);
            engine.run(&world, &mut light_data, &mut LightDirty::default());
        };
        set(8, find_state("torch", &[]));
        set(9, find_state("stone", &[]));
        set(9, BlockState::AIR);

        let column = light_data.get_mut((0, 0)).unwrap();
        assert_eq!(column.get_block_light(9, 8, 8), 13);
    }

    /// Eternal: lights a random 3×3 of columns, a cave under a holed stone
    /// roof with torches, glowstone, water, leaves and slabs, through chunk
    /// loads and then a hundred block edits; returns every block's sky and
    /// block light and every remesh the runs asked for.
    fn light_random_world(seed: u64) -> (Vec<u8>, Vec<SectionKey>, Vec<(i32, i32)>) {
        let table = BlockStateTable::native();
        let mut chunks = ChunkStore::<()>::new(2);
        let sections = chunks.section_count() as usize;
        for x in -1..=1 {
            for z in -1..=1 {
                chunks.insert_chunk(crate::position::ChunkPos::new(x, z), Chunk::empty(sections));
            }
        }
        let min_y = chunks.min_y();
        let kinds = [
            BlockState::AIR,
            find_state("stone", &[]),
            find_state("torch", &[]),
            find_state("glowstone", &[]),
            find_state("water", &[("level", "0")]),
            find_state("oak_leaves", &[]),
            find_state("oak_slab", &[("type", "top"), ("waterlogged", "false")]),
            find_state("glass", &[]),
        ];
        let stone = kinds[1];
        let mut rng = fastrand::Rng::with_seed(seed);
        let span = -16..32;
        let roof = min_y + 40;
        for x in span.clone() {
            for z in span.clone() {
                chunks.set_block_state(x, min_y, z, stone, table);
                if rng.u32(0..12) != 0 {
                    chunks.set_block_state(x, roof, z, stone, table);
                }
                for y in min_y + 1..roof {
                    if rng.u32(0..20) == 0 {
                        let state = kinds[rng.usize(..kinds.len())];
                        chunks.set_block_state(x, y, z, state, table);
                    }
                }
            }
        }
        let mut world = LightWorld::new(table, min_y);
        let mut engine = LevelLightEngine::new(sections as u32 * 16, min_y, true);
        let mut light_data = LightMap::default();
        let mut dirty_sections = Vec::new();
        let mut dirty_columns = Vec::new();
        let mut collect = |out: LightDirty| {
            dirty_sections.extend(out.sections);
            dirty_columns.extend(out.columns);
        };
        for x in -1..=1 {
            for z in -1..=1 {
                world.insert(
                    (x, z),
                    chunks
                        .get_chunk(&crate::position::ChunkPos::new(x, z))
                        .unwrap(),
                );
                engine.on_chunk_loaded(&world, (x, z), &mut light_data);
                // As a server sends a column: its block light, the
                // glowstone's own cells, and no sky light, so the edits'
                // relights spread the sky.
                engine.queue_task(LightTask::ApplyLight {
                    pos: (x, z),
                    sky: vec![SectionEntry::Skip; engine.light_section_count()],
                    block: vec![SectionEntry::Empty; engine.light_section_count()],
                    enable: true,
                });
            }
        }
        let mut out = LightDirty::default();
        engine.run(&world, &mut light_data, &mut out);
        collect(out);
        for _ in 0..100 {
            let (x, z) = (rng.i32(span.clone()), rng.i32(span.clone()));
            let y = if rng.bool() {
                roof
            } else {
                rng.i32(min_y + 1..roof)
            };
            let state = kinds[rng.usize(..kinds.len())];
            let (old, empty_flip) = chunks.set_block_state_tracked(x, y, z, state, table);
            engine.on_block_changed(&world, LightPos::new(x, y, z), old, state, empty_flip);
            if rng.u32(0..4) == 0 {
                let mut out = LightDirty::default();
                engine.run(&world, &mut light_data, &mut out);
                collect(out);
            }
        }
        let mut out = LightDirty::default();
        engine.run(&world, &mut light_data, &mut out);
        collect(out);

        let mut levels = Vec::new();
        for x in span.clone() {
            for z in span.clone() {
                let column = light_data.get_mut((x >> 4, z >> 4)).unwrap();
                for y in min_y - 16..roof + 32 {
                    levels
                        .push(column.get_sky_light(x, y, z) << 4 | column.get_block_light(x, y, z));
                }
            }
        }
        dirty_sections.sort_by_key(|k| (k.x, k.y, k.z));
        dirty_sections.dedup();
        (levels, dirty_sections, dirty_columns)
    }

    /// Eternal: the engine's maps hash with [`fast_hash`] now, where they
    /// hashed with std's SipHash. Every light level, and every remesh, comes
    /// out the same.
    #[test]
    fn fast_hashing_lights_the_same() {
        for seed in 0..6 {
            let before = fast_hash::tests::with_std_hashing(|| light_random_world(seed));
            let after = light_random_world(seed);
            assert!(before.0.iter().any(|&l| l >> 4 == 15), "the sky reached in");
            assert!(before.0.iter().any(|&l| l & 15 > 0), "a block lit");
            assert!(before.0 == after.0, "seed {seed}: levels differ");
            assert_eq!(before.1, after.1, "seed {seed}");
            assert_eq!(before.2, after.2, "seed {seed}");
        }
    }

    #[test]
    fn light_property_change_detection() {
        let _world = TestWorld::new();
        let air = BlockState::AIR;
        let stone = find_state("stone", &[]);
        let torch = find_state("torch", &[]);
        let glass = find_state("glass", &[]);
        let slab = find_state("oak_slab", &[("type", "bottom"), ("waterlogged", "false")]);

        assert!(!has_different_light_properties(
            stone,
            stone,
            _world.block_state_table()
        ));
        assert!(has_different_light_properties(
            air,
            stone,
            _world.block_state_table()
        ));
        assert!(has_different_light_properties(
            air,
            torch,
            _world.block_state_table()
        ));
        // Glass matches air in every light property: no relight, as vanilla.
        assert!(!has_different_light_properties(
            air,
            glass,
            _world.block_state_table()
        ));
        // Shaped states always relight.
        assert!(has_different_light_properties(
            air,
            slab,
            _world.block_state_table()
        ));
        assert!(has_different_light_properties(
            slab,
            air,
            _world.block_state_table()
        ));
    }

    #[test]
    fn lightmap_brightness_follows_vanilla() {
        assert_eq!(super::lightmap_brightness(15, 0.0), 1.0);
        assert_eq!(super::lightmap_brightness(0, 0.0), 0.0);
        assert!((super::lightmap_brightness(0, 0.25) - 0.25).abs() < 1e-6);
        let v = 7.0 / 15.0;
        assert!((super::lightmap_brightness(7, 0.0) - v / (4.0 - 3.0 * v)).abs() < 1e-6);
    }
}
