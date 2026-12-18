use std::collections::{HashMap, HashSet, VecDeque};
use std::mem::offset_of;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eternal_rhi as rhi;
use eternal_rhi::IndirectDrawFeatures;
use eternal_world::position::{BlockPos, ChunkPos};
use glam::DVec3;

use super::mesher::{ChunkAABB, ChunkMeshData, PackedQuad, SectionMesh};
use super::occlusion_graph::ChunkMasks;
use super::tlsf::Tlsf;
use crate::{MAX_FRAMES_IN_FLIGHT, shader, util};

/// Vanilla's default `chunkSectionFadeInTime` (15 twentieths of a second), in
/// milliseconds; the options menu's own default is checked against it.
pub const DEFAULT_CHUNK_FADE_MS: u32 = 750;

/// An arena: 2M vertices, 28 MiB at the 14-byte vertex (vanilla's vertex heap,
/// `UberGpuBuffer`, is 128 MiB). Eternal: the arenas fill one at a time and
/// the last is part empty, so a smaller one wastes less VRAM. Render
/// distance 12 now holds 46-55 MiB of vertices (logs of 2026-12-17), right at
/// the old 56 MiB arena's edge: it went back and forth between one and two
/// arenas (56 and 112 MiB) every few seconds as compaction freed the second
/// and the next column brought it back. At this size it holds two or three
/// (56 or 84 MiB), and each round trip allocates and copies half as much.
const ARENA_SIZE: ArenaSize = ArenaSize::new(2 << 20);
const INDEX_SIZE: u64 = size_of::<u32>() as u64;
/// Discrete GPUs batch a frame's uploads through the staging buffer in one
/// transfer, so it holds several columns to keep sub-flushes rare. Sized for
/// vanilla vertices; a shader pack's larger ones flush sooner.
const STAGING_SIZE: u64 = 12 << 20;
/// Eternal: what a staging buffer shrinks to once uploads stop for
/// [`STAGING_IDLE`], and regrows from (to [`STAGING_SIZE`]) when a batch
/// needs more than half of this.
const STAGING_IDLE_SIZE: u64 = 1 << 20;
const STAGING_IDLE: Duration = Duration::from_secs(8);
/// Without `VK_EXT_memory_budget`, the share of the arenas' memory heaps
/// they may take.
const BUDGET_FRACTION: f64 = 0.25;
/// With it, the least of the budget left for everything else.
const MIN_BUDGET_HEADROOM: u64 = 512 << 20;
/// Compaction starts once the arenas' contents would fit one fewer arena
/// filled this far.
///
/// Eternal: at 0.9 the arenas went back and forth: compaction freed one
/// with a tenth of the room left, the next columns needed it again and a
/// new arena was made, each round allocating and copying an arena's worth
/// mid-play. A quarter of an arena left over keeps the count steady.
const COMPACT_FILL: f64 = 0.75;
/// Eternal: the least time before compaction tries again after backing
/// off. [`BACKOFF_FRAMES`] alone was a fraction of a second at high frame
/// rates.
const BACKOFF_TIME: std::time::Duration = std::time::Duration::from_secs(10);
/// Vertices compaction moves per frame.
const COMPACT_VERTICES_PER_FRAME: u32 = 1 << 18;
/// Past the eviction frontier, starved columns come back only while this
/// fraction of an arena (as `1 / n`) stays free after them.
const FRONTIER_SLACK: u64 = 16;
/// Frames before compaction, or adding an arena, tries again after it
/// failed or finished.
const BACKOFF_FRAMES: u64 = 600;
/// Frames between checks, while columns are starved, for a budget that grew.
const BUDGET_RECHECK_FRAMES: u64 = 60;
/// Draws the meta and indirect buffers start with room for. Growing them
/// waits the GPU out, so start generously.
const INITIAL_META: usize = 16384;
/// Arenas the draw count buffers have room for: far more than any budget
/// allows.
const MAX_ARENAS: usize = 256;

/// One arena's vertex and index heap lengths.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ArenaSize {
    vertices: u32,
    indices: u32,
}

impl ArenaSize {
    /// Room for `vertices`. Eternal: and no indices, which come from the
    /// shared [`super::quad_indices`] buffer; the index heap stays, empty,
    /// so every slice still pairs a vertex and an (empty) index range.
    const fn new(vertices: u32) -> Self {
        Self {
            vertices,
            indices: 0,
        }
    }

    /// Room for `vertices` and six indices per four-vertex quad, as arenas
    /// held before the shared quad indices: the allocator tests still drive
    /// both heaps.
    #[cfg(test)]
    const fn with_indices(vertices: u32) -> Self {
        Self {
            vertices,
            indices: vertices / 2 * 3,
        }
    }

    /// Both heaps in bytes.
    fn bytes(self) -> u64 {
        u64::from(self.vertices) * VERTEX_SIZE + u64::from(self.indices) * INDEX_SIZE
    }
}

/// The cull pass's bindings: meta, frustum, then indirect draws and a count
/// per [`Layer`], and the columns' visibility masks.
const CULL_BINDINGS: &[rhi::BindGroupLayoutEntry] = &[
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
    rhi::BindGroupLayoutEntry::uniform(rhi::ShaderStages::COMPUTE),
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
    // Eternal: the water's far-to-near order (`water_order.comp`).
    rhi::BindGroupLayoutEntry::storage(rhi::ShaderStages::COMPUTE),
];
/// Eternal: the water order buffer's words ahead of its slots: a start and
/// length per run, then the run count. Runs share the translucent count
/// buffer's per-arena draw counts, so there are as many at most.
const ORDER_HEADER_WORDS: usize = 2 * MAX_ARENAS + 1;

/// Eternal: how often at most the water's back-to-front order is made
/// afresh; changes in between are patched in (`ChunkLists::water_patch`).
const WATER_REORDER_EVERY: Duration = Duration::from_millis(50);
/// A draw count per arena, then an index count per arena.
/// Per layer: the draws per arena, the indices per arena, then (opaque
/// layers) the far draws per arena (`cull.comp`'s `split_distance`).
const COUNTS_SIZE: u64 = (3 * MAX_ARENAS * size_of::<u32>()) as u64;
const FRUSTUM_SIZE: u64 = size_of::<FrustumData>() as u64;
/// Column slots the visibility masks start with room for.
const INITIAL_COLUMNS: usize = 1 << 14;
/// The least meta slots an arena's segment holds; segments grow by doubling
/// so a section landing in one rarely moves the rest.
const MIN_SEGMENT: u32 = 64;
/// Staging buffers in flight: one per frame that may still read one, and one
/// written while they do.
const STAGING_SLOTS: usize = MAX_FRAMES_IN_FLIGHT + 1;
/// The longest gap between frames [`upload_budget`] counts, so a hitch
/// doesn't buy the next frame's batch a long one of its own.
const MAX_UPLOAD_GAP: Duration = Duration::from_millis(100);

/// How long a batch may keep flushing and refilling a full staging buffer: a
/// quarter of the time `since_last` frame. Vanilla's
/// (`SectionRenderDispatcher`, 49 MiB a frame) takes whatever a frame has; this
/// one is a fraction of it, and filled once a frame it ties the terrain loaded
/// a second to the frame rate. At a high rate the budget is too short to flush
/// in, and the rest waits a frame.
fn upload_budget(since_last: Duration) -> Duration {
    const UPLOAD_SHARE: u32 = 4;
    since_last.min(MAX_UPLOAD_GAP) / UPLOAD_SHARE
}

/// Vanilla `LevelRenderer.compileSections`' `isNearby` distance, squared.
const NEARBY_DIST_SQ: f32 = 768.0;
/// A camera move this far, squared, re-sorts the draw lists front to back.
const SORT_RECAM_SQ: f64 = 64.0;

/// A render layer of the terrain: the index ranges the cull splits each
/// section's draw into, each drawn by its own pipeline.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// Opaque, no discard; first, so early-Z rejects what it hides.
    Solid,
    /// Alpha-tested.
    Cutout,
    /// Translucent, blended after everything opaque.
    Translucent,
}

/// Whether a column's center is within the always-near X/Z radius of the eye
/// (vanilla `isNearby`), rebased in f64 for precision at extreme coordinates.
/// Also gates mesh-scheduling tiers (`in_game::apply_visibility`).
pub fn column_is_near(pos: ChunkPos, eye: DVec3) -> bool {
    column_dist_sq(pos, eye) < NEARBY_DIST_SQ as f64
}

/// Bit for one section index, 0 outside a column's 32 addressable sections (a
/// camera outside build height resolves to such an index).
pub fn section_bit(si: i32) -> u32 {
    if (0..32).contains(&si) { 1u32 << si } else { 0 }
}

/// A section's `uploaded_ms` as it uploads at `now_ms`: 0 (no fade) when
/// `shown`, else from its first upload without geometry, if it had one.
fn fade_from(shown: bool, bare_ms: Option<u32>, now_ms: u32) -> u32 {
    if shown { 0 } else { bare_ms.unwrap_or(now_ms) }
}

/// Whether a section uploaded at `uploaded_ms` has faded in to vanilla's 0.3
/// (`LevelExtractor.CHUNK_VISIBILITY_THRESHOLD`) by `now_ms`, over `fade_ms`.
fn block_entities_faded_in(uploaded_ms: u32, now_ms: u32, fade_ms: u32) -> bool {
    uploaded_ms == 0 || now_ms.saturating_sub(uploaded_ms) * 10 >= fade_ms * 3
}

/// The column `eye` is in.
fn eye_column(eye: DVec3) -> ChunkPos {
    ChunkPos::containing(BlockPos::containing(eye))
}

/// How far the farthest of `columns` is from `eye`, squared.
fn farthest_from(columns: impl Iterator<Item = ChunkPos>, eye: Option<DVec3>) -> f64 {
    columns
        .map(|pos| eye_dist_sq(pos, eye))
        .fold(f64::NEG_INFINITY, f64::max)
}

/// [`column_dist_sq`], or 0 before there's an eye.
fn eye_dist_sq(pos: ChunkPos, eye: Option<DVec3>) -> f64 {
    eye.map_or(0.0, |eye| column_dist_sq(pos, eye))
}

/// The squared X/Z distance from `eye` to a column's center.
fn column_dist_sq(pos: ChunkPos, eye: DVec3) -> f64 {
    let dx = pos.x as f64 * 16.0 + 8.0 - eye.x;
    let dz = pos.z as f64 * 16.0 + 8.0 - eye.z;
    dx * dx + dz * dz
}

/// A section's entry in the draw lists (`cull.comp`'s `ChunkMeta`): what the
/// cull needs to test and draw it. The cull writes `visibility` each frame;
/// compaction rewrites where the geometry sits.
#[repr(C)]
#[derive(Copy, Clone, PartialEq, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ChunkMeta {
    /// Section-local vertex bounds; the cull shader rebases them via `origin`.
    aabb_min: [f32; 3],
    /// The section's arena: its draw count, and where its draws start.
    arena: u32,
    aabb_max: [f32; 3],
    index_count: u32,
    first_index: u32,
    vertex_offset: i32,
    /// The fade-in factor, read per instance by the vertex stage.
    visibility: u32,
    /// Leading indices belonging to the solid (no-discard) pass; the rest
    /// are cutout.
    solid_index_count: u32,
    /// Absolute section origin as integers (vanilla `ChunkPosition`), bound
    /// as a per-instance vertex attribute; the vertex shader subtracts the
    /// camera block position in integer math, so no large f32 is ever
    /// formed.
    origin: [i32; 3],
    /// Water indices, right after the opaque ones in the same slice.
    translucent_index_count: u32,
    /// The column's slot in the visibility masks and the section's bit.
    column: u32,
    section: u32,
    /// Milliseconds since the store was made at the upload, for the fade; 0
    /// for none.
    uploaded_ms: u32,
    _pad: u32,
    /// Eternal: quads per facing, solid then cutout, two to a word (see
    /// [`super::face_groups`]).
    face_quads: [u32; 6],
    _pad2: [u32; 2],
}

impl ChunkMeta {
    /// An instance entry for a draw outside the chunk arenas: just the
    /// origin, fully faded in.
    pub fn instance(origin: [i32; 3]) -> Self {
        Self {
            origin,
            visibility: 1.0f32.to_bits(),
            ..bytemuck::Zeroable::zeroed()
        }
    }

    /// The squared distance from `eye` to the section's center, as the
    /// front-to-back sort orders by; the origin is rebased in f64 for
    /// precision at extreme coordinates.
    ///
    /// Eternal: the section's own center, not its geometry's, as vanilla
    /// sorts sections: the translucent pass draws in this order reversed,
    /// and two neighbours only come out on the right sides of the face they
    /// share when both centers sit the same way in their cubes (an iceberg
    /// raising one section's box flipped them, leaving seams in the sea).
    fn center_dist_sq(&self, eye: DVec3) -> f64 {
        (origin_dvec(self.origin) + DVec3::splat(8.0) - eye).length_squared()
    }
}

/// A terrain vertex's share of its quad's [`PackedQuad`] (14 bytes): arenas
/// are allocated in vertices, four a quad, and the vertex shaders read the
/// quads as storage.
const VERTEX_SIZE: u64 = (size_of::<PackedQuad>() / 4) as u64;

/// A new id for a buffer of terrain quads (an arena or a moving-block
/// buffer), by which the terrain pipelines cache its storage binding.
pub fn next_vertex_buffer_id() -> u64 {
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Vertex input for the chunk pipelines, vanilla's and a shader pack's:
/// buffer 0 is the arena (bound, but read as storage: it has no attributes),
/// buffer 1 is the meta buffer read per-instance (origin + fade), indexed by
/// the `first_instance` the cull shader writes.
pub const CHUNK_VERTEX_BUFFERS: [rhi::VertexBufferLayout<'static>; 2] =
    chunk_vertex_buffers(VERTEX_SIZE as usize, &[]);

const fn chunk_vertex_buffers(
    stride: usize,
    attributes: &'static [rhi::VertexAttribute],
) -> [rhi::VertexBufferLayout<'static>; 2] {
    [
        rhi::VertexBufferLayout {
            stride: stride as u32,
            step_mode: rhi::VertexStepMode::Vertex,
            attributes,
        },
        rhi::VertexBufferLayout {
            stride: size_of::<ChunkMeta>() as u32,
            step_mode: rhi::VertexStepMode::Instance,
            attributes: &[
                rhi::VertexAttribute {
                    location: 5,
                    format: rhi::VertexFormat::Sint32x3,
                    offset: offset_of!(ChunkMeta, origin) as u32,
                },
                rhi::VertexAttribute {
                    location: 6,
                    format: rhi::VertexFormat::Float32,
                    offset: offset_of!(ChunkMeta, visibility) as u32,
                },
            ],
        },
    ]
}

/// `VkDrawIndexedIndirectCommand`.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct DrawCommand {
    pub index_count: u32,
    pub instance_count: u32,
    pub first_index: u32,
    pub vertex_offset: i32,
    pub first_instance: u32,
}

/// An integer section origin widened for f64 math.
fn origin_dvec(origin: [i32; 3]) -> DVec3 {
    DVec3::new(origin[0] as f64, origin[1] as f64, origin[2] as f64)
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct FrustumData {
    planes: [[f32; 4]; 6],
    /// Meta slots to walk: every segment, headroom included.
    chunk_count: u32,
    /// Camera block position (the render anchor as integers); the cull
    /// subtracts it from the absolute integer section origins.
    cam_block: [i32; 3],
    /// Eye position relative to `cam_block` (small, full precision).
    frac: [f32; 3],
    /// Milliseconds since the store was made, for the fade.
    now_ms: u32,
    /// Whether the columns' occlusion masks apply.
    use_visibility: u32,
    /// How long a section fades in.
    fade_ms: u32,
    /// Eternal: above 0, sections wholly farther than this from the eye on
    /// an axis are culled (a shader pack's `shadowDistanceRenderMul`).
    box_extent: f32,
    /// Eternal: how many of `view_planes` a shadow view culls by; 0 for
    /// none.
    view_plane_count: u32,
    /// Per arena, where its segment starts and how many sections it holds,
    /// four to a row as std140 lays `uint` arrays out.
    arena_base: [[u32; 4]; MAX_ARENAS / 4],
    arena_len: [[u32; 4]; MAX_ARENAS / 4],
    /// Eternal: a shadow view's direction towards the light, xyz, with w 1
    /// when the opaque layer may skip the faces turned from it.
    light: [f32; 4],
    /// Eternal: a shadow view's camera frustum: a section wholly outside a
    /// plane whose inside faces the light can't shade anything in view.
    view_planes: [[f32; 4]; 16],
    /// Eternal: above 0, opaque sections reaching this far from the eye go
    /// to the far half of their draws ([`Band::Far`]).
    split_distance: f32,
    /// Eternal: where that half starts, in draw commands.
    far_offset: u32,
    _pad: [u32; 2],
}

/// Eternal: which of an opaque layer's sections a draw takes: a shader
/// pack's fade into distant terrain discards fragments near the edge of the
/// render distance, which its early-depth copy can't (`shaderpack::early_z`),
/// so those sections draw apart ([`ChunkBufferStore::set_split_distance`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Band {
    All,
    Near,
    Far,
}

/// Eternal: the most runs one section's opaque layer draws in once the
/// faces turned away are skipped (`cull.comp`): three groups hidden at most,
/// one per axis, split seven groups into four runs.
const FACE_RUNS: usize = 4;

// The sizes `cull.comp` lays these out at.
const _: () = assert!(size_of::<ChunkMeta>() == 112);
// Eternal: plus the band split, padded to std140's 16 bytes.
const _: () = assert!(size_of::<FrustumData>() == 2208 + 256 + 16);

/// The columns with uploaded sections, each in a slot the visibility masks
/// and the metas refer to it by.
#[derive(Default)]
pub struct Columns {
    slots: Vec<Option<Column>>,
    free: Vec<u32>,
    /// Eternal: quick-hashed; block entities look their column up here
    /// every frame.
    by_pos: eternal_world::light::fast_hash::Map<ChunkPos, u32>,
    /// Sections over every column.
    sections: usize,
}

pub struct Column {
    pos: ChunkPos,
    sections: Vec<SectionAlloc>,
    /// What the sections take, summed.
    vertices: u64,
    indices: u64,
}

impl Column {
    /// What the column takes, for eviction to weigh; the largest single
    /// slice doesn't matter there, so it's left at 0.
    fn need(&self) -> Need {
        Need {
            vertices: self.vertices,
            indices: self.indices,
            ..Need::default()
        }
    }
}

impl Columns {
    fn get(&self, pos: &ChunkPos) -> Option<&Column> {
        self.by_pos.get(pos).map(|&slot| self.by_slot(slot))
    }

    fn slot(&self, pos: &ChunkPos) -> Option<u32> {
        self.by_pos.get(pos).copied()
    }

    fn by_slot(&self, slot: u32) -> &Column {
        self.slots[slot as usize]
            .as_ref()
            .expect("a column slot in use")
    }

    fn by_slot_mut(&mut self, slot: u32) -> &mut Column {
        self.slots[slot as usize]
            .as_mut()
            .expect("a column slot in use")
    }

    /// `pos`'s slot, taking one if it has none.
    fn slot_or_insert(&mut self, pos: ChunkPos) -> u32 {
        if let Some(&slot) = self.by_pos.get(&pos) {
            return slot;
        }
        let column = Column {
            pos,
            sections: Vec::new(),
            vertices: 0,
            indices: 0,
        };
        let slot = match self.free.pop() {
            Some(slot) => {
                self.slots[slot as usize] = Some(column);
                slot
            }
            None => {
                self.slots.push(Some(column));
                self.slots.len() as u32 - 1
            }
        };
        self.by_pos.insert(pos, slot);
        slot
    }

    fn remove(&mut self, pos: &ChunkPos) -> Option<Column> {
        let slot = self.by_pos.remove(pos)?;
        let column = self.slots[slot as usize].take()?;
        self.free.push(slot);
        self.sections -= column.sections.len();
        Some(column)
    }

    /// Adds `section` to `slot`'s column, returning its index there.
    fn push(&mut self, slot: u32, section: SectionAlloc) -> usize {
        self.sections += 1;
        let column = self.by_slot_mut(slot);
        column.vertices += u64::from(section.vtx_len);
        column.indices += u64::from(section.idx_len);
        column.sections.push(section);
        column.sections.len() - 1
    }

    /// Drops `slot`'s sections `keep` rejects, handing each to `dropped`.
    fn retain(
        &mut self,
        slot: u32,
        mut keep: impl FnMut(&SectionAlloc) -> bool,
        mut dropped: impl FnMut(SectionAlloc),
    ) {
        let column = self.by_slot_mut(slot);
        let mut i = 0;
        let mut removed = 0;
        while i < column.sections.len() {
            if keep(&column.sections[i]) {
                i += 1;
                continue;
            }
            let section = column.sections.swap_remove(i);
            column.vertices -= u64::from(section.vtx_len);
            column.indices -= u64::from(section.idx_len);
            removed += 1;
            dropped(section);
        }
        self.sections -= removed;
    }

    fn iter(&self) -> impl Iterator<Item = (u32, &Column)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, column)| Some((slot as u32, column.as_ref()?)))
    }

    fn len(&self) -> usize {
        self.by_pos.len()
    }

    fn is_empty(&self) -> bool {
        self.by_pos.is_empty()
    }

    fn clear(&mut self) {
        self.slots.clear();
        self.free.clear();
        self.by_pos.clear();
        self.sections = 0;
    }
}

/// One arena's run of meta slots in the meta and indirect buffers: its
/// sections' metas, then headroom up to `cap`, so a section arriving or
/// leaving touches only this run.
#[derive(Default)]
struct Segment {
    base: u32,
    cap: u32,
    metas: Vec<ChunkMeta>,
    /// Slots of the run to write to the GPU, over the next `pending` frame
    /// slots; the end may lie past `metas` to clear slots that emptied.
    dirty: Option<(u32, u32)>,
    pending: u32,
}

impl Segment {
    fn mark(&mut self, lo: u32, hi: u32) {
        self.dirty = Some(match self.dirty {
            Some((a, b)) => (a.min(lo), b.max(hi)),
            None => (lo, hi),
        });
        self.pending = MAX_FRAMES_IN_FLIGHT as u32;
    }
}

/// The per-arena draw lists, kept up to date as sections come and go rather
/// than rebuilt, laid out back to back in the meta buffer.
#[derive(Default)]
pub struct Lists {
    columns: Columns,
    segments: Vec<Segment>,
    /// The next segment the front-to-back sort reaches, while one is under
    /// way.
    sort_at: Option<usize>,
    /// Eye position at the last front-to-back sort, if one ran.
    last_sort_cam: Option<DVec3>,
    /// Eternal: sections listed since the last sort began, appended out of
    /// order, and sort steps since the last sort finished. The translucent
    /// pass draws a segment's water in its order, so newcomers are sorted
    /// in once things settle even if the eye stays put.
    listed_since_sort: u32,
    steps_idle: u32,
    /// Eternal: the lists were cleared since the water's order was last made.
    water_dirty: bool,
    /// Eternal: sections with water listed (+1) and dropped (-1) since the
    /// order was last made, by column slot, section, origin and arena;
    /// entries that cancel out are gone. A re-meshed section is dropped and
    /// listed again in the same place: if it comes back to the same arena
    /// the order stands and only its slot moved.
    water_delta: HashMap<(u32, u32, [i32; 3], u16), i32>,
    /// Eternal: only slots of sections with water moved (a sort, or a
    /// dropped section's gap filled): the order stands and
    /// [`Self::water_reslot`] gives it their new slots. A tick's block
    /// updates start a sort of every list, and rebuilding the order for
    /// each list it moved made the slowest frames 1 ms slower.
    water_slots_moved: bool,
    /// Eternal: the order's sections, `(column slot, section index)`, as
    /// [`Self::water_order`] last made it.
    water_keys: Vec<(u32, i32)>,
    /// Eternal: the order's working list, kept between frames.
    water_scratch: Vec<WaterSection>,
    /// Eternal: the order the worker thread is making from
    /// [`Self::water_snapshot`], by id, while one is wanted: an order made
    /// afresh here meanwhile, or the lists cleared, drop it, as it would
    /// only be older.
    water_job: Option<u64>,
    water_jobs: u64,
    /// Eternal: by meta slot, the place in the shown water order of the
    /// section there, or `u32::MAX`; meaningful only while
    /// [`Self::water_at_ok`]. With it a sort or a dropped section records
    /// which places' slots moved ([`Self::water_fixes`]) or whose section
    /// left ([`Self::water_lost`]), so keeping the shown order up to date
    /// touches those few places rather than finding every section with
    /// water in its column: that walk (`water_reslot` after each sort step,
    /// `water_patch` as sections stream in) was most of the slowest frames'
    /// `cull/water_order` flying over the sea.
    water_at: Vec<u32>,
    /// Eternal: [`Self::water_at`] matches the shown order. Cleared when the
    /// slots are laid out anew or the lists cleared; set when the order is
    /// written whole.
    water_at_ok: bool,
    /// Eternal: `(place, slot)`: shown places whose section moved to `slot`
    /// since the order's slots were last written, oldest first.
    water_fixes: Vec<(u32, u32)>,
    /// Eternal: shown places whose section was dropped or lost its water
    /// since; it may be back (re-meshed), at another slot.
    water_lost: Vec<u32>,
    /// Eternal: [`Self::sort_step`]'s working lists, kept between frames.
    sort_keys: Vec<u64>,
    sort_metas: Vec<ChunkMeta>,
    sort_water: Vec<u32>,
}

/// Eternal: sort steps after a sort before sections listed since start
/// another, though the eye hasn't moved.
const SORT_NEWCOMERS_AFTER: u32 = 30;

impl Lists {
    /// Meta slots over every segment, headroom included.
    fn slots(&self) -> u32 {
        self.segments
            .iter()
            .map(|s| s.base + s.cap)
            .max()
            .unwrap_or(0)
    }

    /// Adds `section` to `slot`'s column and lists it, as
    /// [`Self::list_meta`] does.
    fn insert(&mut self, slot: u32, section: SectionAlloc) -> bool {
        let section_index = section.section_index;
        self.columns.push(slot, section);
        self.list_meta(slot, section_index)
    }

    /// Eternal: puts `section` in place of `slot`'s listed section of the
    /// same index, which must be in the same arena, returning the old one.
    /// Dropping a re-meshed section and listing it again moved the list's
    /// last into its gap and appended it out of order: a sort and upload of
    /// the whole list, and the water's order made afresh, a few times a
    /// second wherever something re-meshes. In place its slot stays.
    fn replace(&mut self, slot: u32, mut section: SectionAlloc) -> SectionAlloc {
        let section_index = section.section_index;
        let column = self.columns.by_slot_mut(slot);
        let current = column
            .sections
            .iter_mut()
            .find(|s| s.section_index == section_index)
            .expect("a listed section to replace");
        debug_assert_eq!(current.arena, section.arena);
        section.meta_index = current.meta_index;
        let old = std::mem::replace(current, section);
        column.vertices = column.vertices - u64::from(old.vtx_len) + u64::from(current.vtx_len);
        column.indices = column.indices - u64::from(old.idx_len) + u64::from(current.idx_len);
        let meta = current.meta(slot);
        let (arena, index) = (old.arena, old.meta_index);
        let segment = &mut self.segments[arena as usize];
        let base = segment.base;
        let before = std::mem::replace(&mut segment.metas[index as usize], meta);
        segment.mark(index, index + 1);
        match (
            before.translucent_index_count != 0,
            meta.translucent_index_count != 0,
        ) {
            (true, false) => {
                // Eternal: its place in the shown order goes with its water.
                self.water_left(base + index);
                self.water_change(&before, arena, -1);
            }
            (false, true) => self.water_change(&meta, arena, 1),
            _ => {}
        }
        old
    }

    /// Lists the meta of `slot`'s section `section_index` in its arena's
    /// segment, laying the segments out anew when that is full. Returns
    /// whether they moved.
    fn list_meta(&mut self, slot: u32, section_index: i32) -> bool {
        let sec = self.section_at(slot, section_index);
        let (arena, meta) = (sec.arena as usize, sec.meta(slot));
        if self.segments.len() <= arena {
            self.segments.resize_with(arena + 1, Segment::default);
        }
        let at = self.segments[arena].metas.len() as u32;
        self.listed_since_sort += 1;
        if meta.translucent_index_count != 0 {
            self.water_change(&meta, arena as u16, 1); // Eternal:
        }
        self.section_at(slot, section_index).meta_index = at;
        let segment = &mut self.segments[arena];
        segment.metas.push(meta);
        if at < segment.cap {
            segment.mark(at, at + 1);
            return false;
        }
        self.relayout();
        true
    }

    /// Drops the meta at `index` of `arena`'s list, moving its last into the
    /// gap.
    fn remove(&mut self, arena: u16, index: u32) {
        let segment = &mut self.segments[arena as usize];
        let last = segment.metas.len() as u32 - 1;
        // Eternal: a water slot going changes the order; one moving into the
        // gap changes only its slot.
        let gone = segment.metas[index as usize];
        let base = segment.base;
        self.water_slots_moved |=
            index < last && segment.metas[last as usize].translucent_index_count != 0;
        // Eternal: a section with water dropped and listed again in the same
        // arena cancels out in `water_delta`, but it comes back at another
        // slot: the order's slots need refreshing even when none moved.
        self.water_slots_moved |= gone.translucent_index_count != 0;
        self.water_left(base + index);
        if index < last {
            self.water_move(base + last, base + index);
        }
        let segment = &mut self.segments[arena as usize];
        segment.metas.swap_remove(index as usize);
        if gone.translucent_index_count != 0 {
            self.water_change(&gone, arena, -1);
        }
        let segment = &mut self.segments[arena as usize];
        segment.mark(index, last + 1);
        if index < last {
            let moved = segment.metas[index as usize];
            self.section_mut(&moved).meta_index = index;
        }
    }

    /// The section `meta` stands for.
    fn section_mut(&mut self, meta: &ChunkMeta) -> &mut SectionAlloc {
        self.section_at(meta.column, meta.section as i32)
    }

    /// `slot`'s section `section_index`.
    fn section_at(&mut self, slot: u32, section_index: i32) -> &mut SectionAlloc {
        self.columns
            .by_slot_mut(slot)
            .sections
            .iter_mut()
            .find(|s| s.section_index == section_index)
            .expect("a column's section")
    }

    /// Drops `slot`'s sections `keep` rejects from their lists and the
    /// column, returning them.
    fn remove_sections(
        &mut self,
        slot: u32,
        keep: impl Fn(&SectionAlloc) -> bool,
    ) -> Vec<SectionAlloc> {
        let to_drop: Vec<i32> = self
            .columns
            .by_slot(slot)
            .sections
            .iter()
            .filter(|s| !keep(s))
            .map(|s| s.section_index)
            .collect();
        for si in to_drop {
            let (arena, index) = {
                let sec = self.section_at(slot, si);
                (sec.arena, sec.meta_index)
            };
            self.remove(arena, index);
        }
        let mut dropped = Vec::new();
        self.columns
            .retain(slot, keep, |section| dropped.push(section));
        dropped
    }

