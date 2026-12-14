//! Eternal: distant terrain generated ahead of the player. In a world whose
//! generator the game holds (singleplayer), every column out to the Distant
//! Terrain distance that was never seen is generated on threads of its own,
//! a square of columns at a time, as the world makes them less what can't
//! be seen from afar: terrain, caves and ravines, surface structures
//! (villages, outposts, temples) and decorations (trees, plants, snow,
//! icebergs), but no ores, underground structures or light. Each column is
//! lit by the sky within
//! itself and written in as if seen. The server's own chunks replace them
//! as they load. An Eternal departure; Pomme only keeps what was seen.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use parking_lot::RwLock;
use pomme_protocol::section::Section;

use super::section::VoxelizedSection;
use super::voxel::States;
use super::world::World;
use crate::position::ChunkPos;

/// A generated column: where it is, its sections from the bottom up and
/// the lowest block's y.
pub(crate) type SourceColumn = (ChunkPos, Vec<Section>, i32);

/// Columns of terrain made from a world's seed.
pub(crate) trait TerrainSource: Send + Sync {
    /// `dimension`'s lowest vanilla section and how many there are, if it's
    /// one it generates.
    fn extent(&self, dimension: &str) -> Option<(i32, i32)>;
    /// The `size` × `size` columns of `dimension` from `min`, decorated.
    fn generate_tile(&self, dimension: &str, min: ChunkPos, size: i32)
    -> Option<Vec<SourceColumn>>;
}

/// Generator threads per core the machine has, leaving the rest to the
/// game, its server and the chunk meshers.
const THREAD_SHARE: usize = 2;
const MAX_THREADS: usize = 16;
/// Chunks a side of the squares generated nearest first, each as one task:
/// its decorations need the terrain two chunks around it, which a bigger
/// square shares among more columns. 16 makes a column about 6.5 ms.
const TILE: i32 = 16;
/// How long a pass of the worker's loop may spend looking for unseen
/// columns and writing generated ones in.
const SLICE: Duration = Duration::from_millis(6);

struct Task {
    source: Arc<dyn TerrainSource>,
    dimension: Arc<str>,
    /// The square, in squares.
    tile: (i32, i32),
    /// Its columns to send back, in Z order so the sections they share are
    /// written once.
    wanted: Vec<ChunkPos>,
    epoch: u32,
}

/// A column the threads made: its sections at every level, leaving out
/// those that are open sky, which is what an unseen section holds.
pub(crate) struct Generated {
    pub dimension: Arc<str>,
    pub pos: ChunkPos,
    pub sections: Vec<VoxelizedSection>,
    pub min_section_y: i32,
    pub section_count: i32,
    /// The square it was generated in, in squares.
    tile: (i32, i32),
    epoch: u32,
}

/// Where generation stands for one dimension around the player.
struct Plan {
    dimension: Arc<str>,
    /// The dimension's lowest vanilla section and how many there are.
    min_section_y: i32,
    section_count: i32,
    center: ChunkPos,
    /// In chunks.
    radius: i32,
    /// Columns this close come from the server.
    near: i32,
    /// Squares by distance, the next one at `cursor`.
    tiles: Vec<(i32, i32)>,
    cursor: usize,
}

impl Plan {
    fn new(
        dimension: Arc<str>,
        (min_section_y, section_count): (i32, i32),
        center: ChunkPos,
        radius: i32,
        near: i32,
    ) -> Self {
        let reach = radius.div_euclid(TILE) + 1;
        let (cx, cz) = (center.x.div_euclid(TILE), center.z.div_euclid(TILE));
        let mut tiles: Vec<(i32, i32)> = (-reach..=reach)
            .flat_map(|dx| (-reach..=reach).map(move |dz| (cx + dx, cz + dz)))
            .collect();
        let distance = |&(tx, tz): &(i32, i32)| {
            let x = (tx * TILE + TILE / 2 - center.x) as i64;
            let z = (tz * TILE + TILE / 2 - center.z) as i64;
            x * x + z * z
        };
        tiles.sort_by_key(distance);
        Self {
            dimension,
            min_section_y,
            section_count,
            center,
            radius,
            near,
            tiles,
            cursor: 0,
        }
    }

