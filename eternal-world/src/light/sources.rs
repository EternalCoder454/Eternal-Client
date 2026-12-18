//! Vanilla `ChunkSkyLightSources`: per-column "lowest Y that still sees full
//! sky", maintained incrementally on block changes and consumed by the sky
//! engine's source add/remove passes.
//!
//! Vanilla packs offsets into a `SimpleBitStorage`; this stores absolute Y
//! per column, same semantics (including the `min_y` slot doubling as the
//! open-column sentinel that reads as `i32::MIN`).

use pomme_block::BlockState;

use crate::block;
use crate::chunk::{Chunk, SectionBlocks};

pub struct ChunkSkyLightSources {
    /// `level.getMinY() - 1`; the stored value for fully open columns.
    min_y: i32,
    /// Lowest full-sky Y per column, indexed `x + z * 16`.
    // Eternal: `i16`s, 512 bytes a loaded column where `i32`s took 1 KB.
    // Every world Y and a packet block position's 12-bit Y fit. Vanilla
    // packs them as 9-bit offsets.
    heightmap: Box<[i16; 256]>,
}

/// Eternal: a Y as [`ChunkSkyLightSources`] stores it. Out-of-range values
/// (none a world or a packet's block position holds) clamp rather than wrap.
fn to_stored(y: i32) -> i16 {
    y.clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

impl ChunkSkyLightSources {
    pub fn new(world_min_y: i32) -> Self {
        let min_y = world_min_y - 1;
        Self {
            min_y,
            heightmap: Box::new([to_stored(min_y); 256]),
        }
    }

    /// Initial build from a loaded chunk (vanilla `fillFrom`).
    pub fn fill_from(
        world_min_y: i32,
        chunk: &Chunk,
        block_state_table: block::BlockStateTable,
    ) -> Self {
        let mut sources = Self::new(world_min_y);
        let Some(top_index) = chunk.sections.iter().rposition(|s| s.block_count > 0) else {
            return sources;
        };
        for z in 0..16 {
            for x in 0..16 {
                let y = sources
                    .find_lowest_source_y(block_state_table, chunk, top_index, x, z)
                    .max(sources.min_y);
                sources.heightmap[Self::index(x, z)] = to_stored(y);
            }
        }
        sources
    }

    fn find_lowest_source_y(
        &self,
        block_state_table: block::BlockStateTable,
        chunk: &Chunk,
        top_index: usize,
        x: i32,
        z: i32,
    ) -> i32 {
        let min_section_y = (self.min_y + 1) >> 4;
        let mut top_state = BlockState::AIR;
        let mut top_y = (min_section_y + top_index as i32 + 1) << 4;
        for index in (0..=top_index).rev() {
            let section = &chunk.sections[index];
            if section.block_count == 0 {
                top_state = BlockState::AIR;
                top_y = (min_section_y + index as i32) << 4;
                continue;
            }
            // Eternal: a section of one block (a sea's water, stone) has the
            // same edge between each of its layers, so it's decided by its
            // top edge and that one, not by sixteen palette reads.
            if let Some(state) = section.single_block_state() {
                let bottom_y = (min_section_y + index as i32) << 4;
                if Self::is_edge_occluded(block_state_table, top_state, state) {
                    return top_y;
                }
                if Self::is_edge_occluded(block_state_table, state, state) {
                    return bottom_y + 15;
                }
                top_state = state;
                top_y = bottom_y;
                continue;
            }
            for y in (0..16).rev() {
                let bottom_state = section.get_block_state(x as u32, y as u32, z as u32);
                if Self::is_edge_occluded(block_state_table, top_state, bottom_state) {
                    return top_y;
                }
                top_state = bottom_state;
                top_y = ((min_section_y + index as i32) << 4) + y;
            }
        }
        self.min_y
    }

    /// Incremental update after the block at (local x, world y, local z)
    /// changed light properties; `column_state` reads this column's block
    /// state by world Y. Returns whether the heightmap changed.
    pub fn update(
        &mut self,
        block_state_table: block::BlockStateTable,
        column_state: &impl Fn(i32) -> BlockState,
        x: i32,
        y: i32,
        z: i32,
    ) -> bool {
        let index = Self::index(x, z);
        let current = i32::from(self.heightmap[index]);
        if y + 1 < current {
            return false;
        }
        let top_state = column_state(y + 1);
        let middle_state = column_state(y);
        if self.update_edge(
            block_state_table,
            column_state,
            index,
            current,
            y + 1,
            top_state,
            middle_state,
        ) {
            return true;
        }
        let bottom_state = column_state(y - 1);
        self.update_edge(
            block_state_table,
            column_state,
            index,
            current,
            y,
            middle_state,
            bottom_state,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn update_edge(
        &mut self,
        block_state_table: block::BlockStateTable,
        column_state: &impl Fn(i32) -> BlockState,
        index: usize,
        old_top_edge_y: i32,
        checked_edge_y: i32,
        top_state: BlockState,
        bottom_state: BlockState,
    ) -> bool {
        if Self::is_edge_occluded(block_state_table, top_state, bottom_state) {
            if checked_edge_y > old_top_edge_y {
                self.heightmap[index] = to_stored(checked_edge_y);
                return true;
            }
        } else if checked_edge_y == old_top_edge_y {
            self.heightmap[index] = to_stored(self.find_lowest_source_below(
                block_state_table,
                column_state,
                checked_edge_y - 1,
                bottom_state,
            ));
            return true;
        }
        false
    }

    fn find_lowest_source_below(
        &self,
        block_state_table: block::BlockStateTable,
        column_state: &impl Fn(i32) -> BlockState,
        start_y: i32,
        start_state: BlockState,
    ) -> i32 {
        let mut top_state = start_state;
        let mut top_y = start_y;
        let mut bottom_y = start_y - 1;
        while bottom_y >= self.min_y {
            let bottom_state = column_state(bottom_y);
            if Self::is_edge_occluded(block_state_table, top_state, bottom_state) {
                return top_y;
            }
            top_state = bottom_state;
            top_y = bottom_y;
            bottom_y -= 1;
        }
        self.min_y
    }

    /// Whether full sky stops between a block and the one below it.
    fn is_edge_occluded(
        block_state_table: block::BlockStateTable,
        top_state: BlockState,
        bottom_state: BlockState,
    ) -> bool {
        block_state_table
            .block_state_data(bottom_state)
            .light_props()
            .dampening
            != 0
            || block::shape_occludes_data(
                block_state_table.block_state_data(top_state),
                block_state_table.block_state_data(bottom_state),
                0, /* DOWN */
            )
    }

    /// Lowest full-sky Y for the column, `i32::MIN` when open below world.
    pub fn lowest_source_y(&self, x: i32, z: i32) -> i32 {
        self.extend_below_world(i32::from(self.heightmap[Self::index(x, z)]))
    }

    pub fn highest_lowest_source_y(&self) -> i32 {
        self.extend_below_world(i32::from(*self.heightmap.iter().max().expect("non-empty")))
    }

    fn extend_below_world(&self, value: i32) -> i32 {
        if value == self.min_y { i32::MIN } else { value }
    }

    fn index(x: i32, z: i32) -> usize {
        (x + z * 16) as usize
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn column(blocks: &HashMap<i32, BlockState>) -> impl Fn(i32) -> BlockState + '_ {
        |y| blocks.get(&y).copied().unwrap_or(BlockState::AIR)
    }

    /// Pre-Eternal `find_lowest_source_y`: every block of every section.
    fn lowest_source_y_by_block(
        sources: &ChunkSkyLightSources,
        block_state_table: block::BlockStateTable,
        chunk: &Chunk,
        top_index: usize,
        x: i32,
        z: i32,
    ) -> i32 {
        let min_section_y = (sources.min_y + 1) >> 4;
        let mut top_state = BlockState::AIR;
        let mut top_y = (min_section_y + top_index as i32 + 1) << 4;
        for index in (0..=top_index).rev() {
            let section = &chunk.sections[index];
            if section.block_count == 0 {
                top_state = BlockState::AIR;
                top_y = (min_section_y + index as i32) << 4;
                continue;
            }
            for y in (0..16).rev() {
                let bottom_state = section.get_block_state(x as u32, y as u32, z as u32);
                if ChunkSkyLightSources::is_edge_occluded(
                    block_state_table,
                    top_state,
                    bottom_state,
                ) {
                    return top_y;
                }
                top_state = bottom_state;
                top_y = ((min_section_y + index as i32) << 4) + y;
            }
        }
        sources.min_y
    }

    /// Eternal: columns of random sections, some one block throughout
    /// (water, stone, glass, leaves, slabs), some mixed, find the same
    /// sources as reading every block did.
    #[test]
    fn one_block_sections_find_the_same_sources() {
        let table = block::BlockStateTable::native();
        let kinds = [
            BlockState::AIR,
            table.find_state("water", &[("level", "0")]),
            table.find_state("stone", &[]),
            table.find_state("glass", &[]),
            table.find_state("oak_leaves", &[]),
            table.find_state("oak_slab", &[("type", "top"), ("waterlogged", "false")]),
            table.find_state("oak_slab", &[("type", "bottom"), ("waterlogged", "false")]),
        ];
        let mut rng = fastrand::Rng::with_seed(7);
        for _ in 0..40 {
            let store = crate::chunk::ChunkStore::<()>::with_origin_chunk();
            let min_y = store.min_y();
            for section in 0..store.section_count() {
                let base = min_y + section * 16;
                match rng.u32(0..4) {
                    0 => {}
                    1 => {
                        // As the server sends one: a single-value palette.
                        let state = kinds[rng.usize(..kinds.len())];
                        let mut bytes = Vec::new();
                        let count: u16 = if state == BlockState::AIR { 0 } else { 4096 };
                        bytes.extend_from_slice(&count.to_be_bytes());
                        bytes.extend_from_slice(&0u16.to_be_bytes());
                        bytes.push(0);
                        pomme_protocol::wire::write_varint(&mut bytes, u32::from(state.id()));
                        bytes.push(0);
                        pomme_protocol::wire::write_varint(&mut bytes, 0);
                        let read = pomme_protocol::section::Section::read(
                            &mut pomme_protocol::codec::Reader::new(&bytes),
                            table.state_count(),
                            64,
                        )
                        .unwrap();
                        assert_eq!(read.states.single_value(), Some(u32::from(state.id())));
                        let chunk = store
                            .get_chunk(&crate::position::ChunkPos::new(0, 0))
                            .unwrap();
                        chunk.write().sections[section as usize] = read;
                    }
                    _ => {
                        for _ in 0..rng.u32(1..600) {
                            let state = kinds[rng.usize(..kinds.len())];
                            let (x, y, z) =
                                (rng.i32(0..16), rng.i32(base..base + 16), rng.i32(0..16));
                            store.set_block_state(x, y, z, state, table);
                        }
                    }
                }
            }
            let chunk = store
                .get_chunk(&crate::position::ChunkPos::new(0, 0))
                .unwrap();
            let chunk = chunk.read();
            let sources = ChunkSkyLightSources::fill_from(min_y, &chunk, table);
            let Some(top_index) = chunk.sections.iter().rposition(|s| s.block_count > 0) else {
                continue;
            };
            for x in 0..16 {
                for z in 0..16 {
                    let want = lowest_source_y_by_block(&sources, table, &chunk, top_index, x, z)
                        .max(sources.min_y);
                    assert_eq!(
                        i32::from(sources.heightmap[ChunkSkyLightSources::index(x, z)]),
                        want
                    );
                }
            }
        }
    }

    #[test]
    fn update_tracks_placed_and_removed_occluders() {
        let block_state_table = block::BlockStateTable::native();
        let stone = block_state_table.find_state("stone", &[]);
        let mut blocks: HashMap<i32, BlockState> = HashMap::new();
        let mut sources = ChunkSkyLightSources::new(-64);
        assert_eq!(sources.lowest_source_y(3, 5), i32::MIN);

        blocks.insert(64, stone);
        assert!(sources.update(block_state_table, &column(&blocks), 3, 64, 5));
        assert_eq!(sources.lowest_source_y(3, 5), 65);

        // A second occluder below doesn't move the edge...
        blocks.insert(60, stone);
        assert!(!sources.update(block_state_table, &column(&blocks), 3, 60, 5));
        assert_eq!(sources.lowest_source_y(3, 5), 65);

        // ...until the top one breaks and the rescan finds it.
        blocks.remove(&64);
        assert!(sources.update(block_state_table, &column(&blocks), 3, 64, 5));
        assert_eq!(sources.lowest_source_y(3, 5), 61);

        // Breaking the last occluder opens the column below the world.
        blocks.remove(&60);
        assert!(sources.update(block_state_table, &column(&blocks), 3, 60, 5));
        assert_eq!(sources.lowest_source_y(3, 5), i32::MIN);
        // Other columns were never touched.
        assert_eq!(sources.lowest_source_y(4, 5), i32::MIN);
    }
}