    /// Takes `slot`'s section `section_index` out of its list, lets `update`
    /// change where its geometry lives, and lists it again. Returns whether
    /// the segments moved.
    fn move_section(
        &mut self,
        slot: u32,
        section_index: i32,
        update: impl FnOnce(&mut SectionAlloc),
    ) -> bool {
        let (arena, index) = {
            let sec = self.section_at(slot, section_index);
            (sec.arena, sec.meta_index)
        };
        self.remove(arena, index);
        update(self.section_at(slot, section_index));
        self.list_meta(slot, section_index)
    }

    /// Eternal: counts a section with water listed or dropped, for
    /// [`Self::water_delta`].
    fn water_change(&mut self, meta: &ChunkMeta, arena: u16, by: i32) {
        let key = (meta.column, meta.section, meta.origin, arena);
        let count = self.water_delta.entry(key).or_insert(0);
        *count += by;
        if *count == 0 {
            self.water_delta.remove(&key);
        }
    }

    /// Eternal: whether the water's order must be made afresh, not just its
    /// slots refreshed.
    fn water_changed(&self) -> bool {
        self.water_dirty || !self.water_delta.is_empty()
    }

    /// Eternal: stops tracking places by slot ([`Self::water_at`]) until the
    /// order is next written whole; the next refresh finds every section in
    /// its column, as it always did.
    fn water_forget(&mut self) {
        self.water_at_ok = false;
        self.water_fixes.clear();
        self.water_lost.clear();
    }

    /// Eternal: indexes the shown order's places by slot after it was
    /// written whole (`words` as `water_order.comp` reads them). While
    /// tracked, every slot still marked holds a section of the new order
    /// (the order holds every listed section with water, and dropped ones
    /// were unmarked), so marking the new places is enough; otherwise every
    /// slot is unmarked first.
    fn water_index(&mut self, words: &[u32]) {
        if !self.water_at_ok {
            self.water_at.clear();
            self.water_at.resize(self.slots() as usize, u32::MAX);
        }
        self.water_fixes.clear();
        self.water_lost.clear();
        self.water_at_ok = true;
        let slots = &words[ORDER_HEADER_WORDS..];
        if slots
            .iter()
            .any(|&slot| slot as usize >= self.water_at.len())
        {
            self.water_forget();
            return;
        }
        for (at, &slot) in slots.iter().enumerate() {
            self.water_at[slot as usize] = at as u32;
        }
    }

    /// Eternal: the section at `slot` is dropped or loses its water: its
    /// place, if it has one, is lost.
    fn water_left(&mut self, slot: u32) {
        if !self.water_at_ok {
            return;
        }
        let Some(&place) = self.water_at.get(slot as usize) else {
            self.water_forget();
            return;
        };
        if place != u32::MAX {
            self.water_lost.push(place);
            self.water_at[slot as usize] = u32::MAX;
            self.water_slots_moved = true;
            self.water_bound();
        }
    }

    /// Eternal: the section at `from` moves to `to`, which is free.
    fn water_move(&mut self, from: u32, to: u32) {
        if !self.water_at_ok {
            return;
        }
        let (from, to) = (from as usize, to as usize);
        if from.max(to) >= self.water_at.len() {
            self.water_forget();
            return;
        }
        let place = std::mem::replace(&mut self.water_at[from], u32::MAX);
        self.water_at[to] = place;
        if place != u32::MAX {
            self.water_fixes.push((place, to as u32));
        }
        self.water_bound();
    }

    /// Eternal: past one fix per place, refreshing every place is no dearer
    /// (and the lists don't grow while nothing draws the terrain).
    fn water_bound(&mut self) {
        if self.water_fixes.len() + self.water_lost.len() > self.water_keys.len() + 64 {
            self.water_forget();
        }
    }

    /// Lays the segments out back to back, each with headroom.
    fn relayout(&mut self) {
        let mut base = 0;
        self.water_slots_moved = true; // Eternal: the slots move
        self.water_forget();
        for segment in &mut self.segments {
            let len = segment.metas.len() as u32;
            segment.base = base;
            segment.cap = len.max(MIN_SEGMENT).next_power_of_two();
            base += segment.cap;
            segment.mark(0, segment.cap);
        }
    }

    /// Starts a front-to-back sort of every list when the eye has moved far
    /// enough since the last, then sorts one list per call until done; one
    /// under way finishes first, so a camera that keeps moving still reaches
    /// every list.
    pub fn sort_step(&mut self, eye: DVec3) {
        let moved = self
            .last_sort_cam
            .is_none_or(|last| (eye - last).length_squared() > SORT_RECAM_SQ);
        if self.sort_at.is_none() {
            self.steps_idle = self.steps_idle.saturating_add(1);
        }
        let newcomers = self.listed_since_sort > 0 && self.steps_idle >= SORT_NEWCOMERS_AFTER;
        if self.sort_at.is_none() && (moved || newcomers) {
            self.last_sort_cam = Some(eye);
            self.sort_at = Some(0);
            self.listed_since_sort = 0;
            self.steps_idle = 0;
        }
        let Some(start) = self.sort_at else {
            return;
        };
        let Some(arena) = (start..self.segments.len()).find(|&i| self.segments[i].metas.len() > 1)
        else {
            self.sort_at = None;
            return;
        };
        self.sort_at = Some(arena + 1);
        let eye = self.last_sort_cam.unwrap_or(eye);
        let mut keys = std::mem::take(&mut self.sort_keys);
        let moved = sort_order(&self.segments[arena].metas, eye, &mut keys);
        if let Some((lo, hi)) = moved {
            self.apply_sort(arena, &keys, lo, hi);
        }
        self.sort_keys = keys;
    }

    /// Eternal: puts `arena`'s metas in the order [`sort_order`] gave,
    /// touching only `lo..hi`, the span that moved: only its sections'
    /// indices change, only it is uploaded again, and the water's order
    /// learns only which of its places moved. Moving the whole segment,
    /// re-finding every section in its column and uploading the whole
    /// segment for each frame slot made the sort steps (and the
    /// `meta_write` and `water_order` after them) most of the slowest
    /// frames flying over new terrain, though most steps move little: a
    /// segment newly sorted from an eye a few blocks away, or one with a
    /// few far newcomers appended, which sort in near its end.
    fn apply_sort(&mut self, arena: usize, keys: &[u64], lo: usize, hi: usize) {
        let from = |k: u64| k as u32 as usize;
        let mut metas = std::mem::take(&mut self.sort_metas);
        metas.clear();
        let segment = &mut self.segments[arena];
        metas.extend(keys[lo..hi].iter().map(|&k| segment.metas[from(k)]));
        segment.metas[lo..hi].copy_from_slice(&metas);
        segment.mark(lo as u32, hi as u32);
        let base = segment.base as usize;
        let mut water_moved = false;
        for (i, (meta, &k)) in (lo..hi).zip(metas.iter().zip(&keys[lo..hi])) {
            if from(k) != i {
                self.section_mut(meta).meta_index = i as u32;
                water_moved |= meta.translucent_index_count != 0;
            }
        }
        self.sort_metas = metas;
        // Eternal: the slots of the segment's water that moved, if any.
        self.water_slots_moved |= water_moved;
        if !water_moved || !self.water_at_ok {
            return;
        }
        if base + hi > self.water_at.len() {
            self.water_forget();
            return;
        }
        // The span is a permutation of itself: read every place before
        // writing any.
        let mut places = std::mem::take(&mut self.sort_water);
        places.clear();
        places.extend(keys[lo..hi].iter().map(|&k| self.water_at[base + from(k)]));
        for (i, (&place, &k)) in (lo..hi).zip(places.iter().zip(&keys[lo..hi])) {
            self.water_at[base + i] = place;
            if place != u32::MAX && from(k) != i {
                self.water_fixes.push((place, (base + i) as u32));
            }
        }
        self.sort_water = places;
        self.water_bound();
    }

    /// Eternal: every section with water, back to front, as runs of one
    /// arena each, `(arena, first, sections)` into the slot list, and the
    /// words `water_order.comp` reads: the runs, their count, the slots.
    ///
    /// Vanilla draws translucent sections farthest first by their centers.
    /// Taken strictly, that order hops between arenas hundreds of times, a
    /// draw call each; but only sections that touch can blend over each
    /// other out of order (ice shows the water right under it, a block or
    /// so behind), so each need only come after its farther neighbours
    /// ([`water_runs`]). Past [`MAX_ARENAS`] runs even so, each arena's water
    /// draws as one run, in order within it.
    fn water_order(
        &mut self,
        eye: DVec3,
        runs_out: &mut Vec<(u16, u32, u32)>,
        words: &mut Vec<u32>,
    ) {
        self.water_dirty = false;
        self.water_slots_moved = false;
        self.water_delta.clear();
        self.water_job = None;
        use eternal_core::slow_frames as sf;
        let t = sf::start();
        let mut water = std::mem::take(&mut self.water_scratch);
        water.clear();
        water.extend(
            self.segments
                .iter()
                .enumerate()
                .flat_map(|(arena, segment)| {
                    segment
                        .metas
                        .iter()
                        .enumerate()
                        .filter(|(_, m)| m.translucent_index_count != 0)
                        .map(move |(i, m)| WaterSection {
                            distance: m.center_dist_sq(eye),
                            arena: arena as u16,
                            slot: segment.base + i as u32,
                            section: m.origin.map(|c| c.div_euclid(16)),
                            key: (m.column, m.section as i32),
                        })
                }),
        );
        sf::add_since("water/collect", t);
        sf::count("water_sections", water.len() as u64);
        let order = water_order_indices(&water);
        let t = sf::start();
        self.water_keys.clear();
        self.water_keys
            .extend(order.iter().map(|&i| water[i as usize].key));
        write_order(
            order.iter().map(|&i| {
                let w = &water[i as usize];
                (w.arena, w.slot)
            }),
            runs_out,
            words,
        );
        self.water_scratch = water;
        // Made from the lists, not the shown order: index it from scratch.
        self.water_forget();
        self.water_index(words);
        sf::add_since("water/words", t);
    }

    /// Eternal: the shown order's sections, for the worker thread to order
    /// afresh from `eye` ([`WaterJob::run`]) while this one keeps drawing
    /// it. Read from the shown order rather than the lists: its slots are
    /// at hand, where the full order walks every list for the few with
    /// water. It must be up to date, patched and its slots refreshed this
    /// frame; `water` is a spare list to fill.
    fn water_snapshot(
        &mut self,
        eye: DVec3,
        runs: &[(u16, u32, u32)],
        words: &[u32],
        mut water: Vec<WaterSection>,
    ) -> WaterJob {
        debug_assert!(!self.water_changed() && !self.water_slots_moved);
        water.clear();
        let slots = &words[ORDER_HEADER_WORDS..];
        for &(arena, first, len) in runs {
            let segment = &self.segments[arena as usize];
            for at in first as usize..(first + len) as usize {
                let slot = slots[at];
                let meta = &segment.metas[(slot - segment.base) as usize];
                water.push(WaterSection {
                    distance: meta.center_dist_sq(eye),
                    arena,
                    slot,
                    section: meta.origin.map(|c| c.div_euclid(16)),
                    key: self.water_keys[at],
                });
            }
        }
        self.water_jobs += 1;
        self.water_job = Some(self.water_jobs);
        WaterJob {
            id: self.water_jobs,
            water,
        }
    }

    /// Eternal: puts the order the worker thread made from
    /// [`Self::water_snapshot`] in place of the shown one, which must be up
    /// to date (patched and its slots refreshed this frame). Sections may
    /// have come and gone since the snapshot, and slots moved; the shown
    /// order already holds every one at its current slot: those patched in
    /// first, then the snapshot's that stayed, in the snapshot's order. So
    /// the two are matched in one walk from the back, by key and place,
    /// without looking each section up in its column: the patched-in ones
    /// stay first, as [`Self::water_patch`] put them, and the rest take the
    /// new order. Returns false, changing nothing, for an
    /// order dropped since.
    fn water_apply(
        &mut self,
        done: &WaterDone,
        runs: &mut Vec<(u16, u32, u32)>,
        words: &mut Vec<u32>,
    ) -> bool {
        if self.water_job != Some(done.id) || self.water_changed() || self.water_slots_moved {
            return false;
        }
        self.water_job = None;
        let shown = self.water_keys.len();
        let mut arena_at: Vec<u16> = Vec::with_capacity(shown);
        for &(arena, _, len) in runs.iter() {
            arena_at.extend(std::iter::repeat_n(arena, len as usize));
        }
        let old_words = std::mem::take(words);
        let slots = &old_words[ORDER_HEADER_WORDS..];
        debug_assert_eq!((arena_at.len(), slots.len()), (shown, shown));
        // Each snapshot section's place in the shown order, if still there.
        // A key alone could be another column's that took a freed slot, so
        // the section's place in the world must match too.
        let mut at = vec![u32::MAX; done.water.len()];
        let mut taken = vec![false; shown];
        let (mut i, mut j) = (done.water.len(), shown);
        while i > 0 && j > 0 {
            let w = &done.water[i - 1];
            if self.water_keys[j - 1] == w.key {
                let segment = &self.segments[arena_at[j - 1] as usize];
                let meta = &segment.metas[(slots[j - 1] - segment.base) as usize];
                if meta.origin.map(|c| c.div_euclid(16)) == w.section {
                    at[i - 1] = (j - 1) as u32;
                    taken[j - 1] = true;
                    j -= 1;
                }
            }
            i -= 1;
        }
        let mut order: Vec<usize> = (0..shown)
            .filter(|&p| !taken[p])
            .chain(
                done.order
                    .iter()
                    .map(|&s| at[s as usize])
                    .filter(|&p| p != u32::MAX)
                    .map(|p| p as usize),
            )
            .collect();
        debug_assert_eq!(order.len(), shown);
        // As in `water_order`: past `MAX_ARENAS` runs, each arena's water as
        // one run, in order within it.
        let run_count = 1 + order
            .windows(2)
            .filter(|p| arena_at[p[0]] != arena_at[p[1]])
            .count();
        if run_count > MAX_ARENAS {
            order.sort_by_key(|&p| arena_at[p]);
        }
        self.water_keys = order.iter().map(|&p| self.water_keys[p]).collect();
        write_order(order.iter().map(|&p| (arena_at[p], slots[p])), runs, words);
        // Eternal: the same sections at the same slots, in new places.
        self.water_index(words);
        true
    }

    /// Eternal: the order [`Self::water_order`] last made, with each
    /// section's current slot; for when only slots moved.
    fn water_reslot(&mut self, words: &mut [u32]) {
        self.water_slots_moved = false;
        if self.water_at_ok {
            self.water_fix(words);
            return;
        }
        for (word, &(column, section_index)) in
            words[ORDER_HEADER_WORDS..].iter_mut().zip(&self.water_keys)
        {
            let section = self
                .columns
                .by_slot(column)
                .sections
                .iter()
                .find(|s| s.section_index == section_index)
                .expect("a listed section with water");
            *word = self.segments[section.arena as usize].base + section.meta_index;
        }
        self.water_index(words);
    }

    /// Eternal: [`Self::water_reslot`] while places are tracked: the moved
    /// places take their new slots, and the lost ones, back at another slot
    /// of the same arena (re-meshed), are found in their columns; the rest
    /// stand. Every lost one must be back: it is when no section with water
    /// was listed or dropped on balance (`!water_changed()`).
    fn water_fix(&mut self, words: &mut [u32]) {
        let slots = &mut words[ORDER_HEADER_WORDS..];
        for &(at, slot) in &self.water_fixes {
            slots[at as usize] = slot;
        }
        self.water_fixes.clear();
        let mut lost = std::mem::take(&mut self.water_lost);
        for &at in &lost {
            let (_, slot) = self.water_slot(self.water_keys[at as usize]);
            slots[at as usize] = slot;
            self.water_at[slot as usize] = at;
        }
        lost.clear();
        self.water_lost = lost;
    }

    /// Eternal: brings the order [`Self::water_order`] last made up to date
    /// without making it afresh, after sections with water were only listed
    /// or dropped: dropped ones leave it, newly listed ones go first, farthest
    /// first (most stream in at the edge, behind everything they touch), and
    /// the rest keep their order with their current slots. A full order costs
    /// about 0.5 ms at 3,000 water sections, and while flying sections come
    /// and go nearly every frame; [`ChunkBufferStore::dispatch_cull`] still
    /// has it made afresh every [`WATER_REORDER_EVERY`], on the water
    /// thread. Returns false, changing nothing, if the lists were cleared or
    /// the order would need more than [`MAX_ARENAS`] runs.
    fn water_patch(
        &mut self,
        eye: DVec3,
        runs_out: &mut Vec<(u16, u32, u32)>,
        words: &mut Vec<u32>,
    ) -> bool {
        if self.water_dirty {
            return false;
        }
        // Net change per section, whatever arena it went to or left: zero for
        // one that moved arena, which keeps its place.
        let mut net: HashMap<(u32, u32, [i32; 3]), i32> = HashMap::new();
        for (&(column, section, origin, _), &by) in &self.water_delta {
            *net.entry((column, section, origin)).or_insert(0) += by;
        }
        let gone: HashSet<(u32, i32)> = net
            .iter()
            .filter(|&(_, &by)| by < 0)
            .map(|(&(column, section, _), _)| (column, section as i32))
            .collect();
        let mut new: Vec<(f64, (u32, i32))> = net
            .iter()
            .filter(|&(_, &by)| by > 0)
            .map(|(&(column, section, _), _)| {
                let key = (column, section as i32);
                (self.water_meta(key).center_dist_sq(eye), key)
            })
            .collect();
        new.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        // Eternal: while places are tracked, a kept section's arena and slot
        // are the shown ones with the moved slots fixed; only the new ones
        // and those that left (gone, or back re-meshed) are found in their
        // columns. Every gone one left, so only those are checked against
        // `gone`.
        let tracked = self.water_at_ok;
        let shown = self.water_keys.len();
        let mut known: Vec<u32> = Vec::new();
        let mut arena_at: Vec<u16> = Vec::new();
        let mut lost = Vec::new();
        if tracked {
            known.extend_from_slice(&words[ORDER_HEADER_WORDS..]);
            for &(at, slot) in &self.water_fixes {
                known[at as usize] = slot;
            }
            arena_at.reserve(shown);
            for &(arena, _, len) in runs_out.iter() {
                arena_at.extend(std::iter::repeat_n(arena, len as usize));
            }
            lost.resize(shown, false);
            for &at in &self.water_lost {
                lost[at as usize] = true;
            }
            debug_assert_eq!((known.len(), arena_at.len()), (shown, shown));
        }
        let mut keys: Vec<(u32, i32)> = Vec::with_capacity(new.len() + shown);
        let mut runs: Vec<(u16, u32, u32)> = Vec::new();
        let mut slots = Vec::with_capacity(new.len() + shown);
        let mut push = |key: (u32, i32), (arena, slot): (u16, u32)| {
            match runs.last_mut() {
                Some((a, _, len)) if *a == arena => *len += 1,
                _ => runs.push((arena, keys.len() as u32, 1)),
            }
            keys.push(key);
            slots.push(slot);
        };
        for &(_, key) in &new {
            push(key, self.water_slot(key));
        }
        for (at, &key) in self.water_keys.iter().enumerate() {
            if tracked && !lost[at] {
                let place = (arena_at[at], known[at]);
                debug_assert!(!gone.contains(&key));
                debug_assert_eq!(place, self.water_slot(key));
                push(key, place);
            } else if !gone.contains(&key) {
                push(key, self.water_slot(key));
            }
        }
        if runs.len() > MAX_ARENAS {
            return false;
        }
        words.clear();
        words.resize(ORDER_HEADER_WORDS, 0);
        for (i, &(_, first, len)) in runs.iter().enumerate() {
            words[2 * i] = first;
            words[2 * i + 1] = len;
        }
        words[2 * MAX_ARENAS] = runs.len() as u32;
        words.extend(slots);
        self.water_keys = keys;
        self.water_delta.clear();
        self.water_slots_moved = false;
        *runs_out = runs;
        self.water_index(words);
        true
    }

    /// Eternal: the arena and slot of a listed section with water.
    fn water_slot(&self, (column, section_index): (u32, i32)) -> (u16, u32) {
        let section = self
            .columns
            .by_slot(column)
            .sections
            .iter()
            .find(|s| s.section_index == section_index)
            .expect("a listed section with water");
        (
            section.arena,
            self.segments[section.arena as usize].base + section.meta_index,
        )
    }

    /// Eternal: the meta of a listed section with water.
    fn water_meta(&self, key: (u32, i32)) -> &ChunkMeta {
        let (arena, slot) = self.water_slot(key);
        let segment = &self.segments[arena as usize];
        &segment.metas[(slot - segment.base) as usize]
    }

    /// Hands the slots marked since to `write`, as `(byte offset, metas)`,
    /// for one frame slot.
    fn write_pending(&mut self, mut write: impl FnMut(usize, &[ChunkMeta])) {
        for segment in &mut self.segments {
            let Some((lo, hi)) = segment.dirty else {
                continue;
            };
            let hi = hi.min(segment.cap);
            // Eternal: the live slots straight from the segment, and zeros
            // only for slots past its end (a shrunk segment), where every
            // dirty range was first copied into a new Vec each frame.
            let len = segment.metas.len() as u32;
            let split = hi.min(len).max(lo);
            if split > lo {
                write(
                    (segment.base + lo) as usize * size_of::<ChunkMeta>(),
                    &segment.metas[lo as usize..split as usize],
                );
            }
            if hi > split {
                let zeros = vec![bytemuck::Zeroable::zeroed(); (hi - split) as usize];
                write(
                    (segment.base + split) as usize * size_of::<ChunkMeta>(),
                    &zeros,
                );
            }
            segment.pending -= 1;
            if segment.pending == 0 {
                segment.dirty = None;
            }
        }
    }

    fn clear(&mut self) {
        self.water_dirty = true; // Eternal: no slot of the order is left
        self.water_job = None;
        self.water_forget();
        self.columns.clear();
        for segment in &mut self.segments {
            segment.metas.clear();
        }
        self.relayout();
        self.sort_at = None;
    }
}

/// One uploaded 16³ section: a self-contained indexed draw plus its tight AABB.
/// `first_index`/`index_count` are the section's index slice and
/// `vertex_offset` its vertex slice base, both in `arena`; `vtx_len` is the
/// slice length, for what the column needs and for compaction.
/// `uploaded_ms` drives the per-section fade so editing one section never
/// re-fades the rest of the column.
pub struct SectionAlloc {
    section_index: i32,
    aabb: ChunkAABB,
    /// Section world origin (`chunk*16`, `min_y + si*16`), used to rebase the
    /// quantized vertices and passed to the GPU via `ChunkMeta.origin`.
    origin: [i32; 3],
    arena: u16,
    first_index: u32,
    /// Opaque index count; water's follow.
    index_count: u32,
    /// Leading indices belonging to the solid (no-discard) pass; the rest are
    /// cutout.
    solid_index_count: u32,
    /// Translucent water indices, stored right after the opaque ones in the
    /// same index allocation and drawn in a separate blended pass.
    translucent_index_count: u32,
    /// Total allocated index slice length (opaque + water), for freeing.
    idx_len: u32,
    vertex_offset: i32,
    vtx_len: u32,
    /// Milliseconds since the store was made at the upload; 0 for no fade.
    uploaded_ms: u32,
    /// Upload epoch this section's geometry came from; an older upload is
    /// rejected. See [`ChunkMeshData::upload_epoch`].
    epoch: u64,
    /// Where its meta sits in its arena's list.
    meta_index: u32,
    /// Eternal: quads per facing, as `ChunkMeta.face_quads`.
    faces: [u32; 6],
}

impl SectionAlloc {
    /// The section with its vertex and index slice lengths.
    fn lens(&self) -> (i32, SliceLens) {
        (self.section_index, (self.vtx_len, self.idx_len))
    }

    fn slice(&self) -> Slice {
        Slice::new(
            self.arena,
            (self.vertex_offset as u32, self.vtx_len),
            (self.first_index, self.idx_len),
        )
    }

    /// The section's draw-list entry, for a column in `slot`.
    fn meta(&self, slot: u32) -> ChunkMeta {
        let [min_x, min_y, min_z, _] = self.aabb.min;
        let [max_x, max_y, max_z, _] = self.aabb.max;
        ChunkMeta {
            aabb_min: [min_x, min_y, min_z],
            arena: u32::from(self.arena),
            aabb_max: [max_x, max_y, max_z],
            index_count: self.index_count,
            // Eternal: a section's quads start the shared quad index buffer,
            // and `vertex_offset` puts them on its vertices.
            first_index: 0,
            vertex_offset: self.vertex_offset,
            visibility: 1.0f32.to_bits(),
            solid_index_count: self.solid_index_count,
            origin: self.origin,
            translucent_index_count: self.translucent_index_count,
            column: slot,
            section: self.section_index as u32,
            uploaded_ms: self.uploaded_ms,
            _pad: 0,
            face_quads: self.faces,
            _pad2: [0; 2],
        }
    }
}

#[cfg(any(test, feature = "cpu-bench"))]
impl Lists {
    /// Lists synthetic `sections` of the column at `pos`, all in `arena`.
    pub fn list(
        &mut self,
        pos: ChunkPos,
        min_y: i32,
        sections: impl IntoIterator<Item = i32>,
        arena: u16,
    ) {
        let slot = self.columns.slot_or_insert(pos);
        for si in sections {
            self.insert(slot, SectionAlloc::synthetic(pos, min_y, si, arena));
        }
    }
}

#[cfg(feature = "cpu-bench")]
impl Lists {
    /// Sets the next sort step at `arena`, keyed to `eye`.
    pub fn sort_from(&mut self, arena: usize, eye: DVec3) {
        self.last_sort_cam = Some(eye);
        self.sort_at = Some(arena);
    }

    /// Drops the column at `pos` from its lists.
    pub fn drop_column(&mut self, pos: ChunkPos) {
        if let Some(slot) = self.columns.slot(&pos) {
            self.remove_sections(slot, |_| false);
            self.columns.remove(&pos);
        }
    }
}

#[cfg(any(test, feature = "cpu-bench"))]
impl SectionAlloc {
    /// A synthetic full-size section `si` of the column at `pos`, in `arena`,
    /// for tests and the CPU bench.
    pub fn synthetic(pos: ChunkPos, min_y: i32, si: i32, arena: u16) -> Self {
        Self {
            section_index: si,
            aabb: ChunkAABB {
                min: [0.0, 0.0, 0.0, 0.0],
                max: [16.0, 16.0, 16.0, 0.0],
            },
            origin: [pos.x * 16, min_y + si * 16, pos.z * 16],
            arena,
            first_index: 0,
            index_count: 6,
            solid_index_count: 6,
            translucent_index_count: 0,
            idx_len: 6,
            vertex_offset: 0,
            vtx_len: 4,
            uploaded_ms: 0,
            epoch: 0,
            meta_index: 0,
            faces: [0; 6],
        }
    }
}

/// A slice of one arena's vertex and index heaps. Freeing goes by offset;
/// the lengths are for the harness's overlap check.
#[derive(Clone, Copy)]
struct Slice {
    arena: u16,
    vertex_offset: u32,
    #[cfg(feature = "test-harness")]
    vertex_len: u32,
    first_index: u32,
    #[cfg(feature = "test-harness")]
    index_len: u32,
}

impl Slice {
    /// A slice of `arena`, its vertices and indices each as (offset, length).
    #[cfg_attr(not(feature = "test-harness"), allow(unused_variables))]
    fn new(
        arena: u16,
        (vertex_offset, vertex_len): (u32, u32),
        (first_index, index_len): (u32, u32),
    ) -> Self {
        Self {
            arena,
            vertex_offset,
            #[cfg(feature = "test-harness")]
            vertex_len,
            first_index,
            #[cfg(feature = "test-harness")]
            index_len,
        }
    }
}

/// A section's vertex and index slice lengths.
type SliceLens = (u32, u32);

/// A copy into arena `.0`, of vertices then indices.
type ArenaCopy = (u16, rhi::BufferCopy, rhi::BufferCopy);

/// Sections an upload batch left without a mesh, per column.
pub struct ChunkUploads {
    /// Starved sections that may fit now, for re-meshing.
    pub remesh: Vec<(ChunkPos, Vec<i32>)>,
    /// Sections that found no room, or were evicted for nearer ones.
    pub starved: Vec<(ChunkPos, Vec<i32>)>,
    /// How many meshes were taken, from the front; the rest didn't fit the
    /// frame's staging room.
    pub taken: usize,
}

/// What a column's sections take: in total, and the largest one's slices.
#[derive(Clone, Copy, Default)]
struct Need {
    vertices: u64,
    indices: u64,
    max_vertices: u32,
    max_indices: u32,
}

impl Need {
    fn add(&mut self, vertices: u32, indices: u32) {
        self.vertices += u64::from(vertices);
        self.indices += u64::from(indices);
        self.max_vertices = self.max_vertices.max(vertices);
        self.max_indices = self.max_indices.max(indices);
    }

    /// Whether `free_vertices` and `free_indices` hold this.
    fn fits_in(self, free_vertices: u64, free_indices: u64) -> bool {
        self.vertices <= free_vertices && self.indices <= free_indices
    }
}

impl FromIterator<SliceLens> for Need {
    fn from_iter<T: IntoIterator<Item = SliceLens>>(slices: T) -> Self {
        let mut need = Self::default();
        for (vertices, indices) in slices {
            need.add(vertices, indices);
        }
        need
    }
}

/// A column's sections that found no room, each with what its newest mesh
/// takes.
#[derive(Default)]
struct Starved {
    sections: HashMap<i32, SliceLens>,
}

impl Starved {
    fn need(&self) -> Need {
        self.sections.values().copied().collect()
    }
}

/// The columns whose sections found no room, or were evicted for nearer
/// ones, and the eviction frontier they wait behind.
struct Waitlist {
    columns: HashMap<ChunkPos, Starved>,
    /// The sections of columns handed back to evict farther ones for, until
    /// a mesh of each reaches [`ChunkBufferStore::upload_batch`]. Until then
    /// the room is theirs: nothing past the frontier comes back to take it,
    /// or the two evict each other for good when the room is free in total
    /// but split into gaps too small for the nearer one's sections. Per
    /// section, as a mesh already on its way may cover only some of them.
    claims: HashMap<ChunkPos, HashSet<i32>>,
    /// Columns this far from the eye, squared, or farther were evicted for
    /// nearer ones, or are past those that were, and wait for room. It moves
    /// back out as room frees, and is gone once nothing waits, so a column
    /// arriving after an unload or a teleport tries for room first.
    frontier_sq: f64,
    /// Waiting columns with room in total but no gaps that hold their
    /// sections, and nothing farther to evict: only compaction, packing an
    /// arena's sections into the others' gaps, makes them room. A drain
    /// spends them: one still short is flagged again when it next fails.
    fragmented: HashSet<ChunkPos>,
}

