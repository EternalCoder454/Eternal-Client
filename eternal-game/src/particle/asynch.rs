//! Eternal: Async Particles. The 20 Hz particle tick (motion, collision,
//! lifetime, light) runs on a worker while the main thread goes on, and the
//! per-frame quads are built across the thread pool.
//!
//! * The state is double buffered: `shown` is the last finished tick, shared
//!   read-only; a job builds the next one beside it. Frames draw `shown`, so
//!   they never wait. While a job runs a frame holds `shown` at the end of its
//!   tick (partial tick 1), which is where the tick before began, so a job that
//!   outlasts a frame freezes the particles instead of stalling.
//! * Collision and light read a [`ChunkMirror`], the worker's own store of
//!   shared column handles, never the main thread's store.
//! * Spawns still land in `pending` on the main thread and join the next job,
//!   after the tick, as vanilla's `particlesToAdd` do.
//! * A tick never waits for the job before it. If that job still runs, the
//!   tick's spawns are kept as `owed` and its job starts the moment the running
//!   one lands (checked every frame and every tick), so no tick is lost, only
//!   drawn late. Only a worker a whole tick further behind than that is waited
//!   for, which bounds the lag at one tick.

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rayon::prelude::*;

use super::*;
use crate::world::chunk::{ChunkMirror, column_neighborhood};

static ENABLED: AtomicBool = AtomicBool::new(true);

/// The Async Particles option.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Relaxed)
}

/// Particles a worker task ticks or a frame builds in one go.
const GRAIN: usize = 1024;

struct Done {
    particles: Arc<Vec<Particle>>,
    mirror: ChunkMirror,
    /// The columns the next tick may touch.
    wanted: Vec<ChunkPos>,
}

#[derive(Default)]
pub struct AsyncState {
    /// Whether the particles live here rather than in `ParticleStore`.
    on: bool,
    shown: Arc<Vec<Particle>>,
    job: Option<Receiver<Done>>,
    /// The spawns of a tick whose job waits for the running one to land.
    owed: Option<Vec<Particle>>,
    mirror: Option<ChunkMirror>,
    wanted: Vec<ChunkPos>,
    wanted_known: bool,
}

impl AsyncState {
    pub fn active(&self) -> bool {
        self.on
    }

    /// Drops everything, and abandons a running job's result.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Takes a finished job's state, waiting for it when `block`.
    fn finish(&mut self, block: bool) {
        let Some(rx) = &self.job else {
            return;
        };
        let done = if block {
            rx.recv().ok()
        } else {
            match rx.try_recv() {
                Ok(done) => Some(done),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => None,
            }
        };
        self.job = None;
        match done {
            Some(done) => {
                self.shown = done.particles;
                self.mirror = Some(done.mirror);
                self.wanted = done.wanted;
            }
            // The worker died with the job; keep the last good tick.
            None => self.wanted_known = false,
        }
    }

    /// Starts the job for one tick: `shown` ticked, then `pending` added.
    /// The job before it must have landed.
    fn launch(
        &mut self,
        chunks: &ChunkStore,
        block_state_table: BlockStateTable,
        sprites: ParticleSprites,
        pending: Vec<Particle>,
    ) {
        debug_assert!(self.job.is_none());
        if !self.wanted_known {
            self.wanted = columns_near(&self.shown);
            self.wanted_known = true;
        }
        let mut wanted = self.wanted.clone();
        wanted.extend(columns_near(&pending));
        let mut mirror = self
            .mirror
            .take()
            .unwrap_or_else(|| ChunkMirror::new(chunks));
        mirror.sync(chunks, &wanted);
        let old = self.shown.clone();
        let (tx, rx) = channel();
        self.job = Some(rx);
        rayon::spawn(move || {
            let _ = tx.send(run(&old, pending, mirror, block_state_table, &sprites));
        });
    }