    /// The next square, or `None` once every one was offered.
    fn next_tile(&mut self) -> Option<(i32, i32)> {
        let tile = self.tiles.get(self.cursor).copied()?;
        self.cursor += 1;
        Some(tile)
    }

    /// `tile`'s columns in range, in Z order.
    fn columns(&self, (tx, tz): (i32, i32)) -> impl Iterator<Item = ChunkPos> + '_ {
        (0..(TILE * TILE) as u32).filter_map(move |i| {
            let (dx, dz) = z_order(i);
            let pos = ChunkPos {
                x: tx * TILE + dx,
                z: tz * TILE + dz,
            };
            let (x, z) = (pos.x - self.center.x, pos.z - self.center.z);
            let distance = x * x + z * z;
            (distance <= self.radius * self.radius && distance > self.near * self.near)
                .then_some(pos)
        })
    }
}

/// `i`'s x and z on a Z-order curve.
fn z_order(i: u32) -> (i32, i32) {
    let compact = |mut v: u32| {
        v &= 0x5555_5555;
        v = (v | v >> 1) & 0x3333_3333;
        v = (v | v >> 2) & 0x0F0F_0F0F;
        v = (v | v >> 4) & 0x00FF_00FF;
        v = (v | v >> 8) & 0x0000_FFFF;
        v as i32
    };
    (compact(i), compact(i >> 1))
}

/// The worker's side of generation: what to generate next and the threads
/// generating it.
pub(crate) struct Pregen {
    source: Option<Arc<dyn TerrainSource>>,
    tasks: Sender<Task>,
    task_rx: Receiver<Task>,
    done_tx: Sender<Generated>,
    pub done: Receiver<Generated>,
    states: Arc<RwLock<Arc<States>>>,
    threads: Vec<JoinHandle<()>>,
    plan: Option<Plan>,
    /// Columns this close come from the server.
    near: i32,
    /// The last view: dimension, chunk and radius in chunks.
    view: Option<(Arc<str>, ChunkPos, i32)>,
    /// Squares sent off, with how many of their columns aren't back yet.
    in_flight: HashMap<(i32, i32), usize>,
    /// Columns of the plan's dimension found seen or generated already.
    checked: HashSet<ChunkPos>,
    /// Counts the times what's generated stopped being wanted, so columns
    /// on their way back from before are dropped.
    epoch: u32,
    /// For the log: columns generated since `since`.
    made: u64,
    since: Instant,
}

impl Pregen {
    pub fn new(states: Arc<States>) -> Self {
        let (tasks, task_rx) = crossbeam_channel::unbounded();
        let (done_tx, done) = crossbeam_channel::unbounded();
        Self {
            source: None,
            tasks,
            task_rx,
            done_tx,
            done,
            states: Arc::new(RwLock::new(states)),
            threads: Vec::new(),
            plan: None,
            near: 0,
            view: None,
            in_flight: HashMap::new(),
            checked: HashSet::new(),
            epoch: 0,
            made: 0,
            since: Instant::now(),
        }
    }

    pub fn set_states(&self, states: Arc<States>) {
        *self.states.write() = states;
    }