impl Default for Waitlist {
    fn default() -> Self {
        Self {
            columns: HashMap::new(),
            claims: HashMap::new(),
            frontier_sq: f64::INFINITY,
            fragmented: HashSet::new(),
        }
    }
}

impl Waitlist {
    /// Nothing waits for room or holds a claim to it.
    fn is_empty(&self) -> bool {
        self.columns.is_empty() && self.claims.is_empty()
    }

    fn is_fragmented(&self) -> bool {
        !self.fragmented.is_empty()
    }

    /// Lists `pos`'s `sections`, each with what its newest mesh takes.
    fn starve(&mut self, pos: ChunkPos, sections: impl IntoIterator<Item = (i32, SliceLens)>) {
        self.columns
            .entry(pos)
            .or_default()
            .sections
            .extend(sections);
    }

    /// Lists `pos`'s evicted `sections` with what their drawn meshes take,
    /// keeping a newer mesh's size for one already waiting.
    fn evicted(&mut self, pos: ChunkPos, sections: impl IntoIterator<Item = (i32, SliceLens)>) {
        let waiting = &mut self.columns.entry(pos).or_default().sections;
        for (section, lens) in sections {
            waiting.entry(section).or_insert(lens);
        }
    }

    /// Hands `pos`'s sections back for re-meshing, holding a claim on the
    /// room until its mesh is uploaded when `claim`.
    fn hand_back(&mut self, pos: ChunkPos, claim: bool) -> Option<Vec<i32>> {
        let starved = self.columns.remove(&pos)?;
        self.fragmented.remove(&pos);
        if claim {
            self.claims
                .entry(pos)
                .or_default()
                .extend(starved.sections.keys());
        }
        self.drop_frontier_if_empty();
        Some(starved.sections.into_keys().collect())
    }

    /// A mesh of `pos`'s `sections` reached upload: their claims are
    /// settled. Returns whether that was the last claim while columns still
    /// wait, which the claims held back from the room.
    fn settle(&mut self, pos: ChunkPos, sections: &HashSet<i32>) -> bool {
        let Some(claim) = self.claims.get_mut(&pos) else {
            return false;
        };
        claim.retain(|s| !sections.contains(s));
        if !claim.is_empty() {
            return false;
        }
        self.claims.remove(&pos);
        self.drop_frontier_if_empty();
        self.claims.is_empty() && !self.columns.is_empty()
    }

    /// `pos`'s `sections` were placed, or dropped for good: they wait no
    /// longer.
    fn stop_waiting(&mut self, pos: ChunkPos, sections: &HashSet<i32>) {
        let Some(starved) = self.columns.get_mut(&pos) else {
            return;
        };
        starved.sections.retain(|s, _| !sections.contains(s));
        if starved.sections.is_empty() {
            self.unlist(pos);
        }
    }

    /// Forgets `pos`, which unloaded.
    fn forget(&mut self, pos: ChunkPos) {
        self.claims.remove(&pos);
        self.unlist(pos);
    }

    fn unlist(&mut self, pos: ChunkPos) {
        self.columns.remove(&pos);
        self.fragmented.remove(&pos);
        self.drop_frontier_if_empty();
    }

    fn drop_frontier_if_empty(&mut self) {
        if self.is_empty() {
            self.frontier_sq = f64::INFINITY;
        }
    }

    /// Pulls the frontier in for `pos`, at `dist` and starved, as
    /// [`eviction_victims`] gave `victims` and whether they and the free
    /// room hold it (`freed`): to the nearest victim; or with none but the
    /// room there and split, just past `pos`, flagged for compaction to make
    /// it room when that `can_defragment`; else to `pos`.
    fn evicting_for(
        &mut self,
        pos: ChunkPos,
        dist: f64,
        victims: &[(f64, ChunkPos)],
        freed: bool,
        can_defragment: bool,
    ) {
        let frontier = match victims.last() {
            Some(&(nearest, _)) => nearest,
            None if freed && can_defragment => {
                self.fragmented.insert(pos);
                dist.next_up()
            }
            None => dist,
        };
        self.pull_frontier(frontier);
    }

    /// Takes the columns [`columns_to_retry`] picks off the list, with the
    /// sections to re-mesh, measuring from `eye`: the room is the arenas'
    /// `heaps` and `to_add` more arenas of `arena` the budget fits, and
    /// `farthest_loaded` is for eviction.
    fn retry(
        &mut self,
        eye: Option<DVec3>,
        heaps: &[(&Tlsf, &Tlsf)],
        to_add: u64,
        arena: ArenaSize,
        farthest_loaded: impl FnOnce() -> f64,
    ) -> Vec<(ChunkPos, Vec<i32>)> {
        let free = with_new_arenas(heaps_free(heaps.iter().copied()), arena, to_add);
        let new_arena = (to_add > 0).then_some(arena);
        let waiting = self.columns.iter().map(|(&pos, s)| {
            let need = s.need();
            Waiting {
                dist: eye_dist_sq(pos, eye),
                pos,
                need,
                fits_an_arena: fits_an_arena(need, new_arena, heaps.iter().copied()),
            }
        });
        let (retry, frontier_sq, fragmented) = columns_to_retry(
            waiting,
            free,
            self.frontier_sq,
            !self.claims.is_empty(),
            farthest_loaded,
            arena,
        );
        self.frontier_sq = frontier_sq;
        if heaps_can_defragment(heaps, arena) {
            self.fragmented.extend(fragmented);
        }
        retry
            .into_iter()
            .filter_map(|(pos, claim)| Some((pos, self.hand_back(pos, claim)?)))
            .collect()
    }

    /// Moves the frontier in to `dist_sq` if that's nearer.
    fn pull_frontier(&mut self, dist_sq: f64) {
        self.frontier_sq = self.frontier_sq.min(dist_sq);
    }

    /// Whether `pos` is at or past the frontier, seen from `eye`.
    fn beyond(&self, pos: ChunkPos, eye: Option<DVec3>) -> bool {
        eye.is_some_and(|eye| column_dist_sq(pos, eye) >= self.frontier_sq)
    }
}

/// One vertex and one index heap, sub-allocated by [`Tlsf`]: a heap of
/// vanilla's `UberGpuBuffer`, its vertex and index halves paired so each
/// arena draws in one call. Device-local behind the staging buffer, in
/// memory of its own so destroying it hands the VRAM back; host-visible,
/// from the shared allocator, on integrated GPUs.
struct Arena {
    vertex_buffer: rhi::backend::Buffer,
    /// Eternal: never reused, so a shader pack's set for this arena's
    /// vertices (see [`ChunkBufferStore::draw_indirect_with`]) can be kept
    /// by it.
    id: u64,
    vertices: Tlsf,
    /// Eternal: always empty (see [`ArenaSize::new`]).
    indices: Tlsf,
    /// Empty, and destroyed at this `frame_seq` once no in-flight frame reads
    /// it. Never allocated from or drawn meanwhile.
    doomed: Option<u64>,
}

impl Arena {
    /// A new arena, or the driver's error when it has no memory for one.
    fn new(
        device: &rhi::backend::Device,
        use_staging: bool,
        size: ArenaSize,
    ) -> Result<Self, String> {
        let vertex_buffer = create_pool(
            device,
            use_staging,
            "vertex_arena",
            u64::from(size.vertices) * VERTEX_SIZE,
            // Eternal: a shader pack's terrain reads its quads' corners
            // (`at_midBlock`).
            rhi::BufferUsages::VERTEX | rhi::BufferUsages::STORAGE,
        )?;
        Ok(Self {
            id: next_vertex_buffer_id(),
            vertex_buffer,
            vertices: Tlsf::new(size.vertices),
            indices: Tlsf::new(size.indices),
            doomed: None,
        })
    }

    fn is_empty(&self) -> bool {
        self.vertices.used() == 0 && self.indices.used() == 0
    }

    fn destroy(self, device: &rhi::backend::Device) {
        self.vertex_buffer.destroy(device);
    }
}

/// The arena that can be drawn from and allocated in: neither destroyed nor
/// doomed.
fn live(slot: &Option<Arena>) -> Option<&Arena> {
    slot.as_ref().filter(|arena| arena.doomed.is_none())
}

/// The `live` arenas, as (id, vertices used, indices used), fullest first,
/// for [`alloc_in`].
fn alloc_order(live: impl Iterator<Item = (u16, u32, u32)>) -> Vec<u16> {
    let mut order: Vec<_> = live.collect();
    order.sort_unstable_by_key(|&(_, vertices, _)| std::cmp::Reverse(vertices));
    order.into_iter().map(|(id, ..)| id).collect()
}

/// A vertex and an index slice from one of the arenas in `order` other than
/// `exclude`, trying them in that order: the fullest first, so the emptiest
/// can drain.
fn alloc_in(
    arenas: &mut [Option<Arena>],
    order: &[u16],
    exclude: Option<u16>,
    vertices: u32,
    indices: u32,
) -> Option<(u16, u32, u32)> {
    for &id in order {
        if exclude == Some(id) {
            continue;
        }
        let Some(arena) = arenas[id as usize].as_mut() else {
            continue;
        };
        if let Some((vertex, index)) =
            alloc_pair(&mut arena.vertices, &mut arena.indices, vertices, indices)
        {
            return Some((id, vertex, index));
        }
    }
    None
}

/// A vertex and an index slice from one arena's heaps, or neither.
fn alloc_pair(
    vertex_heap: &mut Tlsf,
    index_heap: &mut Tlsf,
    vertices: u32,
    indices: u32,
) -> Option<(u32, u32)> {
    let vertex = vertex_heap.alloc(vertices)?;
    let Some(index) = index_heap.alloc(indices) else {
        vertex_heap.free(vertex);
        return None;
    };
    Some((vertex, index))
}

/// The live arenas' (vertex, index) heaps.
fn live_heaps(arenas: &[Option<Arena>]) -> Vec<(&Tlsf, &Tlsf)> {
    arenas
        .iter()
        .filter_map(live)
        .map(|a| (&a.vertices, &a.indices))
        .collect()
}

/// [`compaction_can_help`] arenas of `size` with these (vertex, index)
/// `heaps`.
fn heaps_can_defragment(heaps: &[(&Tlsf, &Tlsf)], size: ArenaSize) -> bool {
    let used: Vec<(u32, u32)> = heaps.iter().map(|(v, i)| (v.used(), i.used())).collect();
    compaction_can_help(&used, size)
}

/// The free vertices and indices of the (vertex, index) `heaps`.
fn heaps_free<'a>(heaps: impl Iterator<Item = (&'a Tlsf, &'a Tlsf)>) -> (u64, u64) {
    let free = |heap: &Tlsf| u64::from(heap.capacity() - heap.used());
    heaps.fold((0, 0), |(v, i), (vertices, indices)| {
        (v + free(vertices), i + free(indices))
    })
}

/// Groups `copies` by destination arena and records them from the `src`
/// vertex and index buffers.
fn record_copies(
    encoder: &rhi::backend::CommandEncoder,
    arenas: &[Option<Arena>],
    src: (rhi::backend::BufferHandle, rhi::backend::BufferHandle),
    copies: &mut [ArenaCopy],
) {
    copies.sort_unstable_by_key(|&(arena, ..)| arena);
    for group in copies.chunk_by(|a, b| a.0 == b.0) {
        let Some(dst) = arenas[group[0].0 as usize].as_ref() else {
            continue;
        };
        // Eternal: the index ranges are all empty now.
        let vertex: Vec<_> = group.iter().map(|&(_, v, _)| v).collect();
        encoder.copy_buffer(src.0, dst.vertex_buffer.handle(), &vertex);
    }
}

/// Records `copies` grouped by their tag, from the vertex and index buffers
/// `src_of` names for each tag; a tag it names none for is skipped.
fn record_grouped<T: Copy + Ord>(
    encoder: &rhi::backend::CommandEncoder,
    arenas: &[Option<Arena>],
    copies: &mut [(T, ArenaCopy)],
    mut src_of: impl FnMut(T) -> Option<(rhi::backend::BufferHandle, rhi::backend::BufferHandle)>,
) {
    copies.sort_unstable_by_key(|&(tag, _)| tag);
    for group in copies.chunk_by(|a, b| a.0 == b.0) {
        let Some(src) = src_of(group[0].0) else {
            continue;
        };
        let mut copies: Vec<_> = group.iter().map(|&(_, copy)| copy).collect();
        record_copies(encoder, arenas, src, &mut copies);
    }
}

/// The camera's draw list and a shader pack's `shadow` one, if made.
fn draw_lists<'a>(
    camera: &'a mut DrawList,
    shadow: &'a mut Option<DrawList>,
) -> impl Iterator<Item = &'a mut DrawList> {
    std::iter::once(camera).chain(shadow)
}

pub struct ChunkBufferStore {
    indirect_draw: IndirectDrawFeatures,
    /// Eternal: per frame slot, the water's far-to-near order for
    /// `water_order.comp` ([`Lists::water_order`]).
    order_buffers: Vec<rhi::backend::Buffer>,
    /// The order's runs as `(arena, first draw, sections)`, which the
    /// translucent pass draws in turn, and the words to write.
    water_runs: Vec<(u16, u32, u32)>,
    order_words: Vec<u32>,
    /// Frame slots still to write `order_words` to, and the eye's block the
    /// order was made from.
    order_pending: u32,
    order_block: Option<[i64; 13]>,
    /// Eternal: when the water's order was last made afresh, and whether
    /// sections were patched into it since.
    water_ordered_at: Instant,
    water_patched: bool,
    /// Eternal: makes the water's order afresh off this thread.
    water_worker: WaterWorker,
    /// By id; a destroyed arena's slot is reused by the next one.
    arenas: Vec<Option<Arena>>,
    /// A frame's uploads, written during the update and copied into the
    /// arenas as the frame starts; one per frame that may still read one.
    staging: Vec<rhi::backend::Buffer>,
    /// How much of each staging buffer's halves the pending copies use, and
    /// the `frame_seq` until which frames may still read it.
    staging_used: [(usize, usize); STAGING_SLOTS],
    staging_busy: [u64; STAGING_SLOTS],
    /// Eternal: when a batch last staged vertices, for shrinking the staging
    /// buffers once uploads go quiet.
    last_staged: Instant,
    /// Eternal: a batch wanted more than a shrunk staging buffer holds since
    /// they last shrank, so `begin_frame` grows the coming frame's one.
    staging_wanted: bool,
    /// When the frame began, and the [`upload_budget`] its batches have.
    frame_began: Instant,
    upload_budget: Duration,
    /// Staging copies to record as the next frame starts, by staging slot.
    pending_copies: Vec<(usize, ArenaCopy)>,
    /// Compaction's copies to record as the next frame starts, by source
    /// arena.
    pending_moves: Vec<(u16, ArenaCopy)>,
    /// The slices `pending_moves` copy out of, retired once they're
    /// recorded so nothing reuses them before.
    moved_from: Vec<Slice>,
    /// A frame began since the pending copies and moves were recorded.
    unrecorded: bool,
    use_staging: bool,
    /// Eternal: the indices every section draws through.
    quad_indices: super::quad_indices::QuadIndices,
    arena_size: ArenaSize,
    /// The most arenas there may be, whatever the budget.
    max_arenas: usize,
    /// Eternal: [`Self::set_split_distance`].
    split_distance: f32,
    waiting: Waitlist,
    /// The starved columns are worth retrying in the next
    /// [`Self::upload_batch`]: a slice was reclaimed, the last claim settled,
    /// a defragment drain ended, the eye reached another column, an arena
    /// went, or the budget grew.
    retry_due: bool,
    /// [`ChunkUploads::starved`] for the batch being uploaded.
    starved: Vec<(ChunkPos, Vec<i32>)>,
    /// The live arenas, fullest first, as of the last arena change or
    /// frame; the order allocation tries them in.
    alloc_order: Vec<u16>,
    /// The arena compaction is emptying, kept out of allocation.
    draining: Option<u16>,
    /// The drain started for [`Waitlist::fragmented`] room, not to shrink
    /// the total.
    defragmenting: bool,
    /// The `frame_seq` before which compaction doesn't start.
    compact_after: u64,
    /// Eternal: with `compact_after`, the earliest time compaction resumes.
    compact_not_before: std::time::Instant,
    /// The frame before which no arena is added, after the driver had no
    /// memory for one.
    add_arena_after: u64,
    /// Arena adds the driver failed in a row, each doubling the wait.
    add_arena_failures: u32,

    lists: Lists,
    /// Per-column bitmask of occlusion-visible section indices (bit `si`), from
    /// the CPU visibility graph. A column absent here defaults to fully
    /// visible, so freshly-loaded-but-not-yet-graphed columns still draw.
    chunk_visibility: Arc<ChunkMasks>,
    /// The masks by column slot, as the cull reads them, and the frame slots
    /// still to receive them.
    column_visibility: Vec<u32>,
    visibility_pending: u32,
    /// Per frame slot, the metas and the column masks the culls read.
    meta_buffers: Vec<rhi::backend::Buffer>,
    visibility_buffers: Vec<rhi::backend::Buffer>,
    /// Capacity, in meta slots and column slots, of those buffers.
    max_meta: usize,
    max_columns: usize,
    camera: DrawList,
    /// A shader pack's shadow view, made on its first cull.
    shadow: Option<DrawList>,
    /// The camera's per-arena draw counts, solid then cutout, copied after
    /// each cull for the debug overlay.
    count_readbacks: Vec<rhi::backend::Buffer>,
    /// The camera, which eviction measures distance from (see
    /// [`Self::set_eye`]).
    eye: Option<DVec3>,
    /// What `uploaded_ms` counts from.
    epoch: std::time::Instant,
    /// The `uploaded_ms` of sections meshed without geometry, by column:
    /// vanilla stamps every compiled section, and fades its block entities
    /// in from then.
    bare_uploads: HashMap<ChunkPos, Vec<(i32, u32)>>,

    compute_pipeline: rhi::backend::ComputePipeline,
    /// Eternal: `water_order.comp`, which lays the water draws out far to
    /// near after the cull.
    order_pipeline: rhi::backend::ComputePipeline,
    compute_layout: rhi::backend::PipelineLayout,
    cull_layout: rhi::backend::BindGroupLayout,

    /// Sections uploaded before the first cull appear at once; later ones
    /// fade in.
    fade_enabled: bool,
    /// How long a section fades in (vanilla `chunkSectionFadeInTime`).
    fade_ms: u32,
    /// Post-cull section draw count read back from the GPU (lags a few frames);
    /// exposed for the debug overlay so occlusion's effect is visible.
    last_draw_count: u32,
    /// Eternal: whether the F3 stats (and the harness report) want the
    /// count readback; off, it is neither copied nor read.
    cull_stats: bool,
    /// Indices the last cull's draws of every layer covered.
    last_index_count: u32,

    /// Monotonic frame counter, bumped once per rendered frame in
    /// `begin_frame`.
    frame_seq: u64,
    /// Slices freed by a re-mesh, unload, eviction or compaction, each tagged
    /// with the `frame_seq` at which it's safe to reclaim
    /// (`MAX_FRAMES_IN_FLIGHT` out, so no in-flight frame still draws it).
    /// Drained in `begin_frame`.
    pending_free: VecDeque<(u64, Slice)>,
    /// Eternal: grown-out-of buffers and the groups that bound them, freed
    /// once no frame in flight reads them (in place of waiting the GPU out).
    garbage: VecDeque<(u64, Garbage)>,
}

impl ChunkBufferStore {
    pub fn new(device: &rhi::backend::Device, indirect_draw: IndirectDrawFeatures) -> Self {
        let use_staging = device.discrete;

        // The integrated path writes mapped memory directly and never touches
        // the staging buffers.
        let staging = (0..STAGING_SLOTS)
            .map(|_| {
                rhi::backend::Buffer::new(
                    device,
                    "staging",
                    if use_staging { STAGING_SIZE } else { 64 << 10 },
                    rhi::BufferUsages::COPY_SRC,
                    rhi::MemoryLocation::staging(),
                )
            })
            .collect();

        let location = arena_location(use_staging);
        tracing::info!(
            "Chunk arenas: {}, {} MB each; their heaps {} MB, budget query {}",
            if use_staging {
                "DEVICE_LOCAL + staging"
            } else {
                "HOST_VISIBLE"
            },
            ARENA_SIZE.bytes() / (1024 * 1024),
            device.memory_bytes(location) / (1024 * 1024),
            if device.memory_budget(location).is_some() {
                "on"
            } else {
                "off"
            },
        );

        let cull_layout = rhi::backend::create_bind_group_layout(device, CULL_BINDINGS);
        let compute_layout = rhi::backend::create_pipeline_layout(device, &[cull_layout], None);
        let compute_pipeline = rhi::backend::create_compute_pipeline(
            device,
            compute_layout,
            "cull",
            shader::include_shader!("cull.comp"),
        );
        let order_pipeline = rhi::backend::create_compute_pipeline(
            device,
            compute_layout,
            "water order",
            shader::include_shader!("water_order.comp"),
        );
        let meta_buffers = meta_buffers(device, INITIAL_META);
        let visibility_buffers = visibility_buffers(device, INITIAL_COLUMNS);
        let order_buffers = order_buffers(device, INITIAL_META);
        let camera = DrawList::new(
            device,
            cull_layout,
            &meta_buffers,
            &visibility_buffers,
            &order_buffers,
            INITIAL_META,
        );

        Self {
            indirect_draw,
            order_buffers,
            water_runs: Vec::new(),
            order_words: Vec::new(),
            order_pending: 0,
            order_block: None,
            water_ordered_at: Instant::now(),
            water_patched: false,
            water_worker: WaterWorker::default(),
            arenas: Vec::new(),
            staging,
            staging_used: [(0, 0); STAGING_SLOTS],
            staging_busy: [0; STAGING_SLOTS],
            last_staged: Instant::now(),
            staging_wanted: false,
            frame_began: Instant::now(),
            upload_budget: Duration::ZERO,
            pending_copies: Vec::new(),
            pending_moves: Vec::new(),
            moved_from: Vec::new(),
            unrecorded: false,
            use_staging,
            quad_indices: super::quad_indices::QuadIndices::new(device, use_staging),
            arena_size: ARENA_SIZE,
            max_arenas: MAX_ARENAS,
            split_distance: 0.0,
            waiting: Waitlist::default(),
            retry_due: false,
            starved: Vec::new(),
            alloc_order: Vec::new(),
            draining: None,
            defragmenting: false,
            compact_after: 0,
            compact_not_before: std::time::Instant::now(),
            add_arena_after: 0,
            add_arena_failures: 0,
            lists: Lists::default(),
            chunk_visibility: Arc::default(),
            column_visibility: Vec::new(),
            visibility_pending: 0,
            bare_uploads: HashMap::new(),
            meta_buffers,
            visibility_buffers,
            max_meta: INITIAL_META,
            max_columns: INITIAL_COLUMNS,
            camera,
            shadow: None,
            count_readbacks: (0..MAX_FRAMES_IN_FLIGHT)
                .map(|_| {
                    rhi::backend::Buffer::new(
                        device,
                        "draw_count_readback",
                        3 * COUNTS_SIZE,
                        rhi::BufferUsages::COPY_DST,
                        rhi::MemoryLocation::Readback,
                    )
                })
                .collect(),
            eye: None,
            epoch: std::time::Instant::now(),
            compute_pipeline,
            order_pipeline,
            compute_layout,
            cull_layout,
            fade_enabled: false,
            fade_ms: DEFAULT_CHUNK_FADE_MS,
            last_draw_count: 0,
            cull_stats: true,
            last_index_count: 0,
            frame_seq: 0,
            pending_free: VecDeque::new(),
            garbage: VecDeque::new(),
        }
    }

    /// Sections drawn last time this frame slot ran (post frustum + occlusion
    /// cull). Read back from the GPU count buffer, so it lags a few frames.
    pub fn sections_drawn(&self) -> u32 {
        self.last_draw_count
    }

    /// Triangles the last cull drew, every layer.
    pub fn triangles_drawn(&self) -> u32 {
        self.last_index_count / 3
    }

    /// Milliseconds since the store was made, never 0 (no fade).
    fn now_ms(&self) -> u32 {
        (self.epoch.elapsed().as_millis() as u32).max(1)
    }

    /// The staging buffer the next frame's uploads go in.
    fn upload_slot(&self) -> usize {
        (self.frame_seq as usize + 1) % STAGING_SLOTS
    }

    /// Records the pending staging copies and compaction moves into the
    /// frame, ahead of its draws.
    fn record_uploads(&mut self, encoder: &rhi::backend::CommandEncoder) {
        self.unrecorded = false;
        if !self.has_pending() {
            return;
        }
        self.record_pending(encoder, self.frame_seq + MAX_FRAMES_IN_FLIGHT as u64);
        encoder.transition_buffers(rhi::BufferUse::CopyDst, rhi::BufferUse::DrawInput);
    }

    fn has_pending(&self) -> bool {
        !(self.pending_copies.is_empty() && self.pending_moves.is_empty())
    }

    /// Submits the pending staging copies and moves now and waits for them,
    /// when a batch outgrows its staging buffer, or a frame that never drew
    /// left them.
    fn flush_now(&mut self, device: &rhi::backend::Device) {
        // Eternal: the slow-frame log counts these waits for the GPU.
        eternal_core::slow_frames::count("staging_flushes", 1);
        device.submit(|encoder| self.record_pending(encoder, 0));
        self.staging_used = [(0, 0); STAGING_SLOTS];
        self.staging_busy = [0; STAGING_SLOTS];
    }

    /// Records the pending staging copies, the staging buffers they read
    /// busy until `busy_until`, then compaction's moves, which may read what
    /// the copies wrote, retiring the slices they moved out of.
    fn record_pending(&mut self, encoder: &rhi::backend::CommandEncoder, busy_until: u64) {
        record_grouped(encoder, &self.arenas, &mut self.pending_copies, |slot| {
            self.staging_used[slot] = (0, 0);
            self.staging_busy[slot] = busy_until;
            let staging = self.staging[slot].handle();
            Some((staging, staging))
        });
        self.pending_copies.clear();
        if self.pending_moves.is_empty() {
            return;
        }
        encoder.transition_buffers(rhi::BufferUse::CopyDst, rhi::BufferUse::CopySrc);
        record_grouped(encoder, &self.arenas, &mut self.pending_moves, |from| {
            let src = self.arenas[from as usize].as_ref()?;
            Some((src.vertex_buffer.handle(), src.vertex_buffer.handle()))
        });
        self.pending_moves.clear();
        let moved = std::mem::take(&mut self.moved_from);
        self.retire_slices(moved);
    }

    /// Upload a batch of mesh results, each replacing the sections in its
    /// `mesh.replaced` range. The vertices go to this frame's staging buffer
    /// and the copies into the arenas are recorded as the frame starts, so a
    /// streaming frame rarely waits for the GPU: a batch outgrowing the
    /// staging buffer, or one past [`upload_budget`], stops there, and the
    /// rest is the caller's to send next frame.
    /// Also returns the starved sections that may fit now, per column, for
    /// re-meshing.
    pub fn upload_batch(
        &mut self,
        device: &rhi::backend::Device,
        meshes: &[ChunkMeshData],
    ) -> ChunkUploads {
        let started = Instant::now();
        if meshes.is_empty() {
            return self.uploads(device, 0);
        }

        // Sub-allocate an exact-size vertex + index slice for each non-empty
        // section. Indices stay section-local and `vertex_offset` rebases the
        // draw, so no packing or rebasing is needed — just one slice per
        // section.
        struct Plan<'a> {
            section_index: i32,
            verts: &'a [u8],
            vertex_count: u32,
            /// Eternal: index counts only; the shared buffer holds them.
            opaque_index_count: u32,
            translucent_index_count: u32,
            index_len: u32,
            arena: u16,
            vtx_off: u32,
            idx_off: u32,
            solid_index_count: u32,
            aabb: ChunkAABB,
            origin: [i32; 3],
            faces: [u32; 6],
        }

