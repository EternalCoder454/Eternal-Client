//! Which loaded columns need (re)meshing, and the mesh jobs that asks the
//! workers for.

use eternal_world::chunk::{ChunkRing, MIN_RING_SIDE};
use eternal_world::position::ChunkPos;

use super::mesher::MeshRequest;

/// One column's mesh scheduling state. A slot whose `pos` isn't the column
/// asked about, or whose `generation` is 0, holds nothing for it.
#[derive(Clone, Copy, Default)]
struct ColumnMeta {
    pos: ChunkPos,
    /// The generation this load of `pos` started at; a mesh from any other
    /// load is stale.
    incarnation: u64,
    /// Bumped by every change that needs a remesh.
    generation: u64,
    dirty_sections: u32,
    /// The subset of `dirty_sections` only edits made dirty, which mesh as
    /// recompiles.
    edited_sections: u32,
    /// The LOD the column was last scheduled at.
    lod: Option<u32>,
    /// The sections a mesh has come back for since the column loaded.
    compiled_sections: u32,
}

impl ColumnMeta {
    fn holds(&self, pos: ChunkPos) -> bool {
        self.generation != 0 && self.pos == pos
    }

    /// The dirty sections that may mesh now. Vanilla `LevelExtractor.extract`
    /// leaves a section's first compile until its neighbour columns are
    /// loaded and lit (`SectionUpdateTracker.hasAllNeighbors`), so nothing
    /// meshes against a missing neighbour and again when it arrives; sections
    /// compiled before recompile either way.
    fn schedulable(&self, has_all_neighbors: impl FnOnce() -> bool) -> u32 {
        let dirty = self.dirty_sections;
        if dirty & !self.compiled_sections != 0 && !has_all_neighbors() {
            dirty & self.compiled_sections
        } else {
            dirty
        }
    }
}

/// Every loaded column's mesh scheduling state. A column needs (re)meshing
/// while it has dirty sections its newest generation hasn't been taken for,
/// regardless of visibility, so an edit to a hidden column is never lost.
pub struct MeshColumns {
    meta: ChunkRing<ColumnMeta>,
    /// Source of the globally unique, nonzero generations in `meta`.
    next_generation: u64,
    /// Something changed what the workers should be doing since the last
    /// [`Self::requests`].
    changed: bool,
    /// Camera 8-block bucket the last requests were ordered from.
    camera: (i32, i32),
    /// Eternal: what the columns' LOD was last checked against (see
    /// [`Self::idle`]).
    lod_key: Option<(ChunkPos, u32)>,
}

impl Default for MeshColumns {
    fn default() -> Self {
        Self::new(MIN_RING_SIDE)
    }
}

impl MeshColumns {
    /// Columns of a chunk store whose `ring_side` is `ring_side`.
    pub fn new(ring_side: i32) -> Self {
        Self {
            meta: ChunkRing::new(ring_side, ColumnMeta::default),
            next_generation: 0,
            changed: true,
            camera: (i32::MIN, i32::MIN),
            lod_key: None,
        }
    }

    /// The side of the chunk store grid the columns are kept for.
    pub fn ring_side(&self) -> i32 {
        self.meta.side()
    }

    /// Eternal: follows the chunk store's grid to `ring_side`, keeping the
    /// columns it still holds (`held`), and asks for the work again, since
    /// a resize also drops the workers' queue.
    pub fn resize(&mut self, ring_side: i32, held: impl Fn(ChunkPos) -> bool) {
        if self.meta.side() != ring_side {
            self.meta.resize(ring_side, ColumnMeta::default, |meta| {
                (meta.generation != 0 && held(meta.pos)).then_some(meta.pos)
            });
        }
        self.changed = true;
    }

    /// Eternal: whether [`Self::requests`] would find nothing to do, so the
    /// caller needn't gather every loaded column for it each frame: the
    /// LOD's inputs `key` (the player's chunk and the detail setting) are
    /// as last time, nothing was marked and the camera kept its bucket.
    pub fn idle(&mut self, key: (ChunkPos, u32), camera: glam::DVec3) -> bool {
        let same_lod = self.lod_key.replace(key) == Some(key);
        let bucket = (
            (camera.x / 8.0).floor() as i32,
            (camera.z / 8.0).floor() as i32,
        );
        same_lod && !self.changed && bucket == self.camera
    }

    fn next_generation(&mut self) -> u64 {
        self.next_generation += 1;
        self.next_generation
    }

    fn get(&self, pos: ChunkPos) -> Option<&ColumnMeta> {
        Some(self.meta.get(pos)).filter(|meta| meta.holds(pos))
    }

