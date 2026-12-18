//! Chunk, light and chunk-batch packets, decoded by pomme for every session.

use std::sync::Arc;

use crossbeam_channel::Sender;
use eternal_game::world::chunk::{Chunk, HeightmapKind};
use eternal_world::position::{BlockPos, ChunkPos};
use pomme_protocol::chunk::{self, BlockEntityInfo, ChunkPacket};
use pomme_protocol::codec::DecodeResult;
use pomme_protocol::serverbound::GamePacket;
use pomme_registry::builtin::BlockEntityKind;
use simdnbt::owned::NbtCompound;

use super::block_wire::{block_entity_nbt, native_block_entity_type};
use super::chunk_batch::ChunkBatchSizeCalculator;
use super::handler::send_ordered;
use super::sender::PacketSender;
use super::{NetworkEvent, PacketLightData};

/// What the network thread needs to parse a column: the registries' sizes
/// (per connection) and the dimension's shape (as of the last `DimensionInfo`).
#[derive(Clone, Copy)]
pub struct ChunkParse {
    pub height: u32,
    pub min_y: i32,
    pub biomes: usize,
    pub block_states: usize,
}

impl ChunkParse {
    pub fn new(biomes: usize, block_states: usize) -> Self {
        let (height, min_y) = super::level_shape::dimension();
        Self {
            height,
            min_y,
            biomes,
            block_states,
        }
    }

    pub fn column(
        self,
        sections: &[u8],
        heightmaps: &[(HeightmapKind, Box<[u64]>)],
    ) -> Result<Chunk, String> {
        Chunk::read(
            sections,
            self.height,
            self.min_y,
            heightmaps,
            self.biomes,
            self.block_states,
        )
        .map_err(|e| e.to_string())
    }
}

/// Decodes a chunk packet; `None` for any other packet.
pub fn handle_raw_chunk_packet(
    packet_id: u32,
    payload: &[u8],
    sender: &PacketSender,
    batch_size_calculator: &mut ChunkBatchSizeCalculator,
    event_tx: &Sender<NetworkEvent>,
    parse: ChunkParse,
) -> Option<DecodeResult<()>> {
    Some(
        super::read_raw_packet(packet_id, payload, chunk::read)?.map(|packet| match packet {
            ChunkPacket::Level {
                x,
                z,
                heightmaps,
                sections,
                block_entities,
                light,
            } => {
                let pos = ChunkPos::new(x, z);
                tracing::trace!("Chunk [{x}, {z}] ({} block entities)", block_entities.len());
                // Eternal: the column parses here, off the game thread; it
                // rides the same ordered queue as the dimension and unload
                // events around it. A bad one is dropped as it was there.
                let heightmaps: Vec<_> = heightmaps
                    .into_iter()
                    .filter_map(|(id, data)| Some((HeightmapKind::from_id(id)?, data)))
                    .collect();
                match parse.column(&sections, &heightmaps) {
                    Ok(chunk) => {
                        super::level_shape::column_queued();
                        send_ordered(
                            event_tx,
                            NetworkEvent::ChunkLoaded {
                                pos,
                                chunk: Box::new(chunk),
                                light: light.into(),
                            },
                        );
                    }
                    Err(e) => tracing::error!("Failed to load chunk [{x}, {z}]: {e}"),
                }
                let entries = block_entities
                    .iter()
                    .filter_map(|be| block_entity(pos, be))
                    .collect();
                send_ordered(
                    event_tx,
                    NetworkEvent::BlockEntitySync {
                        chunk_pos: pos,
                        entries,
                    },
                );
            }
            ChunkPacket::Light { x, z, light } => {
                send_ordered(
                    event_tx,
                    NetworkEvent::LightUpdate {
                        pos: ChunkPos::new(x, z),
                        light: light.into(),
                    },
                );
            }
            ChunkPacket::Forget { x, z } => {
                send_ordered(
                    event_tx,
                    NetworkEvent::ChunkUnloaded {
                        pos: ChunkPos::new(x, z),
                    },
                );
            }
            ChunkPacket::Biomes(chunks) => {
                let chunks = chunks
                    .into_iter()
                    .map(|chunk| (ChunkPos::new(chunk.x, chunk.z), chunk.data))
                    .collect();
                send_ordered(event_tx, NetworkEvent::ChunkBiomes { chunks });
            }
            ChunkPacket::BatchStart => batch_size_calculator.on_batch_start(),
            ChunkPacket::BatchFinished { size } => {
                // Answered on the network thread: vanilla's
                // `handleChunkBatchFinished` is one of the few handlers it
                // doesn't defer to the main thread.
                batch_size_calculator.on_batch_finished(size);
                // Eternal: a backlog on the game thread slows the server
                // instead of blocking this thread.
                sender.send(GamePacket::ChunkBatchReceived {
                    desired_chunks_per_tick: super::level_shape::paced_ask(
                        batch_size_calculator.desired_chunks_per_tick(),
                        super::level_shape::backlog(),
                    ),
                });
            }
            ChunkPacket::CacheCenter { x, z } => {
                send_ordered(event_tx, NetworkEvent::ChunkCacheCenter { x, z });
            }
            ChunkPacket::CacheRadius { radius } => {
                send_ordered(
                    event_tx,
                    NetworkEvent::ServerViewDistance {
                        distance: radius as u32,
                    },
                );
            }
        }),
    )
}

