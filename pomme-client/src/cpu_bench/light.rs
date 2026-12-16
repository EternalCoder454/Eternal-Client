//! Eternal: the light engine taking a join's burst of chunk loads, and the
//! mesher's light: a column meshed with smooth lighting and without.

use std::hint::black_box;

use criterion::Criterion;
use eternal_world::block::BlockStateTable;
use eternal_world::light::bench;
use eternal_world::position::ChunkPos;

use super::fixtures::{Assets, Scene, build_world, build_world_within};

/// Columns per side of the burst's square.
const BURST_RADIUS: i32 = 3;

pub fn bench_engine(c: &mut Criterion, block_state_table: BlockStateTable) {
    let mut group = c.benchmark_group("light");
    group.sample_size(20);
    for scene in Scene::ALL {
        let store = build_world_within(scene, block_state_table, BURST_RADIUS);
        let light = bench::server_light(&store);
        group.bench_function(format!("load/{}", scene.name()), |b| {
            b.iter(|| black_box(bench::load_burst(&store, block_state_table, &light)))
        });
    }
    group.finish();
}

/// Eternal: one block edit's light, placed then broken: a torch and a
/// glowstone on the ground, and a stone roof over the open sky.
pub fn bench_edits(c: &mut Criterion, block_state_table: BlockStateTable) {
    let mut group = c.benchmark_group("light_edit");
    group.sample_size(30);
    let scene = Scene::Plains;
    let store = build_world_within(scene, block_state_table, BURST_RADIUS);
    let light = bench::server_light(&store);
    let mut edits = bench::Edits::new(&store, block_state_table, &light);
    let (x, z) = (8, 8);
    let ground = edits.surface(x, z);
    for (name, block, y) in [
        ("torch", "torch", ground),
        ("glowstone", "glowstone", ground),
        ("sky_block", "stone", ground + 6),
    ] {
        group.bench_function(name, |b| {
            b.iter(|| {
                edits.set(x, y, z, Some(block));
                edits.set(x, y, z, None);
            })
        });
    }
    group.finish();
}

/// Meshing with Smooth Lighting off, beside `mesh/*` with it on: the
/// difference is what ambient occlusion costs.
pub fn bench_flat(c: &mut Criterion, assets: &Assets) {
    let dispatcher = assets.mesh_dispatcher();
    let mut group = c.benchmark_group("mesh_flat");
    group.sample_size(30);
    let (_, fast_leaves, blend) = (
        eternal_terrain::chunk::mesh_options::smooth_lighting(),
        eternal_terrain::chunk::mesh_options::fast_leaves(),
        eternal_terrain::chunk::mesh_options::biome_blend(),
    );
    eternal_terrain::chunk::mesh_options::set(false, fast_leaves, blend);
    for scene in Scene::ALL {
        let store = build_world(scene, assets.block_state_table);
        let sections = 0..store.section_count();
        group.bench_function(scene.name(), |b| {
            b.iter(|| {
                black_box(dispatcher.mesh_sections_now(
                    &store,
                    ChunkPos::new(0, 0),
                    sections.clone(),
                    0,
                ))
            })
        });
    }
    eternal_terrain::chunk::mesh_options::set(true, fast_leaves, blend);
    group.finish();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eternal: an edit and its undo leave every published light byte as it
    /// was, and each edit changes light where vanilla would.
    #[test]
    fn edit_then_undo_restores_light() {
        let table = BlockStateTable::native();
        let store = build_world_within(Scene::Plains, table, 2);
        let light = bench::server_light(&store);
        let mut edits = bench::Edits::new(&store, table, &light);
        let (x, z) = (8, 8);
        let ground = edits.surface(x, z);
        let base = edits.digest();
        for (block, y) in [
            ("torch", ground),
            ("glowstone", ground),
            ("stone", ground + 6),
        ] {
            edits.set(x, y, z, Some(block));
            let placed = edits.digest();
            assert_ne!(placed, base, "{block} changes light");
            edits.set(x, y, z, None);
            assert_eq!(edits.digest(), base, "breaking {block} restores light");
        }
    }
}