    /// Takes a finished job without waiting and starts the owed tick's job
    /// if there is one.
    fn catch_up(
        &mut self,
        chunks: &ChunkStore,
        block_state_table: BlockStateTable,
        sprites: ParticleSprites,
    ) {
        self.finish(false);
        if self.job.is_none()
            && let Some(owed) = self.owed.take()
        {
            self.launch(chunks, block_state_table, sprites, owed);
        }
    }

    /// One tick's job, or its spawns owed while the job before still runs.
    fn submit(
        &mut self,
        chunks: &ChunkStore,
        block_state_table: BlockStateTable,
        sprites: ParticleSprites,
        pending: Vec<Particle>,
    ) {
        self.catch_up(chunks, block_state_table, sprites);
        if self.owed.is_some() {
            // Two ticks behind: only here does the main thread wait, so the
            // drawn state never lags more than a tick.
            self.finish(true);
            self.catch_up(chunks, block_state_table, sprites);
        }
        if self.job.is_none() {
            self.launch(chunks, block_state_table, sprites, pending);
        } else {
            self.owed = Some(pending);
        }
    }

    /// Waits for every started and owed tick, for leaving Async Particles.
    fn drain(
        &mut self,
        chunks: &ChunkStore,
        block_state_table: BlockStateTable,
        sprites: ParticleSprites,
    ) {
        self.finish(true);
        if let Some(owed) = self.owed.take() {
            self.launch(chunks, block_state_table, sprites, owed);
            self.finish(true);
        }
    }
}

/// Every column within one of a particle, deduplicated. Eternal: the sets
/// hash with foldhash, as a tick's new particles each touch one; the order
/// they come out in doesn't matter to the mirror.
fn columns_near(particles: &[Particle]) -> Vec<ChunkPos> {
    let mut own: foldhash::HashSet<(i32, i32)> = foldhash::HashSet::default();
    let mut last = None;
    for p in particles {
        let at = p.pos.floor().as_ivec3();
        let column = (at.x.div_euclid(16), at.z.div_euclid(16));
        if last != Some(column) {
            own.insert(column);
            last = Some(column);
        }
    }
    let near: foldhash::HashSet<ChunkPos> = own
        .into_iter()
        .flat_map(|(x, z)| column_neighborhood(ChunkPos::new(x, z)))
        .collect();
    near.into_iter().collect()
}

/// One tick of `old`, then `pending` appended untouched: the order vanilla's
/// `ParticleEngine.tick` keeps. Particles come out in the order they went in,
/// which is what fixes how translucent ones overlap.
fn run(
    old: &[Particle],
    mut pending: Vec<Particle>,
    mirror: ChunkMirror,
    block_state_table: BlockStateTable,
    sprites: &ParticleSprites,
) -> Done {
    let world = WorldLight {
        chunks: &mirror.store,
        table: block_state_table,
    };
    let parts: Vec<(Vec<Particle>, Vec<Particle>)> = old
        .par_chunks(GRAIN)
        .map(|chunk| {
            let mut out = Vec::with_capacity(chunk.len());
            let mut spawned = Vec::new();
            for p in chunk {
                let mut p = p.clone();
                if p.tick_spawning(&mirror.store, block_state_table, sprites, &mut spawned) {
                    p.light_cache = p.light(&world);
                    out.push(p);
                }
            }
            (out, spawned)
        })
        .collect();
    let mut next =
        Vec::with_capacity(parts.iter().map(|p| p.0.len()).sum::<usize>() + pending.len());
    for (part, spawned) in parts {
        next.extend(part);
        // Vanilla adds what a tick spawns after the tick, unticked.
        pending.extend(spawned);
    }
    pending.par_chunks_mut(GRAIN).for_each(|chunk| {
        chunk
            .iter_mut()
            .for_each(|p| p.light_cache = p.light(&world))
    });
    next.append(&mut pending);
    let wanted = columns_near(&next);
    Done {
        particles: Arc::new(next),
        mirror,
        wanted,
    }
}

