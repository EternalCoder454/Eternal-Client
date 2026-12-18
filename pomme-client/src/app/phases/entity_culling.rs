//! Eternal: raytraced entity culling, in the spirit of the Entity Culling mod.
//!
//! The section occlusion walk can't hide a mob in a sealed cave whose
//! section the sky still reaches, so this traces rays from the eye to the
//! corners and centre of each entity's box through solid full blocks. One clear
//! ray keeps the entity. Results are cached per entity and rechecked on a
//! budget, so a crowd costs a few traces a frame rather than hundreds.
//!
//! A hidden answer holds only while neither the eye nor the entity has
//! changed block: the moment either moves it is traced again, so nothing
//! stays hidden that came into view. A visible answer holds until its
//! recheck even as they move: drawing an entity the terrain covers changes
//! no pixel (the depth test still hides it), and retracing every visible
//! entity each time the eye crossed a block was a burst of a full budget of
//! traces for several frames, which showed in the 1% low.

// Eternal: foldhash, not SipHash; these maps are looked up per entity per
// frame.
use eternal_bake::render_assets::BlockRenderView;
use eternal_game::world::chunk::ChunkStore;
use eternal_world::position::ChunkPos;
use foldhash::HashMap;
use glam::DVec3;

/// Entities this close always draw: a trace past the near plane could
/// clip the camera's own block.
const ALWAYS_VISIBLE_DIST: f64 = 4.0;
/// Milliseconds a cached answer stands before it is traced again: one game
/// tick. Eternal: it was 8 frames, which at a lobby's 5,000 fps retraced
/// every entity every 1.6 ms, 15% of the frame on Hypixel.
const RECHECK_MS: u32 = 50;
/// Traces per frame past which stale answers wait another frame.
const TRACE_BUDGET: usize = 96;
/// Voxels one ray may walk before it gives up and calls the entity visible.
const MAX_STEPS: u32 = 256;

#[derive(Clone, Copy)]
struct Cached {
    hidden: bool,
    /// When it was traced, in [`EntityCuller::now_ms`]'s clock.
    at_ms: u32,
    /// The block holding the entity's box centre when it was traced.
    cell: [i32; 3],
    /// The block holding the eye when it was traced.
    eye_cell: [i32; 3],
}

impl Cached {
    /// Whether this answer stands without a new trace, for an entity now
    /// centred in `cell` seen from `eye_cell`; `over_budget` when no traces
    /// are left this frame.
    fn holds(&self, cell: [i32; 3], eye_cell: [i32; 3], now_ms: u32, over_budget: bool) -> bool {
        let fresh = now_ms.wrapping_sub(self.at_ms) < RECHECK_MS || over_budget;
        if self.hidden {
            // Moved, it is traced again, or drawn while over budget.
            fresh && self.cell == cell && self.eye_cell == eye_cell
        } else {
            fresh
        }
    }
}

/// The cache, kept on the game state.
#[derive(Default)]
pub struct EntityCuller {
    cache: HashMap<i32, Cached>,
    frame: u32,
    eye_cell: [i32; 3],
    /// When the culler first ran, and milliseconds since then this frame.
    epoch: Option<std::time::Instant>,
    now_ms: u32,
}

impl EntityCuller {
    /// Starts a frame. The eye's block is kept with each answer
    /// ([`Cached::holds`]) rather than the cache forgotten when it changes.
    pub fn begin_frame(&mut self, eye: DVec3) {
        self.frame = self.frame.wrapping_add(1);
        let epoch = *self.epoch.get_or_insert_with(std::time::Instant::now);
        self.now_ms = epoch.elapsed().as_millis() as u32;
        self.eye_cell = cell_of(eye);
        // Drop entries for entities gone a while.
        if self.frame % 256 == 0 {
            let now = self.now_ms;
            self.cache.retain(|_, c| now.wrapping_sub(c.at_ms) < 2000);
        }
    }