/// A chunk's block entity at its world position; `None` drops it.
fn block_entity(
    chunk: ChunkPos,
    be: &BlockEntityInfo,
) -> Option<(BlockPos, BlockEntityKind, NbtCompound)> {
    let pos = BlockPos {
        // Eternal: wrapping, as Java's int does; a server's chunk x of
        // i32::MAX panicked a debug build.
        x: chunk
            .x
            .wrapping_mul(16)
            .wrapping_add(i32::from(be.packed_xz >> 4)),
        y: i32::from(be.y),
        z: chunk
            .z
            .wrapping_mul(16)
            .wrapping_add(i32::from(be.packed_xz & 0x0F)),
    };
    let nbt = match &be.tag {
        Some(tag) => block_entity_nbt(tag)?,
        None => Default::default(),
    };
    Some((pos, native_block_entity_type(be.kind)?, nbt))
}

impl From<chunk::LightData> for PacketLightData {
    fn from(light: chunk::LightData) -> Self {
        Self {
            sky_updates: Arc::new(light.sky_updates.into()),
            block_updates: Arc::new(light.block_updates.into()),
            sky_y_mask: light.sky_y_mask.into(),
            block_y_mask: light.block_y_mask.into(),
            empty_sky_y_mask: light.empty_sky_y_mask.into(),
            empty_block_y_mask: light.empty_block_y_mask.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_entities_land_at_their_world_position() {
        let be = BlockEntityInfo {
            packed_xz: 0x59,
            y: -64,
            kind: 7,
            tag: None,
        };
        let (pos, kind, nbt) = block_entity(ChunkPos::new(-2, 3), &be).unwrap();
        assert_eq!(pos, BlockPos::new(-27, -64, 57));
        assert_eq!(kind, native_block_entity_type(7).unwrap());
        assert!(nbt.is_empty());
    }

    #[test]
    fn a_respawn_changes_the_shape_the_next_chunk_parses_with() {
        use crate::net::level_shape;
        level_shape::set_dimension(384, -64);
        let overworld = ChunkParse::new(64, 30000);
        level_shape::set_dimension(256, 0);
        let nether = ChunkParse::new(64, 30000);
        assert_eq!((overworld.height, overworld.min_y), (384, -64));
        assert_eq!((nether.height, nether.min_y), (256, 0));
        // Parsing is a pure function of the data and the captured shape: no
        // data means no sections to read for a zero-height level, and an
        // error for a real one.
        let none = ChunkParse {
            height: 0,
            ..nether
        };
        assert!(none.column(&[], &[]).is_ok());
        assert!(nether.column(&[], &[]).is_err());
    }
}