        impl Plan<'_> {
            fn slice(&self) -> Slice {
                Slice::new(
                    self.arena,
                    (self.vtx_off, self.vertex_count),
                    (self.idx_off, self.index_len),
                )
            }
        }

        // Retired slices only reclaim in `begin_frame`; if rendering is paused
        // while meshing continues (e.g. minimized window) the backlog grows
        // unbounded. Past a sane bound, force a GPU wait and reclaim it all.
        const PENDING_FREE_DRAIN_THRESHOLD: usize = 8192;
        if self.pending_free.len() > PENDING_FREE_DRAIN_THRESHOLD {
            eternal_core::slow_frames::count("upload_wait_idle", 1);
            device.wait_idle();
            while let Some((_, slice)) = self.pending_free.pop_front() {
                self.reclaim(slice);
            }
        }

        let vertex_size = VERTEX_SIZE;
        let slot = self.upload_slot();
        // A frame that began but never drew left its staging buffer waiting
        // on copies no frame recorded; a frame may still be reading it.
        if self.staging_busy[slot] > self.frame_seq {
            eternal_core::slow_frames::count("upload_wait_idle", 1);
            device.wait_idle();
            self.flush_now(device);
        }
        // Eternal: a shrunk staging buffer grows back for a batch that needs
        // it.
        self.regrow_staging(device, slot, meshes);
        let staging_half = self.staging_half(slot);
        let now_ms = self.now_ms();

        // Without staging the batch is held to the same amount: the bytes
        // written since the budget was last asked.
        let mut direct = (0, 0);
        let mut taken = meshes.len();
        for (i, mesh) in meshes.iter().enumerate() {
            // The covered sections this job is authoritative for: reject any
            // where a newer upload (higher epoch) already landed. See
            // `ChunkMeshData::upload_epoch`.
            let accepted: HashSet<i32> = mesh
                .replaced
                .clone()
                .filter(|si| {
                    let stored = self
                        .lists
                        .columns
                        .get(&mesh.pos)
                        .and_then(|c| c.sections.iter().find(|s| s.section_index == *si))
                        .map(|s| s.epoch)
                        .unwrap_or(0);
                    mesh.upload_epoch >= stored
                })
                .collect();
            let upload_secs: Vec<&SectionMesh> = mesh
                .sections
                .iter()
                .filter(|s| accepted.contains(&s.section_index))
                .collect();
            let v_bytes: usize = upload_secs.iter().map(|s| s.vertices.bytes().len()).sum();
            // Eternal: indices are the shared buffer's, never uploaded.
            let i_bytes: usize = 0;
            let quads = upload_secs.iter().map(|s| s.quads()).max().unwrap_or(0);
            if let Some(old) = self.quad_indices.ensure(device, quads) {
                self.retire_garbage(Garbage {
                    buffers: vec![old],
                    groups: Vec::new(),
                });
            }
            let (used_v, used_i) = if self.use_staging {
                self.staging_used[slot]
            } else {
                direct
            };
            if i > 0 {
                let full = used_v + v_bytes > staging_half || used_i + i_bytes > staging_half;
                // Eternal: a full staging buffer ends the batch rather than
                // flushing, which would wait on the GPU for every frame in
                // flight; and the budget is asked each mesh, not only when
                // staging fills, so a burst of small meshes can't overrun
                // the frame either. The rest go next frame, their waitlist
                // claims still held.
                if (full && self.use_staging) || started.elapsed() >= self.upload_budget {
                    taken = i;
                    break;
                }
                if full {
                    direct = (0, 0);
                }
            }
            direct = (direct.0 + v_bytes, direct.1 + i_bytes);
            // Placed or starved again below, they no longer hold the room.
            let unheld = self.waiting.settle(mesh.pos, &accepted);

            if self.use_staging && !upload_secs.is_empty() {
                // Verts and indices share the staging buffer (two halves). A
                // chunk too large for one half is dropped rather than
                // overflowing the buffer. This is permanent, so it's not
                // reported for retry.
                if v_bytes > staging_half || i_bytes > staging_half {
                    tracing::warn!(
                        "Chunk {:?} too large for staging ({} v / {} i bytes), skipping",
                        mesh.pos,
                        v_bytes,
                        i_bytes,
                    );
                    self.retire_sections(mesh.pos, &accepted);
                    self.drop_if_empty(mesh.pos);
                    self.waiting.stop_waiting(mesh.pos, &accepted);
                    continue;
                }
            }

            // Allocate the new slices before retiring the old: no room then
            // keeps the old mesh drawn inside the frontier instead of
            // dropping it.
            let mut plans: Vec<Plan> = Vec::with_capacity(upload_secs.len());
            let mut lens: HashMap<i32, SliceLens> = HashMap::new();
            // Past the eviction frontier a column waits for room instead.
            let beyond = self.waiting.beyond(mesh.pos, self.eye);
            let mut no_room = beyond;
            for sec in &upload_secs {
                let vcount = sec.vertices.len() as u32;
                // Eternal: no index slice of its own.
                let icount = 0;
                if vcount == 0 {
                    continue;
                }
                lens.insert(sec.section_index, (vcount, icount));
                if no_room {
                    continue;
                }
                let current = self
                    .lists
                    .columns
                    .get(&mesh.pos)
                    .and_then(|c| {
                        c.sections
                            .iter()
                            .find(|s| s.section_index == sec.section_index)
                    })
                    .map(|s| s.arena);
                let Some((arena, vtx_off, idx_off)) =
                    self.alloc_slice(device, vcount, icount, current)
                else {
                    no_room = true;
                    continue;
                };
                debug_assert_eq!(
                    sec.vertices.bytes().len() as u64,
                    u64::from(vcount) * vertex_size
                );
                plans.push(Plan {
                    section_index: sec.section_index,
                    verts: sec.vertices.bytes(),
                    vertex_count: vcount,
                    opaque_index_count: sec.opaque_index_count,
                    translucent_index_count: sec.translucent_index_count,
                    index_len: icount,
                    arena,
                    vtx_off,
                    idx_off,
                    solid_index_count: sec.solid_index_count,
                    faces: sec.faces,
                    aabb: sec.aabb,
                    origin: [
                        mesh.pos.x * 16,
                        mesh.min_y + sec.section_index * 16,
                        mesh.pos.z * 16,
                    ],
                });
            }
            let need: Need = lens.values().copied().collect();
            // A column with nothing to place doesn't wait.
            if no_room && need.vertices > 0 {
                // Never drawn, so these go straight back.
                for p in &plans {
                    self.free_slice(p.slice());
                }
                if beyond {
                    // Its old mesh would go stale; it waits with the rest.
                    self.evict(mesh.pos);
                } else {
                    tracing::debug!("No room for {:?}'s mesh, keeping its old one", mesh.pos);
                    self.evict_beyond(mesh.pos, need);
                }
                self.report_starved(mesh.pos, accepted.iter().copied());
                let sections = accepted
                    .iter()
                    .map(|&si| (si, lens.get(&si).copied().unwrap_or_default()));
                self.waiting.starve(mesh.pos, sections);
                continue;
            }

            self.waiting.stop_waiting(mesh.pos, &accepted);
            // Placed, its room is taken and the rest may try what's left.
            self.retry_due |= unheld;
            // Eternal: a re-meshed section placed in its arena again takes its
            // old place in the lists (`Lists::replace`); the rest are
            // dropped and listed anew.
            let in_place: HashSet<i32> = plans
                .iter()
                .filter(|p| {
                    self.lists
                        .columns
                        .get(&mesh.pos)
                        .and_then(|c| {
                            c.sections
                                .iter()
                                .find(|s| s.section_index == p.section_index)
                        })
                        .is_some_and(|s| s.arena == p.arena)
                })
                .map(|p| p.section_index)
                .collect();
            let dropping: HashSet<i32> = accepted.difference(&in_place).copied().collect();
            // Remember which sections were present so a re-meshed one swaps
            // instantly while a freshly revealed one still fades in.
            let mut was_present = self.retire_sections(mesh.pos, &dropping);
            was_present.extend(&in_place);
            for &si in &accepted {
                if !plans.iter().any(|p| p.section_index == si)
                    && self.bare_upload_ms(mesh.pos, si).is_none()
                {
                    let ms = self.upload_ms(mesh.pos, si, &was_present, now_ms);
                    self.bare_uploads
                        .entry(mesh.pos)
                        .or_default()
                        .push((si, ms));
                }
            }
            if plans.is_empty() {
                // Every accepted section is now empty.
                self.drop_if_empty(mesh.pos);
                continue;
            }

            if self.use_staging {
                let mv: usize = plans.iter().map(|p| p.verts.len()).sum();
                let mi: usize = plans
                    .iter()
                    .map(|p| p.index_len as usize * INDEX_SIZE as usize)
                    .sum();
                // The batch's first mesh gets here with the half short after
                // an edit uploaded earlier in the frame, a later one inside
                // the budget; it alone fits a half (checked above), so a
                // flush always makes room.
                let (stg_v, stg_i) = self.staging_used[slot];
                if stg_v + mv > staging_half || stg_i + mi > staging_half {
                    self.flush_now(device);
                }
                let (mut stg_v, stg_i) = self.staging_used[slot];
                for p in &plans {
                    self.staging[slot].write_at(stg_v, p.verts);
                    let vbytes = p.verts.len();
                    let vertex = rhi::BufferCopy {
                        src_offset: stg_v as u64,
                        dst_offset: u64::from(p.vtx_off) * vertex_size,
                        size: vbytes as u64,
                    };
                    stg_v += vbytes;
                    // Eternal: no indices to copy; `record_copies` skips it.
                    let index = rhi::BufferCopy {
                        src_offset: 0,
                        dst_offset: 0,
                        size: 0,
                    };
                    self.pending_copies.push((slot, (p.arena, vertex, index)));
                }
                eternal_core::slow_frames::count(
                    "staged_bytes",
                    (stg_v - self.staging_used[slot].0) as u64,
                );
                self.staging_used[slot] = (stg_v, stg_i);
                self.last_staged = Instant::now();
            } else {
                for p in &plans {
                    let Some(arena) = self.arenas[p.arena as usize].as_mut() else {
                        continue;
                    };
                    let base = u64::from(p.vtx_off) * vertex_size;
                    arena.vertex_buffer.write_at(base as usize, p.verts);
                }
            }

            eternal_core::slow_frames::count("sections", plans.len() as u64);
            let column = self.column_slot(mesh.pos);
            for p in &plans {
                let uploaded_ms = self.upload_ms(mesh.pos, p.section_index, &was_present, now_ms);
                let section = SectionAlloc {
                    section_index: p.section_index,
                    aabb: p.aabb,
                    origin: p.origin,
                    arena: p.arena,
                    first_index: p.idx_off,
                    index_count: p.opaque_index_count,
                    solid_index_count: p.solid_index_count,
                    faces: p.faces,
                    translucent_index_count: p.translucent_index_count,
                    idx_len: p.index_len,
                    vertex_offset: {
                        // A quad's corners are read by `gl_VertexIndex >> 2`.
                        debug_assert!(p.vtx_off.is_multiple_of(4), "quad-aligned slice");
                        p.vtx_off as i32
                    },
                    vtx_len: p.vertex_count,
                    uploaded_ms,
                    epoch: mesh.upload_epoch,
                    meta_index: 0,
                };
                if in_place.contains(&p.section_index) {
                    let old = self.lists.replace(column, section);
                    self.retire_slices([old.slice()]);
                } else {
                    self.lists.insert(column, section);
                }
            }
        }

        self.ensure_meta_capacity(device);
        eternal_core::slow_frames::count("meshes", taken as u64);

        self.uploads(device, taken)
    }

    /// The batch's starved sections, and those to retry: after the batch, so
    /// the retry sees the room it took and nothing it hands back is placed
    /// in the same batch.
    fn uploads(&mut self, device: &rhi::backend::Device, taken: usize) -> ChunkUploads {
        let mut remesh = Vec::new();
        // Until something changes, the arenas are as full as before and the
        // retry would fail too.
        if std::mem::take(&mut self.retry_due) {
            self.retry_starved(device, &mut remesh);
        }
        ChunkUploads {
            remesh,
            starved: std::mem::take(&mut self.starved),
            taken,
        }
    }

    /// [`fade_from`] for `pos`'s section `si`: shown at once when re-meshed
    /// or uploaded before the first cull.
    fn upload_ms(&self, pos: ChunkPos, si: i32, was_present: &HashSet<i32>, now_ms: u32) -> u32 {
        fade_from(
            was_present.contains(&si) || !self.fade_enabled,
            self.bare_upload_ms(pos, si),
            now_ms,
        )
    }

    fn bare_upload_ms(&self, pos: ChunkPos, si: i32) -> Option<u32> {
        let sections = self.bare_uploads.get(&pos)?;
        sections.iter().find(|&&(s, _)| s == si).map(|&(_, ms)| ms)
    }

    /// `pos`'s column slot, made with its visibility mask if it has none.
    fn column_slot(&mut self, pos: ChunkPos) -> u32 {
        let slot = self.lists.columns.slot_or_insert(pos) as usize;
        if self.column_visibility.len() <= slot {
            // The buffers may still hold a mask from before a clear.
            self.column_visibility.resize(slot + 1, u32::MAX);
            self.visibility_pending = MAX_FRAMES_IN_FLIGHT as u32;
        }
        let mask = self.chunk_visibility.get(&pos).copied().unwrap_or(u32::MAX);
        if self.column_visibility[slot] != mask {
            self.column_visibility[slot] = mask;
            self.visibility_pending = MAX_FRAMES_IN_FLIGHT as u32;
        }
        slot as u32
    }

    /// Grow the meta and indirect buffers to hold every segment, and the
    /// visibility masks every column. No-op while capacity suffices.
    fn ensure_meta_capacity(&mut self, device: &rhi::backend::Device) {
        let slots = self.lists.slots() as usize;
        let columns = self.column_visibility.len();
        if slots <= self.max_meta && columns <= self.max_columns {
            return;
        }
        // Eternal: in-flight frames still read the old buffers and the groups
        // that bind them; they go to the garbage, freed once those frames
        // finish, and the draw lists get new groups.
        let mut garbage = Garbage::default();
        let grow_meta = slots > self.max_meta;
        if grow_meta {
            self.max_meta = (slots.saturating_mul(3) / 2)
                .next_power_of_two()
                .max(self.max_meta * 2);
            garbage.buffers.append(&mut self.meta_buffers);
            self.meta_buffers = meta_buffers(device, self.max_meta);
            garbage.buffers.append(&mut self.order_buffers);
            self.order_buffers = order_buffers(device, self.max_meta);
            self.order_block = None;
            for segment in &mut self.lists.segments {
                segment.mark(0, segment.cap);
            }
        }
        if columns > self.max_columns {
            self.max_columns = columns.next_power_of_two().max(self.max_columns * 2);
            garbage.buffers.append(&mut self.visibility_buffers);
            self.visibility_buffers = visibility_buffers(device, self.max_columns);
            self.visibility_pending = MAX_FRAMES_IN_FLIGHT as u32;
        }
        for list in draw_lists(&mut self.camera, &mut self.shadow) {
            if grow_meta {
                list.regrow(device, self.max_meta, &mut garbage);
            }
            list.bind(
                device,
                self.cull_layout,
                &self.meta_buffers,
                &self.visibility_buffers,
                &self.order_buffers,
                &mut garbage,
            );
        }
        self.retire_garbage(garbage);
    }

    /// Eternal: frees `garbage` once every frame that may read it is done.
    fn retire_garbage(&mut self, garbage: Garbage) {
        let free_at = self.frame_seq + MAX_FRAMES_IN_FLIGHT as u64;
        self.garbage.push_back((free_at, garbage));
    }

    /// Drops `pos`'s column once none of its sections remain.
    fn drop_if_empty(&mut self, pos: ChunkPos) {
        if self
            .lists
            .columns
            .get(&pos)
            .is_some_and(|c| c.sections.is_empty())
        {
            self.lists.columns.remove(&pos);
        }
    }

    /// Return one slice's vertex and index ranges to its arena.
    fn free_slice(&mut self, slice: Slice) {
        if let Some(arena) = self.arenas[slice.arena as usize].as_mut() {
            arena.vertices.free(slice.vertex_offset);
            arena.indices.free(slice.first_index);
        }
    }

    /// A vertex and an index slice in one arena: `prefer` first when it has
    /// room, then stopping a drain to take its arena's room, then taking
    /// back a doomed arena or adding one when they're all full; `None` once
    /// that would pass the budget.
    fn alloc_slice(
        &mut self,
        device: &rhi::backend::Device,
        vertices: u32,
        indices: u32,
        prefer: Option<u16>,
    ) -> Option<(u16, u32, u32)> {
        // Eternal: a re-meshed section stays in its arena when it fits, as if
        // it hadn't moved. Placed elsewhere, the water's order is made afresh
        // (its runs are per arena), and underground water re-meshing dozens
        // of times a second put that in the slowest 1% of frames.
        if let Some(id) = prefer.filter(|&id| self.draining != Some(id))
            && let Some(arena) = self.arenas.get_mut(id as usize).and_then(Option::as_mut)
            && arena.doomed.is_none()
            && let Some((vertex, index)) =
                alloc_pair(&mut arena.vertices, &mut arena.indices, vertices, indices)
        {
            return Some((id, vertex, index));
        }
        let alloc = |this: &mut Self| {
            alloc_in(
                &mut this.arenas,
                &this.alloc_order,
                this.draining,
                vertices,
                indices,
            )
        };
        if let Some(found) = alloc(self) {
            return Some(found);
        }
        // Before evicting or growing, take the room compaction is draining.
        if self.draining.is_some() {
            self.back_off_compaction();
            if let Some(found) = alloc(self) {
                return Some(found);
            }
        }
        if self.revive_arena() || (self.can_add_arena(device) && self.add_arena(device)) {
            return alloc(self);
        }
        None
    }

    /// Takes back an arena doomed for being empty, which still holds its
    /// share of the budget, returning whether there was one.
    fn revive_arena(&mut self) -> bool {
        let Some(arena) = self
            .arenas
            .iter_mut()
            .flatten()
            .find(|a| a.doomed.is_some())
        else {
            return false;
        };
        arena.doomed = None;
        self.refresh_alloc_order();
        true
    }

    fn can_add_arena(&self, device: &rhi::backend::Device) -> bool {
        self.arenas_to_add(device) > 0
    }

    /// How many more arenas fit the budget of the heaps arenas go in: what
    /// `VK_EXT_memory_budget` says this process may use, less headroom for
    /// everything else, or without it a share of them. The first always
    /// fits.
    fn arenas_to_add(&self, device: &rhi::backend::Device) -> u64 {
        let arenas = self.arena_count();
        let cap = (self.max_arenas as u64).saturating_sub(arenas);
        if cap == 0 || self.frame_seq < self.add_arena_after {
            return 0;
        }
        let bytes = self.arena_size.bytes();
        let location = arena_location(self.use_staging);
        let fit = match device.memory_budget(location) {
            Some(budget) => {
                let headroom = MIN_BUDGET_HEADROOM.max(budget.budget / 8);
                budget.budget.saturating_sub(budget.usage + headroom) / bytes
            }
            None => {
                let share = (device.memory_bytes(location) as f64 * BUDGET_FRACTION) as u64;
                (share / bytes).saturating_sub(arenas)
            }
        };
        let fit = if arenas == 0 { fit.max(1) } else { fit };
        cap.min(fit)
    }

    /// Adds an arena, returning whether it did. When the driver has no
    /// memory for one, none is added for a while, longer each time, so
    /// columns starve and evict instead.
    fn add_arena(&mut self, device: &rhi::backend::Device) -> bool {
        let arena = match Arena::new(device, self.use_staging, self.arena_size) {
            Ok(arena) => {
                self.add_arena_failures = 0;
                arena
            }
            Err(error) => {
                self.add_arena_after =
                    self.frame_seq + (BACKOFF_FRAMES << self.add_arena_failures.min(6));
                self.add_arena_failures += 1;
                tracing::warn!("{error}; no chunk arena added for a while");
                return false;
            }
        };
        match self.arenas.iter().position(Option::is_none) {
            Some(id) => self.arenas[id] = Some(arena),
            None => self.arenas.push(Some(arena)),
        }
        self.refresh_alloc_order();
        self.log_arenas("added");
        eternal_core::slow_frames::count("arenas_added", 1);
        true
    }

    fn refresh_alloc_order(&mut self) {
        self.alloc_order = alloc_order(self.live_use());
    }

    /// Arenas allocated, doomed ones included.
    fn arena_count(&self) -> u64 {
        self.arenas.iter().flatten().count() as u64
    }

    fn log_arenas(&self, change: &str) {
        let arenas = self.arena_count();
        // Eternal: the vertices in use too, to see how full the arenas run.
        let used: u64 = self.live_use().map(|(_, v, _)| u64::from(v)).sum();
        tracing::info!(
            "Chunk arena {change}: {arenas} arenas, {} MB ({} MB in use)",
            arenas * self.arena_size.bytes() / (1024 * 1024),
            used * VERTEX_SIZE / (1024 * 1024)
        );
    }

    /// Evicts the columns farthest from the eye, all farther than `pos`, until
    /// they free what `pos` needs, so a full budget draws a shorter distance
    /// instead of leaving holes nearby. The evicted columns starve until
    /// there's room for them again; when even all of them can't make room,
    /// none goes and `pos` waits past the frontier. When the room is there
    /// but split, `pos` stays inside for compaction to make it room.
    fn evict_beyond(&mut self, pos: ChunkPos, need: Need) {
        let Some(eye) = self.eye else {
            return;
        };
        let dist = column_dist_sq(pos, eye);
        let loaded = self
            .lists
            .columns
            .iter()
            .map(|(_, column)| (column_dist_sq(column.pos, eye), column.pos, column.need()));
        let (victims, freed) = eviction_victims(loaded, dist, need, self.free_room());
        let can_defragment = self.can_defragment();
        self.waiting
            .evicting_for(pos, dist, &victims, freed, can_defragment);
        for (_, victim) in victims {
            self.evict(victim);
            tracing::debug!("Evicted {victim:?} for {pos:?}");
        }
    }

    /// Adds `pos`'s `sections` to the batch's [`ChunkUploads::starved`].
    fn report_starved(&mut self, pos: ChunkPos, sections: impl Iterator<Item = i32>) {
        self.starved.push((pos, sections.collect()));
    }

    /// Drops `pos`'s mesh, starving the column until there's room for it.
    fn evict(&mut self, pos: ChunkPos) {
        let sections: Vec<_> = self
            .take_column(pos)
            .iter()
            .map(SectionAlloc::lens)
            .collect();
        if !sections.is_empty() {
            self.report_starved(pos, sections.iter().map(|&(si, _)| si));
            self.waiting.evicted(pos, sections);
        }
    }

    /// Drops `pos`'s column from the draw lists and retires its slices,
    /// returning its sections.
    fn take_column(&mut self, pos: ChunkPos) -> Vec<SectionAlloc> {
        let Some(slot) = self.lists.columns.slot(&pos) else {
            return Vec::new();
        };
        let dropped = self.lists.remove_sections(slot, |_| false);
        self.retire_slices(dropped.iter().map(SectionAlloc::slice));
        self.lists.columns.remove(&pos);
        dropped
    }

    /// Hands the starved columns that could fit now back for re-meshing, as
    /// [`columns_to_retry`] picks them, counting the arenas the budget still
    /// fits as room.
    fn retry_starved(
        &mut self,
        device: &rhi::backend::Device,
        out: &mut Vec<(ChunkPos, Vec<i32>)>,
    ) {
        if self.waiting.columns.is_empty() {
            return;
        }
        let to_add = self.arenas_to_add(device);
        // The draining arena too: allocation stops draining to use it.
        let heaps = live_heaps(&self.arenas);
        let eye = self.eye;
        let columns = &self.lists.columns;
        out.extend(
            self.waiting
                .retry(eye, &heaps, to_add, self.arena_size, || {
                    farthest_from(columns.iter().map(|(_, column)| column.pos), eye)
                }),
        );
    }

    /// A retired slice no frame reads any more goes back, and may make room
    /// for a starved column.
    fn reclaim(&mut self, slice: Slice) {
        self.free_slice(slice);
        self.retry_due = true;
    }

    /// Retires `pos`'s `sections`, returning those it had; the others stay.
    fn retire_sections(&mut self, pos: ChunkPos, sections: &HashSet<i32>) -> HashSet<i32> {
        let Some(slot) = self.lists.columns.slot(&pos) else {
            return HashSet::new();
        };
        let dropped = self
            .lists
            .remove_sections(slot, |s| !sections.contains(&s.section_index));
        self.retire_slices(dropped.iter().map(SectionAlloc::slice));
        dropped.iter().map(|s| s.section_index).collect()
    }

    /// Defer returning slices to the arenas until `MAX_FRAMES_IN_FLIGHT`
    /// frames have passed, so the GPU can't still be reading them from an
    /// in-flight frame. Use for slices that were potentially drawn.
    fn retire_slices(&mut self, slices: impl IntoIterator<Item = Slice>) {
        let retire_at = self.frame_seq + MAX_FRAMES_IN_FLIGHT as u64;
        for slice in slices {
            self.pending_free.push_back((retire_at, slice));
        }
    }

    /// Advance one frame, reclaim any slices whose retirement deadline has
    /// passed, then free empty arenas and compact. Call once per rendered
    /// frame, right after the frame's fence has been waited (that wait
    /// guarantees the frame from `MAX_FRAMES_IN_FLIGHT` ago — and everything
    /// before it — is done on the GPU).
    pub fn begin_frame(&mut self, device: &rhi::backend::Device) {
        // The last frame never drew, so nothing recorded what it left.
        if std::mem::replace(&mut self.unrecorded, true) && self.has_pending() {
            self.flush_now(device);
        }
        self.frame_seq += 1;
        let now = Instant::now();
        self.upload_budget = upload_budget(now - std::mem::replace(&mut self.frame_began, now));
        while self
            .pending_free
            .front()
            .is_some_and(|&(retire_at, _)| retire_at <= self.frame_seq)
        {
            let (_, slice) = self.pending_free.pop_front().unwrap();
            self.reclaim(slice);
        }
        if !self.waiting.is_empty()
            && self.frame_seq.is_multiple_of(BUDGET_RECHECK_FRAMES)
            && self.can_add_arena(device)
        {
            self.retry_due = true;
        }
        while self
            .garbage
            .front()
            .is_some_and(|&(free_at, _)| free_at <= self.frame_seq)
        {
            self.garbage.pop_front().unwrap().1.destroy(device);
        }
        self.free_empty_arenas(device);
        self.refresh_alloc_order();
        self.compact(device);
        self.shrink_idle_staging(device);
        self.grow_staging_ahead(device);
    }

    /// Eternal: half a slot's staging buffer, the most one chunk may stage.
    fn staging_half(&self, slot: usize) -> usize {
        self.staging[slot].size() as usize / 2
    }

    /// Eternal: gives `slot` a full-size staging buffer when `meshes` hold
    /// more than half of its shrunk one (so none is dropped as too large).
    /// A slot already holding this frame's earlier uploads stays small
    /// rather than flushing them, which waited on the GPU: the batch ends
    /// where it fills, the rest go next frame, and [`Self::begin_frame`]
    /// grows that frame's slot first. Only a first mesh too large for the
    /// shrunk half, which no frame could stage, still flushes.
    fn regrow_staging(
        &mut self,
        device: &rhi::backend::Device,
        slot: usize,
        meshes: &[ChunkMeshData],
    ) {
        if !self.use_staging || self.staging[slot].size() >= STAGING_SIZE {
            return;
        }
        let bytes_of = |mesh: &ChunkMeshData| -> usize {
            mesh.sections
                .iter()
                .map(|section| section.vertices.bytes().len())
                .sum()
        };
        let half = self.staging_half(slot);
        if meshes.iter().map(bytes_of).sum::<usize>() <= half {
            return;
        }
        self.staging_wanted = true;
        if self.staging_used[slot] != (0, 0) {
            if meshes.first().is_some_and(|mesh| bytes_of(mesh) <= half) {
                return;
            }
            self.flush_now(device);
        }
        // Nothing reads the old one: its copies were flushed or never recorded.
        self.grow_staging(device, slot);
    }

    /// Eternal: swaps `slot`'s staging buffer, which no frame reads, for a
    /// full-size one.
    fn grow_staging(&mut self, device: &rhi::backend::Device, slot: usize) {
        eternal_core::slow_frames::count("staging_grown", 1);
        let grown = rhi::backend::Buffer::new(
            device,
            "staging",
            STAGING_SIZE,
            rhi::BufferUsages::COPY_SRC,
            rhi::MemoryLocation::staging(),
        );
        std::mem::replace(&mut self.staging[slot], grown).destroy(device);
    }

    /// Eternal: once a batch wanted a full-size staging buffer, grows the
    /// one the coming frame uploads into while it is empty and no frame
    /// reads it, ahead of the batch.
    fn grow_staging_ahead(&mut self, device: &rhi::backend::Device) {
        let slot = self.upload_slot();
        if !self.use_staging
            || !self.staging_wanted
            || self.staging[slot].size() >= STAGING_SIZE
            || self.staging_used[slot] != (0, 0)
            || self.staging_busy[slot] > self.frame_seq
        {
            return;
        }
        self.grow_staging(device, slot);
    }

    /// Eternal: after [`STAGING_IDLE`] without an upload, swaps each idle
    /// full-size staging buffer for a small one.
    fn shrink_idle_staging(&mut self, device: &rhi::backend::Device) {
        if !self.use_staging || self.last_staged.elapsed() < STAGING_IDLE {
            return;
        }
        self.staging_wanted = false;
        for slot in 0..STAGING_SLOTS {
            if self.staging[slot].size() <= STAGING_IDLE_SIZE
                || self.staging_used[slot] != (0, 0)
                || self.staging_busy[slot] > self.frame_seq
            {
                continue;
            }
            let small = rhi::backend::Buffer::new(
                device,
                "staging",
                STAGING_IDLE_SIZE,
                rhi::BufferUsages::COPY_SRC,
                rhi::MemoryLocation::staging(),
            );
            std::mem::replace(&mut self.staging[slot], small).destroy(device);
        }
    }

    /// Destroys doomed arenas no frame reads any more, and dooms the empty
    /// ones [`arenas_to_doom`] picks, as vanilla destroys an empty heap.
    fn free_empty_arenas(&mut self, device: &rhi::backend::Device) {
        let mut destroyed = false;
        for slot in self.arenas.iter_mut() {
            if slot
                .as_ref()
                .and_then(|a| a.doomed)
                .is_some_and(|at| at <= self.frame_seq)
            {
                if let Some(arena) = slot.take() {
                    arena.destroy(device);
                }
                destroyed = true;
            }
        }
        if destroyed {
            // The budget it held may take another arena now.
            self.retry_due = true;
            self.log_arenas("freed");
        }
        let live: Vec<(u16, bool)> = self
            .arenas
            .iter()
            .enumerate()
            .filter_map(|(id, slot)| live(slot).map(|arena| (id as u16, arena.is_empty())))
            .collect();
        for id in arenas_to_doom(&live, !self.waiting.is_empty()) {
            if let Some(arena) = self.arenas[id as usize].as_mut() {
                // Frames from here on skip it; earlier ones are done by then.
                arena.doomed = Some(self.frame_seq + MAX_FRAMES_IN_FLIGHT as u64);
            }
            if self.draining == Some(id) {
                self.stop_draining();
            }
        }
    }

    /// Leaves the draining arena to allocation again.
    fn stop_draining(&mut self) {
        self.draining = None;
        self.defragmenting = false;
    }

    /// Stops draining and waits a while before compacting again, as the
    /// room is wanted.
    fn back_off_compaction(&mut self) {
        self.stop_draining();
        self.compact_after = self.frame_seq + BACKOFF_FRAMES;
        self.compact_not_before = std::time::Instant::now() + BACKOFF_TIME;
    }

    /// Once the arenas' contents would fit one fewer, drains the emptiest
    /// into the rest, a bounded amount per frame, so freeing it can shrink
    /// the total. The copies are recorded as the frame starts.
    ///
    /// Not while columns are starved: they want the room, and the arena it
    /// frees would only be added back for them. Unless the room is
    /// [`Waitlist::fragmented`]: then the emptiest drains at any fill into
    /// the others' gaps, and stays whole for them, once per flagging.
    fn compact(&mut self, device: &rhi::backend::Device) {
        if !self.waiting.is_fragmented() {
            if !self.waiting.is_empty() {
                self.stop_draining();
                return;
            }
            if self.defragmenting {
                self.stop_draining();
            }
        }
        if self.frame_seq < self.compact_after
            || std::time::Instant::now() < self.compact_not_before
        {
            return;
        }
        let from = match self.draining {
            Some(id) => id,
            None => {
                let Some(id) = self.arena_to_drain() else {
                    return;
                };
                tracing::debug!("Compacting chunk arena {id}");
                self.draining = Some(id);
                self.defragmenting = self.waiting.is_fragmented();
                id
            }
        };

        let vertex_size = VERTEX_SIZE;
        let mut moved = 0;
        let mut no_room = false;
        // The arena's list is the sections in it; nothing lands in it while
        // it drains.
        let in_from: Vec<(u32, i32)> =
            self.lists
                .segments
                .get(from as usize)
                .map_or_else(Vec::new, |segment| {
                    segment
                        .metas
                        .iter()
                        .map(|m| (m.column, m.section as i32))
                        .collect()
                });
        for (column, section_index) in in_from {
            if moved >= COMPACT_VERTICES_PER_FRAME {
                break;
            }
            let (vtx_len, idx_len) = {
                let sec = self.lists.section_at(column, section_index);
                (sec.vtx_len, sec.idx_len)
            };
            let Some((to, vertex, index)) = alloc_in(
                &mut self.arenas,
                &self.alloc_order,
                Some(from),
                vtx_len,
                idx_len,
            ) else {
                tracing::debug!("No room to compact chunk arena {from}");
                no_room = true;
                break;
            };
            let relaid = self.lists.move_section(column, section_index, |sec| {
                self.pending_moves.push((
                    from,
                    (
                        to,
                        rhi::BufferCopy {
                            src_offset: sec.vertex_offset as u64 * vertex_size,
                            dst_offset: u64::from(vertex) * vertex_size,
                            size: u64::from(sec.vtx_len) * vertex_size,
                        },
                        rhi::BufferCopy {
                            src_offset: u64::from(sec.first_index) * INDEX_SIZE,
                            dst_offset: u64::from(index) * INDEX_SIZE,
                            size: u64::from(sec.idx_len) * INDEX_SIZE,
                        },
                    ),
                ));
                self.moved_from.push(sec.slice());
                sec.arena = to;
                sec.first_index = index;
                sec.vertex_offset = vertex as i32;
            });
            if relaid {
                self.ensure_meta_capacity(device);
            }
            moved += vtx_len;
        }
        eternal_core::slow_frames::count("compact_vertices", u64::from(moved));
        let drained = self.defragmenting
            && self
                .lists
                .segments
                .get(from as usize)
                .is_none_or(|segment| segment.metas.is_empty());
        if no_room || drained {
            if self.defragmenting {
                // Retried, the columns it was for take the room or flag it
                // again for the next drain.
                self.waiting.fragmented.clear();
                self.retry_due = true;
            }
            self.back_off_compaction();
        }
    }

    /// Free vertices and indices across the live arenas.
    fn free_room(&self) -> (u64, u64) {
        heaps_free(live_heaps(&self.arenas).into_iter())
    }

    fn arena_to_drain(&self) -> Option<u16> {
        // Eternal: an empty arena (the one kept back from dooming) has
        // nothing to drain.
        arena_to_drain(
            self.live_use()
                .filter(|&(_, vertices, indices)| vertices > 0 || indices > 0),
            self.arena_size,
            self.waiting.is_fragmented(),
        )
    }

    fn can_defragment(&self) -> bool {
        heaps_can_defragment(&live_heaps(&self.arenas), self.arena_size)
    }

    /// Each live arena as (id, vertices used, indices used).
    fn live_use(&self) -> impl Iterator<Item = (u16, u32, u32)> + '_ {
        self.arenas.iter().enumerate().filter_map(|(id, slot)| {
            live(slot).map(|a| (id as u16, a.vertices.used(), a.indices.used()))
        })
    }

    pub fn remove(&mut self, pos: &ChunkPos) {
        self.waiting.forget(*pos);
        self.take_column(*pos);
        self.bare_uploads.remove(pos);
    }

    /// Destroys every arena; the next upload makes them anew.
    fn drop_arenas(&mut self, device: &rhi::backend::Device) {
        for arena in self.arenas.drain(..).flatten() {
            arena.destroy(device);
        }
        self.alloc_order.clear();
        self.lists.segments.clear();
    }

    /// Arenas of `vertices`, at most `max` of them, so the harness fills
    /// them at a small render distance. A new size, or a cap under the
    /// arenas there are, drops every mesh and the arenas;
    /// returns whether it did. The caller waits for in-flight frames first.
    #[cfg(feature = "test-harness")]
    pub fn set_arena_limits(
        &mut self,
        device: &rhi::backend::Device,
        vertices: u32,
        max: usize,
    ) -> bool {
        self.max_arenas = max.clamp(1, MAX_ARENAS);
        let size = ArenaSize::new(vertices);
        if size == self.arena_size && self.arena_count() as usize <= self.max_arenas {
            return false;
        }
        self.arena_size = size;
        self.clear();
        self.drop_arenas(device);
        true
    }

    pub fn clear(&mut self) {
        self.lists.clear();
        self.column_visibility.clear();
        self.bare_uploads.clear();
        for arena in self.arenas.iter_mut().flatten() {
            arena.vertices.reset();
            arena.indices.reset();
        }
        self.pending_free.clear();
        self.pending_copies.clear();
        self.pending_moves.clear();
        self.moved_from.clear();
        self.staging_used = [(0, 0); STAGING_SLOTS];
        self.waiting = Waitlist::default();
        self.eye = None;
        self.stop_draining();
        self.fade_enabled = false;
    }

    /// A column not drawing its newest mesh, or none, for lack of room,
    /// nearer than the eviction frontier or with an arena to add for it: one
    /// that should fit.
    #[cfg(feature = "test-harness")]
    pub fn starved_column(&self, device: &rhi::backend::Device) -> Option<ChunkPos> {
        let can_add = self.can_add_arena(device);
        self.waiting
            .columns
            .keys()
            .find(|&&pos| can_add || !self.waiting.beyond(pos, self.eye))
            .copied()
    }

    /// Compaction has an arena to drain, or a drained one to free.
    #[cfg(feature = "test-harness")]
    pub fn compacting(&self) -> bool {
        self.draining.is_some()
            || self.arenas.iter().flatten().any(|a| a.doomed.is_some())
            || self.arena_to_drain().is_some()
    }

    /// Columns wait for room while the eye's own column draws inside the
    /// eviction frontier: too little room evicted far columns, not near ones.
    #[cfg(feature = "test-harness")]
    pub fn evicted(&self) -> Result<(), String> {
        if self.waiting.columns.is_empty() {
            return Err("no column waits for room".into());
        }
        let eye = self.eye.ok_or("nothing culled yet")?;
        let own = eye_column(eye);
        if self.lists.columns.get(&own).is_none() || self.waiting.beyond(own, self.eye) {
            return Err(format!(
                "the eye's column {own:?} isn't drawn inside the eviction frontier"
            ));
        }
        Ok(())
    }

    /// Where an arena's ranges overlap, if they do: live sections, slices
    /// awaiting reclaim and free ranges must never share a vertex or index.
    #[cfg(feature = "test-harness")]
    pub fn slice_overlap(&self) -> Option<String> {
        let mut ranges: Vec<[Vec<(u32, u32)>; 2]> = self
            .arenas
            .iter()
            .map(|slot| match slot {
                Some(a) => [
                    a.vertices.free_blocks().collect(),
                    a.indices.free_blocks().collect(),
                ],
                None => Default::default(),
            })
            .collect();
        let live = self
            .lists
            .columns
            .iter()
            .flat_map(|(_, c)| &c.sections)
            .map(SectionAlloc::slice);
        let retired = self
            .pending_free
            .iter()
            .map(|&(_, slice)| slice)
            .chain(self.moved_from.iter().copied());
        for slice in live.chain(retired) {
            let Some([vertex, index]) = ranges
                .get_mut(slice.arena as usize)
                .filter(|_| self.arenas[slice.arena as usize].is_some())
            else {
                return Some(format!("a slice in arena {}, which is gone", slice.arena));
            };
            vertex.push((slice.vertex_offset, slice.vertex_len));
            // Eternal: empty index ranges sit nowhere.
            if slice.index_len > 0 {
                index.push((slice.first_index, slice.index_len));
            }
        }
        ranges
            .into_iter()
            .enumerate()
            .flat_map(|(id, [vertex, index])| [(id, "vertex", vertex), (id, "index", index)])
            .find_map(|(id, pool, mut ranges)| {
                ranges.sort_unstable();
                ranges
                    .windows(2)
                    .find(|w| w[0].0 + w[0].1 > w[1].0)
                    .map(|w| {
                        format!(
                            "arena {id}'s {pool} ranges {:?} and {:?} overlap",
                            w[0], w[1]
                        )
                    })
            })
    }

    pub fn chunk_count(&self) -> u32 {
        self.lists.columns.len() as u32
    }

    /// Whether `pos`'s section `section` shows its block entities: not
    /// occluded and faded in (see [`block_entities_faded_in`]). Unlike
    /// vanilla's `visibleSections`, off-screen sections pass too, and the
    /// GPU clips what they draw.
    pub fn shows_block_entities(&self, pos: ChunkPos, section: i32) -> bool {
        let visible = self
            .chunk_visibility
            .get(&pos)
            .is_none_or(|mask| mask & section_bit(section) != 0);
        let uploaded_ms = self
            .lists
            .columns
            .get(&pos)
            .and_then(|column| column.sections.iter().find(|s| s.section_index == section))
            .map(|s| s.uploaded_ms)
            .or_else(|| self.bare_upload_ms(pos, section));
        visible
            && uploaded_ms.is_none_or(|ms| block_entities_faded_in(ms, self.now_ms(), self.fade_ms))
    }

    /// Eternal: reads the cull's counts back only while `wanted`.
    pub fn set_cull_stats(&mut self, wanted: bool) {
        self.cull_stats = wanted;
    }

    pub fn set_fade_ms(&mut self, fade_ms: u32) {
        self.fade_ms = fade_ms;
    }

    /// Push the CPU visibility graph's per-column visible-section masks.
    /// Columns not present default to fully visible, so the cull only omits
    /// sections the graph proved occluded.
    pub fn set_chunk_visibility(&mut self, vis: Arc<ChunkMasks>) {
        self.chunk_visibility = vis;
        for (slot, column) in self.lists.columns.iter() {
            self.column_visibility[slot as usize] = self
                .chunk_visibility
                .get(&column.pos)
                .copied()
                .unwrap_or(u32::MAX);
        }
        self.visibility_pending = MAX_FRAMES_IN_FLIGHT as u32;
    }

    /// The cull's view of the frame: the camera, the clock and the segments.
    fn frustum_data(
        &self,
        frustum: &[[f32; 4]; 6],
        anchor: DVec3,
        eye: DVec3,
        use_visibility: bool,
        light: Option<[f32; 3]>,
        box_extent: f32,
        view: Option<&[[f32; 4]; 6]>,
    ) -> FrustumData {
        let (view_planes, view_plane_count) = match (view, light) {
            (Some(view), Some(l)) if !rhi::perf_off("shadow_extrude") => {
                extruded_view_planes(view, l)
            }
            (Some(view), Some(l)) => {
                // The light-facing camera planes alone (Audit 9's cull).
                let mut out = [[0.0; 4]; 16];
                let mut n = 0;
                for p in view
                    .iter()
                    .filter(|p| p[0] * l[0] + p[1] * l[1] + p[2] * l[2] >= 0.0)
                {
                    out[n] = *p;
                    n += 1;
                }
                (out, n as u32)
            }
            _ => ([[0.0; 4]; 16], 0),
        };
        let mut data = FrustumData {
            planes: *frustum,
            chunk_count: self.lists.slots(),
            cam_block: anchor.as_ivec3().to_array(),
            frac: (eye - anchor).as_vec3().to_array(),
            now_ms: self.now_ms(),
            use_visibility: u32::from(use_visibility),
            fade_ms: self.fade_ms,
            box_extent,
            view_plane_count,
            arena_base: [[0; 4]; MAX_ARENAS / 4],
            arena_len: [[0; 4]; MAX_ARENAS / 4],
            light: light.map_or([0.0; 4], |l| [l[0], l[1], l[2], 1.0]), // Eternal:
            view_planes,
            split_distance: 0.0,
            far_offset: 0,
            _pad: [0; 2],
        };
        for (id, segment) in self.lists.segments.iter().enumerate() {
            data.arena_base[id / 4][id % 4] = segment.base;
            data.arena_len[id / 4][id % 4] = segment.metas.len() as u32;
        }
        data
    }

    /// Where eviction and the frontier measure from: the camera, which the
    /// loading screen moves before any cull.
    pub fn set_eye(&mut self, eye: DVec3) {
        if !self.waiting.is_empty()
            && self
                .eye
                .is_none_or(|last| eye_column(last) != eye_column(eye))
        {
            self.retry_due = true;
        }
        self.eye = Some(eye);
    }

    /// `anchor` must be the same `Camera::anchor()` this frame's
    /// `CameraUniform` was built with, so the cull's block/fraction split
    /// matches the vertex shader's.
    pub fn dispatch_cull(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        frustum: &[[f32; 4]; 6],
        anchor: DVec3,
        eye: DVec3,
    ) {
        use eternal_core::slow_frames as sf;
        let t = sf::start();
        self.set_eye(eye);
        self.record_uploads(encoder);
        sf::add_since("cull/record_uploads", t);
        if self.lists.columns.is_empty() {
            return;
        }

        // Front-to-back order is an early-Z optimization, so it follows the
        // camera a list per frame, once it has moved far enough.
        let t = sf::start();
        self.lists.sort_step(eye);
        sf::add_since("cull/sort_step", t);
        let t = sf::start();
        // Eternal: the water's order follows the lists, and the eye only
        // when it crosses a plane where two touching sections swap which is
        // farther ([`water_order_cell`]). The shown order is kept up to date
        // every frame: sections listed or dropped are patched in
        // ([`Lists::water_patch`]), moved slots refreshed. It is made afresh
        // at most every [`WATER_REORDER_EVERY`], on the water thread from a
        // copy of the shown order, and put in place when done, a frame or so
        // later ([`Lists::water_apply`]); until then the last order draws,
        // which the cap allows anyway. Made here, about 0.6 ms at 3,200
        // water sections, it was most of the slowest frames flying over the
        // sea. The first order, and one the patch can't keep within
        // [`MAX_ARENAS`] runs or after the lists were cleared, are still
        // made here; the lists are nearly empty then, or it is rare.
        let block = water_order_cell(eye);
        let order_here = move |store: &mut Self| {
            store.order_block = Some(block);
            store.water_ordered_at = Instant::now();
            store.water_patched = false;
            store
                .lists
                .water_order(eye, &mut store.water_runs, &mut store.order_words);
        };
        if self.order_block.is_none() {
            order_here(self);
            self.order_pending = MAX_FRAMES_IN_FLIGHT as u32;
        } else if self.lists.water_changed() {
            if self
                .lists
                .water_patch(eye, &mut self.water_runs, &mut self.order_words)
            {
                self.water_patched = true;
            } else {
                order_here(self);
            }
            self.order_pending = MAX_FRAMES_IN_FLIGHT as u32;
        } else if self.lists.water_slots_moved {
            self.lists.water_reslot(&mut self.order_words);
            self.order_pending = MAX_FRAMES_IN_FLIGHT as u32;
        }
        if let Some(done) = self.water_worker.try_result() {
            let t = sf::start();
            if self
                .lists
                .water_apply(&done, &mut self.water_runs, &mut self.order_words)
            {
                self.order_pending = MAX_FRAMES_IN_FLIGHT as u32;
            }
            self.water_worker.spare = done.water;
            sf::add_since("water/apply", t);
        }
        let due = self.water_ordered_at.elapsed() >= WATER_REORDER_EVERY;
        let stale = self.order_block != Some(block) || self.water_patched;
        if due && stale && !self.water_worker.busy && !self.lists.water_keys.is_empty() {
            let t = sf::start();
            self.order_block = Some(block);
            self.water_ordered_at = Instant::now();
            self.water_patched = false;
            let spare = std::mem::take(&mut self.water_worker.spare);
            let job = self
                .lists
                .water_snapshot(eye, &self.water_runs, &self.order_words, spare);
            self.water_worker.start(job);
            sf::add_since("water/snapshot", t);
        }
        sf::add_since("cull/water_order", t);
        let t = sf::start();
        if self.order_pending > 0 {
            self.order_buffers[frame].write(bytemuck::cast_slice(&self.order_words));
            self.order_pending -= 1;
        }
        sf::add_since("cull/order_write", t);
        let t = sf::start();
        let meta = &mut self.meta_buffers[frame];
        self.lists.write_pending(|offset, metas| {
            meta.write_at(offset, bytemuck::cast_slice(metas));
        });
        sf::add_since("cull/meta_write", t);
        let t = sf::start();
        if self.visibility_pending > 0 {
            self.visibility_buffers[frame].write(bytemuck::cast_slice(&self.column_visibility));
            self.visibility_pending -= 1;
        }
        sf::add_since("cull/visibility_write", t);
        let t = sf::start();

        // This frame slot's GPU work has completed (fence-waited at frame
        // start), so its readback holds the previous cull's totals: per layer,
        // the draws per arena then the indices per arena.
        if self.cull_stats {
            (self.last_draw_count, self.last_index_count) =
                self.count_readbacks[frame].read(|bytes| {
                    let words: &[u32] = bytemuck::cast_slice(bytes);
                    let (layers, _) = words.as_chunks::<{ 3 * MAX_ARENAS }>();
                    let mut draws = 0;
                    let mut indices = 0;
                    for (layer, counts) in layers.iter().enumerate() {
                        let (per_arena, rest) = counts.split_at(MAX_ARENAS);
                        let (per_arena_indices, far) = rest.split_at(MAX_ARENAS);
                        if layer != Layer::Translucent as usize {
                            draws += per_arena.iter().chain(far).sum::<u32>();
                        }
                        indices += per_arena_indices.iter().sum::<u32>();
                    }
                    (draws, indices)
                });
        }
        sf::add_since("cull/stats", t);
        let t = sf::start();
        let mut data = self.frustum_data(frustum, anchor, eye, true, None, 0.0, None);
        data.split_distance = self.split_distance;
        sf::add_since("cull/frustum_data", t);
        self.camera.cull(
            encoder,
            [&self.compute_pipeline, &self.order_pipeline],
            frame,
            &data,
            self.water_runs.len() as u32,
            !self.indirect_draw.count,
        );
        encoder.transition_buffers(rhi::BufferUse::StorageWrite, rhi::BufferUse::CopySrc);
        if self.cull_stats {
            let readback = self.count_readbacks[frame].handle();
            for (i, count) in self
                .camera
                .counts
                .iter()
                .map(|counts| &counts[frame])
                .enumerate()
            {
                encoder.copy_buffer(
                    count.handle(),
                    readback,
                    &[rhi::BufferCopy {
                        src_offset: 0,
                        dst_offset: i as u64 * COUNTS_SIZE,
                        size: COUNTS_SIZE,
                    }],
                );
            }
            encoder.transition_buffers(rhi::BufferUse::CopyDst, rhi::BufferUse::HostRead);
        }
        self.fade_enabled = true;
    }

    /// Culls every section, the camera's occluded ones too, against a shader
    /// pack's shadow view `frustum`, after this frame's
    /// [`Self::dispatch_cull`].
    #[allow(clippy::too_many_arguments)] // Eternal: the light direction
    pub fn dispatch_shadow_cull(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
        frustum: &[[f32; 4]; 6],
        anchor: DVec3,
        eye: DVec3,
        toward_light: [f32; 3], // Eternal:
        box_extent: Option<f32>,
        view: Option<&[[f32; 4]; 6]>,
    ) {
        if self.lists.columns.is_empty() {
            return;
        }
        let data = self.frustum_data(
            frustum,
            anchor,
            eye,
            false,
            Some(toward_light),
            box_extent.unwrap_or(0.0),
            view,
        );
        // Both culls write the sections' fade.
        encoder.transition_buffers(rhi::BufferUse::StorageWrite, rhi::BufferUse::StorageWrite);
        let shadow = self.shadow.get_or_insert_with(|| {
            DrawList::new(
                device,
                self.cull_layout,
                &self.meta_buffers,
                &self.visibility_buffers,
                &self.order_buffers,
                self.max_meta,
            )
        });
        shadow.cull(
            encoder,
            [&self.compute_pipeline, &self.order_pipeline],
            frame,
            &data,
            self.water_runs.len() as u32,
            !self.indirect_draw.count,
        );
    }

    /// Issue one render `layer`'s indirect draws for `view`, one call per
    /// arena over its segment of the draw lists; the caller binds the
    /// matching pipeline first. The layers share each arena's vertex/index
    /// buffers, the meta buffer and the cull-written draw lists.
    ///
    /// Eternal: water draws far to near across the arenas, in runs
    /// ([`Lists::water_order`], `water_order.comp`); within a section the
    /// mesher sorts the quads.
    pub fn draw_indirect(
        &self,
        pass: &rhi::backend::RenderPassEncoder,
        frame: usize,
        layer: Layer,
        view: View,
    ) {
        self.draw_indirect_with(pass, frame, layer, view, &mut |_, _| {});
    }

    /// Eternal: [`Self::draw_indirect`], calling `on_arena` with each
    /// arena's id and vertex buffer before its draws, for a shader pack to
    /// bind the vertices its terrain reads.
    pub fn draw_indirect_with(
        &self,
        pass: &rhi::backend::RenderPassEncoder,
        frame: usize,
        layer: Layer,
        view: View,
        on_arena: &mut dyn FnMut(u64, &rhi::backend::Buffer),
    ) {
        self.draw_band_with(pass, frame, layer, view, Band::All, on_arena);
    }

    /// Eternal: whether the camera's opaque layers come in two bands this
    /// frame ([`Self::set_split_distance`]).
    pub fn split(&self) -> bool {
        self.split_distance > 0.0
    }

    /// Eternal: from the next [`Self::dispatch_cull`], the camera's opaque
    /// sections reaching `distance` blocks from the eye (0 for none) draw in
    /// [`Band::Far`], the rest in [`Band::Near`].
    ///
    /// Eternal: the first split makes the camera's far band
    /// (`DrawList::far_band`), before the cull that writes it.
    pub fn set_split_distance(&mut self, device: &rhi::backend::Device, distance: f32) {
        self.split_distance = distance.max(0.0);
        if self.split() && !self.camera.far_band {
            // Frames in flight still read the old buffers through the old
            // groups; both go to the garbage, as when the lists grow.
            let mut garbage = Garbage::default();
            self.camera.far_band = true;
            self.camera.regrow(device, self.max_meta, &mut garbage);
            self.camera.bind(
                device,
                self.cull_layout,
                &self.meta_buffers,
                &self.visibility_buffers,
                &self.order_buffers,
                &mut garbage,
            );
            self.retire_garbage(garbage);
        }
    }

    /// [`Self::draw_indirect_with`] for one [`Band`] of an opaque layer's
    /// camera draws; the shadow view and water have only one.
    pub fn draw_band_with(
        &self,
        pass: &rhi::backend::RenderPassEncoder,
        frame: usize,
        layer: Layer,
        view: View,
        band: Band,
        on_arena: &mut dyn FnMut(u64, &rhi::backend::Buffer),
    ) {
        let split = view == View::Camera && layer != Layer::Translucent && self.split();
        let (near, far) = match band {
            _ if !split => (band != Band::Far, false),
            Band::All => (true, true),
            Band::Near => (true, false),
            Band::Far => (false, true),
        };
        if near {
            self.draw_list(pass, frame, layer, view, false, on_arena);
        }
        if far {
            self.draw_list(pass, frame, layer, view, true, on_arena);
        }
    }

    fn draw_list(
        &self,
        pass: &rhi::backend::RenderPassEncoder,
        frame: usize,
        layer: Layer,
        view: View,
        far: bool,
        on_arena: &mut dyn FnMut(u64, &rhi::backend::Buffer),
    ) {
        if self.lists.columns.is_empty() {
            return;
        }
        let list = match (view, &self.shadow) {
            (View::Camera, _) => &self.camera,
            (View::Shadow, Some(shadow)) => shadow,
            (View::Shadow, None) => return,
        };
        // Eternal: a list without the far band culled everything into the
        // near one.
        if far && !list.far_band {
            return;
        }
        let indirect = list.draws[layer as usize][frame].handle();
        let count = list.counts[layer as usize][frame].handle();
        // Binding 1: the meta buffer, read per instance for the section
        // origin + fade (indexed by `first_instance`).
        pass.set_vertex_buffer(1, self.meta_buffers[frame].handle());
        let stride = size_of::<DrawCommand>() as u32;
        if layer == Layer::Translucent {
            self.draw_water_runs(pass, indirect, count, on_arena);
            return;
        }
        for (id, (slot, segment)) in self.arenas.iter().zip(&self.lists.segments).enumerate() {
            let Some(arena) = live(slot).filter(|_| !segment.metas.is_empty()) else {
                continue;
            };
            // Binding 0: the arena's packed vertices.
            on_arena(arena.id, &arena.vertex_buffer);
            pass.set_vertex_buffer(0, arena.vertex_buffer.handle());
            pass.set_index_buffer(self.quad_indices.handle());
            // Eternal: an opaque layer's section draws in up to
            // `FACE_RUNS` runs of the faces that look at the camera.
            let runs = match layer {
                Layer::Solid | Layer::Cutout => FACE_RUNS as u32,
                Layer::Translucent => 1,
            };
            let max_draws = segment.metas.len() as u32 * runs;
            // Eternal: the far band's half starts past the near one's.
            let far_base = if far { list.capacity * FACE_RUNS } else { 0 } as u64;
            let offset = (u64::from(segment.base * runs) + far_base) * u64::from(stride);
            if self.indirect_draw.count {
                let counter = if far { 2 * MAX_ARENAS + id } else { id };
                let count_offset = (counter * size_of::<u32>()) as u64;
                pass.draw_indexed_indirect_count(
                    indirect,
                    offset,
                    count,
                    count_offset,
                    max_draws,
                    stride,
                );
            } else if self.indirect_draw.multi_draw {
                pass.draw_indexed_indirect(indirect, offset, max_draws, stride);
            } else {
                for i in 0..max_draws {
                    pass.draw_indexed_indirect(indirect, offset + u64::from(i * stride), 1, stride);
                }
            }
        }
    }

    /// Eternal: the water's runs in order, far to near, each from its arena
    /// (`water_order.comp` filled them and counted each run's draws in the
    /// per-arena counts).
    fn draw_water_runs(
        &self,
        pass: &rhi::backend::RenderPassEncoder,
        indirect: rhi::backend::BufferHandle,
        count: rhi::backend::BufferHandle,
        on_arena: &mut dyn FnMut(u64, &rhi::backend::Buffer),
    ) {
        let stride = size_of::<DrawCommand>() as u32;
        let mut bound = None;
        for (i, &(id, first, len)) in self.water_runs.iter().enumerate() {
            let Some(arena) = self.arenas.get(id as usize).and_then(live) else {
                continue;
            };
            if bound != Some(id) {
                on_arena(arena.id, &arena.vertex_buffer);
                pass.set_vertex_buffer(0, arena.vertex_buffer.handle());
                pass.set_index_buffer(self.quad_indices.handle());
                bound = Some(id);
            }
            let offset = u64::from(first) * u64::from(stride);
            if self.indirect_draw.count {
                let count_offset = (i * size_of::<u32>()) as u64;
                pass.draw_indexed_indirect_count(
                    indirect,
                    offset,
                    count,
                    count_offset,
                    len,
                    stride,
                );
            } else if self.indirect_draw.multi_draw {
                pass.draw_indexed_indirect(indirect, offset, len, stride);
            } else {
                for j in 0..len {
                    pass.draw_indexed_indirect(indirect, offset + u64::from(j * stride), 1, stride);
                }
            }
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        self.drop_arenas(device);
        for (_, garbage) in self.garbage.drain(..) {
            garbage.destroy(device);
        }
        util::destroy_buffers(device, &mut self.staging);
        util::destroy_buffers(device, &mut self.meta_buffers);
        util::destroy_buffers(device, &mut self.visibility_buffers);
        util::destroy_buffers(device, &mut self.order_buffers);
        for list in draw_lists(&mut self.camera, &mut self.shadow) {
            list.destroy(device);
        }
        util::destroy_buffers(device, &mut self.count_readbacks);

        self.quad_indices.destroy(device);
        self.compute_pipeline.destroy(device);
        self.order_pipeline.destroy(device);
        self.compute_layout.destroy(device);
        self.cull_layout.destroy(device);
    }
}

