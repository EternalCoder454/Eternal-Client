//! Eternal: the worlds' generators, for the client to draw land far past
//! what the server has generated. A tile of columns comes back as the world
//! makes them up to its Features stage, less what can't be seen from afar:
//! terrain, caves and ravines, surface structures (villages, outposts,
//! temples) and the decorations on top (trees, plants, snow, icebergs), but
//! no ores, underground structures or light. It's made on the caller's
//! thread without touching the server's chunks or save.

use std::io::Cursor;
use std::sync::{Arc, Weak};

use pomme_protocol::codec::Reader;
use pomme_protocol::section::Section;
use steel_core::chunk::Chunk;
use steel_core::chunk::section::{ChunkSection, Sections};
use steel_core::server::Server;
use steel_core::world::World;
use steel_core::worldgen::context::ChunkGeneratorType;
use steel_core::worldgen::generator::{generate_decorated_preview, generate_terrain_preview};
use steel_registry::{REGISTRY, RegistryExt};
use steel_utils::ChunkPos;

/// One world's generator and the height it builds.
struct PreviewWorld {
    /// The world's key, as the client names its dimension.
    key: String,
    generator: Arc<ChunkGeneratorType>,
    /// The world, for decorations: its generation context reads the seed
    /// and dimension from it. Weak, so the server can close it while a
    /// preview is wanted; then only bare terrain can be made. Kept as `Any`
    /// so the types holding it don't spell out `World`, whose auto traits
    /// take more recursion to prove than the client crate allows.
    world: Weak<dyn std::any::Any + Send + Sync>,
    min_y: i32,
    height: i32,
}

/// Every world's generator, taken once the server is up.
pub struct TerrainPreviews {
    worlds: Vec<PreviewWorld>,
}

/// A column's sections from the bottom up, and the lowest block's y.
pub struct PreviewColumn {
    pub sections: Vec<Section>,
    pub min_y: i32,
}

impl TerrainPreviews {
    pub(crate) fn new(server: &Server) -> Self {
        let worlds = server
            .worlds
            .values()
            // Under a roof the land is out of sight, as it is to the
            // client's distant terrain.
            .filter(|world| world.dimension_type.has_skylight)
            .map(|world| PreviewWorld {
                key: world.key.to_string(),
                generator: Arc::clone(&world.chunk_map.world_gen_context.generator),
                world: erase(world),
                min_y: world.dimension_type.min_y,
                height: world.dimension_type.height,
            })
            .collect();
        Self { worlds }
    }

    /// `dimension`'s lowest section and how many sections it's tall, if it
    /// has a generator here.
    #[must_use]
    pub fn extent(&self, dimension: &str) -> Option<(i32, i32)> {
        let world = self.worlds.iter().find(|world| world.key == dimension)?;
        Some((world.min_y.div_euclid(16), world.height / 16))
    }

    /// Chunk `x`/`z` of `dimension` as the generator lays out its terrain,
    /// or `None` for a dimension it doesn't generate.
    #[must_use]
    pub fn generate(&self, dimension: &str, x: i32, z: i32) -> Option<PreviewColumn> {
        let world = self.worlds.iter().find(|world| world.key == dimension)?;
        let sections: Box<[ChunkSection]> = (0..world.height / 16)
            .map(|_| ChunkSection::new_empty())
            .collect();
        let chunk = Chunk::new(
            Sections::from_owned(sections),
            ChunkPos::new(x, z),
            world.min_y,
            world.height,
            Weak::new(),
        );
        generate_terrain_preview(&world.generator, &chunk);
        column(&chunk, world.min_y)
    }

    /// The `size` × `size` chunks of `dimension` from chunk `x`/`z`, as
    /// [`Self::generate`] lays them out and then decorated (trees, plants,
    /// snow, ...), each with its chunk position. `None` for a dimension it
    /// doesn't generate or once the server has closed the world.
    #[must_use]
    pub fn generate_tile(
        &self,
        dimension: &str,
        x: i32,
        z: i32,
        size: i32,
    ) -> Option<Vec<(i32, i32, PreviewColumn)>> {
        let preview = self.worlds.iter().find(|world| world.key == dimension)?;
        // Held for the tile, so the world outlives the features reading it.
        let world = preview.world.upgrade()?.downcast::<World>().ok()?;
        let mut columns = Vec::with_capacity((size * size) as usize);
        let mut failed = false;
        generate_decorated_preview(
            &world.chunk_map.world_gen_context,
            ChunkPos::new(x, z),
            size,
            |chunk| match column(chunk, preview.min_y) {
                Some(column) => {
                    let pos = chunk.pos();
                    columns.push((pos.0.x, pos.0.y, column));
                }
                None => failed = true,
            },
        );
        (!failed).then_some(columns)
    }
}

/// `world`, weakly and with its type erased (see `PreviewWorld::world`).
fn erase(world: &Arc<World>) -> Weak<dyn std::any::Any + Send + Sync> {
    let world: Arc<dyn std::any::Any + Send + Sync> = Arc::clone(world) as _;
    Arc::downgrade(&world)
}

