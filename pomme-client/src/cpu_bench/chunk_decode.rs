//! Decoding one `level_chunk_with_light` frame into the client's chunk-load
//! fields with pomme's raw decoder.

use std::hint::black_box;
use std::sync::Arc;

use criterion::Criterion;
use eternal_net_client::net::PacketLightData;
use eternal_world::block::BlockStateTable;
use eternal_world::chunk::HeightmapKind;
use eternal_world::position::ChunkPos;
use pomme_protocol::wire::write_varint;
use pomme_protocol::{Direction, PacketTable, Phase};

use super::fixtures::{Scene, build_world};

/// Light sections in an overworld column: 24 block sections plus padding.
const LIGHT_SECTIONS: usize = 26;
/// `Heightmap.Types` ids of the two maps a server sends: `WORLD_SURFACE` and
/// `MOTION_BLOCKING`.
const HEIGHTMAPS: [u32; 2] = [1, 4];
/// The longs in one heightmap: 256 nine-bit heights, seven to a long.
const HEIGHTMAP_LONGS: usize = 37;
/// Biome registry size: the bench column only uses id 0.
const BIOMES: usize = 64;

pub fn bench(c: &mut Criterion, block_state_table: BlockStateTable) {
    let frame = plains_frame(block_state_table);
    let (sections, heightmaps, light) = pomme(&frame);
    assert!(!sections.is_empty());
    assert_eq!(heightmaps.len(), HEIGHTMAPS.len());
    assert_eq!(light.sky_updates.len(), LIGHT_SECTIONS);

    let mut group = c.benchmark_group("chunk_decode");
    group.bench_function("pomme", |b| b.iter(|| black_box(pomme(&frame))));
    // What the main thread then does with it: the column's sections and
    // heightmaps parsed into the chunk store.
    let mut store = eternal_game::world::chunk::ChunkStore::new(8);
    group.bench_function("column", |b| {
        b.iter(|| {
            store
                .load_chunk(
                    ChunkPos::new(0, 0),
                    black_box(&sections),
                    &heightmaps,
                    BIOMES,
                    block_state_table,
                )
                .expect("the bench column loads");
        });
    });
    group.finish();
}

type Decoded = (
    Arc<Box<[u8]>>,
    Vec<(HeightmapKind, Box<[u64]>)>,
    PacketLightData,
);

/// The raw decode plus what `chunk_wire` builds from it.
fn pomme(frame: &[u8]) -> Decoded {
    let mut r = pomme_protocol::codec::Reader::new(frame);
    r.varint().unwrap();
    let packet = pomme_protocol::chunk::read("level_chunk_with_light", &mut r)
        .expect("level_chunk_with_light is a chunk packet")
        .expect("the bench frame decodes");
    let pomme_protocol::chunk::ChunkPacket::Level {
        heightmaps,
        sections,
        light,
        ..
    } = packet
    else {
        unreachable!()
    };
    let heightmaps = heightmaps
        .into_iter()
        .filter_map(|(id, data)| Some((HeightmapKind::from_id(id)?, data)))
        .collect();
    (Arc::new(sections), heightmaps, light.into())
}

/// The bench plains column at the origin as a native frame, with every
/// light section present (`ClientboundLevelChunkWithLightPacket`).
fn plains_frame(block_state_table: BlockStateTable) -> Vec<u8> {
    scene_frame(Scene::Plains, block_state_table)
}

/// Eternal: [`plains_frame`] for any scene, for the net benches. The light
/// is noisy rather than one repeated byte, as lit terrain is.
pub(super) fn scene_frame(scene: Scene, block_state_table: BlockStateTable) -> Vec<u8> {
    let store = build_world(scene, block_state_table);
    let chunk = store.get_chunk(&ChunkPos::new(0, 0)).expect("bench column");
    let mut sections = Vec::new();
    for section in chunk.read().sections.iter() {
        section.write(&mut sections);
    }

    let mut frame = Vec::new();
    let id = PacketTable::native()
        .id(
            Phase::Game,
            Direction::Clientbound,
            "level_chunk_with_light",
        )
        .expect("level_chunk_with_light id");
    write_varint(&mut frame, id);
    // x and z.
    frame.extend([0u8; 8]);
    write_varint(&mut frame, HEIGHTMAPS.len() as u32);
    for kind in HEIGHTMAPS {
        write_varint(&mut frame, kind);
        long_array(&mut frame, &[0x0123_4567; HEIGHTMAP_LONGS]);
    }
    write_varint(&mut frame, sections.len() as u32);
    frame.extend(sections);
    // No block entities.
    write_varint(&mut frame, 0);
    // Sky and block masks with every section set, then no empty ones.
    let all = [(1u64 << LIGHT_SECTIONS) - 1];
    for mask in [&all[..], &all, &[], &[]] {
        bit_set(&mut frame, mask);
    }
    for _ in 0..2 {
        write_varint(&mut frame, LIGHT_SECTIONS as u32);
        let mut seed = 0x1234_5678_u32;
        for section in 0..LIGHT_SECTIONS {
            write_varint(&mut frame, 2048);
            // Open sky above the ground, falloff with some noise below it.
            frame.extend((0..2048).map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                match (section, seed % 8) {
                    (s, _) if s > 8 => 0xFF,
                    (_, 0..=1) => seed as u8,
                    (_, 2..=4) => 0x88,
                    _ => 0x44,
                }
            }));
        }
    }
    frame
}

/// A bit set as `BitSet.toByteArray` writes it: little-endian bytes, without
/// trailing zeros.
fn bit_set(frame: &mut Vec<u8>, words: &[u64]) {
    let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let len = bytes
        .iter()
        .rposition(|&b| b != 0)
        .map_or(0, |last| last + 1);
    bytes.truncate(len);
    write_varint(frame, bytes.len() as u32);
    frame.extend(bytes);
}

fn long_array(frame: &mut Vec<u8>, longs: &[u64]) {
    write_varint(frame, longs.len() as u32);
    for long in longs {
        frame.extend(long.to_be_bytes());
    }
}