    /// The first of `loaded` not meshed yet, or with sections waiting to
    /// mesh again. Sections held back for their neighbours
    /// ([`ColumnMeta::schedulable`]) aren't waiting on a mesh.
    #[cfg(feature = "test-harness")]
    pub fn first_unmeshed(
        &self,
        loaded: impl IntoIterator<Item = ChunkPos>,
        has_all_neighbors: impl Fn(ChunkPos) -> bool,
    ) -> Option<ChunkPos> {
        loaded.into_iter().find(|&pos| {
            self.get(pos)
                .is_none_or(|meta| meta.schedulable(|| has_all_neighbors(pos)) != 0)
        })
    }

    /// Whether a player's edit to `sections` of `pos` may mesh at once: the
    /// same gate as [`ColumnMeta::schedulable`], which vanilla applies to
    /// edits too.
    pub fn may_mesh_edit_now(
        &self,
        pos: ChunkPos,
        sections: u32,
        has_all_neighbors: impl FnOnce() -> bool,
    ) -> bool {
        let compiled = self.get(pos).map_or(0, |meta| meta.compiled_sections);
        sections & !compiled == 0 || has_all_neighbors()
    }

    /// Which load of `pos` the columns are tracking, if any.
    pub fn incarnation(&self, pos: ChunkPos) -> Option<u64> {
        self.get(pos).map(|meta| meta.incarnation)
    }

    /// Forgets every column, for a new level. Generations keep rising, so
    /// none is ever mistaken for one a worker already took.
    pub fn reset(&mut self) {
        *self = Self {
            next_generation: self.next_generation,
            ..Self::new(self.ring_side())
        };
    }

    /// Marks `sections` of `pos` for remeshing under a fresh generation, as
    /// edits (recompiles) or as new content.
    pub fn mark(&mut self, pos: ChunkPos, sections: u32, edit: bool) {
        let generation = self.next_generation();
        let meta = self.meta.get_mut(pos);
        if !meta.holds(pos) {
            *meta = ColumnMeta {
                pos,
                incarnation: generation,
                ..ColumnMeta::default()
            };
        }
        meta.generation = generation;
        meta.dirty_sections |= sections;
        if edit {
            meta.edited_sections |= sections;
        } else {
            meta.edited_sections &= !sections;
        }
        self.changed = true;
    }

    /// Marks `sections` of `pos` again if the columns still track it, as
    /// new content.
    pub fn remark(&mut self, pos: ChunkPos, sections: u32) {
        if self.get(pos).is_some() {
            self.mark(pos, sections, false);
        }
    }

    /// Forgets `pos` when it unloads, returning a generation newer than
    /// anything queued for it, to retire that work with.
    pub fn forget(&mut self, pos: ChunkPos) -> Option<u64> {
        self.get(pos)?;
        let retired = self.next_generation();
        *self.meta.get_mut(pos) = ColumnMeta::default();
        Some(retired)
    }

    /// Adopts a finished mesh of `sections`: they stop being dirty unless the
    /// column has been marked again since `generation` was asked for.
    pub fn meshed(&mut self, pos: ChunkPos, generation: u64, sections: u32) {
        let meta = self.meta.get_mut(pos);
        if !meta.holds(pos) {
            return;
        }
        meta.compiled_sections |= sections;
        if meta.generation == generation {
            meta.dirty_sections &= !sections;
            meta.edited_sections &= meta.dirty_sections;
        }
    }

