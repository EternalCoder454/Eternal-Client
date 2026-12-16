//! Headless CPU benchmarks (`just bench [filter]`): the chunk mesher and its
//! worker queue, the chunk draw lists, cave culling, chunk packet decoding,
//! block collision and distant terrain, with no window or Vulkan device.
//! Criterion reports each run's change against the last.

mod chunk_decode;
mod collision;
mod dispatch;
mod distant;
mod fixtures;
mod light;
mod lists;
mod mesh;
mod mesh_hash;
mod net;
mod occlusion;
mod tab_list;

use criterion::Criterion;
use eternal_client_services::dirs::DataDirs;

/// Runs every bench whose id contains `filter` (all when `None`); returns the
/// process exit code.
pub fn run(version: &str, dirs: &DataDirs, filter: Option<&str>) -> i32 {
    apply_blend_env();
    let block_state_table = block_state_table(version);

    let mut c = Criterion::default();
    if let Some(filter) = filter {
        c = c.with_filter(filter);
    }

    // The mesh and visgraph fixtures load block render assets and the atlas
    // from disk; skip that when the filter leaves neither group to run.
    let needs_assets = filter.is_none_or(|f| {
        ["mesh", "dispatch", "visgraph", "distant"]
            .iter()
            .any(|group| group.contains(f) || f.contains(group))
    });
    if needs_assets {
        let Some(assets) = load_assets(version, dirs, block_state_table) else {
            return 1;
        };
        mesh::bench(&mut c, &assets);
        light::bench_flat(&mut c, &assets);
        dispatch::bench(&mut c, &assets);
        occlusion::bench_sections(&mut c, &assets);
        distant::bench(&mut c, &assets);
    }
    light::bench_engine(&mut c, block_state_table);
    light::bench_edits(&mut c, block_state_table); // Eternal:
    chunk_decode::bench(&mut c, block_state_table);
    collision::bench(&mut c, block_state_table);
    net::bench(&mut c, block_state_table);
    lists::bench(&mut c);
    occlusion::bench_walk(&mut c);
    tab_list::bench(&mut c); // Eternal:

    c.final_summary();
    0
}

/// Prints [`mesh_hash::scene_hashes`] for every bench scene; returns the
/// process exit code.
pub fn mesh_hash(version: &str, dirs: &DataDirs) -> i32 {
    apply_blend_env();
    let Some(assets) = load_assets(version, dirs, block_state_table(version)) else {
        return 1;
    };
    println!("scene    geometry         all bytes");
    for scene in fixtures::Scene::ALL {
        let [geometry, all] = mesh_hash::scene_hashes(&assets, scene);
        println!("{:<8} {geometry:016x} {all:016x}", scene.name());
    }
    0
}

/// Eternal: `POMME_BENCH_BLEND=<radius>` sets the Biome Blend the mesh benches
/// and hash run at (default: the game's).
fn apply_blend_env() {
    if let Some(r) = std::env::var("POMME_BENCH_BLEND")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
    {
        eternal_terrain::chunk::mesh_options::set(true, false, r);
    }
}

fn block_state_table(version: &str) -> eternal_world::block::BlockStateTable {
    let protocol = pomme_protocol::ProtocolVersion::from_name(version)
        .map(|v| v.protocol)
        .unwrap_or_else(|| {
            tracing::warn!(
                "no block-state data for version {version}, using {} — expect state drift",
                pomme_protocol::version::NATIVE.name
            );
            pomme_protocol::version::NATIVE.protocol
        });
    eternal_world::block::BlockStateTable::for_protocol(protocol)
}

fn load_assets(
    version: &str,
    dirs: &DataDirs,
    block_state_table: eternal_world::block::BlockStateTable,
) -> Option<fixtures::Assets> {
    fixtures::Assets::load(version, dirs, block_state_table)
        .inspect_err(|e| eprintln!("cpu-bench: {e}"))
        .ok()
}