    /// Generates from `source` from now on, past the `near` chunks the
    /// server sends; `None` stops.
    pub fn set_source(&mut self, source: Option<Arc<dyn TerrainSource>>, near: i32) {
        let same = match (&self.source, &source) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.forget();
        }
        self.source = source;
        self.near = near;
        if self.source.is_some() && self.threads.is_empty() {
            self.spawn();
        }
        self.replan();
    }

    fn spawn(&mut self) {
        let cores = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
        let count = (cores / THREAD_SHARE).clamp(1, MAX_THREADS);
        for i in 0..count {
            let tasks = self.task_rx.clone();
            let done = self.done_tx.clone();
            let states = Arc::clone(&self.states);
            let thread = std::thread::Builder::new()
                .name(format!("distant-gen-{i}"))
                .spawn(move || {
                    // Background work: the render thread and the integrated
                    // server come first.
                    crate::renderer::chunk::mesher::lower_current_thread_priority();
                    generate_loop(&tasks, &done, &states);
                })
                .expect("failed to spawn a distant terrain generator thread");
            self.threads.push(thread);
        }
        tracing::info!("Generating distant terrain on {count} threads");
    }

    /// Drops the plan and everything on its way, as for another dimension,
    /// folder or source.
    pub fn forget(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.plan = None;
        self.in_flight.clear();
        self.checked.clear();
        while self.task_rx.try_recv().is_ok() {}
    }

    /// Plans around the player in `dimension`, `radius` chunks out; `None`
    /// with distant terrain off.
    pub fn set_view(&mut self, view: Option<(Arc<str>, ChunkPos, i32)>) {
        self.view = view;
        self.replan();
    }

    fn replan(&mut self) {
        let near = self.near;
        let Some((dimension, center, radius)) = self.view.clone() else {
            if self.plan.is_some() {
                self.forget();
            }
            return;
        };
        let extent = self
            .source
            .as_ref()
            .and_then(|source| source.extent(&dimension));
        let Some(extent) = extent.filter(|_| radius > near) else {
            if self.plan.is_some() {
                self.forget();
            }
            return;
        };
        if self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.dimension != dimension)
        {
            self.forget();
        }
        if self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.center == center && plan.radius == radius && plan.near == near)
        {
            return;
        }
        if self.plan.is_none() {
            self.made = 0;
            self.since = Instant::now();
        }
        self.plan = Some(Plan::new(dimension, extent, center, radius, near));
    }

    /// Squares sent off at once: one a thread and half as many again
    /// waiting, so the nearest are next when the player moves.
    fn tiles_wanted(&self) -> usize {
        self.threads.len() + self.threads.len().div_ceil(2)
    }

    /// Whether there are squares left to hand out and threads short of
    /// work, so the worker shouldn't sleep.
    pub fn wants_more(&self) -> bool {
        self.plan
            .as_ref()
            .is_some_and(|plan| plan.cursor < plan.tiles.len())
            && self.in_flight.len() < self.tiles_wanted()
    }

    /// Hands out the next squares with unseen columns while threads are
    /// short of work, for up to a slice.
    pub fn top_up(&mut self, world: &mut World) {
        let want = self.tiles_wanted();
        let (Some(plan), Some(source)) = (self.plan.as_mut(), self.source.as_ref()) else {
            return;
        };
        let (min_section_y, section_count) = (plan.min_section_y, plan.section_count);
        let start = Instant::now();
        while self.in_flight.len() < want && start.elapsed() < SLICE {
            let Some(tile) = plan.next_tile() else {
                break;
            };
            if self.in_flight.contains_key(&tile) {
                continue;
            }
            let wanted: Vec<ChunkPos> = plan
                .columns(tile)
                .filter(|&pos| self.checked.insert(pos))
                .filter(|&pos| !world.column_seen(pos, min_section_y, section_count))
                .collect();
            if wanted.is_empty() {
                continue;
            }
            self.in_flight.insert(tile, wanted.len());
            let _ = self.tasks.send(Task {
                source: Arc::clone(source),
                dimension: Arc::clone(&plan.dimension),
                tile,
                wanted,
                epoch: self.epoch,
            });
        }
    }

    /// A column back from the threads, if it's still wanted: it's of the
    /// planned dimension and nothing was seen there since it was sent.
    pub fn accept(&mut self, generated: Generated, world: &mut World) -> Option<Generated> {
        if generated.epoch != self.epoch {
            return None;
        }
        if let Some(left) = self.in_flight.get_mut(&generated.tile) {
            *left -= 1;
            if *left == 0 {
                self.in_flight.remove(&generated.tile);
            }
        }
        if generated.sections.is_empty() {
            // Its square failed, or it's all open sky.
            return None;
        }
        if world.column_seen(
            generated.pos,
            generated.min_section_y,
            generated.section_count,
        ) {
            return None;
        }
        self.made += 1;
        let elapsed = self.since.elapsed();
        if elapsed >= Duration::from_secs(10) {
            tracing::info!(
                "Distant terrain: generated {} columns in {:.1} s ({:.0}/s)",
                self.made,
                elapsed.as_secs_f64(),
                self.made as f64 / elapsed.as_secs_f64()
            );
            self.made = 0;
            self.since = Instant::now();
        }
        Some(generated)
    }

    /// The dimension being generated.
    pub fn dimension(&self) -> Option<&Arc<str>> {
        self.plan.as_ref().map(|plan| &plan.dimension)
    }

    pub const fn slice() -> Duration {
        SLICE
    }
}