/// The front-to-back order of `metas` from `eye` ([`Lists::sort_step`]), as
/// `keys`: each meta's distance bits over its index, so `keys[i]`'s low
/// half is the index of the meta that goes at `i`. Returns the span `lo..hi`
/// outside which nothing moves, or `None` if the metas are in order already.
///
/// Eternal: the order is the stable sort by distance that sorted the metas
/// themselves: with the index in the key every key differs, so ties keep
/// their order as a stable sort keeps them. Sorting the 8-byte keys rather
/// than the 112-byte metas, each distance found once rather than per
/// comparison, and the sort's run detection makes a segment that is in
/// order but for a few newcomers at its end close to one pass.
fn sort_order(metas: &[ChunkMeta], eye: DVec3, keys: &mut Vec<u64>) -> Option<(usize, usize)> {
    keys.clear();
    keys.extend(metas.iter().enumerate().map(|(i, m)| {
        // Distances are never negative, so their bits sort as they do.
        (u64::from((m.center_dist_sq(eye) as f32).to_bits()) << 32) | i as u64
    }));
    if keys.is_sorted() {
        return None;
    }
    keys.sort();
    let stays = |(i, &k): (usize, &u64)| k as u32 as usize == i;
    let lo = keys.iter().enumerate().position(|p| !stays(p))?;
    let hi = keys.iter().enumerate().rposition(|p| !stays(p))? + 1;
    Some((lo, hi))
}

/// Eternal: a section with water, for [`Lists::water_order`].
#[derive(Clone, Copy)]
struct WaterSection {
    distance: f64,
    arena: u16,
    slot: u32,
    /// Its section coordinates.
    section: [i32; 3],
    /// Its column's slot and its section index, which find it again.
    key: (u32, i32),
}

/// Eternal: [`Lists::water_order`]'s order of `water`, listed in any order,
/// as indices into it: farthest first, ties by key, so the same sections
/// come out the same however they were listed (the worker's from the shown
/// order, the full one from the lists); each after its touching farther
/// ones ([`water_runs`]); and past [`MAX_ARENAS`] runs, each arena's as one
/// run.
fn water_order_indices(water: &[WaterSection]) -> Vec<u32> {
    use eternal_core::slow_frames as sf;
    let t = sf::start();
    let mut by_distance: Vec<u32> = (0..water.len() as u32).collect();
    by_distance.sort_unstable_by(|&a, &b| {
        let (a, b) = (&water[a as usize], &water[b as usize]);
        b.distance.total_cmp(&a.distance).then(a.key.cmp(&b.key))
    });
    let sorted: Vec<WaterSection> = by_distance.iter().map(|&i| water[i as usize]).collect();
    sf::add_since("water/sort", t);
    let t = sf::start();
    let mut order = water_runs(&sorted);
    sf::add_since("water/runs", t);
    if runs_of(&sorted, &order).len() > MAX_ARENAS {
        order.sort_by_key(|&i| sorted[i].arena);
    }
    order.into_iter().map(|i| by_distance[i]).collect()
}

