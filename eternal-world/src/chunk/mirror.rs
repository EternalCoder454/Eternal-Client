//! Eternal: a worker thread's view of a few columns of a [`ChunkStore`].
//!
//! Async Particles tick on another thread. The main thread keeps writing
//! the real store (chunk packets, block updates, light), so the worker gets
//! a store of its own that holds only shared handles to the columns it
//! needs: the column locks are the live ones, so a block change shows up in
//! the next collision without any copy, and the grid and the light map are
//! the worker's alone, so a chunk load or unload never races with a read.

use super::{ChunkGrid, ChunkPos, ChunkStore, ColumnExtra};

pub struct ChunkMirror<E = ()> {
    pub store: ChunkStore<E>,
    held: Vec<ChunkPos>,
}

impl<E: ColumnExtra> ChunkMirror<E> {
    /// A mirror whose grid is `src`'s size, so the columns it copies from
    /// `src`'s distinct slots never share one here.
    pub fn new(src: &ChunkStore<E>) -> Self {
        Self {
            store: ChunkStore::with_grid_radius(src.grid.chunk_radius, src.height, src.min_y),
            held: Vec::new(),
        }
    }

    /// Makes the mirror hold exactly `wanted`'s columns that `src` has.
    pub fn sync(&mut self, src: &ChunkStore<E>, wanted: &[ChunkPos]) {
        if self.store.height != src.height
            || self.store.min_y != src.min_y
            || self.store.grid.chunk_radius != src.grid.chunk_radius
        {
            *self = Self::new(src);
        }
        let grid: &mut ChunkGrid = &mut self.store.grid;
        for pos in self.held.drain(..) {
            let index = grid.index(pos);
            if matches!(&grid.chunks[index], Some((at, _)) if *at == pos) {
                grid.chunks[index] = None;
            }
            self.store.light_data.remove(&(pos.x, pos.z));
        }
        for &pos in wanted {
            let Some(column) = src.grid.get(pos) else {
                continue;
            };
            let index = grid.index(pos);
            grid.chunks[index] = Some((pos, column.clone()));
            match src.light_data.get(&(pos.x, pos.z)) {
                Some(light) => {
                    self.store.light_data.insert((pos.x, pos.z), light.clone());
                }
                None => {
                    self.store.light_data.remove(&(pos.x, pos.z));
                }
            }
            self.held.push(pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirror_holds_only_the_wanted_columns_it_can_see() {
        let src = ChunkStore::<()>::new(8);
        let mut mirror = ChunkMirror::new(&src);
        mirror.sync(&src, &[ChunkPos::new(0, 0)]);
        // Nothing is loaded, so nothing is held, and nothing panics.
        assert!(mirror.store.get_chunk(&ChunkPos::new(0, 0)).is_none());
        assert!(mirror.held.is_empty());
    }

    #[test]
    fn a_mirror_follows_its_stores_grid_size() {
        let mut src = ChunkStore::<()>::new(8);
        let pos = ChunkPos::new(30, 0);
        src.insert_chunk(
            pos,
            super::super::Chunk::empty(src.section_count() as usize),
        );
        let mut mirror = ChunkMirror::new(&src);
        mirror.sync(&src, &[pos]);
        assert!(mirror.store.get_chunk(&pos).is_some());
        assert!(src.set_view_distance(64).is_empty());
        mirror.sync(&src, &[pos]);
        assert_eq!(mirror.store.ring_side(), src.ring_side());
        assert!(mirror.store.get_chunk(&pos).is_some());
    }
}