impl Drop for Pregen {
    fn drop(&mut self) {
        self.forget();
        // Closing the queue ends the threads once they finish a column.
        let (tasks, _) = crossbeam_channel::unbounded();
        drop(std::mem::replace(&mut self.tasks, tasks));
        let (_, task_rx) = crossbeam_channel::unbounded();
        drop(std::mem::replace(&mut self.task_rx, task_rx));
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn generate_loop(tasks: &Receiver<Task>, done: &Sender<Generated>, states: &RwLock<Arc<States>>) {
    while let Ok(task) = tasks.recv() {
        let min = ChunkPos {
            x: task.tile.0 * TILE,
            z: task.tile.1 * TILE,
        };
        let mut columns: HashMap<ChunkPos, (Vec<Section>, i32)> = task
            .source
            .generate_tile(&task.dimension, min, TILE)
            .into_iter()
            .flatten()
            .map(|(pos, sections, min_y)| (pos, (sections, min_y)))
            .collect();
        let states = Arc::clone(&states.read());
        for pos in task.wanted {
            // A column missing from the square comes back empty, so the
            // square is still counted done.
            let (sections, min_section_y, section_count) = match columns.remove(&pos) {
                Some((sections, min_y)) => {
                    let min_section_y = min_y.div_euclid(16);
                    let count = sections.len() as i32;
                    (
                        voxelize(&states, pos, &sections, min_section_y),
                        min_section_y,
                        count,
                    )
                }
                None => (Vec::new(), 0, 0),
            };
            let generated = Generated {
                sections,
                dimension: Arc::clone(&task.dimension),
                pos,
                min_section_y,
                section_count,
                tile: task.tile,
                epoch: task.epoch,
            };
            if done.send(generated).is_err() {
                return;
            }
        }
    }
}

/// A generated column's sections as distant terrain, lit by the sky as
/// the game lights it within the column: full straight down until a block
/// dims it, then spread sideways and up into overhangs and caves, a level
/// a block. Light from the columns around isn't seen, so a cave mouth on a
/// chunk's edge is a little darker than in game. Sections of open sky are
/// left out.
pub(crate) fn voxelize(
    states: &States,
    pos: ChunkPos,
    sections: &[Section],
    min_section_y: i32,
) -> Vec<VoxelizedSection> {
    let height = sections.len() * 16;
    let mut opacity = vec![0u8; 256 * height];
    // One above the highest block.
    let mut top = 0;
    for (i, section) in sections.iter().enumerate() {
        let cells = &mut opacity[i * 4096..(i + 1) * 4096];
        if let Some(id) = section.states.single_value() {
            cells.fill(states.state_opacity(id));
            if states.block(id) != 0 {
                top = (i + 1) * 16;
            }
            continue;
        }
        for (c, cell) in cells.iter_mut().enumerate() {
            let (x, y, z) = ((c & 15) as u32, (c >> 8) as u32, (c >> 4 & 15) as u32);
            let id = section.states.get(x, y, z);
            *cell = states.state_opacity(id);
            if states.block(id) != 0 {
                top = top.max(i * 16 + y as usize + 1);
            }
        }
    }
    let light = sky_light(&opacity, top);
    sections
        .iter()
        .enumerate()
        .filter(|&(i, _)| i * 16 < top)
        .map(|(i, section)| {
            let mut update = VoxelizedSection::new(pos.x, min_section_y + i as i32, pos.z);
            let base = i * 4096;
            update.convert(states, section, |x, y, z| {
                light[base + (y << 8 | z << 4 | x)]
            });
            update.mip(states);
            update
        })
        .collect()
}

/// Sky light for a column of cells, `y << 8 | z << 4 | x`, given each
/// cell's opacity and one above its highest block: vanilla's sky light,
/// held to the column.
fn sky_light(opacity: &[u8], top: usize) -> Vec<u8> {
    let mut light = vec![15u8; opacity.len()];
    let mut sky = [15u8; 256];
    for y in (0..top).rev() {
        for (xz, column) in sky.iter_mut().enumerate() {
            let cell = y << 8 | xz;
            let dims = opacity[cell];
            *column = if dims >= 15 {
                0
            } else {
                column.saturating_sub(dims)
            };
            light[cell] = *column;
        }
    }
    // Sideways, up and down a level a block, through what isn't opaque.
    let reach = |cell: usize| {
        let (x, z, y) = (cell & 15, cell >> 4 & 15, cell >> 8);
        [
            (x > 0).then(|| cell - 1),
            (x < 15).then(|| cell + 1),
            (z > 0).then(|| cell - 16),
            (z < 15).then(|| cell + 16),
            (y > 0).then(|| cell - 256),
            (y + 1 < top).then(|| cell + 256),
        ]
    };
    let spreads = |light: &[u8], from: usize, to: usize| {
        opacity[to] < 15 && light[from] > light[to] + opacity[to].max(1)
    };
    let mut queue: Vec<usize> = (0..top * 256)
        .filter(|&cell| {
            light[cell] > 1
                && reach(cell)
                    .into_iter()
                    .flatten()
                    .any(|to| spreads(&light, cell, to))
        })
        .collect();
    while let Some(cell) = queue.pop() {
        for to in reach(cell).into_iter().flatten() {
            if spreads(&light, cell, to) {
                light[to] = light[cell] - opacity[to].max(1);
                queue.push(to);
            }
        }
    }
    light
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn z_order_covers_a_tile_once() {
        let mut seen: Vec<(i32, i32)> = (0..(TILE * TILE) as u32).map(z_order).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), (TILE * TILE) as usize);
        assert!(
            seen.iter()
                .all(|&(x, z)| (0..TILE).contains(&x) && (0..TILE).contains(&z))
        );
    }