    /// The jobs the workers should have now, or `None` when nothing changed
    /// since the last call and the camera stayed in its 8-block bucket.
    /// Columns whose LOD (`lod`) moved since they were scheduled remesh
    /// whole (`full`); columns whose newest generation a worker already took
    /// (`claimed`) are left to it; sections never meshed wait for
    /// `has_all_neighbors` ([`ColumnMeta::schedulable`]).
    pub fn requests(
        &mut self,
        loaded: &[ChunkPos],
        camera: glam::DVec3,
        full: u32,
        lod: impl Fn(ChunkPos) -> u32,
        claimed: impl Fn(ChunkPos) -> u64,
        has_all_neighbors: impl Fn(ChunkPos) -> bool,
    ) -> Option<Vec<MeshRequest>> {
        for &pos in loaded {
            if self
                .get(pos)
                .is_some_and(|meta| meta.lod.is_some_and(|scheduled| scheduled != lod(pos)))
            {
                self.mark(pos, full, false);
            }
        }

        let bucket = (
            (camera.x / 8.0).floor() as i32,
            (camera.z / 8.0).floor() as i32,
        );
        if !self.changed && bucket == self.camera {
            return None;
        }
        self.changed = false;
        self.camera = bucket;

        let mut requests = Vec::new();
        for &pos in loaded {
            let meta = self.meta.get_mut(pos);
            // Eternal: the claim, which takes the workers' lock, read only
            // for the few columns with work: most of a scan's are clean.
            if !meta.holds(pos) || meta.dirty_sections == 0 || claimed(pos) >= meta.generation {
                continue;
            }
            let dirty = meta.schedulable(|| has_all_neighbors(pos));
            if dirty == 0 {
                continue;
            }
            let column_lod = lod(pos);
            meta.lod = Some(column_lod);
            // One job per column: a sparse dirty set meshes the clean sections
            // between its first and last dirty one too.
            requests.push(MeshRequest {
                pos,
                lod: column_lod,
                incarnation: meta.incarnation,
                content_gen: meta.generation,
                sections: dirty.trailing_zeros() as i32..32 - dirty.leading_zeros() as i32,
                recompile: meta.edited_sections & dirty == dirty,
            });
        }
        Some(requests)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: u32 = 0xFFFFFF;
    const CAMERA: glam::DVec3 = glam::DVec3::new(8.0, 64.0, 8.0);

    fn requests(columns: &mut MeshColumns, loaded: &[ChunkPos], lod: u32) -> Vec<MeshRequest> {
        columns
            .requests(loaded, CAMERA, FULL, |_| lod, |_| 0, |_| true)
            .unwrap_or_default()
    }

    /// Eternal: the scan is skipped only while nothing it reads moved.
    #[test]
    fn idle_until_the_work_the_lod_or_the_camera_moves() {
        let pos = ChunkPos::new(0, 0);
        let key = (pos, 8);
        let mut columns = MeshColumns::default();
        assert!(!columns.idle(key, CAMERA), "the first frame scans");
        columns.mark(pos, FULL, false);
        assert_eq!(requests(&mut columns, &[pos], 0).len(), 1);
        assert!(columns.idle(key, CAMERA));

        columns.mark(pos, 1, true);
        assert!(!columns.idle(key, CAMERA), "a marked section");
        requests(&mut columns, &[pos], 0);
        assert!(columns.idle(key, CAMERA));

        assert!(
            !columns.idle((ChunkPos::new(1, 0), 8), CAMERA),
            "the player moved chunk"
        );
        requests(&mut columns, &[pos], 0);
        assert!(
            !columns.idle((ChunkPos::new(1, 0), 4), CAMERA),
            "the detail changed"
        );
        requests(&mut columns, &[pos], 0);
        let far = CAMERA + glam::DVec3::X * 16.0;
        assert!(
            !columns.idle((ChunkPos::new(1, 0), 4), far),
            "the camera left its bucket"
        );
    }

    #[test]
    fn a_first_mesh_waits_for_the_neighbours() {
        let pos = ChunkPos::new(0, 0);
        let mut columns = MeshColumns::default();
        let ask = |columns: &mut MeshColumns, neighbours: bool| {
            columns
                .requests(&[pos], CAMERA, FULL, |_| 0, |_| 0, |_| neighbours)
                .unwrap_or_default()
        };
        columns.mark(pos, FULL, false);
        assert!(ask(&mut columns, false).is_empty());
        #[cfg(feature = "test-harness")]
        {
            assert_eq!(columns.first_unmeshed([pos], |_| false), None);
            assert_eq!(columns.first_unmeshed([pos], |_| true), Some(pos));
        }
        // Nor may a player's edit mesh it on the spot.
        assert!(!columns.may_mesh_edit_now(pos, 1 << 5, || false));
        assert!(columns.may_mesh_edit_now(pos, 1 << 5, || true));
        // A neighbour's light marks the column again.
        columns.mark(pos, FULL, false);
        let first = ask(&mut columns, true);
        assert_eq!(first[0].sections, 0..24);
        columns.meshed(pos, first[0].content_gen, FULL);

        // Once meshed, a section recompiles whatever its neighbours.
        assert!(columns.may_mesh_edit_now(pos, 1 << 5, || false));
        columns.mark(pos, 1 << 5, true);
        let edit = ask(&mut columns, false);
        assert_eq!(edit[0].sections, 5..6);
        assert!(edit[0].recompile);
    }

    #[test]
    fn a_marked_column_asks_once_until_marked_again() {
        let pos = ChunkPos::new(0, 0);
        let mut columns = MeshColumns::default();
        columns.mark(pos, FULL, false);
        let first = requests(&mut columns, &[pos], 0);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].sections, 0..24);
        assert!(!first[0].recompile);
        assert!(
            columns
                .requests(&[pos], CAMERA, FULL, |_| 0, |_| 0, |_| true)
                .is_none(),
            "nothing changed and the camera stayed put"
        );
        columns.meshed(pos, first[0].content_gen, FULL);
        columns.mark(pos, 1 << 5, true);
        let edit = requests(&mut columns, &[pos], 0);
        assert_eq!(edit[0].sections, 5..6);
        assert!(edit[0].recompile);
    }

    #[test]
    fn moving_away_remeshes_at_the_new_lod() {
        let pos = ChunkPos::new(10, 0);
        let mut columns = MeshColumns::default();
        columns.mark(pos, FULL, false);
        let near = requests(&mut columns, &[pos], 0);
        columns.meshed(pos, near[0].content_gen, FULL);
        assert!(requests(&mut columns, &[pos], 0).is_empty());
        let far = requests(&mut columns, &[pos], 1);
        assert_eq!(far.len(), 1);
        assert_eq!(far[0].lod, 1);
        assert_eq!(far[0].sections, 0..24);
    }

    #[test]
    fn a_taken_generation_is_left_to_its_worker() {
        let pos = ChunkPos::new(0, 0);
        let mut columns = MeshColumns::default();
        columns.mark(pos, FULL, false);
        let generation = requests(&mut columns, &[pos], 0)[0].content_gen;
        columns.mark(pos, 1, false);
        let newer = columns
            .requests(&[pos], CAMERA, FULL, |_| 0, |_| generation + 1, |_| true)
            .unwrap();
        assert!(newer.is_empty(), "a worker took the newest generation");
    }

    #[test]
    fn a_result_from_before_a_newer_mark_keeps_its_sections_dirty() {
        let pos = ChunkPos::new(0, 0);
        let mut columns = MeshColumns::default();
        columns.mark(pos, FULL, false);
        let old = requests(&mut columns, &[pos], 0)[0].content_gen;
        columns.mark(pos, 1 << 3, true);
        columns.meshed(pos, old, FULL);
        let again = requests(&mut columns, &[pos], 0);
        assert_eq!(again[0].sections, 0..24, "the whole column is still dirty");
        assert!(!again[0].recompile, "it holds new content, not only edits");
    }

    #[test]
    fn a_reloaded_column_is_a_new_incarnation() {
        let pos = ChunkPos::new(0, 0);
        let mut columns = MeshColumns::default();
        columns.mark(pos, FULL, false);
        let first = columns.incarnation(pos).unwrap();
        let retired = columns.forget(pos).unwrap();
        assert_eq!(columns.incarnation(pos), None);
        assert_eq!(columns.forget(pos), None);
        columns.mark(pos, FULL, false);
        let second = columns.incarnation(pos).unwrap();
        assert!(first < retired && retired < second);
    }

    #[test]
    fn generations_keep_rising_across_a_reset() {
        let pos = ChunkPos::new(0, 0);
        let mut columns = MeshColumns::default();
        columns.mark(pos, FULL, false);
        let before = columns.incarnation(pos).unwrap();
        columns.reset();
        assert_eq!(columns.incarnation(pos), None);
        columns.mark(pos, FULL, false);
        assert!(columns.incarnation(pos).unwrap() > before);
    }

    #[test]
    fn a_resize_keeps_the_held_columns_state() {
        let (kept, dropped) = (ChunkPos::new(20, -20), ChunkPos::new(-5, 5));
        let mut columns = MeshColumns::default();
        columns.mark(kept, FULL, false);
        columns.mark(dropped, FULL, false);
        let incarnation = columns.incarnation(kept).unwrap();
        requests(&mut columns, &[kept, dropped], 0);
        columns.resize(MIN_RING_SIDE + 40, |pos| pos == kept);
        assert_eq!(columns.ring_side(), MIN_RING_SIDE + 40);
        assert_eq!(columns.incarnation(kept), Some(incarnation));
        assert_eq!(columns.incarnation(dropped), None);
        assert_eq!(requests(&mut columns, &[kept], 0).len(), 1, "asked again");
        columns.reset();
        assert_eq!(columns.ring_side(), MIN_RING_SIDE + 40);
    }

    #[test]
    fn remarking_ignores_columns_no_longer_tracked() {
        let pos = ChunkPos::new(0, 0);
        let mut columns = MeshColumns::default();
        columns.remark(pos, FULL);
        assert!(requests(&mut columns, &[pos], 0).is_empty());
    }
}
