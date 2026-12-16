//! Meshing one full column (snapshot build included), per scene.

use std::hint::black_box;

use criterion::Criterion;
use eternal_world::position::ChunkPos;

use super::fixtures::{Assets, Scene, build_glass_world, build_world};

pub fn bench(c: &mut Criterion, assets: &Assets) {
    // `mesh_sections_now` meshes on the calling thread; the dispatcher's
    // workers stay idle.
    let dispatcher = assets.mesh_dispatcher();

    let mut group = c.benchmark_group("mesh");
    group.sample_size(30);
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
    // Eternal: glass towers, with Connected Glass on and then off.
    let store = build_glass_world(assets.block_state_table);
    let sections = 0..store.section_count();
    for (name, on) in [("glass", true), ("glass_unconnected", false)] {
        eternal_terrain::chunk::ctm::set_options(true, on);
        group.bench_function(name, |b| {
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
    eternal_terrain::chunk::ctm::set_options(true, true);
    group.finish();
}