/// Eternal: the words `water_order.comp` reads for sections in `order`, as
/// `(arena, slot)`: the runs of one arena, their count, the slots; and the
/// runs as `(arena, first, sections)`. The caller keeps the runs within
/// [`MAX_ARENAS`].
fn write_order(
    order: impl Iterator<Item = (u16, u32)>,
    runs: &mut Vec<(u16, u32, u32)>,
    words: &mut Vec<u32>,
) {
    runs.clear();
    words.clear();
    words.resize(ORDER_HEADER_WORDS, 0);
    for (i, (arena, slot)) in order.enumerate() {
        match runs.last_mut() {
            Some(run) if run.0 == arena => run.2 += 1,
            _ => runs.push((arena, i as u32, 1)),
        }
        words.push(slot);
    }
    debug_assert!(runs.len() <= MAX_ARENAS);
    for (i, &(_, first, len)) in runs.iter().take(MAX_ARENAS).enumerate() {
        words[2 * i] = first;
        words[2 * i + 1] = len;
    }
    words[2 * MAX_ARENAS] = runs.len() as u32;
}

/// Eternal: an order for the water thread to make
/// ([`Lists::water_snapshot`]).
struct WaterJob {
    id: u64,
    water: Vec<WaterSection>,
}

/// Eternal: a [`WaterJob`] done: its sections back, and their order as
/// indices into them.
struct WaterDone {
    id: u64,
    water: Vec<WaterSection>,
    order: Vec<u32>,
}

impl WaterJob {
    fn run(self) -> WaterDone {
        let order = water_order_indices(&self.water);
        WaterDone {
            id: self.id,
            water: self.water,
            order,
        }
    }
}

/// Eternal: the thread that makes the water's order afresh, so the frame
/// that wants it only copies the shown order's sections out and, a frame or
/// so later, the result in ([`Lists::water_apply`]); made on the render
/// thread it was about 0.6 ms at 3,200 water sections, the main 1% low cost
/// flying over the sea. Its own thread rather than the meshing pool, which
/// can be busy for longer than the order may wait; [`water_runs`]' scratch
/// stays warm there too. Started on first use, it ends with its sender.
#[derive(Default)]
struct WaterWorker {
    thread: Option<(
        crossbeam_channel::Sender<WaterJob>,
        crossbeam_channel::Receiver<WaterDone>,
    )>,
    /// An order is under way.
    busy: bool,
    /// The last order's sections, to fill again.
    spare: Vec<WaterSection>,
}

const WATER_THREAD_GONE: &str = "the water order thread panicked";

impl WaterWorker {
    fn start(&mut self, job: WaterJob) {
        let (jobs, _) = self.thread.get_or_insert_with(|| {
            let (jobs, rx) = crossbeam_channel::unbounded::<WaterJob>();
            let (tx, done) = crossbeam_channel::unbounded::<WaterDone>();
            std::thread::Builder::new()
                .name("water-order".into())
                .spawn(move || {
                    while let Ok(job) = rx.recv() {
                        if tx.send(job.run()).is_err() {
                            break;
                        }
                    }
                })
                .expect("failed to spawn the water order thread");
            (jobs, done)
        });
        jobs.send(job).expect(WATER_THREAD_GONE);
        self.busy = true;
    }

    fn try_result(&mut self) -> Option<WaterDone> {
        let (_, done) = self.thread.as_ref()?;
        let done = eternal_core::util::try_recv_live(done, WATER_THREAD_GONE)?;
        self.busy = false;
        Some(done)
    }
}

/// Eternal: `water` (sorted farthest first) in an order that keeps every
/// section after the touching ones (sharing a face, edge or corner) farther
/// than it, staying in one arena while any of its sections may go next
/// (farthest first among them), then moving to the arena whose farthest
/// ready section is farthest. As indices into `water`.
fn water_runs(water: &[WaterSection]) -> Vec<usize> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    // Eternal: kept between calls; the water is re-ordered every frame
    // sections stream in, and building these was a quarter of a pack
    // frame's CPU time at render distance 32.
    thread_local! {
        static SCRATCH: std::cell::Cell<WaterScratch> = std::cell::Cell::new(WaterScratch::default());
    }
    let mut scratch = SCRATCH.take();
    let WaterScratch {
        grid,
        edges,
        starts,
        waiting,
    } = &mut scratch;
    let index = WaterIndex::new(water, grid);
    // Per section, the nearer neighbours waiting on it (`edges` from
    // `starts[i]`), and how many farther ones it waits on.
    edges.clear();
    starts.clear();
    waiting.clear();
    waiting.resize(water.len(), 0);
    match &index {
        // Eternal: the grid has a cell of margin all round, so each
        // neighbour is the section's cell plus a fixed stride, with no
        // bounds checks; this was most of the order's 0.5 ms at 3,200
        // water sections.
        WaterIndex::Grid { min, dims } => {
            let strides = [(dims[1] * dims[2]) as isize, dims[2] as isize, 1];
            let mut offsets = [0isize; 27];
            let mut k = 0;
            for dx in -1..=1isize {
                for dy in -1..=1isize {
                    for dz in -1..=1isize {
                        offsets[k] = dx * strides[0] + dy * strides[1] + dz * strides[2];
                        k += 1;
                    }
                }
            }
            for (i, w) in water.iter().enumerate() {
                starts.push(edges.len() as u32);
                let cell = WaterIndex::padded_cell(w.section, *min, *dims) as isize;
                for off in offsets {
                    let j = grid[(cell + off) as usize];
                    if j != u32::MAX && j as usize > i {
                        edges.push(j);
                        waiting[j as usize] += 1;
                    }
                }
            }
            // Leave the grid all empty for the next call, without
            // clearing every cell of it.
            for w in water {
                grid[WaterIndex::padded_cell(w.section, *min, *dims)] = u32::MAX;
            }
        }
        WaterIndex::Map(_) => {
            for (i, w) in water.iter().enumerate() {
                starts.push(edges.len() as u32);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let n = [w.section[0] + dx, w.section[1] + dy, w.section[2] + dz];
                            if let Some(j) = index.get(n)
                                && j > i
                            {
                                edges.push(j as u32);
                                waiting[j] += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    starts.push(edges.len() as u32);
    let arenas = water
        .iter()
        .map(|w| w.arena as usize + 1)
        .max()
        .unwrap_or(0);
    let mut ready: Vec<BinaryHeap<Reverse<usize>>> =
        (0..arenas).map(|_| BinaryHeap::new()).collect();
    for (i, w) in water.iter().enumerate() {
        if waiting[i] == 0 {
            ready[w.arena as usize].push(Reverse(i));
        }
    }
    let mut order = Vec::with_capacity(water.len());
    let mut current = water.first().map_or(0, |w| w.arena as usize);
    while order.len() < water.len() {
        let next = match ready[current].pop() {
            Some(Reverse(i)) => i,
            None => {
                let Some(arena) = (0..arenas)
                    .filter_map(|a| ready[a].peek().map(|&Reverse(i)| (i, a)))
                    .min()
                    .map(|(_, a)| a)
                else {
                    break;
                };
                current = arena;
                continue;
            }
        };
        order.push(next);
        for &j in &edges[starts[next] as usize..starts[next + 1] as usize] {
            let j = j as usize;
            waiting[j] -= 1;
            if waiting[j] == 0 {
                ready[water[j].arena as usize].push(Reverse(j));
            }
        }
    }
    SCRATCH.set(scratch);
    order
}

/// Eternal: which side of every plane the eye is on where two touching
/// sections are equally far, so the water's order is made again only when
/// one of [`water_runs`]' constraints can change.
///
/// Sections `a` and `a + d` (`d` a step to a face, edge or corner
/// neighbour) have centers `16a + 8` and `16(a + d) + 8`; the eye is as far
/// from both where `d . eye = d . (16a + 8) + 8|d|^2`, which works out to
/// `d . eye` a multiple of 16 for every one of the 13 directions (up to
/// sign). So the floors of `d . eye / 16` say which of each touching pair is
/// farther.
fn water_order_cell(eye: DVec3) -> [i64; 13] {
    const DIRS: [[f64; 3]; 13] = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 0.0, 1.0],
        [1.0, 0.0, -1.0],
        [0.0, 1.0, 1.0],
        [0.0, 1.0, -1.0],
        [1.0, 1.0, 1.0],
        [1.0, 1.0, -1.0],
        [1.0, -1.0, 1.0],
        [1.0, -1.0, -1.0],
    ];
    DIRS.map(|d| ((d[0] * eye.x + d[1] * eye.y + d[2] * eye.z) / 16.0).floor() as i64)
}

/// Eternal: [`water_runs`]' lists, kept between calls.
#[derive(Default)]
struct WaterScratch {
    grid: Vec<u32>,
    edges: Vec<u32>,
    starts: Vec<u32>,
    waiting: Vec<u32>,
}

/// Eternal: each water section's index by its coordinates: a dense grid
/// over their bounds with one empty cell of margin on every side (kept all
/// `u32::MAX` between calls), or a map past [`WaterIndex::GRID_CELLS`].
enum WaterIndex {
    Grid { min: [i32; 3], dims: [usize; 3] },
    Map(HashMap<[i32; 3], usize>),
}

impl WaterIndex {
    /// Render distance 64's sections fit (129 x 24 x 129 cells, 1.6 MB).
    const GRID_CELLS: usize = 1 << 19;

    fn new(water: &[WaterSection], grid: &mut Vec<u32>) -> Self {
        let mut min = [i32::MAX; 3];
        let mut max = [i32::MIN; 3];
        for w in water {
            for a in 0..3 {
                min[a] = min[a].min(w.section[a]);
                max[a] = max[a].max(w.section[a]);
            }
        }
        // The margin: one empty cell before and after on each axis.
        let dims: [usize; 3] =
            std::array::from_fn(|a| (max[a] as i64 - min[a] as i64 + 3).max(0) as usize);
        let cells = dims.iter().try_fold(1usize, |n, &d| n.checked_mul(d));
        match cells {
            Some(cells) if !water.is_empty() && cells <= Self::GRID_CELLS => {
                if grid.len() < cells {
                    grid.resize(cells, u32::MAX);
                }
                for (i, w) in water.iter().enumerate() {
                    // A later section at the same place wins, as the map's
                    // insert did.
                    grid[Self::padded_cell(w.section, min, dims)] = i as u32;
                }
                Self::Grid { min, dims }
            }
            _ => Self::Map(
                water
                    .iter()
                    .enumerate()
                    .map(|(i, w)| (w.section, i))
                    .collect(),
            ),
        }
    }

    /// The cell of a section inside the bounds: one past `min` on each
    /// axis, for the margin.
    #[inline]
    fn padded_cell(at: [i32; 3], min: [i32; 3], dims: [usize; 3]) -> usize {
        let mut cell = 0;
        for a in 0..3 {
            cell = cell * dims[a] + (at[a] as i64 - min[a] as i64 + 1) as usize;
        }
        cell
    }

    /// The map's lookup; the grid is read by stride in [`water_runs`].
    #[inline]
    fn get(&self, at: [i32; 3]) -> Option<usize> {
        match self {
            Self::Grid { .. } => None,
            Self::Map(map) => map.get(&at).copied(),
        }
    }
}

/// Eternal: `order`'s runs of one arena, as `(arena, first, sections)`.
fn runs_of(water: &[WaterSection], order: &[usize]) -> Vec<(u16, u32, u32)> {
    let mut runs: Vec<(u16, u32, u32)> = Vec::new();
    for (i, &w) in order.iter().enumerate() {
        let arena = water[w].arena;
        match runs.last_mut() {
            Some(run) if run.0 == arena => run.2 += 1,
            _ => runs.push((arena, i as u32, 1)),
        }
    }
    runs
}

/// Per frame slot, a meta buffer of `draws` slots.
fn meta_buffers(device: &rhi::backend::Device, draws: usize) -> Vec<rhi::backend::Buffer> {
    util::create_per_frame_host_buffers(
        device,
        (draws * size_of::<ChunkMeta>()) as u64,
        rhi::BufferUsages::STORAGE | rhi::BufferUsages::VERTEX,
        "chunk_meta",
    )
}

/// Eternal: per frame slot, a water order buffer for `draws` meta slots.
fn order_buffers(device: &rhi::backend::Device, draws: usize) -> Vec<rhi::backend::Buffer> {
    util::create_per_frame_host_buffers(
        device,
        ((ORDER_HEADER_WORDS + draws) * size_of::<u32>()) as u64,
        rhi::BufferUsages::STORAGE,
        "water_order",
    )
}

/// Per frame slot, a visibility mask buffer of `columns` slots.
fn visibility_buffers(device: &rhi::backend::Device, columns: usize) -> Vec<rhi::backend::Buffer> {
    util::create_per_frame_host_buffers(
        device,
        (columns * size_of::<u32>()) as u64,
        rhi::BufferUsages::STORAGE,
        "column_visibility",
    )
}

/// Of the `loaded` columns, as (distance from the eye squared, position,
/// what they take), those to evict for `need`: the farthest first, all
/// farther than `limit`, until they free it, nearest last; and whether they
/// and the `free` room together hold it, with none when they don't. The free
/// room doesn't cut the victims short, as it may be split into gaps too
/// small to use.
fn eviction_victims(
    loaded: impl Iterator<Item = (f64, ChunkPos, Need)>,
    limit: f64,
    need: Need,
    (free_vertices, free_indices): (u64, u64),
) -> (Vec<(f64, ChunkPos)>, bool) {
    let mut far: Vec<_> = loaded.filter(|&(dist, ..)| dist > limit).collect();
    far.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let mut freed = Need::default();
    let mut victims = Vec::new();
    for (dist, pos, taken) in far {
        if need.fits_in(freed.vertices, freed.indices) {
            break;
        }
        freed.vertices += taken.vertices;
        freed.indices += taken.indices;
        victims.push((dist, pos));
    }
    let fits = need.fits_in(
        freed.vertices.saturating_add(free_vertices),
        freed.indices.saturating_add(free_indices),
    );
    if !fits {
        victims.clear();
    }
    (victims, fits)
}

/// Whether compaction, which only moves sections between arenas, can make
/// room: of two or more arenas of `size` with `used` (vertices, indices)
/// each, one's sections fit the others' free room.
fn compaction_can_help(used: &[(u32, u32)], size: ArenaSize) -> bool {
    let free = |&(v, i): &(u32, u32)| (u64::from(size.vertices - v), u64::from(size.indices - i));
    let (free_vertices, free_indices) = used
        .iter()
        .map(free)
        .fold((0, 0), |(v, i), (fv, fi)| (v + fv, i + fi));
    used.len() > 1
        && used.iter().any(|arena| {
            let (own_vertices, own_indices) = free(arena);
            u64::from(arena.0) <= free_vertices - own_vertices
                && u64::from(arena.1) <= free_indices - own_indices
        })
}

/// The `free` (vertices, indices), and `count` arenas of `size` more.
fn with_new_arenas((vertices, indices): (u64, u64), size: ArenaSize, count: u64) -> (u64, u64) {
    (
        vertices.saturating_add(u64::from(size.vertices).saturating_mul(count)),
        indices.saturating_add(u64::from(size.indices).saturating_mul(count)),
    )
}

/// Whether `need`'s largest section fits one of the (vertex, index)
/// `heaps`, or a `new_arena`.
fn fits_an_arena<'a>(
    need: Need,
    new_arena: Option<ArenaSize>,
    mut heaps: impl Iterator<Item = (&'a Tlsf, &'a Tlsf)>,
) -> bool {
    new_arena
        .is_some_and(|size| need.max_vertices <= size.vertices && need.max_indices <= size.indices)
        || heaps.any(|(vertices, indices)| {
            vertices.fits(need.max_vertices) && indices.fits(need.max_indices)
        })
}

/// A starved column, for [`columns_to_retry`].
struct Waiting {
    /// From the eye, squared.
    dist: f64,
    pos: ChunkPos,
    need: Need,
    /// Its largest section fits some arena.
    fits_an_arena: bool,
}

/// The starved columns to hand back, nearest first, each with whether it
/// claims the room (see [`Waitlist::claims`]), and the eviction frontier
/// after. Inside the frontier a column comes back, claiming, when it fits
/// the free vertices and indices, or when a loaded column farther out (the
/// farthest is at `farthest_loaded()`, asked at most once and only then) can
/// be evicted for it; either way the free room is its, so no farther column
/// takes it first. Past the frontier, only while no column holds a claim
/// (`claimed`, or one nearer in this pass) or was left short, and
/// [`FRONTIER_SLACK`] of an arena stays free after, moving the frontier out
/// past it, so the frontier doesn't swing back and forth as columns come and
/// go.
fn columns_to_retry(
    waiting: impl Iterator<Item = Waiting>,
    (mut free_vertices, mut free_indices): (u64, u64),
    mut frontier_sq: f64,
    claimed: bool,
    farthest_loaded: impl FnOnce() -> f64,
    arena: ArenaSize,
) -> (Vec<(ChunkPos, bool)>, f64, Vec<ChunkPos>) {
    let mut waiting: Vec<Waiting> = waiting.collect();
    waiting.sort_unstable_by(|a, b| a.dist.total_cmp(&b.dist));
    let farthest_loaded = std::cell::LazyCell::new(farthest_loaded);
    let mut retry = Vec::new();
    let mut held = claimed;
    let mut fragmented = Vec::new();
    for column in waiting {
        // With nothing to place it takes no room, wherever it is.
        if column.need.vertices == 0 {
            retry.push((column.pos, false));
            continue;
        }
        let past = column.dist >= frontier_sq;
        if past && held {
            break;
        }
        let (keep_vertices, keep_indices) = if past {
            (
                u64::from(arena.vertices) / FRONTIER_SLACK,
                u64::from(arena.indices) / FRONTIER_SLACK,
            )
        } else {
            (0, 0)
        };
        let room = column.need.fits_in(
            free_vertices.saturating_sub(keep_vertices),
            free_indices.saturating_sub(keep_indices),
        );
        if !(room && column.fits_an_arena) {
            if past {
                break;
            }
            held = true;
            if column.dist >= *farthest_loaded {
                if room {
                    fragmented.push(column.pos);
                }
                continue;
            }
        }
        free_vertices = free_vertices.saturating_sub(column.need.vertices);
        free_indices = free_indices.saturating_sub(column.need.indices);
        if past {
            frontier_sq = column.dist.next_up();
        } else {
            held = true;
        }
        retry.push((column.pos, !past));
    }
    (retry, frontier_sq, fragmented)
}

/// The arena compaction should drain, of the `live` ones as (id, vertices
/// used, indices used): the emptiest, once the others could hold everything
/// filled to [`COMPACT_FILL`], or at any fill to `defragment`.
fn arena_to_drain(
    live: impl Iterator<Item = (u16, u32, u32)>,
    arena: ArenaSize,
    defragment: bool,
) -> Option<u16> {
    let live: Vec<_> = live.collect();
    if live.len() < 2 {
        return None;
    }
    let emptiest = live.iter().min_by_key(|&&(_, v, _)| v).map(|&(id, ..)| id);
    if defragment {
        return emptiest;
    }
    let used_vertices: u64 = live.iter().map(|&(_, v, _)| u64::from(v)).sum();
    let used_indices: u64 = live.iter().map(|&(.., i)| u64::from(i)).sum();
    let room = (live.len() - 1) as f64 * COMPACT_FILL;
    if used_vertices as f64 > room * f64::from(arena.vertices)
        || used_indices as f64 > room * f64::from(arena.indices)
    {
        return None;
    }
    emptiest
}

/// Of the `live` arenas as (id, empty), those to doom: every empty one but
/// the last arena left, and none while columns are `waiting` for room, as
/// the arena would only be added back for them.
fn arenas_to_doom(live: &[(u16, bool)], waiting: bool) -> Vec<u16> {
    if waiting {
        return Vec::new();
    }
    let mut left = live.len();
    let mut doomed = Vec::new();
    for &(id, empty) in live {
        if left > 1 && empty {
            doomed.push(id);
            left -= 1;
        }
    }
    doomed
}

/// Where arenas live: device-local behind the staging buffer, or
/// host-visible.
fn arena_location(use_staging: bool) -> rhi::MemoryLocation {
    if use_staging {
        rhi::MemoryLocation::Device
    } else {
        rhi::MemoryLocation::Host
    }
}

/// An arena heap, in [`arena_location`]; a copy source and target, for
/// compaction.
fn create_pool(
    device: &rhi::backend::Device,
    use_staging: bool,
    label: &str,
    size: u64,
    usage: rhi::BufferUsages,
) -> Result<rhi::backend::Buffer, String> {
    let usage = usage | rhi::BufferUsages::COPY_SRC | rhi::BufferUsages::COPY_DST;
    let location = arena_location(use_staging);
    if use_staging {
        rhi::backend::Buffer::try_dedicated(device, label, size, usage, location)
    } else {
        rhi::backend::Buffer::try_new(device, label, size, usage, location)
    }
}

/// Which view's draw lists [`ChunkBufferStore::draw_indirect`] draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Camera,
    /// A shader pack's shadow pass.
    Shadow,
}

/// Eternal: buffers and bind groups retired together; see
/// [`ChunkBufferStore::retire_garbage`].
#[derive(Default)]
struct Garbage {
    buffers: Vec<rhi::backend::Buffer>,
    groups: Vec<rhi::backend::BindGroup>,
}

impl Garbage {
    fn destroy(self, device: &rhi::backend::Device) {
        for buffer in self.buffers {
            buffer.destroy(device);
        }
        util::destroy_bind_groups(device, self.groups);
    }
}

/// One view's cull: per frame slot, its frustum and the draw lists it
/// writes over the shared metas, a range and a draw count per arena and
/// [`Layer`].
struct DrawList {
    cull_sets: Vec<rhi::backend::BindGroup>,
    frustum_buffers: Vec<rhi::backend::Buffer>,
    /// By [`Layer`], then frame slot.
    draws: [Vec<rhi::backend::Buffer>; 3],
    counts: [Vec<rhi::backend::Buffer>; 3],
    /// Eternal: the sections the draws hold; the opaque layers' far band
    /// starts after that many ([`Band::Far`]).
    capacity: usize,
    /// Eternal: whether the opaque layers' draws have room for the far band.
    /// Only a shader pack that fades terrain by distance splits the camera's
    /// draws, so the band is made the first time one does
    /// ([`ChunkBufferStore::set_split_distance`]): without it the camera's
    /// opaque indirect buffers are half the size (7.5 MiB less at 16k meta
    /// slots, three frames).
    far_band: bool,
}

impl DrawList {
    fn new(
        device: &rhi::backend::Device,
        layout: rhi::backend::BindGroupLayout,
        meta: &[rhi::backend::Buffer],
        visibility: &[rhi::backend::Buffer],
        order: &[rhi::backend::Buffer],
        draws: usize,
    ) -> Self {
        let count = |name: &str| {
            util::create_per_frame_host_buffers(
                device,
                COUNTS_SIZE,
                rhi::BufferUsages::STORAGE
                    | rhi::BufferUsages::INDIRECT
                    | rhi::BufferUsages::COPY_SRC,
                name,
            )
        };
        let mut this = Self {
            cull_sets: vec![rhi::backend::BindGroup::default(); MAX_FRAMES_IN_FLIGHT],
            frustum_buffers: util::create_per_frame_host_buffers(
                device,
                FRUSTUM_SIZE,
                rhi::BufferUsages::UNIFORM,
                "frustum_ubo",
            ),
            draws: Default::default(),
            capacity: 0,
            far_band: false,
            counts: [
                count("draw_count"),
                count("draw_count_cutout"),
                count("draw_count_water"),
            ],
        };
        let mut none = Garbage::default();
        this.regrow(device, draws, &mut none);
        this.bind(device, layout, meta, visibility, order, &mut none);
        none.destroy(device);
        this
    }

    /// Remakes the per-frame indirect buffers to hold `draws`; the caller
    /// binds after.
    fn regrow(&mut self, device: &rhi::backend::Device, draws: usize, garbage: &mut Garbage) {
        self.capacity = draws;
        // Eternal: the opaque layers hold a near band, and a far one once
        // the view splits ([`Self::far_band`]).
        let opaque_runs = if self.far_band {
            2 * FACE_RUNS
        } else {
            FACE_RUNS
        };
        for ((buffers, name), runs) in self
            .draws
            .iter_mut()
            .zip([
                "indirect_cmds",
                "indirect_cmds_cutout",
                "indirect_cmds_water",
            ])
            .zip([opaque_runs, opaque_runs, 1])
        {
            let size = (draws * runs * size_of::<DrawCommand>()) as u64;
            garbage.buffers.append(buffers);
            // Eternal: the cull shader writes them and the draws read them;
            // the CPU never does, so they live in video memory, not host.
            *buffers = (0..MAX_FRAMES_IN_FLIGHT)
                .map(|_| {
                    rhi::backend::Buffer::new(
                        device,
                        name,
                        size,
                        rhi::BufferUsages::STORAGE
                            | rhi::BufferUsages::INDIRECT
                            | rhi::BufferUsages::COPY_DST,
                        rhi::MemoryLocation::Device,
                    )
                })
                .collect();
        }
    }

    /// Points each frame's cull group at its buffers.
    fn bind(
        &mut self,
        device: &rhi::backend::Device,
        layout: rhi::backend::BindGroupLayout,
        meta: &[rhi::backend::Buffer],
        visibility: &[rhi::backend::Buffer],
        order: &[rhi::backend::Buffer],
        garbage: &mut Garbage,
    ) {
        let storage = rhi::backend::BindingResource::storage;
        let uniform = rhi::backend::BindingResource::uniform;
        for i in 0..MAX_FRAMES_IN_FLIGHT {
            let draws = |layer: Layer| {
                let buffer = &self.draws[layer as usize][i];
                storage(buffer, buffer.size())
            };
            let counts = |layer: Layer| storage(&self.counts[layer as usize][i], COUNTS_SIZE);
            let bindings = [
                (0, storage(&meta[i], meta[i].size())),
                (1, uniform(&self.frustum_buffers[i], FRUSTUM_SIZE)),
                (2, draws(Layer::Solid)),
                (3, counts(Layer::Solid)),
                (4, draws(Layer::Cutout)),
                (5, counts(Layer::Cutout)),
                (6, draws(Layer::Translucent)),
                (7, counts(Layer::Translucent)),
                (8, storage(&visibility[i], visibility[i].size())),
                (9, storage(&order[i], order[i].size())),
            ];
            let old = std::mem::replace(
                &mut self.cull_sets[i],
                device.create_bind_group(layout, &bindings),
            );
            garbage.groups.push(old);
        }
    }

    /// Records the cull of every segment against `data`'s frustum into this
    /// frame slot's draw lists.
    /// `zero_indirect`: without drawIndirectCount the whole draw list is
    /// drawn, so slots the cull leaves unfilled must read as no-op draws.
    ///
    /// Eternal: then `order` lays the water draws of each of the `runs`
    /// out far to near.
    fn cull(
        &mut self,
        encoder: &rhi::backend::CommandEncoder,
        [pipeline, order]: [&rhi::backend::ComputePipeline; 2],
        frame: usize,
        data: &FrustumData,
        runs: u32,
        zero_indirect: bool,
    ) {
        let data = &FrustumData {
            far_offset: (self.capacity * FACE_RUNS) as u32,
            // Eternal: without room for the far band nothing may be written
            // there; every section then goes to the near one.
            split_distance: if self.far_band {
                data.split_distance
            } else {
                0.0
            },
            ..*data
        };
        self.frustum_buffers[frame].write(bytemuck::bytes_of(data));
        for counts in &mut self.counts {
            counts[frame].zero();
        }
        if zero_indirect {
            for draws in &self.draws {
                let buffer = &draws[frame];
                encoder.fill_buffer(buffer.handle(), 0, buffer.size(), 0);
            }
            encoder.transition_buffers(rhi::BufferUse::CopyDst, rhi::BufferUse::StorageWrite);
        }
        encoder.dispatch(
            pipeline,
            self.cull_sets[frame],
            &[],
            [data.chunk_count.div_ceil(64), 1, 1],
        );
        if runs > 0 {
            encoder.transition_buffers(rhi::BufferUse::StorageWrite, rhi::BufferUse::StorageWrite);
            encoder.dispatch(order, self.cull_sets[frame], &[], [runs, 1, 1]);
        }
        encoder.transition_buffers(rhi::BufferUse::StorageWrite, rhi::BufferUse::DrawInput);
    }

    fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.frustum_buffers);
        for buffers in self.draws.iter_mut().chain(&mut self.counts) {
            util::destroy_buffers(device, buffers);
        }
        util::destroy_bind_groups(device, self.cull_sets.drain(..));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::Entry;

    use super::*;

    /// Eternal: a caster whose shadow reaches into view stays inside every
    /// extruded plane; one off to the side of the view is cut.
    #[test]
    fn the_extruded_frustum_keeps_casters_that_shadow_the_view() {
        use glam::{Mat4, Vec3, Vec4};
        // A right-handed perspective (0..1 depth) looking along `dir`.
        let (near, far, f, aspect) = (0.05f32, 200.0f32, 1.0 / 0.6f32.tan(), 16.0f32 / 9.0);
        let proj = Mat4::from_cols(
            Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            Vec4::new(0.0, f, 0.0, 0.0),
            Vec4::new(0.0, 0.0, far / (near - far), -1.0),
            Vec4::new(0.0, 0.0, near * far / (near - far), 0.0),
        );
        let dir = Vec3::new(0.3, -0.2, -1.0).normalize();
        let side = dir.cross(Vec3::Y).normalize();
        let up = side.cross(dir);
        let view = Mat4::from_cols(
            Vec4::new(side.x, up.x, -dir.x, 0.0),
            Vec4::new(side.y, up.y, -dir.y, 0.0),
            Vec4::new(side.z, up.z, -dir.z, 0.0),
            Vec4::W,
        );
        let m = proj * view;
        let r = |i: usize| m.row(i);
        let planes: [[f32; 4]; 6] = [
            r(3) + r(0),
            r(3) - r(0),
            r(3) + r(1),
            r(3) - r(1),
            r(2),
            r(3) - r(2),
        ]
        .map(|p: Vec4| (p / p.truncate().length()).to_array());
        let inside = |planes: &[[f32; 4]], x: Vec3| {
            planes
                .iter()
                .all(|p| p[0] * x.x + p[1] * x.y + p[2] * x.z + p[3] >= -1e-3)
        };
        let mut seed = 7u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        for _ in 0..40 {
            let light = Vec3::new(next() - 0.5, next() * 0.9 + 0.1, next() - 0.5).normalize();
            let (out, n) = super::extruded_view_planes(&planes, light.to_array());
            let out = &out[..n as usize];
            for _ in 0..400 {
                let receiver = Vec3::new(next() - 0.5, next() - 0.5, next() - 0.5) * 300.0;
                if !inside(&planes, receiver) {
                    continue;
                }
                let caster = receiver + light * next() * 300.0;
                assert!(inside(out, caster), "{caster} shadows {receiver}");
            }
        }
        // Light straight above, camera looking along -z: a block far to the
        // side shadows nothing in view.
        let (out, n) = super::extruded_view_planes(&planes, [0.0, 1.0, 0.0]);
        assert!(!inside(&out[..n as usize], Vec3::new(500.0, 20.0, 0.0)));
    }

    #[test]
    fn a_batch_may_upload_for_a_quarter_of_the_gap_between_frames() {
        let ms = Duration::from_millis;
        // 30 fps, and uncapped, where the share is too short to flush in.
        assert_eq!(
            upload_budget(Duration::from_micros(33_332)),
            Duration::from_micros(8_333)
        );
        assert_eq!(
            upload_budget(Duration::from_micros(600)),
            Duration::from_micros(150)
        );
        // A hitch counts as the longest gap.
        assert_eq!(upload_budget(ms(100)), ms(25));
        assert_eq!(upload_budget(ms(2_000)), ms(25));
    }

    /// Every section's `meta_index` finds its own meta.
    fn indices_hold(lists: &Lists) {
        for (slot, column) in lists.columns.iter() {
            for section in &column.sections {
                let meta =
                    lists.segments[section.arena as usize].metas[section.meta_index as usize];
                assert_eq!(
                    (meta.column, meta.section),
                    (slot, section.section_index as u32)
                );
            }
        }
    }

    #[test]
    fn lists_keep_their_indices_through_removal_and_sorting() {
        let mut lists = Lists::default();
        let near = ChunkPos::new(0, 0);
        let far = ChunkPos::new(4, 0);
        lists.list(far, -64, [4, 5, 6], 0);
        lists.list(near, -64, [4, 5], 0);
        indices_hold(&lists);
        assert_eq!(lists.segments[0].metas.len(), 5);

        // The last meta moves into the gap.
        let dropped = lists.remove_sections(0, |s| s.section_index != 5);
        assert_eq!(dropped.len(), 1);
        assert_eq!(lists.segments[0].metas.len(), 4);
        indices_hold(&lists);

        // One step sorts the list front to back and keeps the indices.
        lists.sort_step(DVec3::new(8.0, 8.0, 8.0));
        indices_hold(&lists);
        let origins: Vec<i32> = lists.segments[0]
            .metas
            .iter()
            .map(|m| m.origin[0])
            .collect();
        assert_eq!(origins, [0, 0, 64, 64]);
        assert_eq!(lists.sort_at, Some(1));
        lists.sort_step(DVec3::new(8.0, 8.0, 8.0));
        assert_eq!(lists.sort_at, None);
    }

    /// Eternal: after sorts and dropped sections move only slots, the kept
    /// water order with its slots refreshed is the order made afresh.
    #[test]
    fn water_reslot_matches_a_fresh_order_after_slots_move() {
        let mut lists = Lists::default();
        for x in 0..6 {
            let pos = ChunkPos::new(x, x % 3);
            let slot = lists.columns.slot_or_insert(pos);
            for si in 0..4 {
                let mut section = SectionAlloc::synthetic(pos, -64, si, (x % 2) as u16);
                if (x + si) % 2 == 0 {
                    section.translucent_index_count = 6;
                }
                lists.insert(slot, section);
            }
        }
        let eye = DVec3::new(20.0, 0.0, 8.0);
        let (mut runs, mut words) = (Vec::new(), Vec::new());
        lists.water_order(eye, &mut runs, &mut words);
        // Sorting from elsewhere, and a dry section dropped, move water
        // slots without changing which sections have water.
        lists.sort_step(DVec3::new(-200.0, 0.0, 0.0));
        lists.sort_step(DVec3::new(-200.0, 0.0, 0.0));
        lists.remove_sections(0, |s| s.section_index != 1);
        // A section with water re-meshed into the same arena.
        let pos = ChunkPos::new(2, 2);
        let slot = lists.columns.slot(&pos).unwrap();
        let dropped = lists.remove_sections(slot, |s| s.section_index != 0);
        assert_eq!(dropped[0].translucent_index_count, 6);
        let mut again = SectionAlloc::synthetic(pos, -64, 0, 0);
        again.translucent_index_count = 6;
        lists.insert(slot, again);
        assert!(lists.water_slots_moved && !lists.water_changed());
        lists.water_reslot(&mut words);
        let (mut fresh_runs, mut fresh) = (Vec::new(), Vec::new());
        lists.water_order(eye, &mut fresh_runs, &mut fresh);
        assert_eq!(words, fresh);
        // Into another arena, the order is made afresh.
        let dropped = lists.remove_sections(slot, |s| s.section_index != 0);
        let mut moved = SectionAlloc::synthetic(pos, -64, 0, 1);
        moved.translucent_index_count = dropped[0].translucent_index_count;
        lists.insert(slot, moved);
        assert!(lists.water_changed());
    }

    /// Eternal: a patched water order holds the same sections, at their
    /// current slots, as one made afresh, with new sections first and runs
    /// that cover it all.
    #[test]
    fn water_patch_keeps_every_section_with_water() {
        let mut lists = Lists::default();
        for x in 0..6 {
            let pos = ChunkPos::new(x, x % 3);
            let slot = lists.columns.slot_or_insert(pos);
            for si in 0..4 {
                let mut section = SectionAlloc::synthetic(pos, -64, si, (x % 2) as u16);
                if (x + si) % 2 == 0 {
                    section.translucent_index_count = 6;
                }
                lists.insert(slot, section);
            }
        }
        let eye = DVec3::new(20.0, 0.0, 8.0);
        let (mut runs, mut words) = (Vec::new(), Vec::new());
        lists.water_order(eye, &mut runs, &mut words);
        // A new column with water, a column gone, and a section moved arena.
        let pos = ChunkPos::new(9, 1);
        let slot = lists.columns.slot_or_insert(pos);
        for si in 0..3 {
            let mut section = SectionAlloc::synthetic(pos, -64, si, 1);
            section.translucent_index_count = 6;
            lists.insert(slot, section);
        }
        let gone = lists.columns.slot(&ChunkPos::new(4, 1)).unwrap();
        lists.remove_sections(gone, |_| false);
        let moved_pos = ChunkPos::new(2, 2);
        let moved_slot = lists.columns.slot(&moved_pos).unwrap();
        let dropped = lists.remove_sections(moved_slot, |s| s.section_index != 0);
        let mut moved = SectionAlloc::synthetic(moved_pos, -64, 0, 1);
        moved.translucent_index_count = dropped[0].translucent_index_count;
        lists.insert(moved_slot, moved);
        assert!(lists.water_changed());
        assert!(lists.water_patch(eye, &mut runs, &mut words));
        assert!(!lists.water_changed());
        let (mut fresh_runs, mut fresh) = (Vec::new(), Vec::new());
        lists.water_order(eye, &mut fresh_runs, &mut fresh);
        let mut patched_slots = words[ORDER_HEADER_WORDS..].to_vec();
        let mut fresh_slots = fresh[ORDER_HEADER_WORDS..].to_vec();
        // The new column's three go first.
        let new_slots: Vec<u32> = (0..3).map(|si| lists.water_slot((slot, si)).1).collect();
        let mut first = patched_slots[..3].to_vec();
        first.sort();
        let mut want = new_slots.clone();
        want.sort();
        assert_eq!(first, want);
        patched_slots.sort();
        fresh_slots.sort();
        assert_eq!(patched_slots, fresh_slots);
        let covered: u32 = runs.iter().map(|r| r.2).sum();
        assert_eq!(covered as usize, patched_slots.len());
        assert_eq!(words[2 * MAX_ARENAS] as usize, runs.len());
    }

    /// Eternal: six columns of four sections over two arenas, every other
    /// section with water.
    fn wet_lists() -> Lists {
        let mut lists = Lists::default();
        for x in 0..6 {
            let pos = ChunkPos::new(x, x % 3);
            let slot = lists.columns.slot_or_insert(pos);
            for si in 0..4 {
                let mut section = SectionAlloc::synthetic(pos, -64, si, (x % 2) as u16);
                if (x + si) % 2 == 0 {
                    section.translucent_index_count = 6;
                }
                lists.insert(slot, section);
            }
        }
        lists
    }

    /// Eternal: what `dispatch_cull` does each frame to the shown water
    /// order: sections listed or dropped patched in, moved slots refreshed.
    fn keep_shown(
        lists: &mut Lists,
        eye: DVec3,
        runs: &mut Vec<(u16, u32, u32)>,
        words: &mut Vec<u32>,
    ) {
        if lists.water_changed() {
            assert!(lists.water_patch(eye, runs, words));
        } else if lists.water_slots_moved {
            lists.water_reslot(words);
        }
    }

    /// Eternal: the shown water order holds every listed section with water
    /// once, at its current slot, in runs of its current arena that cover
    /// it all.
    fn shown_order_holds(lists: &Lists, runs: &[(u16, u32, u32)], words: &[u32]) {
        let slots = &words[ORDER_HEADER_WORDS..];
        assert_eq!(slots.len(), lists.water_keys.len());
        assert_eq!(words[2 * MAX_ARENAS] as usize, runs.len());
        let mut at = 0;
        for (i, &(arena, first, len)) in runs.iter().enumerate() {
            assert_eq!((words[2 * i], words[2 * i + 1], first), (first, len, at));
            for p in first..first + len {
                let key = lists.water_keys[p as usize];
                assert_eq!(lists.water_slot(key), (arena, slots[p as usize]));
            }
            at += len;
        }
        assert_eq!(at as usize, slots.len());
        let mut listed: Vec<(u32, i32)> = lists
            .segments
            .iter()
            .flat_map(|s| &s.metas)
            .filter(|m| m.translucent_index_count != 0)
            .map(|m| (m.column, m.section as i32))
            .collect();
        listed.sort();
        let mut shown = lists.water_keys.clone();
        shown.sort();
        assert_eq!(shown, listed);
    }

    /// Eternal: the order the water thread makes from a snapshot of the
    /// shown one is the order made here, and one made here meanwhile drops
    /// it.
    #[test]
    fn water_order_off_thread_matches_the_full_one() {
        let mut lists = wet_lists();
        let (mut runs, mut words) = (Vec::new(), Vec::new());
        lists.water_order(DVec3::new(20.0, 0.0, 8.0), &mut runs, &mut words);
        let eye = DVec3::new(-30.0, -40.0, 70.0);
        let mut worker = WaterWorker::default();
        worker.start(lists.water_snapshot(eye, &runs, &words, Vec::new()));
        let started = Instant::now();
        let done = loop {
            if let Some(done) = worker.try_result() {
                break done;
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        };
        assert!(!worker.busy);
        assert!(lists.water_apply(&done, &mut runs, &mut words));
        shown_order_holds(&lists, &runs, &words);
        let keys = lists.water_keys.clone();
        let (mut fresh_runs, mut fresh) = (Vec::new(), Vec::new());
        lists.water_order(eye, &mut fresh_runs, &mut fresh);
        assert_eq!(runs, fresh_runs);
        assert_eq!(words, fresh);
        assert_eq!(keys, lists.water_keys);

        let done = lists.water_snapshot(eye, &runs, &words, Vec::new()).run();
        lists.water_order(eye, &mut runs, &mut words);
        let before = words.clone();
        assert!(!lists.water_apply(&done, &mut runs, &mut words));
        assert_eq!(words, before);
    }

    /// Eternal: sections that come and go while the water thread works,
    /// and slots that move, are all in the order it puts in place: those
    /// patched in first, the rest in its order.
    #[test]
    fn water_order_off_thread_keeps_what_changed_meanwhile() {
        let mut lists = wet_lists();
        let (mut runs, mut words) = (Vec::new(), Vec::new());
        let eye = DVec3::new(20.0, 0.0, 8.0);
        lists.water_order(eye, &mut runs, &mut words);
        let done = lists.water_snapshot(eye, &runs, &words, Vec::new()).run();
        // A column gone, and its slot taken by a new one with water at the
        // same section indices.
        let gone_pos = ChunkPos::new(4, 1);
        let gone = lists.columns.slot(&gone_pos).unwrap();
        lists.remove_sections(gone, |_| false);
        lists.columns.remove(&gone_pos);
        keep_shown(&mut lists, eye, &mut runs, &mut words);
        let pos = ChunkPos::new(9, 1);
        let slot = lists.columns.slot_or_insert(pos);
        assert_eq!(slot, gone);
        for si in 0..4 {
            let mut section = SectionAlloc::synthetic(pos, -64, si, 1);
            section.translucent_index_count = 6;
            lists.insert(slot, section);
        }
        keep_shown(&mut lists, eye, &mut runs, &mut words);
        // A section moved arena, and slots moved by sorting from elsewhere.
        let moved_pos = ChunkPos::new(2, 2);
        let moved_slot = lists.columns.slot(&moved_pos).unwrap();
        let dropped = lists.remove_sections(moved_slot, |s| s.section_index != 0);
        let mut moved = SectionAlloc::synthetic(moved_pos, -64, 0, 1);
        moved.translucent_index_count = dropped[0].translucent_index_count;
        lists.insert(moved_slot, moved);
        lists.sort_step(DVec3::new(-200.0, 0.0, 0.0));
        lists.sort_step(DVec3::new(-200.0, 0.0, 0.0));
        keep_shown(&mut lists, eye, &mut runs, &mut words);
        shown_order_holds(&lists, &runs, &words);

        assert!(lists.water_apply(&done, &mut runs, &mut words));
        shown_order_holds(&lists, &runs, &words);
        assert!(lists.water_keys[..4].iter().all(|k| k.0 == slot));
        let kept: Vec<(u32, i32)> = done
            .order
            .iter()
            .map(|&s| done.water[s as usize].key)
            .filter(|k| k.0 != gone)
            .collect();
        assert_eq!(lists.water_keys[4..], kept[..]);
    }

    /// Eternal: a test's random numbers below `n`.
    fn lcg(seed: u32) -> impl FnMut(u32) -> u32 {
        let mut seed = seed;
        move |n| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) % n
        }
    }

    /// Eternal: the key sort gives the order the stable sort of the metas
    /// themselves gave, on random lists and on lists nearly in order (sorted
    /// from an eye a few blocks away, a few newcomers at the end), and
    /// nothing outside the span it reports moves.
    #[test]
    fn sort_order_matches_the_stable_sort_of_the_metas() {
        let mut next = lcg(11);
        let mut keys = Vec::new();
        for round in 0..400 {
            let len = 1 + next(300) as usize;
            // A small world, so many sections tie on distance.
            let mut metas: Vec<ChunkMeta> = (0..len)
                .map(|i| {
                    let mut meta = ChunkMeta::instance([
                        (next(16) as i32 - 8) * 16,
                        (next(8) as i32 - 4) * 16,
                        (next(16) as i32 - 8) * 16,
                    ]);
                    meta.column = i as u32;
                    meta
                })
                .collect();
            let eye = DVec3::new(
                next(256) as f64 - 128.0 + 0.5,
                next(64) as f64 - 32.0,
                next(256) as f64 - 128.0 + 0.25,
            );
            if round % 2 == 1 {
                let near = eye
                    + DVec3::new(
                        next(9) as f64 - 4.0,
                        next(5) as f64 - 2.0,
                        next(9) as f64 - 4.0,
                    );
                metas.sort_by_key(|m| (m.center_dist_sq(near) as f32).to_bits());
                for _ in 0..next(4) {
                    let newcomer = metas.remove(next(len as u32) as usize);
                    metas.push(newcomer);
                }
            }
            let mut want = metas.clone();
            want.sort_by_key(|m| (m.center_dist_sq(eye) as f32).to_bits());
            let got: Vec<ChunkMeta> = match sort_order(&metas, eye, &mut keys) {
                None => metas.clone(),
                Some((lo, hi)) => {
                    assert!(lo < hi && hi <= len);
                    for (i, &k) in keys.iter().enumerate() {
                        assert!((lo..hi).contains(&i) || k as u32 as usize == i);
                    }
                    keys.iter().map(|&k| metas[k as u32 as usize]).collect()
                }
            };
            assert_eq!(got, want, "round {round}");
        }
    }

    /// Eternal: through sorts from a moving eye, columns streaming in and
    /// out, sections re-meshed in place or dropped and listed again (in
    /// their arena or another), and segments laid out anew, the shown water
    /// order kept from the tracked places holds every section with water at
    /// its current slot, as finding each in its column does; each sort step
    /// leaves its segment in order, uploads every meta it moved and keeps
    /// the indices.
    #[test]
    fn tracked_water_places_match_a_full_refresh() {
        let mut next = lcg(5);
        let mut lists = Lists::default();
        let mut eye = DVec3::new(80.0, -40.0, 80.0);
        let (mut runs, mut words) = (Vec::new(), Vec::new());
        let mut keys = Vec::new();
        let mut shown = false;
        let mut tracked = 0;
        for frame in 0..600 {
            for _ in 0..next(4) {
                let pos = ChunkPos::new(next(10) as i32, next(10) as i32);
                let Some(slot) = lists.columns.slot(&pos) else {
                    let slot = lists.columns.slot_or_insert(pos);
                    for si in 0..4 {
                        let mut section = SectionAlloc::synthetic(pos, -64, si, next(3) as u16);
                        if next(2) == 0 {
                            section.translucent_index_count = 6;
                        }
                        lists.insert(slot, section);
                    }
                    continue;
                };
                let si = next(4) as i32;
                match next(4) {
                    0 => {
                        lists.remove_sections(slot, |_| false);
                        lists.columns.remove(&pos);
                    }
                    1 => {
                        let arena = lists.section_at(slot, si).arena;
                        let mut section = SectionAlloc::synthetic(pos, -64, si, arena);
                        if next(2) == 0 {
                            section.translucent_index_count = 6;
                        }
                        lists.replace(slot, section);
                    }
                    _ => {
                        let dropped = lists.remove_sections(slot, |s| s.section_index != si);
                        let arena = if next(2) == 0 {
                            dropped[0].arena
                        } else {
                            next(3) as u16
                        };
                        let mut section = SectionAlloc::synthetic(pos, -64, si, arena);
                        section.translucent_index_count = dropped[0].translucent_index_count;
                        lists.insert(slot, section);
                    }
                }
            }
            eye += DVec3::new(
                next(7) as f64 - 3.0,
                next(3) as f64 - 1.0,
                next(7) as f64 - 3.0,
            ) * 0.75;

            let before: Vec<Vec<ChunkMeta>> =
                lists.segments.iter().map(|s| s.metas.clone()).collect();
            for segment in &mut lists.segments {
                segment.dirty = None;
            }
            let sort_at = lists.sort_at;
            lists.sort_step(eye);
            indices_hold(&lists);
            for (segment, before) in lists.segments.iter().zip(&before) {
                let (lo, hi) = segment.dirty.unwrap_or((0, 0));
                for (i, (now, was)) in segment.metas.iter().zip(before).enumerate() {
                    let marked = (lo as usize..hi as usize).contains(&i);
                    assert!(now == was || marked, "frame {frame}: {i} moved unmarked");
                }
            }
            if let Some(at) = lists.sort_at.filter(|_| lists.sort_at != sort_at) {
                let cam = lists.last_sort_cam.unwrap();
                assert!(sort_order(&lists.segments[at - 1].metas, cam, &mut keys).is_none());
            }

            // As `dispatch_cull` keeps the shown order.
            if !shown {
                lists.water_order(eye, &mut runs, &mut words);
                shown = true;
            } else if lists.water_changed() {
                tracked += u32::from(lists.water_at_ok);
                if !lists.water_patch(eye, &mut runs, &mut words) {
                    lists.water_order(eye, &mut runs, &mut words);
                }
            } else if lists.water_slots_moved {
                tracked += u32::from(lists.water_at_ok);
                lists.water_reslot(&mut words);
            }
            assert!(!lists.water_changed() && !lists.water_slots_moved);
            shown_order_holds(&lists, &runs, &words);
            if frame % 7 == 0 && !lists.water_keys.is_empty() {
                let done = lists.water_snapshot(eye, &runs, &words, Vec::new()).run();
                assert!(lists.water_apply(&done, &mut runs, &mut words));
                shown_order_holds(&lists, &runs, &words);
            }
        }
        // Most refreshes took the tracked way.
        assert!(tracked > 200, "{tracked}");
    }

    /// Eternal: a section re-meshed into its arena keeps its slot, so the
    /// list stays sorted and only that slot is uploaded again.
    #[test]
    fn a_replaced_section_keeps_its_slot() {
        let mut lists = Lists::default();
        let pos = ChunkPos::new(0, 0);
        lists.list(pos, -64, [0, 1, 2], 0);
        let slot = lists.columns.slot(&pos).unwrap();
        let eye = DVec3::new(8.0, -60.0, 8.0);
        lists.sort_step(eye);
        lists.sort_step(eye);
        let order: Vec<u32> = lists.segments[0].metas.iter().map(|m| m.section).collect();
        let listed_before = lists.listed_since_sort;
        lists.segments[0].dirty = None;
        let mut again = SectionAlloc::synthetic(pos, -64, 1, 0);
        again.vtx_len = 40;
        let old = lists.replace(slot, again);
        assert_eq!(old.section_index, 1);
        indices_hold(&lists);
        let after: Vec<u32> = lists.segments[0].metas.iter().map(|m| m.section).collect();
        assert_eq!(order, after);
        assert_eq!(lists.listed_since_sort, listed_before);
        let index = lists.section_at(slot, 1).meta_index;
        assert_eq!(lists.segments[0].dirty, Some((index, index + 1)));
        assert_eq!(lists.columns.by_slot(slot).vertices, {
            let sections = &lists.columns.by_slot(slot).sections;
            sections.iter().map(|s| u64::from(s.vtx_len)).sum::<u64>()
        });
        // Gaining water counts as a change to the water's order.
        let mut wet = SectionAlloc::synthetic(pos, -64, 2, 0);
        wet.translucent_index_count = 6;
        lists.replace(slot, wet);
        assert!(lists.water_changed());
    }

    #[test]
    fn block_entities_wait_for_their_section_to_fade_to_three_tenths() {
        assert!(block_entities_faded_in(0, 5, 1000));
        assert!(!block_entities_faded_in(1000, 1299, 1000));
        assert!(block_entities_faded_in(1000, 1300, 1000));
        assert!(block_entities_faded_in(1000, 1000, 0));
    }

    #[test]
    fn a_section_fades_from_its_first_upload() {
        // Re-meshed, or uploaded before the first cull: no fade.
        assert_eq!(fade_from(true, Some(500), 2000), 0);
        // Freshly revealed.
        assert_eq!(fade_from(false, None, 2000), 2000);
        // Meshed without geometry first: keeps fading from then.
        assert_eq!(fade_from(false, Some(500), 2000), 500);
    }

    #[test]
    fn a_sort_under_way_finishes_while_the_eye_moves() {
        let mut lists = Lists::default();
        let pos = ChunkPos::new(0, 0);
        for arena in 0..3 {
            lists.list(pos, -64, [arena * 2, arena * 2 + 1], arena as u16);
        }
        // The first sort runs even with the eye at the origin.
        lists.sort_step(DVec3::ZERO);
        assert_eq!(lists.sort_at, Some(1));
        // Moving on doesn't restart it before every list is sorted.
        lists.sort_step(DVec3::new(100.0, 0.0, 0.0));
        lists.sort_step(DVec3::new(200.0, 0.0, 0.0));
        assert_eq!(lists.sort_at, Some(3));
        lists.sort_step(DVec3::new(300.0, 0.0, 0.0));
        assert_eq!(lists.sort_at, None);
        // Then the next starts from where the eye is.
        lists.sort_step(DVec3::new(400.0, 0.0, 0.0));
        assert_eq!(lists.sort_at, Some(1));
        assert_eq!(lists.last_sort_cam, Some(DVec3::new(400.0, 0.0, 0.0)));
    }

    #[test]
    fn sections_listed_since_are_sorted_in_once_things_settle() {
        let mut lists = Lists::default();
        let pos = ChunkPos::new(0, 0);
        lists.list(pos, -64, [0, 1], 0);
        // The first sort.
        lists.sort_step(DVec3::ZERO);
        lists.sort_step(DVec3::ZERO);
        assert_eq!(lists.sort_at, None);
        // A newcomer waits out the settle, then a sort starts from here.
        lists.list(ChunkPos::new(1, 0), -64, [0, 1], 0);
        for _ in 0..SORT_NEWCOMERS_AFTER - 1 {
            lists.sort_step(DVec3::ZERO);
            assert_eq!(lists.sort_at, None);
        }
        lists.sort_step(DVec3::ZERO);
        assert_eq!(lists.sort_at, Some(1));
    }

    #[test]
    fn water_keeps_after_its_farther_neighbours_but_groups_by_arena() {
        let section = |distance: f64, arena: u16, x: i32| WaterSection {
            distance,
            arena,
            slot: x as u32,
            section: [x, 3, 0],
            key: (0, 0),
        };
        // A row of sections farthest first, alternating arenas, then a
        // lone one far off in arena 0.
        let water = [
            section(9.0, 0, 0),
            section(8.0, 1, 1),
            section(7.0, 0, 2),
            section(6.0, 1, 3),
            section(5.0, 0, 20),
        ];
        let order = water_runs(&water);
        // Touching ones keep far before near.
        let rank = |i: usize| order.iter().position(|&o| o == i).unwrap();
        for i in 0..3 {
            assert!(rank(i) < rank(i + 1), "{order:?}");
        }
        // The lone one rides along with the first run of arena 0.
        assert_eq!(order, [0, 4, 1, 2, 3]);
        assert_eq!(runs_of(&water, &order).len(), 4);
    }

    #[test]
    fn segments_lie_back_to_back_with_headroom() {
        let mut lists = Lists::default();
        let pos = ChunkPos::new(0, 0);
        lists.list(pos, -64, [0, 1], 0);
        lists.list(pos, -64, [2], 2);
        let layout: Vec<(u32, u32, usize)> = lists
            .segments
            .iter()
            .map(|s| (s.base, s.cap, s.metas.len()))
            .collect();
        assert_eq!(layout, [(0, 64, 2), (64, 64, 0), (128, 64, 1)]);
        assert_eq!(lists.slots(), 192);

        // Filling a segment lays them out anew, doubling it.
        lists.list(pos, -64, 3..66, 0);
        assert_eq!(lists.segments[0].cap, 128);
        assert_eq!(lists.segments[2].base, 192);
        indices_hold(&lists);

        // A frame's pending write covers the slots that changed, cleared
        // slots included, for each frame slot in flight: the live slots, then
        // zeros for the ones past each segment's end.
        let mut writes = Vec::new();
        lists.write_pending(|offset, metas| writes.push((offset, metas.len())));
        let meta = size_of::<ChunkMeta>();
        assert_eq!(
            writes,
            [
                (0, 65),
                (65 * meta, 63),
                (128 * meta, 64),
                (192 * meta, 1),
                (193 * meta, 63)
            ]
        );
        for _ in 1..MAX_FRAMES_IN_FLIGHT {
            lists.write_pending(|_, _| {});
        }
        lists.remove_sections(0, |s| s.section_index != 2);
        writes.clear();
        lists.write_pending(|offset, metas| writes.push((offset, metas.len())));
        assert_eq!(writes, [(192 * meta, 1)]);
        lists.write_pending(|offset, metas| writes.push((offset, metas.len())));
        assert_eq!(writes, [(192 * meta, 1), (192 * meta, 1)]);
    }

    fn need(vertices: u64) -> Need {
        let indices = vertices / 2 * 3;
        Need {
            vertices,
            indices,
            max_vertices: vertices as u32,
            max_indices: indices as u32,
        }
    }

    #[test]
    fn eviction_takes_the_farthest_until_the_need_is_met() {
        let loaded = [
            (1.0, ChunkPos::new(1, 0), need(100)),
            (9.0, ChunkPos::new(3, 0), need(100)),
            (4.0, ChunkPos::new(2, 0), need(100)),
            (16.0, ChunkPos::new(4, 0), need(100)),
        ];
        let far = vec![(16.0, ChunkPos::new(4, 0)), (9.0, ChunkPos::new(3, 0))];
        assert_eq!(
            eviction_victims(loaded.into_iter(), 2.0, need(150), (0, 0)),
            (far.clone(), true)
        );
        // Never one nearer than the column it's for, and none when the
        // farther ones can't free enough.
        assert_eq!(
            eviction_victims(loaded.into_iter(), 8.0, need(1000), (0, 0)),
            (vec![], false)
        );
        // Free room counts toward the need but evicts no fewer.
        assert_eq!(
            eviction_victims(loaded.into_iter(), 8.0, need(1000), (800, u64::MAX)),
            (far, true)
        );
        // Nothing farther, but room in total: what failed was the gaps.
        assert_eq!(
            eviction_victims(loaded.into_iter(), 16.0, need(100), (100, u64::MAX)),
            (vec![], true)
        );
        assert_eq!(
            eviction_victims(loaded.into_iter(), 0.0, Need::default(), (0, 0)),
            (vec![], true)
        );
    }

    fn waiting(dist: f64, x: i32, vertices: u64) -> Waiting {
        Waiting {
            dist,
            pos: ChunkPos::new(x, 0),
            need: need(vertices),
            fits_an_arena: true,
        }
    }

    #[test]
    fn starved_columns_inside_the_frontier_come_back_for_eviction() {
        let free = (100, 150);
        // The near one fits; the next doesn't, but a farther loaded column
        // can be evicted for it.
        let (retry, frontier, _) = columns_to_retry(
            [waiting(1.0, 1, 50), waiting(4.0, 2, 500)].into_iter(),
            free,
            100.0,
            false,
            || 9.0,
            ARENA_SIZE,
        );
        assert_eq!(
            retry,
            [(ChunkPos::new(1, 0), true), (ChunkPos::new(2, 0), true)]
        );
        assert_eq!(frontier, 100.0);
        // One coming back for eviction keeps the free room from a farther
        // one, past the frontier, that would fit it otherwise.
        let slack = u64::from(ARENA_SIZE.vertices) / FRONTIER_SLACK;
        let (retry, frontier, _) = columns_to_retry(
            [waiting(4.0, 2, slack + 11), waiting(200.0, 9, 1)].into_iter(),
            (slack + 10, u64::MAX),
            100.0,
            false,
            || 300.0,
            ARENA_SIZE,
        );
        assert_eq!(retry, [(ChunkPos::new(2, 0), true)]);
        assert_eq!(frontier, 100.0);
        // Nothing loaded farther out, so it waits.
        let (retry, _, fragmented) = columns_to_retry(
            [waiting(4.0, 2, 500)].into_iter(),
            free,
            100.0,
            false,
            || 1.0,
            ARENA_SIZE,
        );
        assert!(retry.is_empty());
        assert!(fragmented.is_empty());
    }

    /// Room enough in total but no gap for the largest section, and nothing
    /// farther to evict: compaction has to make it room.
    #[test]
    fn a_column_with_room_split_too_small_asks_for_compaction() {
        let split = Waiting {
            fits_an_arena: false,
            ..waiting(4.0, 2, 50)
        };
        let (retry, _, fragmented) = columns_to_retry(
            [split].into_iter(),
            (100, 150),
            100.0,
            false,
            || 1.0,
            ARENA_SIZE,
        );
        assert!(retry.is_empty());
        assert_eq!(fragmented, [ChunkPos::new(2, 0)]);
    }

    /// The evicting column's room, free in total but split too small for it,
    /// isn't handed to the column it evicted while it holds a claim, or the
    /// two evict each other for good.
    #[test]
    fn columns_past_the_frontier_wait_for_nearer_claims() {
        let slack = u64::from(ARENA_SIZE.vertices) / FRONTIER_SLACK;
        let free = (slack + 1000, u64::MAX);
        let evicted = || [waiting(200.0, 9, 100)].into_iter();
        // A claim from an earlier pass holds it back.
        let (retry, frontier, _) =
            columns_to_retry(evicted(), free, 100.0, true, || 300.0, ARENA_SIZE);
        assert!(retry.is_empty());
        assert_eq!(frontier, 100.0);
        // So does a nearer column handed back in this pass, though both fit.
        let both = [waiting(4.0, 2, 100), waiting(200.0, 9, 100)].into_iter();
        let (retry, ..) = columns_to_retry(both, free, 100.0, false, || 300.0, ARENA_SIZE);
        assert_eq!(retry, [(ChunkPos::new(2, 0), true)]);
        // And one nearer left short, with nothing farther to evict.
        let short = [waiting(4.0, 2, u64::MAX / 4), waiting(200.0, 9, 100)].into_iter();
        let (retry, ..) = columns_to_retry(short, free, 100.0, false, || 1.0, ARENA_SIZE);
        assert!(retry.is_empty());
        // Once nothing nearer holds it, it comes back without a claim.
        let (retry, ..) = columns_to_retry(evicted(), free, 100.0, false, || 300.0, ARENA_SIZE);
        assert_eq!(retry, [(ChunkPos::new(9, 0), false)]);
    }

    #[test]
    fn compaction_helps_while_an_arena_fits_the_others_free_room() {
        let size = ArenaSize::with_indices(1000);
        let used = |vertices: u32| (vertices, vertices / 2 * 3);
        assert!(!compaction_can_help(&[used(100)], size));
        assert!(compaction_can_help(&[used(500), used(500)], size));
        // The emptiest holds more than the others have free.
        assert!(!compaction_can_help(
            &[used(880), used(880), used(940)],
            size
        ));
        assert!(compaction_can_help(
            &[used(100), used(880), used(940)],
            size
        ));
    }

    #[test]
    fn columns_with_nothing_to_place_always_come_back() {
        let pos = ChunkPos::new(3, 0);
        let empty = Waiting {
            dist: 9.0,
            pos,
            need: Need::default(),
            fits_an_arena: false,
        };
        let (retry, frontier_sq, _) = columns_to_retry(
            [empty].into_iter(),
            (0, 0),
            4.0,
            true,
            || 1.0,
            ArenaSize::with_indices(4096),
        );
        assert_eq!(retry, [(pos, false)]);
        assert_eq!(frontier_sq, 4.0);
    }

    #[test]
    fn starved_columns_past_the_frontier_need_slack() {
        let slack = u64::from(ARENA_SIZE.vertices) / FRONTIER_SLACK;
        let free = (slack + 100, u64::MAX);
        let (retry, frontier, _) = columns_to_retry(
            [
                waiting(25.0, 5, 100),
                waiting(36.0, 6, 100),
                waiting(49.0, 7, 1),
            ]
            .into_iter(),
            free,
            16.0,
            false,
            || f64::INFINITY,
            ARENA_SIZE,
        );
        // The first fits with the slack left and moves the frontier past it;
        // the second doesn't, and nothing farther comes back.
        assert_eq!(retry, [(ChunkPos::new(5, 0), false)]);
        assert_eq!(frontier, 25.0f64.next_up());
    }

    #[test]
    fn compaction_drains_the_emptiest_once_the_rest_hold_it() {
        let quarter = ARENA_SIZE.vertices / 4;
        let drain = |live: &[(u16, u32, u32)], defragment| {
            arena_to_drain(live.iter().copied(), ARENA_SIZE, defragment)
        };
        assert_eq!(drain(&[(0, quarter, 0)], false), None);
        assert_eq!(
            drain(&[(0, quarter * 2, 0), (3, quarter / 2, 0)], false),
            Some(3)
        );
        assert_eq!(drain(&[(0, quarter * 3, 0), (3, quarter, 0)], false), None);
        // Fragmented room drains the emptiest whatever the fill.
        assert_eq!(
            drain(&[(0, quarter * 3, 0), (3, quarter, 0)], true),
            Some(3)
        );
        assert_eq!(drain(&[(0, quarter, 0)], true), None);
    }

    #[test]
    fn retrying_columns_that_fit_never_walks_the_loaded_ones() {
        let (retry, ..) = columns_to_retry(
            [waiting(1.0, 1, 50)].into_iter(),
            (100, 150),
            100.0,
            false,
            || panic!("asked for the farthest loaded column"),
            ARENA_SIZE,
        );
        assert_eq!(retry, [(ChunkPos::new(1, 0), true)]);
    }

    #[test]
    fn empty_arenas_but_one_are_doomed_unless_columns_wait() {
        let live = [(0, true), (2, false), (5, true), (7, true)];
        assert_eq!(arenas_to_doom(&live, false), [0, 5, 7]);
        assert_eq!(arenas_to_doom(&[(0, true), (1, true)], false), [0]);
        assert!(arenas_to_doom(&[(0, true)], false).is_empty());
        assert!(arenas_to_doom(&live, true).is_empty());
    }

    /// Fragmentation lasts while the column it starves waits, not while
    /// any column does.
    #[test]
    fn fragmentation_goes_with_its_column() {
        let (split, other) = (ChunkPos::new(1, 0), ChunkPos::new(2, 0));
        let mut waiting = Waitlist::default();
        waiting.starve(split, sized([0]));
        waiting.starve(other, sized([0]));
        waiting.fragmented.insert(split);
        assert!(waiting.is_fragmented());
        waiting.hand_back(split, true);
        assert!(!waiting.is_fragmented());

        waiting.fragmented.insert(other);
        waiting.forget(other);
        assert!(!waiting.is_fragmented());
    }

    fn heap_refs(heaps: &[(Tlsf, Tlsf)]) -> Vec<(&Tlsf, &Tlsf)> {
        heaps.iter().map(|(v, i)| (v, i)).collect()
    }

    /// An arena, and a vertex and an index offset in it.
    type Slot = (usize, u32, u32);

    /// A drawn section's slot and lens.
    type Placed = (usize, u32, u32, SliceLens);

    /// The store's uploads, eviction and retries without the GPU: arenas
    /// are bare heaps, retired slices free at once, and a handed-back column
    /// re-meshes by the next frame. Its choices go through the waitlist,
    /// eviction and retry functions the store's do. Not modelled: arenas
    /// doomed or taken back, the backoff after a failed add, and compaction
    /// with its drains, which the arena scripts cover.
    struct Sim {
        size: ArenaSize,
        max_arenas: usize,
        heaps: Vec<(Tlsf, Tlsf)>,
        /// Each loaded column's newest mesh, per section.
        meshes: HashMap<ChunkPos, HashMap<i32, SliceLens>>,
        drawn: HashMap<ChunkPos, HashMap<i32, Placed>>,
        /// Meshes due next frame: handed back, or new.
        pending: Vec<(ChunkPos, HashSet<i32>)>,
        waiting: Waitlist,
        eye: DVec3,
        retry_due: bool,
        frame: u64,
        handed_back: usize,
    }

    impl Sim {
        fn new(vertices: u32) -> Self {
            Self {
                size: ArenaSize::with_indices(vertices),
                max_arenas: 2,
                heaps: Vec::new(),
                meshes: HashMap::new(),
                drawn: HashMap::new(),
                pending: Vec::new(),
                waiting: Waitlist::default(),
                eye: DVec3::new(8.0, 0.0, 8.0),
                retry_due: false,
                frame: 0,
                handed_back: 0,
            }
        }

        fn free_room(&self) -> (u64, u64) {
            heaps_free(heap_refs(&self.heaps).into_iter())
        }

        fn alloc_in(heaps: &mut [(Tlsf, Tlsf)], (v, i): SliceLens) -> Option<Slot> {
            heaps
                .iter_mut()
                .enumerate()
                .find_map(|(id, (hv, hi))| alloc_pair(hv, hi, v, i).map(|(vo, io)| (id, vo, io)))
        }

        fn alloc(&mut self, lens: SliceLens) -> Option<Slot> {
            if let Some(found) = Self::alloc_in(&mut self.heaps, lens) {
                return Some(found);
            }
            if self.heaps.len() >= self.max_arenas {
                return None;
            }
            self.heaps
                .push((Tlsf::new(self.size.vertices), Tlsf::new(self.size.indices)));
            Self::alloc_in(&mut self.heaps, lens)
        }

        fn free(&mut self, (id, vo, io): Slot) {
            self.heaps[id].0.free(vo);
            self.heaps[id].1.free(io);
        }

        fn can_defragment(&self) -> bool {
            heaps_can_defragment(&heap_refs(&self.heaps), self.size)
        }

        fn reclaim(&mut self, at: Slot) {
            self.free(at);
            self.retry_due = true;
        }

        fn upload(&mut self, pos: ChunkPos, accepted: &HashSet<i32>) {
            let Some(mesh) = self.meshes.get(&pos) else {
                return;
            };
            let mut lens: Vec<(i32, SliceLens)> = accepted
                .iter()
                .filter_map(|&si| mesh.get(&si).map(|&l| (si, l)))
                .filter(|&(_, (v, i))| v > 0 && i > 0)
                .collect();
            lens.sort_unstable();
            let unheld = self.waiting.settle(pos, accepted);
            let beyond = self.waiting.beyond(pos, Some(self.eye));
            let mut no_room = beyond;
            let mut plans = Vec::new();
            for &(si, l) in &lens {
                if no_room {
                    continue;
                }
                match self.alloc(l) {
                    Some(at) => plans.push((si, at, l)),
                    None => no_room = true,
                }
            }
            let need: Need = lens.iter().map(|&(_, l)| l).collect();
            if no_room && need.vertices > 0 {
                for (_, at, _) in plans {
                    self.free(at);
                }
                if beyond {
                    self.evict(pos);
                } else {
                    self.evict_beyond(pos, need);
                }
                let lens: HashMap<i32, SliceLens> = lens.into_iter().collect();
                self.waiting.starve(
                    pos,
                    accepted
                        .iter()
                        .map(|&si| (si, lens.get(&si).copied().unwrap_or_default())),
                );
                return;
            }
            self.waiting.stop_waiting(pos, accepted);
            self.retry_due |= unheld;
            let column = self.drawn.entry(pos).or_default();
            let old: Vec<_> = accepted.iter().filter_map(|si| column.remove(si)).collect();
            for (si, (id, vo, io), l) in plans {
                column.insert(si, (id, vo, io, l));
            }
            if column.is_empty() {
                self.drawn.remove(&pos);
            }
            for (id, vo, io, _) in old {
                self.reclaim((id, vo, io));
            }
        }

        fn evict(&mut self, pos: ChunkPos) {
            if let Some(sections) = self.drawn.remove(&pos) {
                for &(id, vo, io, _) in sections.values() {
                    self.reclaim((id, vo, io));
                }
                self.waiting
                    .evicted(pos, sections.iter().map(|(&si, s)| (si, s.3)));
            }
        }

        fn evict_beyond(&mut self, pos: ChunkPos, need: Need) {
            let dist = column_dist_sq(pos, self.eye);
            let loaded = self.drawn.iter().map(|(&p, sections)| {
                let need: Need = sections.values().map(|s| s.3).collect();
                (column_dist_sq(p, self.eye), p, need)
            });
            let (victims, freed) = eviction_victims(loaded, dist, need, self.free_room());
            let can_defragment = self.can_defragment();
            self.waiting
                .evicting_for(pos, dist, &victims, freed, can_defragment);
            for (_, victim) in victims {
                self.evict(victim);
            }
        }

        fn retry(&mut self) {
            let to_add = self.max_arenas.saturating_sub(self.heaps.len()) as u64;
            let heaps = heap_refs(&self.heaps);
            let eye = Some(self.eye);
            let drawn = &self.drawn;
            let handed = self.waiting.retry(eye, &heaps, to_add, self.size, || {
                farthest_from(drawn.keys().copied(), eye)
            });
            self.handed_back += handed.len();
            self.pending.extend(
                handed
                    .into_iter()
                    .map(|(pos, sections)| (pos, sections.into_iter().collect())),
            );
        }

        fn unload(&mut self, pos: ChunkPos) {
            self.meshes.remove(&pos);
            self.waiting.forget(pos);
            if let Some(sections) = self.drawn.remove(&pos) {
                for (id, vo, io, _) in sections.into_values() {
                    self.reclaim((id, vo, io));
                }
            }
        }

        fn move_eye(&mut self, eye: DVec3) {
            if !self.waiting.is_empty() && eye_column(self.eye) != eye_column(eye) {
                self.retry_due = true;
            }
            self.eye = eye;
        }

        /// One frame: the budget recheck, last frame's hand-backs and
        /// `meshes` upload, then the retry.
        fn frame(&mut self, meshes: Vec<(ChunkPos, HashSet<i32>)>) {
            self.frame += 1;
            if !self.waiting.is_empty()
                && self.frame.is_multiple_of(BUDGET_RECHECK_FRAMES)
                && self.heaps.len() < self.max_arenas
            {
                self.retry_due = true;
            }
            let mut batch = std::mem::take(&mut self.pending);
            batch.extend(meshes);
            for (pos, sections) in batch {
                self.upload(pos, &sections);
            }
            if std::mem::take(&mut self.retry_due) {
                self.retry();
            }
        }

        /// Runs frames until nothing is due, or `limit` of them.
        fn settle(&mut self, limit: u64) {
            for _ in 0..limit {
                let growing = !self.waiting.is_empty() && self.heaps.len() < self.max_arenas;
                if self.pending.is_empty() && !self.retry_due && !growing {
                    return;
                }
                self.frame(Vec::new());
            }
        }

        fn check(&self) {
            for (id, (hv, hi)) in self.heaps.iter().enumerate() {
                let (v, i) = self
                    .drawn
                    .values()
                    .flat_map(HashMap::values)
                    .filter(|s| s.0 == id)
                    .fold((0, 0), |(v, i), s| (v + s.3.0, i + s.3.1));
                assert_eq!((hv.used(), hi.used()), (v, i), "arena {id} accounting");
            }
            for pos in self
                .waiting
                .columns
                .keys()
                .chain(self.waiting.claims.keys())
            {
                assert!(self.meshes.contains_key(pos), "{pos:?} waits but unloaded");
            }
            if self.waiting.is_empty() {
                assert_eq!(self.waiting.frontier_sq, f64::INFINITY);
            }
            if self.pending.is_empty() {
                assert!(self.waiting.claims.is_empty(), "a claim outlived its mesh");
            }
            for (pos, starved) in &self.waiting.columns {
                assert!(
                    starved.need().vertices > 0,
                    "{pos:?} waits with nothing to place"
                );
            }
            for (&pos, mesh) in &self.meshes {
                let drawn = self.drawn.get(&pos);
                let waits = |si: &i32| {
                    self.waiting
                        .columns
                        .get(&pos)
                        .is_some_and(|s| s.sections.contains_key(si))
                        || self
                            .pending
                            .iter()
                            .any(|(p, sections)| *p == pos && sections.contains(si))
                };
                for (si, &(v, i)) in mesh {
                    let current = drawn.and_then(|d| d.get(si)).is_some_and(|s| s.3 == (v, i));
                    let empty = v == 0 || i == 0;
                    let shown = if empty {
                        drawn.is_none_or(|d| !d.contains_key(si))
                    } else {
                        current
                    };
                    assert!(shown || waits(si), "{pos:?} section {si} lost");
                }
            }
        }
    }

    /// Random loads, re-meshes, unloads, moves and budget changes never lose
    /// a section, leak room or loop, and with room for everything nothing
    /// waits.
    #[test]
    fn random_streaming_keeps_every_column_drawn_or_waiting() {
        const STEPS: usize = 300;
        for seed in 0..24 {
            let mut rng = fastrand::Rng::with_seed(seed);
            let mut sim = Sim::new(4096);
            let mesh = |rng: &mut fastrand::Rng| -> SliceLens {
                if rng.bool() {
                    (0, 0)
                } else {
                    let quads = rng.u32(1..=170);
                    (quads * 4, quads * 6)
                }
            };
            for _ in 0..STEPS {
                let eye_col = eye_column(sim.eye);
                let near = |rng: &mut fastrand::Rng| {
                    ChunkPos::new(eye_col.x + rng.i32(-6..=6), eye_col.z + rng.i32(-6..=6))
                };
                let loaded: Vec<ChunkPos> = sim.meshes.keys().copied().collect();
                let mut uploads = Vec::new();
                match rng.u32(0..100) {
                    0..35 => {
                        if let Entry::Vacant(slot) = sim.meshes.entry(near(&mut rng)) {
                            let sections: HashMap<i32, SliceLens> =
                                (0..24).map(|si| (si, mesh(&mut rng))).collect();
                            uploads.push((*slot.key(), sections.keys().copied().collect()));
                            slot.insert(sections);
                        }
                    }
                    35..60 if !loaded.is_empty() => {
                        let pos = loaded[rng.usize(..loaded.len())];
                        let edited: HashSet<i32> =
                            (0..rng.usize(1..=24)).map(|_| rng.i32(0..24)).collect();
                        for &si in &edited {
                            let lens = mesh(&mut rng);
                            sim.meshes.get_mut(&pos).unwrap().insert(si, lens);
                        }
                        uploads.push((pos, edited));
                    }
                    60..75 if !loaded.is_empty() => sim.unload(loaded[rng.usize(..loaded.len())]),
                    75..85 => {
                        let to = sim.eye
                            + DVec3::new(
                                f64::from(rng.i32(-48..=48)),
                                0.0,
                                f64::from(rng.i32(-48..=48)),
                            );
                        sim.move_eye(to);
                    }
                    _ => sim.max_arenas = rng.usize(1..=5).max(sim.heaps.len()),
                }
                sim.frame(uploads);
                sim.settle(600);
                sim.check();
            }
            sim.max_arenas = usize::MAX;
            sim.retry_due = true;
            sim.settle(100_000);
            sim.check();
            assert!(
                sim.waiting.is_empty(),
                "seed {seed}: columns wait with room for all"
            );
            // A column coming back again and again would outrun the steps.
            assert!(
                sim.handed_back < STEPS,
                "seed {seed}: {} hand-backs in {STEPS} steps",
                sim.handed_back
            );
        }
    }

    /// Sections of 10 vertices each.
    fn sized<const N: usize>(sections: [i32; N]) -> [(i32, SliceLens); N] {
        sections.map(|s| (s, (10, 15)))
    }

    #[test]
    fn a_column_needs_its_waiting_sections_newest_meshes() {
        let pos = ChunkPos::new(1, 0);
        let mut waiting = Waitlist::default();
        waiting.starve(pos, [(0, (10, 15)), (1, (20, 30))]);
        waiting.starve(pos, [(1, (5, 6)), (2, (40, 60))]);
        let need = waiting.columns[&pos].need();
        assert_eq!((need.vertices, need.max_vertices), (55, 40));
        waiting.stop_waiting(pos, &HashSet::from([2]));
        let need = waiting.columns[&pos].need();
        assert_eq!((need.vertices, need.max_vertices), (15, 10));
    }

    #[test]
    fn an_eviction_keeps_newer_waiting_sizes() {
        let pos = ChunkPos::new(1, 0);
        let mut waiting = Waitlist::default();
        waiting.starve(pos, [(3, (500, 750))]);
        waiting.evicted(pos, [(3, (20, 30)), (4, (10, 15))]);
        let need = waiting.columns[&pos].need();
        assert_eq!((need.vertices, need.max_vertices), (510, 500));
    }

    #[test]
    fn the_last_claim_settling_lets_the_rest_retry() {
        let (claimed, other) = (ChunkPos::new(1, 0), ChunkPos::new(2, 0));
        let mut waiting = Waitlist::default();
        waiting.starve(claimed, sized([0, 1]));
        waiting.starve(other, sized([0]));
        waiting.hand_back(claimed, true);
        assert!(!waiting.settle(claimed, &HashSet::from([0])));
        assert!(waiting.settle(claimed, &HashSet::from([1])));
    }

    #[test]
    fn placed_sections_leave_the_waitlist() {
        let pos = ChunkPos::new(1, 0);
        let mut waiting = Waitlist::default();
        waiting.starve(pos, sized([0, 1]));
        waiting.pull_frontier(0.0);
        waiting.fragmented.insert(pos);
        waiting.stop_waiting(pos, &HashSet::from([0]));
        assert!(waiting.is_fragmented());
        waiting.stop_waiting(pos, &HashSet::from([1]));
        assert!(waiting.is_empty());
        assert!(!waiting.is_fragmented());
        assert_eq!(waiting.frontier_sq, f64::INFINITY);
    }

    #[test]
    fn the_frontier_goes_once_nothing_waits() {
        let at = DVec3::new(8.0, 0.0, 8.0);
        let eye = Some(at);
        let (near, far) = (ChunkPos::new(1, 0), ChunkPos::new(4, 0));
        let mut waiting = Waitlist::default();
        assert!(!waiting.beyond(far, eye));

        waiting.starve(near, sized([0, 1]));
        waiting.starve(far, sized([0, 1]));
        waiting.pull_frontier(column_dist_sq(far, at));
        assert!(waiting.beyond(far, eye));
        assert!(!waiting.beyond(near, eye));
        assert!(!waiting.beyond(far, None));

        // One still waits, so the frontier holds.
        assert_eq!(waiting.hand_back(far, false).map(|s| s.len()), Some(2));
        assert!(waiting.beyond(far, eye));
        // Handed back with a claim, the last one holds it until a mesh of
        // every section it was handed back for reaches upload.
        assert!(waiting.hand_back(near, true).is_some());
        assert!(!waiting.is_empty());
        assert!(waiting.beyond(far, eye));
        waiting.settle(near, &HashSet::from([0]));
        assert!(waiting.beyond(far, eye));
        waiting.settle(near, &HashSet::from([1]));
        assert!(waiting.is_empty());
        assert!(!waiting.beyond(far, eye));

        // An unload of the last one drops it too, claim and all.
        waiting.starve(near, sized([0]));
        waiting.pull_frontier(0.0);
        waiting.hand_back(near, true);
        waiting.forget(near);
        assert!(waiting.is_empty());
        assert!(!waiting.beyond(far, eye));
    }
}

