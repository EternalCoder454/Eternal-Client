//! Chunk storage. The store, columns, sections and the worker mirror live in
//! `eternal-world` (Eternal, 2026-12-15 crate split); the client's store
//! carries its block entities with each column.

pub use eternal_world::chunk::*;
use eternal_world::position::ChunkPos;

use super::block_entity::BlockEntities;

/// The client's chunk store: columns with their block entities.
pub type ChunkStore = eternal_world::chunk::ChunkStore<BlockEntities>;

/// A worker thread's view of a few columns of a [`ChunkStore`].
pub type ChunkMirror = eternal_world::chunk::ChunkMirror<BlockEntities>;

impl ColumnExtra for BlockEntities {
    fn remove_column(&mut self, pos: ChunkPos) {
        BlockEntities::remove_column(self, pos);
    }
}

/// The live world's light for code outside the mesher, over the client's
/// store (Eternal: the terrain crate's is generic over the column data).
pub type WorldLight<'a> = crate::renderer::chunk::block_lighter::WorldLight<'a, BlockEntities>;