impl ParticleStore {
    /// How many particles are live, wherever they are kept, counting the
    /// spawns a late job still owes.
    pub fn live_len(&self) -> usize {
        if self.asynch.on {
            self.asynch.shown.len() + self.asynch.owed.as_ref().map_or(0, Vec::len)
        } else {
            self.particles.len()
        }
    }

    /// Brings the particles back from the worker, for Async Particles
    /// switched off. The one place that waits for every job: a settings
    /// change, not a frame.
    pub fn leave_async(&mut self, chunks: &ChunkStore, block_state_table: BlockStateTable) {
        if !self.asynch.on {
            return;
        }
        self.asynch.drain(chunks, block_state_table, self.sprites);
        let shown = std::mem::take(&mut self.asynch.shown);
        self.particles = Arc::try_unwrap(shown).unwrap_or_else(|shared| (*shared).clone());
        self.asynch.reset();
    }

    pub fn tick_async(&mut self, chunks: &ChunkStore, block_state_table: BlockStateTable) {
        let state = &mut self.asynch;
        if !state.on {
            state.on = true;
            state.shown = Arc::new(std::mem::take(&mut self.particles));
            state.wanted_known = false;
        }
        self.tick_emitters();
        self.tick_tracking(None); // Eternal: crit emitters
        let pending = std::mem::take(&mut self.pending);
        self.asynch
            .submit(chunks, block_state_table, self.sprites, pending);
        self.emitters.append(&mut self.pending_emitters);
    }