    /// Whether the entity `id`, whose box spans `lo..hi`, is hidden behind
    /// solid blocks; `budget` counts the traces left this frame.
    pub fn hidden(
        &mut self,
        id: i32,
        lo: DVec3,
        hi: DVec3,
        eye: DVec3,
        budget: &mut usize,
        world: &impl Cursor,
    ) -> bool {
        let centre = (lo + hi) * 0.5;
        if centre.distance_squared(eye) < ALWAYS_VISIBLE_DIST * ALWAYS_VISIBLE_DIST {
            return false;
        }
        // Inside the box: always visible.
        if eye.cmpge(lo).all() && eye.cmple(hi).all() {
            return false;
        }
        let cell = cell_of(centre);
        if let Some(c) = self.cache.get(&id)
            && c.holds(cell, self.eye_cell, self.now_ms, *budget == 0)
        {
            return c.hidden;
        }
        if *budget == 0 {
            // Unknown and over budget: draw it.
            return false;
        }
        *budget -= 1;
        let hidden = !box_seen(eye, lo, hi, world);
        self.cache.insert(
            id,
            Cached {
                hidden,
                at_ms: self.now_ms,
                cell,
                eye_cell: self.eye_cell,
            },
        );
        hidden
    }
}

/// The trace budget for one frame.
pub const fn frame_budget() -> usize {
    TRACE_BUDGET
}

fn cell_of(p: DVec3) -> [i32; 3] {
    [p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32]
}

/// What a ray stops at.
pub trait Opacity {
    fn opaque(&mut self, x: i32, y: i32, z: i32) -> bool;
}

/// Whether any of the box's 8 corners or its centre, pulled in a hair so a
/// corner never sits in the neighbouring block, has a clear line to the eye.
fn box_seen(eye: DVec3, lo: DVec3, hi: DVec3, world: &impl Cursor) -> bool {
    let inset = DVec3::splat(0.05);
    let (lo, hi) = (lo + inset, hi - inset);
    let centre = (lo + hi) * 0.5;
    let mut points = [centre; 9];
    for (i, point) in points.iter_mut().skip(1).enumerate() {
        *point = DVec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
    }
    // A fresh cursor per trace keeps the opacity lookups' column cache local.
    points
        .iter()
        .any(|&to| clear_line(eye, to, &mut world.cursor()))
}

/// Amanatides–Woo walk from `from` to `to`; the start and end blocks don't
/// count, as the eye and the entity are in them.
fn clear_line(from: DVec3, to: DVec3, world: &mut impl Opacity) -> bool {
    let dir = to - from;
    let mut cell = cell_of(from);
    let end = cell_of(to);
    let step = [
        dir.x.signum() as i32,
        dir.y.signum() as i32,
        dir.z.signum() as i32,
    ];
    let axis = |i: usize| (from[i], dir[i], cell[i]);
    let mut t_max = [0.0f64; 3];
    let mut t_delta = [0.0f64; 3];
    for i in 0..3 {
        let (o, d, c) = axis(i);
        if d == 0.0 {
            t_max[i] = f64::INFINITY;
            t_delta[i] = f64::INFINITY;
        } else {
            let edge = if d > 0.0 {
                f64::from(c + 1)
            } else {
                f64::from(c)
            };
            t_max[i] = (edge - o) / d;
            t_delta[i] = 1.0 / d.abs();
        }
    }
    for _ in 0..MAX_STEPS {
        let i = if t_max[0] < t_max[1] {
            if t_max[0] < t_max[2] { 0 } else { 2 }
        } else if t_max[1] < t_max[2] {
            1
        } else {
            2
        };
        if t_max[i] > 1.0 {
            return true;
        }
        cell[i] += step[i];
        t_max[i] += t_delta[i];
        if cell == end {
            return true;
        }
        if world.opaque(cell[0], cell[1], cell[2]) {
            return false;
        }
    }
    true
}

/// Opacity over the client's chunk store, with each ray's last column kept
/// so most steps skip the grid lookup.
pub struct StoreOpacity<'a> {
    pub store: &'a ChunkStore,
    pub blocks: BlockRenderView<'a>,
}