    #[test]
    fn plans_go_nearest_first_and_leave_the_servers_columns() {
        let center = ChunkPos { x: 100, z: -40 };
        let mut plan = Plan::new("minecraft:overworld".into(), (-4, 24), center, 40, 12);
        let mut all = Vec::new();
        while let Some(tile) = plan.next_tile() {
            all.extend(plan.columns(tile));
        }
        let distance = |pos: &ChunkPos| {
            let (x, z) = (pos.x - center.x, pos.z - center.z);
            x * x + z * z
        };
        assert!(
            all.iter()
                .all(|pos| distance(pos) > 144 && distance(pos) <= 1600)
        );
        let unique: HashSet<_> = all.iter().copied().collect();
        assert_eq!(unique.len(), all.len());
        // Every column in the ring is offered.
        let ring = (-40..=40)
            .flat_map(|x| (-40..=40).map(move |z| (x, z)))
            .filter(|&(x, z)| x * x + z * z > 144 && x * x + z * z <= 1600)
            .count();
        assert_eq!(all.len(), ring);
        // The first square's columns are nearer than the last's.
        assert!(distance(&all[0]) < distance(all.last().unwrap()));
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;
    use crate::renderer::distant::section::SectionKey;
    use crate::renderer::distant::voxel;
    use crate::world::block::BlockStateTable;

    /// A column of `sections`: stone up to `ground`, water from there to
    /// `water`, air above.
    fn column(table: &BlockStateTable, sections: usize, ground: u32, water: u32) -> Vec<Section> {
        let stone = u32::from(table.find_state("stone", &[]).id());
        let fluid = u32::from(table.find_state("water", &[]).id());
        let mut out = vec![Section::default(); sections];
        for (i, section) in out.iter_mut().enumerate() {
            let mut count = 0;
            for y in 0..16u32 {
                let world_y = i as u32 * 16 + y;
                let id = if world_y < ground {
                    stone
                } else if world_y < water {
                    fluid
                } else {
                    continue;
                };
                for z in 0..16 {
                    for x in 0..16 {
                        section.states.get_and_set(x, y, z, id, table.state_count());
                        count += 1;
                    }
                }
            }
            section.block_count = count;
        }
        out
    }

    #[test]
    fn a_generated_column_is_lit_from_the_sky_and_leaves_open_sky_out() {
        let table = BlockStateTable::native();
        let states = States::new(table);
        let sections = column(&table, 6, 20, 24);
        let out = voxelize(&states, ChunkPos { x: 0, z: 0 }, &sections, 0);
        // Sections 2..6 are open sky: what an unseen one holds already.
        assert_eq!(out.len(), 2);
        let top = out.iter().find(|s| s.y == 1).expect("the water's section");
        let light = |y: usize| voxel::light(top.level(0)[(y << 8) | 5 << 4 | 5]) & 15;
        assert_eq!(light(15), 15, "open air over the water");
        let dampening = states.state_opacity(u32::from(table.find_state("water", &[]).id()));
        assert_eq!(light(7), 15 - dampening, "the water's top block");
        assert_eq!(light(4), 15 - 4 * dampening, "the water's bottom block");
        assert_eq!(light(3), 0, "stone under the water");
    }

    #[test]
    fn sky_light_reaches_a_cave_through_its_shaft() {
        // Stone 32 high, a cave along x at y 10, open to the sky through a
        // shaft at x 0, z 0.
        let mut opacity = vec![15u8; 256 * 32];
        let cell = |x: usize, y: usize, z: usize| y << 8 | z << 4 | x;
        for x in 0..16 {
            opacity[cell(x, 10, 0)] = 0;
        }
        for y in 10..32 {
            opacity[cell(0, y, 0)] = 0;
        }
        let light = sky_light(&opacity, 32);
        assert_eq!(light[cell(0, 10, 0)], 15, "straight down the shaft");
        assert_eq!(light[cell(5, 10, 0)], 10, "a level a block along the cave");
        assert_eq!(light[cell(15, 10, 0)], 0, "past where it reaches");
        assert_eq!(light[cell(5, 11, 0)], 0, "stone stays dark");
    }

    #[test]
    fn a_column_counts_as_seen_once_written_and_only_its_own() {
        let table = BlockStateTable::native();
        let states = States::new(table);
        let mut world = World::in_memory();
        let pos = ChunkPos { x: 3, z: -2 };
        assert!(!world.column_seen(pos, 0, 6));
        for update in voxelize(&states, pos, &column(&table, 6, 20, 24), 0) {
            world.insert_update(&update);
        }
        assert!(world.column_seen(pos, 0, 6));
        // Its neighbour shares the level-0 section but not the footprint.
        assert!(!world.column_seen(ChunkPos { x: 2, z: -2 }, 0, 6));
        assert!(world.get(SectionKey::of_vanilla(4, 3, 0, -2)).is_some());
    }

    /// How fast the worker can take generated columns in: voxelizing (on
    /// the generator threads) and writing every level, files included.
    /// `cargo test -p pomme-client --release --lib generated_column_intake --
    /// --ignored --nocapture`
    #[test]
    #[ignore = "a benchmark"]
    fn generated_column_intake() {
        let table = BlockStateTable::native();
        let states = States::new(table);
        let side = 32;
        let columns: Vec<_> = (0..side * side)
            .map(|i| {
                let ground = 64 + 64 + (i * 7 % 23) as u32;
                (i, column(&table, 24, ground, ground.max(126)))
            })
            .collect();
        let start = Instant::now();
        let voxelized: Vec<_> = columns
            .iter()
            .map(|(i, sections)| {
                let (dx, dz) = z_order(*i as u32);
                voxelize(&states, ChunkPos { x: dx, z: dz }, sections, -4)
            })
            .collect();
        let voxelize_ms = start.elapsed().as_secs_f64() * 1000.0 / columns.len() as f64;
        let dir = crate::renderer::distant::world::tests::temp_dir("intake-bench");
        let mut world = World::new(Some(dir.clone()));
        let start = Instant::now();
        for column in &voxelized {
            for update in column {
                world.insert_update(update);
            }
        }
        let insert_ms = start.elapsed().as_secs_f64() * 1000.0 / columns.len() as f64;
        world.flush();
        let intake_ms = start.elapsed().as_secs_f64() * 1000.0 / columns.len() as f64;
        println!("insert {insert_ms:.3} ms a column, the rest writing files");
        println!(
            "voxelize {voxelize_ms:.3} ms a column (generator threads); write in {intake_ms:.3} ms a column ({:.0}/s on the worker)",
            1000.0 / intake_ms
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