/// Eternal: the camera frustum swept away from the light, as planes a shadow
/// caster must be inside of to shadow anything in view (Iris's shadow
/// culling). The camera planes facing the light hold as they are; each pair
/// of one facing it and one turned away adds the plane through both that
/// runs along the light, the frustum's silhouette swept out. Any blend of
/// two planes with non-negative weights keeps the whole frustum inside, so
/// every such pair is safe to cull by, adjacent or not.
fn extruded_view_planes(view: &[[f32; 4]; 6], light: [f32; 3]) -> ([[f32; 4]; 16], u32) {
    let facing = |p: &[f32; 4]| p[0] * light[0] + p[1] * light[1] + p[2] * light[2];
    let mut out = [[0.0; 4]; 16];
    let mut n = 0;
    for p in view {
        if facing(p) >= 0.0 {
            out[n] = *p;
            n += 1;
        }
    }
    for a in view {
        let fa = facing(a);
        if fa < 0.0 {
            continue;
        }
        for b in view {
            let fb = facing(b);
            if fb >= 0.0 || n == out.len() {
                continue;
            }
            // -fb * a + fa * b: both weights >= 0, normal across the light.
            let plane: [f32; 4] = std::array::from_fn(|k| -fb * a[k] + fa * b[k]);
            let len = (plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2]).sqrt();
            if len > 1e-6 {
                out[n] = plane.map(|v| v / len);
                n += 1;
            }
        }
    }
    (out, n as u32)
}

#[cfg(test)]
mod water_runs_tests {
    use super::*;

    /// The map-and-lists version [`water_runs`] replaced.
    fn reference(water: &[WaterSection]) -> Vec<usize> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let at: HashMap<[i32; 3], usize> = water
            .iter()
            .enumerate()
            .map(|(i, w)| (w.section, i))
            .collect();
        let mut nearer: Vec<Vec<usize>> = vec![Vec::new(); water.len()];
        let mut waiting = vec![0u32; water.len()];
        for (i, w) in water.iter().enumerate() {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let n = [w.section[0] + dx, w.section[1] + dy, w.section[2] + dz];
                        if let Some(&j) = at.get(&n)
                            && j > i
                        {
                            nearer[i].push(j);
                            waiting[j] += 1;
                        }
                    }
                }
            }
        }
        let arenas = water
            .iter()
            .map(|w| w.arena as usize + 1)
            .max()
            .unwrap_or(0);
        let mut ready: Vec<BinaryHeap<Reverse<usize>>> =
            (0..arenas).map(|_| BinaryHeap::new()).collect();
        for (i, w) in water.iter().enumerate() {
            if waiting[i] == 0 {
                ready[w.arena as usize].push(Reverse(i));
            }
        }
        let mut order = Vec::new();
        let mut current = water.first().map_or(0, |w| w.arena as usize);
        while order.len() < water.len() {
            let next = match ready[current].pop() {
                Some(Reverse(i)) => i,
                None => {
                    let Some(arena) = (0..arenas)
                        .filter_map(|a| ready[a].peek().map(|&Reverse(i)| (i, a)))
                        .min()
                        .map(|(_, a)| a)
                    else {
                        break;
                    };
                    current = arena;
                    continue;
                }
            };
            order.push(next);
            for &j in &nearer[next] {
                waiting[j] -= 1;
                if waiting[j] == 0 {
                    ready[water[j].arena as usize].push(Reverse(j));
                }
            }
        }
        order
    }

    fn sections(seed: u64, n: usize, spread: i32, arenas: u16) -> Vec<WaterSection> {
        let mut x = seed;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut water: Vec<WaterSection> = (0..n)
            .map(|_| WaterSection {
                distance: (next() % 100_000) as f64,
                arena: (next() % u64::from(arenas)) as u16,
                slot: 0,
                section: [
                    (next() % spread as u64) as i32 - spread / 2,
                    (next() % 6) as i32 - 4,
                    (next() % spread as u64) as i32 - spread / 2,
                ],
                key: (0, 0),
            })
            .collect();
        water.sort_by(|a, b| b.distance.total_cmp(&a.distance));
        water
    }

    /// Eternal: while [`water_order_cell`] stays the same, no two touching
    /// sections swap which is farther from the eye.
    #[test]
    fn water_order_cell_covers_every_touching_pair() {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 1_000_000) as f64 / 1_000_000.0
        };
        let dist = |eye: DVec3, s: [i32; 3]| {
            let c = DVec3::new(
                s[0] as f64 * 16.0 + 8.0,
                s[1] as f64 * 16.0 + 8.0,
                s[2] as f64 * 16.0 + 8.0,
            );
            (c - eye).length_squared()
        };
        let mut same = 0;
        for _ in 0..20_000 {
            let a = DVec3::new(
                next() * 96.0 - 48.0,
                next() * 96.0 - 48.0,
                next() * 96.0 - 48.0,
            );
            let b = a + DVec3::new(next() * 6.0 - 3.0, next() * 6.0 - 3.0, next() * 6.0 - 3.0);
            if water_order_cell(a) != water_order_cell(b) {
                continue;
            }
            same += 1;
            for sx in -4..4 {
                for sy in -4..4 {
                    for sz in -4..4 {
                        let s = [sx, sy, sz];
                        for d in [-1, 0, 1] {
                            for e in [-1, 0, 1] {
                                for f in [-1, 0, 1] {
                                    let n = [sx + d, sy + e, sz + f];
                                    let at_a = dist(a, s) - dist(a, n);
                                    let at_b = dist(b, s) - dist(b, n);
                                    if at_a != 0.0 && at_b != 0.0 {
                                        assert_eq!(
                                            at_a > 0.0,
                                            at_b > 0.0,
                                            "{a:?} {b:?} {s:?} {n:?}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(same > 1000, "too few pairs in one cell: {same}");
    }

    #[test]
    #[ignore]
    fn bench_water_runs() {
        for arenas in [1u16, 3, 8, 24] {
            let mut water = Vec::new();
            let mut x = 88172645463325252u64;
            for sx in -12..=12 {
                for sz in -12..=12 {
                    for sy in -1..4 {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        let c = DVec3::new(
                            sx as f64 * 16.0 + 8.0,
                            sy as f64 * 16.0 + 8.0,
                            sz as f64 * 16.0 + 8.0,
                        );
                        water.push(WaterSection {
                            distance: (c - DVec3::new(3.0, 70.0, 5.0)).length_squared(),
                            arena: (x % u64::from(arenas)) as u16,
                            slot: 0,
                            section: [sx, sy, sz],
                            key: (0, 0),
                        });
                    }
                }
            }
            water.sort_by(|a, b| b.distance.total_cmp(&a.distance));
            let _ = water_runs(&water);
            let t = std::time::Instant::now();
            for _ in 0..200 {
                std::hint::black_box(water_runs(std::hint::black_box(&water)));
            }
            let runs = runs_of(&water, &water_runs(&water)).len();
            eprintln!(
                "ZZ arenas {arenas}: {} sections, {:.3} ms, {runs} runs",
                water.len(),
                t.elapsed().as_secs_f64() * 1000.0 / 200.0
            );
        }
    }

    #[test]
    fn grid_index_orders_like_the_map() {
        for seed in 1..40 {
            let water = sections(seed, 300, 12, 3);
            assert_eq!(water_runs(&water), reference(&water), "seed {seed}");
        }
        // Spread past the grid's limit: the map fallback.
        let mut far = sections(7, 50, 4, 2);
        far[3].section[0] = 1 << 20;
        assert_eq!(water_runs(&far), reference(&far));
        assert!(water_runs(&[]).is_empty());
    }
}