/// Something that hands out a fresh cursor per ray.
pub trait Cursor {
    type Cursor<'c>: Opacity
    where
        Self: 'c;
    fn cursor(&self) -> Self::Cursor<'_>;
}

pub struct StoreCursor<'a> {
    store: &'a StoreOpacity<'a>,
    column: Option<(
        ChunkPos,
        Option<parking_lot::RwLockReadGuard<'a, eternal_world::chunk::Chunk>>,
    )>,
}

impl<'a> Opacity for StoreCursor<'a> {
    fn opaque(&mut self, x: i32, y: i32, z: i32) -> bool {
        let pos = ChunkPos::new(x.div_euclid(16), z.div_euclid(16));
        if self.column.as_ref().is_none_or(|(at, _)| *at != pos) {
            let guard = self.store.store.borrow_chunk(&pos).map(|lock| lock.read());
            self.column = Some((pos, guard));
        }
        let Some((_, Some(chunk))) = &self.column else {
            // An unloaded column hides nothing.
            return false;
        };
        let state = chunk.block_state(x, y, z, self.store.store.min_y());
        self.store.blocks.is_opaque_full_cube(state)
    }
}

impl<'a> Cursor for StoreOpacity<'a> {
    type Cursor<'c>
        = StoreCursor<'c>
    where
        Self: 'c;
    fn cursor(&self) -> StoreCursor<'_> {
        StoreCursor {
            store: self,
            column: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// A set of solid blocks.
    struct Solid(HashSet<[i32; 3]>);

    impl Opacity for &Solid {
        fn opaque(&mut self, x: i32, y: i32, z: i32) -> bool {
            self.0.contains(&[x, y, z])
        }
    }

    impl Cursor for Solid {
        type Cursor<'c> = &'c Solid;
        fn cursor(&self) -> &Solid {
            self
        }
    }

    fn slab(y: i32) -> Solid {
        let mut set = HashSet::new();
        for x in -40..40 {
            for z in -40..40 {
                set.insert([x, y, z]);
            }
        }
        Solid(set)
    }

    fn zombie_at(x: f64, y: f64, z: f64) -> (DVec3, DVec3) {
        (
            DVec3::new(x - 0.3, y, z - 0.3),
            DVec3::new(x + 0.3, y + 1.95, z + 0.3),
        )
    }

    #[test]
    fn a_floor_hides_what_is_under_it() {
        let world = slab(10);
        let mut culler = EntityCuller::default();
        let eye = DVec3::new(0.5, 30.0, 0.5);
        culler.begin_frame(eye);
        let mut budget = frame_budget();
        let (lo, hi) = zombie_at(3.5, 2.0, 1.5);
        assert!(culler.hidden(1, lo, hi, eye, &mut budget, &world));
        let (lo, hi) = zombie_at(3.5, 15.0, 1.5);
        assert!(!culler.hidden(2, lo, hi, eye, &mut budget, &world));
    }

    #[test]
    fn one_gap_is_enough_to_see_it() {
        let mut world = slab(10);
        world.0.remove(&[3, 10, 1]);
        let mut culler = EntityCuller::default();
        let eye = DVec3::new(3.5, 30.0, 1.5);
        culler.begin_frame(eye);
        let mut budget = frame_budget();
        let (lo, hi) = zombie_at(3.5, 2.0, 1.5);
        assert!(!culler.hidden(1, lo, hi, eye, &mut budget, &world));
    }

    /// Eternal: a hidden answer is traced again as soon as the eye changes
    /// block, so an entity the eye moves into view of draws that frame.
    #[test]
    fn a_hidden_answer_is_retraced_when_the_eye_moves() {
        let world = slab(10);
        let mut culler = EntityCuller::default();
        let (lo, hi) = zombie_at(3.5, 2.0, 1.5);
        let above = DVec3::new(0.5, 30.0, 0.5);
        culler.begin_frame(above);
        let mut budget = frame_budget();
        assert!(culler.hidden(1, lo, hi, above, &mut budget, &world));
        // Under the floor now: seen at once, not after a recheck.
        let below = DVec3::new(-6.5, 5.0, 0.5);
        culler.begin_frame(below);
        let mut budget = frame_budget();
        assert!(!culler.hidden(1, lo, hi, below, &mut budget, &world));
        assert_eq!(budget, frame_budget() - 1);
    }

    /// Eternal: a hidden answer is traced again as soon as the entity
    /// changes block.
    #[test]
    fn a_hidden_answer_is_retraced_when_the_entity_moves() {
        let world = slab(10);
        let mut culler = EntityCuller::default();
        let eye = DVec3::new(0.5, 30.0, 0.5);
        culler.begin_frame(eye);
        let mut budget = frame_budget();
        let (lo, hi) = zombie_at(3.5, 2.0, 1.5);
        assert!(culler.hidden(1, lo, hi, eye, &mut budget, &world));
        // Climbed above the floor.
        let (lo, hi) = zombie_at(3.5, 15.0, 1.5);
        culler.begin_frame(eye);
        let mut budget = frame_budget();
        assert!(!culler.hidden(1, lo, hi, eye, &mut budget, &world));
        assert_eq!(budget, frame_budget() - 1);
    }

    /// Eternal: a visible answer stands as the eye moves, without a trace,
    /// until its recheck.
    #[test]
    fn a_visible_answer_holds_as_the_eye_moves() {
        let world = slab(10);
        let mut culler = EntityCuller::default();
        let (lo, hi) = zombie_at(3.5, 15.0, 1.5);
        let eye = DVec3::new(0.5, 30.0, 0.5);
        culler.begin_frame(eye);
        let mut budget = frame_budget();
        assert!(!culler.hidden(1, lo, hi, eye, &mut budget, &world));
        let traced_ms = culler.now_ms;
        let eye = DVec3::new(1.5, 30.0, 0.5);
        culler.begin_frame(eye);
        // Still within the recheck, however slow the test runs.
        culler.now_ms = traced_ms;
        let mut budget = frame_budget();
        assert!(!culler.hidden(1, lo, hi, eye, &mut budget, &world));
        assert_eq!(budget, frame_budget());
    }

    #[test]
    fn when_an_answer_holds() {
        let at = |hidden| Cached {
            hidden,
            at_ms: 1000,
            cell: [1, 2, 3],
            eye_cell: [0, 30, 0],
        };
        let (cell, eye) = ([1, 2, 3], [0, 30, 0]);
        let fresh = 1000 + RECHECK_MS - 1;
        let stale = 1000 + RECHECK_MS;
        for hidden in [false, true] {
            assert!(at(hidden).holds(cell, eye, fresh, false));
            assert!(!at(hidden).holds(cell, eye, stale, false));
            // Over budget, an unmoved answer waits another frame.
            assert!(at(hidden).holds(cell, eye, stale, true));
        }
        // Moved: hidden is traced again (or drawn over budget); visible
        // stands.
        for (cell, eye) in [([1, 3, 3], eye), (cell, [0, 31, 0])] {
            assert!(!at(true).holds(cell, eye, fresh, false));
            assert!(!at(true).holds(cell, eye, fresh, true));
            assert!(at(false).holds(cell, eye, fresh, false));
            assert!(!at(false).holds(cell, eye, stale, false));
        }
        // The clock wrapping round doesn't make an answer fresh for ever.
        let wrapped = Cached {
            at_ms: u32::MAX - 10,
            ..at(false)
        };
        assert!(wrapped.holds(cell, eye, 5, false));
        assert!(!wrapped.holds(cell, eye, RECHECK_MS, false));
    }

    #[test]
    fn over_budget_unknowns_draw() {
        let world = slab(10);
        let mut culler = EntityCuller::default();
        let eye = DVec3::new(0.5, 30.0, 0.5);
        culler.begin_frame(eye);
        let mut budget = 0;
        let (lo, hi) = zombie_at(3.5, 2.0, 1.5);
        assert!(!culler.hidden(1, lo, hi, eye, &mut budget, &world));
    }
}