/// `chunk`'s sections in the protocol's form.
fn column(chunk: &Chunk, min_y: i32) -> Option<PreviewColumn> {
    let (states, biomes) = (
        usize::from(REGISTRY.blocks.next_state_id),
        REGISTRY.biomes.len(),
    );
    let mut out = Cursor::new(Vec::new());
    let sections = chunk
        .sections()
        .sections
        .iter()
        .map(|section| {
            let mut section = section.write();
            section.recalculate_counts();
            out.get_mut().clear();
            out.set_position(0);
            section.write(&mut out);
            // SteelMC writes 26.3's sections.
            Section::read_26_3(&mut Reader::new(out.get_ref()), states, biomes)
        })
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    Some(PreviewColumn { sections, min_y })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use steel_core::worldgen::WorldGeneratorRegistry;
    use steel_utils::Identifier;

    use super::*;

    /// An overworld's previews, with the world its decorations read held
    /// alive by the runtime and world returned with it.
    fn overworld(seed: i64) -> (TerrainPreviews, Arc<World>, Arc<tokio::runtime::Runtime>) {
        use steel_core::entity::damage::DamageHistory;
        use steel_core::level_data::{GameTimeSource, WorldGenerationSettings};
        use steel_core::world::{WorldConfig, WorldStorageConfig};
        use steel_registry::vanilla_dimension_types;
        use steel_utils::types::{Difficulty, GameType};

        steel_core::bootstrap::init_globals();
        let registry = WorldGeneratorRegistry::new_with_builtins().expect("built-in generators");
        let key = Identifier::vanilla("overworld".to_owned());
        let config = registry
            .validate_config(&key, &toml::Value::Table(toml::map::Map::new()))
            .expect("the overworld's default config");
        let pool = Arc::new(
            rayon::ThreadPoolBuilder::new()
                .num_threads(1)
                .build()
                .expect("a pool"),
        );
        let output = registry
            .create(None, &config, seed, Arc::clone(&pool))
            .expect("the overworld generator");
        let generator = Arc::new(output.generator);
        let dimension = &vanilla_dimension_types::OVERWORLD;
        let runtime = Arc::new(tokio::runtime::Runtime::new().expect("a runtime"));
        let world = runtime
            .block_on(World::new_with_config(
                Arc::clone(&runtime),
                key.clone(),
                dimension,
                seed,
                WorldConfig {
                    damage_history: Arc::new(DamageHistory::default()),
                    game_time_source: GameTimeSource::Primary,
                    storage: WorldStorageConfig::RamOnly,
                    level_data_path: None,
                    generator: Arc::clone(&generator),
                    generation_settings: WorldGenerationSettings::from_generator_config(
                        key,
                        &toml::Value::Table(toml::map::Map::new()),
                        dimension.key.clone(),
                        dimension.min_y,
                        dimension.height,
                    ),
                    view_distance: 2,
                    simulation_distance: 2,
                    max_chained_neighbor_updates: 1_000_000,
                    compression: None,
                    is_flat: false,
                    sea_level: 63,
                    default_gamemode: GameType::Survival,
                    difficulty: Difficulty::Normal,
                },
                pool,
            ))
            .expect("a test world");
        let previews = TerrainPreviews {
            worlds: vec![PreviewWorld {
                key: "minecraft:overworld".to_owned(),
                generator,
                world: erase(&world),
                min_y: output.dimension_type.min_y,
                height: output.dimension_type.height,
            }],
        };
        (previews, world, runtime)
    }

    #[test]
    fn a_column_is_ground_under_open_sky() {
        let (previews, _world, _runtime) = overworld(12345);
        assert_eq!(previews.extent("minecraft:overworld"), Some((-4, 24)));
        assert!(previews.generate("minecraft:the_nether", 0, 0).is_none());
        let column = previews
            .generate("minecraft:overworld", 3, -7)
            .expect("an overworld column");
        assert_eq!(column.min_y, -64);
        assert_eq!(column.sections.len(), 24);
        // Bedrock and stone below, nothing but air at the build limit.
        assert_eq!(column.sections[0].block_count, 4096);
        assert_eq!(column.sections[23].block_count, 0);
        // The same seed lays out the same land.
        let again = previews
            .generate("minecraft:overworld", 3, -7)
            .expect("an overworld column");
        assert_eq!(column.sections, again.sections);
    }

    /// A forest tile grows trees: logs and leaves stand on its ground, the
    /// same ones every time, and its columns match bare terrain below them.
    #[test]
    fn a_tile_is_decorated_with_trees() {
        let (previews, world, _runtime) = overworld(12345);
        assert!(
            previews
                .generate_tile("minecraft:the_nether", 0, 0, 2)
                .is_none()
        );
        let tile = previews
            .generate_tile("minecraft:overworld", 0, 0, 4)
            .expect("an overworld tile");
        assert_eq!(tile.len(), 16);
        let again = previews
            .generate_tile("minecraft:overworld", 0, 0, 4)
            .expect("an overworld tile");
        assert!(
            tile.iter()
                .zip(&again)
                .all(|(a, b)| (a.0, a.1) == (b.0, b.1) && a.2.sections == b.2.sections)
        );
        // Trees somewhere along a line of tiles (this seed's spawn is at sea).
        let leaves = |column: &PreviewColumn| {
            column.sections.iter().any(|section| {
                (0..4096u32).any(|i| {
                    let state = section.states.get(i & 15, i >> 8, (i >> 4) & 15);
                    REGISTRY
                        .blocks
                        .by_state_id(steel_utils::BlockStateId(state as u16))
                        .is_some_and(|block| block.key.path.ends_with("_leaves"))
                })
            })
        };
        let forest = (0..16).any(|i| {
            previews
                .generate_tile("minecraft:overworld", i * 40, -i * 25, 4)
                .expect("an overworld tile")
                .iter()
                .any(|(_, _, column)| leaves(column))
        });
        assert!(forest, "no leaves along the line");
        drop(world);
        assert!(
            previews
                .generate_tile("minecraft:overworld", 0, 0, 1)
                .is_none()
        );
    }

    /// Villages stand in the land: a bell (every village has one) somewhere
    /// in 64 × 64 chunks, and ravines cut it.
    /// `cargo test -p pomme-singleplayer --release -- --ignored a_village`
    #[test]
    #[ignore = "generates 4096 columns"]
    fn a_village_stands_somewhere() {
        let (previews, _world, _runtime) = overworld(12345);
        let found = |name: &str| -> usize {
            let tiles: Vec<(i32, i32)> = (0..4).flat_map(|x| (0..4).map(move |z| (x, z))).collect();
            std::thread::scope(|scope| {
                let handles: Vec<_> = tiles
                    .iter()
                    .map(|&(tx, tz)| {
                        let previews = &previews;
                        scope.spawn(move || {
                            let tile = previews
                                .generate_tile(
                                    "minecraft:overworld",
                                    tx * 16 + 100,
                                    tz * 16 - 50,
                                    16,
                                )
                                .expect("an overworld tile");
                            tile.iter()
                                .flat_map(|(_, _, column)| &column.sections)
                                .map(|section| {
                                    (0..4096u32)
                                        .filter(|&i| {
                                            let state =
                                                section.states.get(i & 15, i >> 8, (i >> 4) & 15);
                                            REGISTRY
                                                .blocks
                                                .by_state_id(steel_utils::BlockStateId(
                                                    state as u16,
                                                ))
                                                .is_some_and(|block| block.key.path == name)
                                        })
                                        .count()
                                })
                                .sum::<usize>()
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).sum()
            })
        };
        let bells = found("bell");
        println!("bells: {bells}");
        assert!(bells > 0, "no village");
    }

    /// Prints columns a second, on one thread and on half the machine.
    /// `cargo test -p pomme-singleplayer --release -- --ignored --nocapture`
    #[test]
    #[ignore = "a benchmark"]
    fn preview_throughput() {
        let (previews, _world, _runtime) = overworld(12345);
        let side = 48;
        let run = |threads: usize| {
            let next = AtomicUsize::new(0);
            let start = Instant::now();
            std::thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| {
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= side * side {
                                break;
                            }
                            let (x, z) = ((i % side) as i32 + 500, (i / side) as i32 - 300);
                            let column = previews.generate("minecraft:overworld", x, z);
                            assert!(column.is_some());
                        }
                    });
                }
            });
            (side * side) as f64 / start.elapsed().as_secs_f64()
        };
        let cores = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
        // Decorated tiles, each on one thread as the client runs them.
        let tiles = |size: i32, threads: usize| {
            let count = 32usize;
            let next = AtomicUsize::new(0);
            let start = Instant::now();
            std::thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| {
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= count {
                                break;
                            }
                            let (x, z) = ((i % 8) as i32 * size + 500, (i / 8) as i32 * size - 300);
                            let tile = previews.generate_tile("minecraft:overworld", x, z, size);
                            assert!(tile.is_some());
                        }
                    });
                }
            });
            (count as i32 * size * size) as f64 / start.elapsed().as_secs_f64()
        };
        for size in [8, 16] {
            let one = tiles(size, 1);
            let half = tiles(size, (cores / 2).max(1));
            println!(
                "decorated {size}x{size} tiles: {one:.0} columns/s on 1 thread ({:.2} ms each), {half:.0} columns/s on {} threads",
                1000.0 / one,
                (cores / 2).max(1)
            );
        }
        let one = run(1);
        let half = run((cores / 2).max(1));
        println!(
            "terrain previews: {one:.0} columns/s on 1 thread ({:.2} ms each), {half:.0} columns/s on {} threads",
            1000.0 / one,
            (cores / 2).max(1)
        );
    }
}