    pub fn extract_async(
        &mut self,
        partial_tick: f32,
        anchor: DVec3,
        world: &WorldLight,
        cull: Option<&ViewCull>,
    ) -> Vec<ParticleQuad> {
        self.asynch
            .catch_up(world.chunks, world.table, self.sprites);
        // A job in flight means `shown` is the tick before: hold it at its end.
        let partial_tick = if self.asynch.job.is_some() {
            1.0
        } else {
            partial_tick
        };
        self.asynch
            .shown
            .par_iter()
            .with_min_len(GRAIN)
            .filter_map(|p| {
                if cull.is_some_and(|c| !p.in_view(partial_tick, anchor, c)) {
                    return None;
                }
                Some(p.quad(
                    partial_tick,
                    anchor,
                    p.light_lane_of(p.light_cache, partial_tick),
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames<const N: usize>() -> [AtlasRegion; N] {
        std::array::from_fn(|i| AtlasRegion {
            u_min: i as f32,
            ..AtlasRegion::UNIT
        })
    }

    fn sprites() -> ParticleSprites {
        ParticleSprites {
            end_rod: frames(),
            generic: frames(),
            explosion: frames(),
            flame: AtlasRegion::UNIT,
            nautilus: AtlasRegion::UNIT,
            crit: AtlasRegion::UNIT,
            splash: [AtlasRegion::UNIT; 4],
            bubble: AtlasRegion::UNIT,
            lava: AtlasRegion::UNIT,
            soul_flame: AtlasRegion::UNIT,
            big_smoke: [AtlasRegion::UNIT; 12],
            drip_hang: AtlasRegion::UNIT,
            drip_fall: AtlasRegion::UNIT,
            drip_land: AtlasRegion::UNIT,
        }
    }

    /// A mix of every kind, free-falling over an empty world.
    fn mixed(sprites: &ParticleSprites) -> Vec<Particle> {
        let mut out = Vec::new();
        for i in 0..3000 {
            let pos = DVec3::new(
                f64::from(i % 97) - 40.0,
                64.0 + f64::from(i % 5),
                -f64::from(i % 31),
            );
            let vel = DVec3::new(0.01, 0.02, -0.01) * f64::from(i % 7);
            out.push(match i % 5 {
                0 => Particle::flame(pos, vel, &sprites.flame),
                1 => Particle::end_rod(pos, vel, &sprites.end_rod),
                2 => Particle::smoke(pos, vel, &sprites.generic, 1.0),
                3 => Particle::poof(pos, vel, &sprites.generic),
                _ => Particle::explosion(pos, 1.0, &sprites.explosion),
            });
        }
        out
    }

    fn state(p: &Particle) -> (DVec3, DVec3, i32, [f32; 4], [f32; 3], f32) {
        (
            p.pos,
            p.prev_pos,
            p.age,
            [p.u0, p.u1, p.v0, p.v1],
            p.color,
            p.alpha,
        )
    }

    #[test]
    fn a_worker_tick_matches_the_serial_one_in_order() {
        let sprites = sprites();
        let table = BlockStateTable::native();
        let chunks = ChunkStore::new(8);
        let mut serial = mixed(&sprites);
        let mut shown = Arc::new(serial.clone());
        let mut mirror = ChunkMirror::new(&chunks);
        for tick in 0..60 {
            serial.retain_mut(|p| p.tick(&chunks, table, &sprites));
            let extra = if tick % 10 == 0 {
                vec![Particle::flame(
                    DVec3::new(0.5, 64.0, 0.5),
                    DVec3::ZERO,
                    &sprites.flame,
                )]
            } else {
                Vec::new()
            };
            serial.extend(extra.clone());
            mirror.sync(&chunks, &[]);
            let done = run(&shown, extra, mirror, table, &sprites);
            shown = done.particles;
            mirror = done.mirror;
            assert_eq!(shown.len(), serial.len(), "tick {tick}");
            for (a, b) in shown.iter().zip(&serial) {
                assert_eq!(state(a), state(b), "tick {tick}");
            }
        }
    }

    /// Eternal: a tick that finds the job before it still running is owed,
    /// not waited for, and lands in order once that job does.
    #[test]
    fn a_tick_behind_a_running_job_is_owed_not_waited_for() {
        let sprites = sprites();
        let table = BlockStateTable::native();
        let chunks = ChunkStore::new(8);
        let mut serial = mixed(&sprites);
        let mut worker = AsyncState {
            on: true,
            shown: Arc::new(serial.clone()),
            ..AsyncState::default()
        };

        worker.submit(&chunks, table, sprites, Vec::new());
        serial.retain_mut(|p| p.tick(&chunks, table, &sprites));
        // Hold the first job's result back, as a busy pool would.
        let first = worker.job.take().unwrap();
        let (tx, rx) = channel();
        worker.job = Some(rx);

        let extra = vec![Particle::flame(
            DVec3::new(0.5, 64.0, 0.5),
            DVec3::ZERO,
            &sprites.flame,
        )];
        worker.submit(&chunks, table, sprites, extra.clone());
        serial.retain_mut(|p| p.tick(&chunks, table, &sprites));
        serial.extend(extra);
        assert!(worker.owed.is_some());
        worker.catch_up(&chunks, table, sprites);
        assert!(worker.owed.is_some(), "nothing landed yet");

        tx.send(first.recv().unwrap()).unwrap();
        worker.catch_up(&chunks, table, sprites);
        assert!(
            worker.owed.is_none(),
            "the owed tick starts once its input lands"
        );
        worker.finish(true);
        assert_eq!(worker.shown.len(), serial.len());
        for (a, b) in worker.shown.iter().zip(&serial) {
            assert_eq!(state(a), state(b));
        }
    }

    #[test]
    fn columns_near_cover_a_particle_and_its_neighbours() {
        let sprites = sprites();
        let p = Particle::flame(DVec3::new(17.0, 64.0, -1.0), DVec3::ZERO, &sprites.flame);
        let near = columns_near(&[p]);
        assert_eq!(near.len(), 9);
        assert!(near.contains(&ChunkPos::new(1, -1)));
        assert!(near.contains(&ChunkPos::new(0, -2)));
        assert!(near.contains(&ChunkPos::new(2, 0)));
    }
}
